use std::collections::HashMap;
use tempfile::tempdir;
use winopti_apps::{
    bulk_upgrade_skip_reason, can_upgrade, classify_startup_item, classify_third_party_services,
    classify_winget_failure, decode_userassist_name, ensure_winget_direct_download,
    format_app_last_used, format_last_used, lookup_usage_ts, msi_packed_guid, parse_display_icon,
    parse_display_icon_spec, parse_schtasks_logon_csv, parse_userassist_blob, parse_winget_show,
    parse_winget_upgrade_output, retired_reason, startup_approved_payload, upgrade_block_reason,
    InstalledApp, ServiceRow,
};

#[test]
fn parses_winget_upgrade_table_es_and_en_with_unicode_columns() {
    let es_table = "\
- \r
Nombre                   Id                         Versión   Disponible Origen\r
--------------------------------------------------------------------------------\r
Git                      Git.Git                    2.46.0    2.47.1     winget\r
Visual Studio Code       Microsoft.VisualStudioCode 1.94.2    1.95.3     winget\r
2 actualizaciones disponibles.\r
";
    let rows = parse_winget_upgrade_output(es_table);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, "Git.Git");
    assert_eq!(rows[0].available, "2.47.1");
    assert_eq!(rows[1].name, "Visual Studio Code");
}

#[test]
fn handles_upgrade_exceptions_bulk_skips_and_failures() {
    let vcpp = InstalledApp {
        name: "Microsoft Visual C++ 2015-2022 Redistributable (x64)".to_string(),
        version: "14.40.33810.0".to_string(),
        available_version: "14.42.34433.0".to_string(),
        protected_reason: "Componente critico de sistema, seguridad o runtime".to_string(),
        ..Default::default()
    };
    assert!(can_upgrade(&vcpp));
    assert!(!bulk_upgrade_skip_reason(&vcpp).is_empty());

    let teams_old = InstalledApp {
        name: "Teams Machine-Wide Installer".to_string(),
        available_version: "1.7.0".to_string(),
        ..Default::default()
    };
    assert!(!retired_reason(&teams_old).is_empty());
    assert!(!can_upgrade(&teams_old));

    let py = InstalledApp {
        name: "Python 3.12.7".to_string(),
        version: "3.12.7".to_string(),
        available_version: "3.13.0".to_string(),
        ..Default::default()
    };
    assert!(!bulk_upgrade_skip_reason(&py).is_empty());

    let (cat, _msg, url) = classify_winget_failure(
        1,
        "El instalador falló 1603. Consulta https://example.com/setup",
    );
    assert_eq!(cat, "needs_interactive");
    assert_eq!(url, "https://example.com/setup");
}

#[test]
fn parses_winget_show_display_icon_and_msi_guid_safely() {
    let show = concat!(
        "Nombre: Git\r\n",
        "Editor: The Git Development Community\r\n",
        "Página principal: https://git-scm.com/\r\n",
        "Descripción: Distributed version control system\r\n",
        "  for fast collaboration.\r\n",
        "Licencia: GPL-2.0\r\n",
    );
    let info = parse_winget_show(show);
    assert_eq!(info.publisher, "The Git Development Community");
    assert_eq!(info.homepage, "https://git-scm.com/");
    assert!(info.description.contains("for fast collaboration."));

    assert_eq!(
        msi_packed_guid("{12345678-1234-5678-1234-567812345678}"),
        "87654321432187652143658721436587"
    );
    assert_eq!(parse_display_icon(r"\\servidor\share\app.exe,0"), "");
    assert_eq!(
        parse_display_icon(r#""C:\Windows\System32\notepad.exe",0"#),
        r"C:\Windows\System32\notepad.exe"
    );
    assert!(upgrade_block_reason(&InstalledApp {
        upgrade_status: "editor_only".to_string(),
        ..Default::default()
    })
    .contains("actualizador propio"));
}

#[test]
fn ensures_winget_direct_download_preserves_existing_keys_and_backups() {
    let dir = tempdir().unwrap();
    let cfg = dir.path().join("settings.json");
    std::fs::write(&cfg, "{\"visual\":{\"progressBar\":\"accent\"}}\n").unwrap();
    let res1 = ensure_winget_direct_download(Some(&cfg));
    assert_eq!(res1, "aplicado");
    let res2 = ensure_winget_direct_download(Some(&cfg));
    assert_eq!(res2, "ok");
    let raw = std::fs::read_to_string(&cfg).unwrap();
    assert!(raw.contains("\"wininet\""));
    assert!(raw.contains("\"progressBar\""));
    assert!(dir.path().join("settings.json.winoptiai.bak").exists());
}

#[test]
fn usage_telemetry_rot13_userassist_and_lookup_work_accurately() {
    let now = 1_764_700_000.0;
    assert_eq!(format_last_used(now - 60.0, Some(now)), "Hoy");
    assert_eq!(format_last_used(now - 86_400.0, Some(now)), "Ayer");
    assert!(format_app_last_used(0.0, now - 86_400.0 * 60.0, Some(now)).starts_with("Inst. "));

    let decoded = decode_userassist_name("P:\\Cebtenz Svyrf\\Tvg\\ovt.rkr");
    assert_eq!(decoded, r"C:\Program Files\Git\big.exe");
    assert_eq!(parse_userassist_blob(&[0u8; 40]), 0.0);

    let mut usage = HashMap::new();
    usage.insert("__norm:excel".to_string(), now - 120.0);
    assert!(lookup_usage_ts(&usage, "Microsoft 365 Apps", "", "") > 0.0);
    assert_eq!(
        lookup_usage_ts(&usage, "Microsoft 365 Language Pack", "", ""),
        0.0
    );
}

#[test]
fn startup_classifier_payload_schtasks_and_services_behave_accurately() {
    let now = 1_764_700_000.0;
    let (rec_sec, _, _, prot) = classify_startup_item(
        "SecurityHealth",
        r"C:\Windows\System32\SecurityHealthSystray.exe",
        0.0,
        20.0,
        "",
        "Sistema",
        Some(now),
    );
    assert_eq!(rec_sec, "MANTENER");
    assert!(prot);

    let (rec_stale, _, _, _) = classify_startup_item(
        "Spotify",
        r"C:\Users\u\AppData\Roaming\Spotify\Spotify.exe",
        now - 40.0 * 86_400.0,
        180.0,
        "",
        "Usuario",
        Some(now),
    );
    assert_eq!(rec_stale, "DESACTIVAR");

    assert_eq!(startup_approved_payload(true, None)[0], 0x02);
    assert_eq!(startup_approved_payload(false, Some(now))[0], 0x03);

    let csv = "\"Host\",\"Nombre de tarea\",\"Siguiente\",\"Estado\",\"Modo\",\"Ultima\",\"Resultado\",\"Autor\",\"Tarea que se ejecutara\",\"Tipo de programacion\"\n\
    \"PC\",\"\\Custom\\SlackAuto\",\"N/D\",\"Listo\",\"No\",\"N/D\",\"0\",\"Slack\",\"C:\\Apps\\slack.exe\",\"Al iniciar sesion\"\n\
    \"PC\",\"\\Microsoft\\Windows\\WinTask\",\"N/D\",\"Listo\",\"No\",\"N/D\",\"0\",\"Microsoft\",\"sc.exe\",\"Al iniciar sesion\"\n";
    let tasks = parse_schtasks_logon_csv(csv, &HashMap::new(), &HashMap::new(), Some(now));
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].name, "SlackAuto");

    let svcs = classify_third_party_services(
        &[
            ServiceRow {
                name: "SysSvc".into(),
                display_name: "SystemSvc".into(),
                path_name: r"C:\Windows\System32\svchost.exe -k netsvcs".into(),
                start_mode: "Auto".into(),
            },
            ServiceRow {
                name: "OllamaSvc".into(),
                display_name: "Ollama Local".into(),
                path_name: r"C:\Apps\ollama\ollama.exe serve".into(),
                start_mode: "Auto".into(),
            },
        ],
        &HashMap::new(),
        &HashMap::new(),
        Some(now),
    );
    assert_eq!(svcs.len(), 1);
    assert_eq!(svcs[0].name, "Ollama Local");
}

#[test]
fn uninstall_and_service_commands_are_safe_and_verdicts_honest() {
    use winopti_apps::app_manager::{
        cmd_shell_line, normalize_uninstall_command, uninstall_verdict,
    };
    use winopti_apps::startup_manager::sc_config_start_args;

    // cmd.exe /d /s /c "<linea>": se conservan las comillas de las rutas con espacios.
    assert_eq!(
        cmd_shell_line(r#"  "C:\Program Files\App\unins000.exe" /SILENT  "#),
        r#"/d /s /c ""C:\Program Files\App\unins000.exe" /SILENT""#
    );
    // MsiExec /I abre Reparar o Modificar: se cambia por /X sin tocar el resto.
    assert_eq!(
        normalize_uninstall_command("MsiExec.exe /I{12345678-1234-1234-1234-1234567890AB}"),
        "MsiExec.exe /X{12345678-1234-1234-1234-1234567890AB}"
    );
    assert_eq!(
        normalize_uninstall_command("msiexec /i {ABC}"),
        "msiexec /X {ABC}"
    );
    assert_eq!(
        normalize_uninstall_command(r#" "C:\Program Files\App\uninstall.exe" /S "#),
        r#""C:\Program Files\App\uninstall.exe" /S"#
    );
    assert_eq!(
        normalize_uninstall_command(r"msiexec /i C:\paquetes\app.msi"),
        r"msiexec /i C:\paquetes\app.msi"
    );

    // Solo es exito si la app desaparecio del Registro.
    let (ok, msg) = uninstall_verdict("Demo", Some(0), false);
    assert!(ok && msg.contains("desinstalado"));
    let (ok, msg) = uninstall_verdict("Demo", Some(0), true);
    assert!(!ok && msg.contains("sigue registrada"));
    let (ok, msg) = uninstall_verdict("Demo", None, true);
    assert!(!ok && msg.contains("sigue abierto"));
    let (ok, msg) = uninstall_verdict("Demo", Some(1603), true);
    assert!(!ok && msg.contains("1603"));

    // sc.exe exige "start=" y el valor como argumentos separados.
    assert_eq!(
        sc_config_start_args("Spooler", "demand"),
        ["config", "Spooler", "start=", "demand"]
    );
}

/// "Actualizar (Admin UAC)" solo pasa a winget un ID sin comillas, barras ni espacios.
#[test]
fn elevated_upgrade_only_accepts_plain_winget_ids() {
    use winopti_apps::app_manager::{is_safe_winget_id, upgrade_app_winget_elevated};
    for ok in [
        "Git.Git",
        "Notepad++.Notepad++",
        "Microsoft.VCRedist.2015+.x64",
        "Python.Python.3.13",
        "9NBLGGH4NNS1",
    ] {
        assert!(is_safe_winget_id(ok), "{ok} deberia aceptarse");
    }
    for bad in [
        "",
        r#"Foo" --override "/quiet TRANSFORMS=c:\malo.mst"#,
        r"ARP\User\X64\Foo",
        "Foo Bar",
        "--manifest",
        "Foo\u{0}Bar",
    ] {
        assert!(!is_safe_winget_id(bad), "{bad:?} deberia rechazarse");
    }

    // Sin un ID valido no se abre ninguna consola elevada (ni se cae al nombre del Registro).
    let mut app = InstalledApp {
        name: r#"App" --override "malo"#.to_string(),
        version: "1.0".to_string(),
        available_version: "1.1".to_string(),
        winget_id: String::new(),
        ..Default::default()
    };
    let (ok, msg) = upgrade_app_winget_elevated(&mut app);
    assert!(!ok);
    assert!(msg.contains("ID de winget"), "{msg}");
}

/// Lo que ya no arranca con Windows no se vuelve a sugerir para desactivar.
#[test]
fn disabled_startup_items_are_not_suggested_again() {
    use winopti_apps::{
        apply_enabled_state, recommendation_rank, refresh_startup_recommendation, StartupItem,
    };
    let now = 1_800_000_000.0;
    let mut item = StartupItem {
        item_id: "HKCU_RUN:JuegoLauncher".to_string(),
        name: "JuegoLauncher".to_string(),
        command: r"C:\Juegos\launcher.exe".to_string(),
        location_kind: "HKCU_RUN".to_string(),
        scope: "Usuario".to_string(),
        entry_name: "JuegoLauncher".to_string(),
        enabled: true,
        last_used_ts: 0.0,
        ram_mb: 50.0,
        publisher: String::new(),
        recommendation: String::new(),
        rec_tone: String::new(),
        reason: String::new(),
        protected: false,
    };
    refresh_startup_recommendation(&mut item, Some(now));
    assert_eq!(item.recommendation, "DESACTIVAR");

    // Desactivado: queda resuelto, sin volver a sugerir lo mismo.
    item.enabled = false;
    refresh_startup_recommendation(&mut item, Some(now));
    assert_eq!(item.recommendation, "LISTO");
    assert_eq!(item.rec_tone, "ok");

    // Reactivado: vuelve a su semaforo normal.
    item.enabled = true;
    refresh_startup_recommendation(&mut item, Some(now));
    assert_eq!(item.recommendation, "DESACTIVAR");

    // Algo esencial (antivirus) que quedo desactivado: se sugiere reactivarlo.
    let mut av = StartupItem {
        name: "Bitdefender Agent".to_string(),
        command: r"C:\Program Files\Bitdefender\bdagent.exe".to_string(),
        enabled: false,
        ..item.clone()
    };
    refresh_startup_recommendation(&mut av, Some(now));
    assert!(av.protected);
    assert_eq!(av.recommendation, "REACTIVAR");
    assert_eq!(av.rec_tone, "warn");

    // apply_enabled_state no toca lo que sigue activo.
    let mut active = item.clone();
    apply_enabled_state(&mut active);
    assert_eq!(active.recommendation, "DESACTIVAR");

    // Orden: primero lo que pide accion, al final lo ya resuelto.
    let mut recs = ["LISTO", "MANTENER", "REACTIVAR", "PAUSAR", "DESACTIVAR"];
    recs.sort_by_key(|r| recommendation_rank(r));
    assert_eq!(
        recs,
        ["DESACTIVAR", "REACTIVAR", "PAUSAR", "MANTENER", "LISTO"]
    );
}

/// Caso real del 04/12/2026: con Bitdefender como antivirus, Windows deja en inicio manual los
/// servicios de Microsoft Defender. No es algo que reactivar (falsa alarma en Inicio y en la
/// Prueba rapida); un servicio comun en manual si queda LISTO.
#[test]
fn essential_services_in_manual_start_are_not_flagged_to_reactivate() {
    use winopti_apps::apply_enabled_state;
    let now = 1_800_000_000.0;
    let defender = r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18.25110.5-0";
    let mut svcs = classify_third_party_services(
        &[
            ServiceRow {
                name: "WinDefend".into(),
                display_name: "Servicio Antivirus de Microsoft Defender".into(),
                path_name: format!(r#""{defender}\MsMpEng.exe""#),
                start_mode: "Manual".into(),
            },
            ServiceRow {
                name: "WdNisSvc".into(),
                display_name: "Servicio de inspección de red de Microsoft Defender".into(),
                path_name: format!(r#""{defender}\NisSrv.exe""#),
                start_mode: "Manual".into(),
            },
            ServiceRow {
                name: "JuegoUpdater".into(),
                display_name: "Actualizador del juego".into(),
                path_name: r"C:\Juegos\updater.exe".into(),
                start_mode: "Manual".into(),
            },
            ServiceRow {
                name: "bdagent-svc".into(),
                display_name: "Bitdefender Auxiliary Service".into(),
                path_name: r#""C:\Program Files\Bitdefender\bdservicehost.exe""#.into(),
                start_mode: "Auto".into(),
            },
        ],
        &HashMap::new(),
        &HashMap::new(),
        Some(now),
    );
    for item in &mut svcs {
        apply_enabled_state(item);
    }
    let rec = |name: &str| {
        let it = svcs.iter().find(|i| i.entry_name == name).expect(name);
        (it.enabled, it.protected, it.recommendation.as_str())
    };
    assert_eq!(rec("WinDefend"), (false, true, "MANTENER"));
    assert_eq!(rec("WdNisSvc"), (false, true, "MANTENER"));
    assert_eq!(rec("JuegoUpdater"), (false, false, "LISTO"));
    assert_eq!(rec("bdagent-svc"), (true, true, "MANTENER"));
    assert!(svcs.iter().all(|i| i.recommendation != "REACTIVAR"));
    let windefend = svcs.iter().find(|i| i.entry_name == "WinDefend").unwrap();
    assert!(
        windefend.reason.contains("inicio manual"),
        "{}",
        windefend.reason
    );
}

#[test]
fn parses_icon_specs_preserving_index_extensionless_and_versioned_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let app_root = dir.path().join("Application");
    std::fs::create_dir_all(&app_root).unwrap();
    let exe = app_root.join("msedge.exe");
    std::fs::write(&exe, b"MZ").unwrap();

    // Ruta versionada vieja que ya no existe: debe resolverse a Application\msedge.exe manteniendo ,0.
    let stale_spec = format!(
        r#""{}\158.0.4370.61\msedge.exe",0"#,
        app_root.to_string_lossy()
    );
    assert_eq!(
        parse_display_icon_spec(&stale_spec),
        format!("{},0", exe.to_string_lossy())
    );

    // Archivo sin extension (como ProductIcon de MSI `NodeIcon`).
    let node_ico = dir.path().join("NodeIcon");
    std::fs::write(&node_ico, [0u8, 0, 1, 0]).unwrap();
    assert_eq!(
        parse_display_icon_spec(&node_ico.to_string_lossy()),
        node_ico.to_string_lossy()
    );

    // Indice negativo conservado en archivo existente.
    let od = dir.path().join("OneDriveSetup.exe");
    std::fs::write(&od, b"MZ").unwrap();
    assert_eq!(
        parse_display_icon_spec(&format!(r#""{},-101""#, od.to_string_lossy())),
        format!("{},-101", od.to_string_lossy())
    );
}
