use std::fs;
use std::path::Path;

use rusqlite::Connection;
use tempfile::tempdir;

use winopti_core::metrics_history::{
    classify_event, EventCategory, MetricSample, MetricsStore, MinuteAggregator, RANGE_24H,
};
use winopti_core::ps_runner::{check_script, ps_single_quote, run_ps, PsError};
use winopti_core::safety_guard::{
    is_protected_path, is_protected_process_name, is_safe_to_touch_file, PreOpBackupManager,
    QuarantineVault,
};
use winopti_core::sre_policy::{
    disk_alert_due, SREPolicyConfig, SREPolicyEngine, DISK_ALERT_EVERY_SECS,
};

#[test]
fn static_av_friendly_and_zero_emoji_guardrails() {
    let crates_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir");
    let forbidden = [
        concat!("-", "Encoded", "Command"),
        concat!("ExecutionPolicy", " Bypass"),
        concat!("WindowStyle", " Hidden"),
        concat!("Add-Type", " -TypeDefinition"),
        concat!("vss", "admin"),
        concat!("task", "kill"),
        concat!("Set-", "MpPreference"),
    ];
    let mut violations = Vec::new();
    let mut emoji_hits = Vec::new();
    visit_rs(crates_root, &mut |path, src| {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let skip_av = name == "ps_runner.rs" || name == "security_and_parity.rs";
        if !skip_av {
            let low = src.to_ascii_lowercase();
            for pat in forbidden {
                if low.contains(&pat.to_ascii_lowercase()) {
                    violations.push(format!("{}: contiene '{}'", path.display(), pat));
                }
            }
        }
        for ch in src.chars() {
            let cp = ch as u32;
            if (0x1F300..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp) {
                emoji_hits.push(format!("{}: U+{:X}", path.display(), cp));
            }
        }
    });
    assert!(
        violations.is_empty(),
        "Patrones AV prohibidos:\n{}",
        violations.join("\n")
    );
    assert!(
        emoji_hits.is_empty(),
        "Emojis prohibidos:\n{}",
        emoji_hits.join("\n")
    );
}

fn visit_rs(dir: &Path, cb: &mut impl FnMut(&Path, &str)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().and_then(|s| s.to_str()) == Some("target") {
                continue;
            }
            visit_rs(&p, cb);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            if let Ok(txt) = fs::read_to_string(&p) {
                cb(&p, &txt);
            }
        }
    }
}

#[test]
fn safety_guard_whitelists_and_quarantine_roundtrip() {
    assert!(is_protected_path(
        Path::new(r"C:\Windows\System32\cmd.exe"),
        false
    ));
    assert!(!is_protected_path(
        Path::new(r"C:\Windows\Temp\x.tmp"),
        true
    ));
    assert!(is_protected_process_name("bdservicehost.exe"));
    assert!(is_protected_process_name("OneDrive.exe"));

    let dir = tempdir().unwrap();
    let sample = dir.path().join("junk_test.log");
    fs::write(&sample, b"residuo de prueba").unwrap();
    assert!(is_safe_to_touch_file(&sample, false, true).0);

    let vault = QuarantineVault::new(Some(dir.path())).unwrap();
    let (ok, _msg, rec) = vault.quarantine_path(&sample, "Basura:Logs", false, true);
    assert!(ok);
    let rec = rec.unwrap();
    assert!(!sample.exists());
    assert_eq!(vault.list_items().len(), 1);

    let (ok_r, _) = vault.restore_item(&rec.item_id);
    assert!(ok_r);
    assert!(sample.exists());
    assert!(vault.list_items().is_empty());
}

/// Retencion de la v0.6.10 que la 1.0.1 recupera: al abrir se borran solo los lotes `Basura:*`
/// con mas de 30 dias; lo reciente y lo que no es Basura se conserva.
#[test]
fn vault_retention_purges_only_old_junk_and_runs_at_startup() {
    let dir = tempdir().unwrap();
    let vault = QuarantineVault::new(Some(dir.path())).unwrap();
    let mut ids = Vec::new();
    for (name, cat) in [
        ("viejo.tmp", "Basura:Sistema"),
        ("reciente.tmp", "Basura:Sistema"),
        ("foto.jpg", "Duplicados"),
    ] {
        let p = dir.path().join(name);
        fs::write(&p, b"contenido de prueba").unwrap();
        let (ok, _, rec) = vault.quarantine_path(&p, cat, false, true);
        assert!(ok, "{name}");
        ids.push(rec.unwrap());
    }
    // Fechas: viejo y foto con 45 dias; reciente con 18 dias.
    let old = (chrono::Local::now() - chrono::Duration::days(45)).to_rfc3339();
    let recent = (chrono::Local::now() - chrono::Duration::days(18)).to_rfc3339();
    let raw = fs::read_to_string(&vault.manifest_path).unwrap();
    let mut items: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap();
    for it in &mut items {
        let date = if it["original_path"]
            .as_str()
            .unwrap()
            .ends_with("reciente.tmp")
        {
            &recent
        } else {
            &old
        };
        it["quarantined_at"] = serde_json::Value::String(date.clone());
    }
    fs::write(&vault.manifest_path, serde_json::to_string(&items).unwrap()).unwrap();

    let (purged, freed) = vault.purge_expired_items(30, true);
    assert_eq!(purged, 1);
    assert!(freed > 0);
    assert!(!Path::new(&ids[0].vault_path).exists());
    assert!(Path::new(&ids[1].vault_path).exists());
    assert!(Path::new(&ids[2].vault_path).exists());
    let left: Vec<String> = vault.list_items().into_iter().map(|r| r.category).collect();
    assert_eq!(left.len(), 2);
    assert!(left.contains(&"Duplicados".to_string()));

    // La app la lanza sola al abrir (no solo con el boton de la Boveda).
    let main_rs = include_str!("../../winopti-app/src/main.rs");
    assert!(main_rs.contains("self.storage.spawn_vault_retention()"));
}

#[test]
fn backup_pruning_keeps_last_20() {
    let dir = tempdir().unwrap();
    let mgr = PreOpBackupManager::new(Some(dir.path())).unwrap();
    for i in 0..25 {
        fs::create_dir_all(
            mgr.backups_dir
                .join(format!("20261202_1000{i:02}_ai_boost")),
        )
        .unwrap();
    }
    fs::create_dir_all(mgr.backups_dir.join("20261202_110000_limpieza")).unwrap();
    let removed = mgr.prune_operation_snapshots("ai_boost", 20);
    assert_eq!(removed, 5);
}

#[test]
fn sre_adaptive_backoff_grows_after_ineffective_relief() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("config.json"),
        r#"{
  "auto_ram_relief_enabled": true,
  "ram_threshold_gb": 2.0,
  "hysteresis_seconds": 300,
  "consecutive_breaches_required": 1
}"#,
    )
    .unwrap();
    let mut eng = SREPolicyEngine::new(Some(dir.path())).unwrap();

    // Primer alivio: si no libera memoria, la pausa sigue en 5 min tras el primer fallo.
    assert!(eng.evaluate_ram_pressure(1.0, Some(1000.0)));
    assert_eq!(eng.current_relief_cooldown_secs(), 300);
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 300);
    assert!(!eng.evaluate_ram_pressure(1.0, Some(1299.0)));

    // Segundo fallo seguido: la pausa crece a 15, 30 y 60 min, con tope en 60.
    assert!(eng.evaluate_ram_pressure(1.0, Some(1300.0)));
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 900);
    assert!(!eng.evaluate_ram_pressure(1.0, Some(2199.0)));
    assert!(eng.evaluate_ram_pressure(1.0, Some(2200.0)));
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 1800);
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 3600);
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 3600);

    // Un alivio efectivo devuelve la pausa normal.
    eng.record_auto_relief_outcome(128.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 300);

    // Superar el umbral por poco no borra la pausa ampliada; hacerlo con holgura si.
    eng.record_auto_relief_outcome(0.0);
    eng.record_auto_relief_outcome(0.0);
    assert_eq!(eng.current_relief_cooldown_secs(), 900);
    assert!(!eng.evaluate_ram_pressure(2.1, Some(2300.0)));
    assert_eq!(eng.current_relief_cooldown_secs(), 900);
    assert!(!eng.evaluate_ram_pressure(2.4, Some(2310.0)));
    assert_eq!(eng.current_relief_cooldown_secs(), 300);
}

#[test]
fn sre_policy_parses_v0610_config_and_enforces_hysteresis() {
    let dir = tempdir().unwrap();
    let cfg_path = dir.path().join("config.json");
    fs::write(
        &cfg_path,
        r#"{
  "auto_ram_relief_enabled": true,
  "ram_threshold_gb": 2.1,
  "hysteresis_seconds": 300,
  "consecutive_breaches_required": 3,
  "theme_mode": "light",
  "language": "es",
  "daily_watch_hours": [9, 14, 19],
  "extra_future_key": 123
}"#,
    )
    .unwrap();

    let mut eng = SREPolicyEngine::new(Some(dir.path())).unwrap();
    assert_eq!(eng.config.ram_threshold_gb, 2.1);
    assert_eq!(eng.config.theme_mode, "light");

    assert!(!eng.evaluate_ram_pressure(1.5, Some(1000.0)));
    assert!(!eng.evaluate_ram_pressure(1.4, Some(1002.0)));
    assert!(eng.evaluate_ram_pressure(1.3, Some(1004.0)));
    assert!(!eng.evaluate_ram_pressure(1.1, Some(1010.0)));
    assert!(!eng.evaluate_ram_pressure(1.1, Some(1012.0)));
    assert!(!eng.evaluate_ram_pressure(1.1, Some(1014.0)));
    assert!(!eng.evaluate_ram_pressure(1.2, Some(1320.0)));
    assert!(!eng.evaluate_ram_pressure(1.2, Some(1322.0)));
    assert!(eng.evaluate_ram_pressure(1.2, Some(1324.0)));

    eng.record_audit_event("usuario", "AI Boost", "Libre 2.1 -> 2.4 GB", 300.0)
        .unwrap();
    eng.record_audit_event("usuario", "AI Boost", "Libre 2.1 -> 2.4 GB", 300.0)
        .unwrap();
    assert_eq!(eng.read_recent_audit(10).len(), 1);
    let _ = SREPolicyConfig::default();
    // Claves nuevas de la 1.0.0 (ventana Configuracion): un config.json viejo las toma por defecto.
    assert!(eng.config.animations_enabled);
    assert_eq!(eng.config.last_disk_alert_ts, 0.0);
    assert_eq!(eng.config.storage_alert_threshold_gb, 2.0);
}

#[test]
fn disk_alert_waits_a_day_and_can_be_turned_off() {
    let day = DISK_ALERT_EVERY_SECS;
    // Queda 1,5 GB de 256 GB y el umbral es 2 GB: avisa la primera vez.
    assert!(disk_alert_due(2.0, 1.5, 256.0, 0.0, 1_000_000.0));
    // No repite antes de un dia; si despues sigue lleno, vuelve a avisar.
    assert!(!disk_alert_due(
        2.0,
        1.5,
        256.0,
        1_000_000.0,
        1_000_000.0 + day - 1.0
    ));
    assert!(disk_alert_due(
        2.0,
        1.5,
        256.0,
        1_000_000.0,
        1_000_000.0 + day
    ));
    // Con espacio suficiente, umbral 0 (apagada) o sin dato del disco: no avisa.
    assert!(!disk_alert_due(2.0, 2.5, 256.0, 0.0, 1_000_000.0));
    assert!(!disk_alert_due(0.0, 0.1, 256.0, 0.0, 1_000_000.0));
    assert!(!disk_alert_due(2.0, 0.0, 0.0, 0.0, 1_000_000.0));
    // Si el reloj del equipo retrocedio, no se queda callada para siempre.
    assert!(disk_alert_due(2.0, 1.5, 256.0, 9_000_000.0, 1_000_000.0));
}

#[test]
fn metrics_store_migrates_legacy_7col_and_aggregates_initial_10s() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("metrics.sqlite");
    {
        let con = Connection::open(&db).unwrap();
        con.execute_batch(
            "CREATE TABLE samples (
                ts INTEGER PRIMARY KEY,
                ram_free_gb REAL NOT NULL,
                ram_total_gb REAL NOT NULL,
                cpu_pct REAL NOT NULL,
                cpu_temp_c REAL,
                disk_free_gb REAL,
                app_ram_mb REAL
            );
            INSERT INTO samples VALUES (1000, 6.0, 16.0, 22.0, 58.0, 120.0, 110.0);",
        )
        .unwrap();
    }

    let store = MetricsStore::open(db).unwrap();
    store
        .add(
            &MetricSample {
                ts: 1900,
                ram_free_gb: 5.5,
                ram_total_gb: 16.0,
                cpu_pct: 35.0,
                cpu_temp_c: Some(61.0),
                disk_free_gb: Some(119.5),
                app_ram_mb: Some(115.0),
                disk_active_pct: Some(42.0),
                commit_pct: Some(68.0),
                gpu_vram_mb: Some(512.0),
                net_kbps: Some(320.0),
            },
            Some(2000),
        )
        .unwrap();
    let rows = store.query(RANGE_24H, Some(2000), 720).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].disk_active_pct, Some(42.0));

    let mut agg = MinuteAggregator::new(60.0, Some(10.0));
    assert!(agg
        .add(
            6.0,
            16.0,
            20.0,
            None,
            Some(10.0),
            Some(50.0),
            None,
            None,
            Some(100.0)
        )
        .is_none());
    let first = agg.add(
        5.5,
        16.0,
        25.0,
        None,
        Some(15.0),
        Some(55.0),
        None,
        None,
        Some(110.0),
    );
    assert!(first.is_some());
    assert!(agg
        .add(5.0, 16.0, 30.0, None, None, None, None, None, Some(130.0))
        .is_none());
    assert!(agg
        .add(5.0, 16.0, 35.0, None, None, None, None, None, Some(170.0))
        .is_some());
    assert_eq!(
        classify_event("usuario", "AI Boost"),
        Some(EventCategory::Boost)
    );
}

#[test]
fn ps_runner_blocks_evasion_and_executes_clean_script() {
    assert!(matches!(
        check_script("powershell -EncodedCommand AAA"),
        Err(PsError::ForbiddenPattern(_))
    ));
    assert!(matches!(
        check_script("Add-Type -TypeDefinition 'x'"),
        Err(PsError::ForbiddenPattern(_))
    ));
    assert_eq!(ps_single_quote("O'Brien"), "'O''Brien'");
    let res = run_ps("[Console]::Out.Write('ok_rust')").unwrap();
    assert_eq!(res.returncode, 0);
    assert_eq!(res.stdout, "ok_rust");
}

#[test]
fn quarantine_many_commits_in_steps_and_never_overwrites_a_bad_manifest() {
    use winopti_core::safety_guard::{BUNDLE_COMMIT_EVERY, MANIFEST_COMMIT_EVERY};
    assert_eq!(MANIFEST_COMMIT_EVERY, 50);
    assert_eq!(BUNDLE_COMMIT_EVERY, 500);

    // 1) manifest.json danado: se guarda una copia y el lote queda registrado completo
    //    (120 elementos = confirmaciones de 50 + 50 + 20).
    let dir = tempdir().unwrap();
    let vault = QuarantineVault::new(Some(dir.path())).unwrap();
    fs::write(&vault.manifest_path, "{ esto no es json").unwrap();
    let src = dir.path().join("lote");
    fs::create_dir_all(&src).unwrap();
    let entries: Vec<(std::path::PathBuf, String)> = (0..120)
        .map(|i| {
            let p = src.join(format!("residuo_{i:03}.tmp"));
            fs::write(&p, format!("dato {i}")).unwrap();
            (p, "Basura:Prueba".to_string())
        })
        .collect();
    let res = vault.quarantine_many(&entries, false, None, None);
    assert_eq!(res.moved, 120);
    assert!(!res.interrupted);
    assert_eq!(vault.list_items().len(), 120);
    assert!(entries.iter().all(|(p, _)| !p.exists()));
    let backups: Vec<_> = fs::read_dir(&vault.root_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("manifest.corrupt-")
        })
        .collect();
    assert!(!backups.is_empty());
    assert_eq!(
        fs::read_to_string(backups[0].path()).unwrap(),
        "{ esto no es json"
    );

    // 2) manifest.json ilegible (una carpeta en su lugar): no se mueve nada, porque nada debe
    //    quedar en la Boveda sin registro de restauracion.
    let dir2 = tempdir().unwrap();
    let vault2 = QuarantineVault::new(Some(dir2.path())).unwrap();
    fs::create_dir_all(&vault2.manifest_path).unwrap();
    let keep = dir2.path().join("intacto.tmp");
    fs::write(&keep, b"no tocar").unwrap();
    let res2 = vault2.quarantine_many(
        &[(keep.clone(), "Basura:Prueba".to_string())],
        false,
        None,
        None,
    );
    assert_eq!(res2.moved, 0);
    assert!(res2.interrupted);
    assert_eq!(res2.remaining.len(), 1);
    assert!(keep.exists());
}

#[test]
fn two_vault_instances_writing_at_once_never_lose_restore_records() {
    // La interfaz y una tarea abren cada una su QuarantineVault sobre la misma carpeta.
    let tmp = tempdir().unwrap();
    let base = tmp.path().to_path_buf();
    let src_dir = base.join("origen");
    fs::create_dir_all(&src_dir).unwrap();
    let mut handles = Vec::new();
    for worker in 0..4 {
        let base = base.clone();
        let src_dir = src_dir.clone();
        handles.push(std::thread::spawn(move || {
            let vault = QuarantineVault::new(Some(&base)).unwrap();
            for i in 0..15 {
                let f = src_dir.join(format!("w{worker}_{i}.txt"));
                fs::write(&f, format!("contenido {worker} {i}")).unwrap();
                let (ok, msg, _) = vault.quarantine_path(&f, "Prueba:Concurrente", true, true);
                assert!(ok, "{msg}");
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let records = QuarantineVault::new(Some(&base)).unwrap().list_items();
    assert_eq!(
        records.len(),
        60,
        "cada archivo movido debe conservar su registro"
    );
}
