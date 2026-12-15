use winopti_process::background_apps::{caution_note, is_excluded_background_process};
use winopti_process::process_manager::{
    is_installer_process_name, is_protected_or_agent, FocusModeManager, ProcessTracker,
    TRIM_MAX_PER_RUN,
};
use winopti_process::telemetry::{
    diagnose_bottleneck, BottleneckCode, BottleneckTone, LiveSystemTelemetry,
    SustainedBottleneckMonitor, TelemetrySampler,
};

#[test]
fn bottleneck_diagnosis_covers_all_states() {
    let base = LiveSystemTelemetry {
        commit_pct: 50.0,
        disk_active_pct: 12.0,
        cpu_utility_pct: 20.0,
        ..LiveSystemTelemetry::default()
    };
    assert_eq!(
        diagnose_bottleneck(&base, 45.0, 8.0, 1.8).code,
        BottleneckCode::Balanced
    );

    let mut therm = base.clone();
    therm.cpu_temp_c = Some(91.0);
    let d_therm = diagnose_bottleneck(&therm, 45.0, 8.0, 1.8);
    assert_eq!(d_therm.code, BottleneckCode::Thermal);
    assert_eq!(d_therm.tone, BottleneckTone::Risk);

    let mut disk = base.clone();
    disk.disk_active_pct = 95.0;
    assert_eq!(
        diagnose_bottleneck(&disk, 45.0, 8.0, 1.8).code,
        BottleneckCode::DiskIo
    );

    assert_eq!(
        diagnose_bottleneck(&base, 90.0, 1.2, 1.8).code,
        BottleneckCode::MemoryCommit
    );

    let mut comp = base.clone();
    comp.cpu_utility_pct = 94.0;
    assert_eq!(
        diagnose_bottleneck(&comp, 45.0, 8.0, 1.8).code,
        BottleneckCode::Compute
    );

    let elev = diagnose_bottleneck(&base, 85.0, 2.5, 1.8);
    assert_eq!(elev.code, BottleneckCode::Elevated);
}

#[test]
fn sustained_monitor_enforces_30s_sustain_and_cooldown() {
    let mut mon = SustainedBottleneckMonitor::new(30.0, 600.0);
    let risk_disk = diagnose_bottleneck(
        &LiveSystemTelemetry {
            disk_active_pct: 95.0,
            ..LiveSystemTelemetry::default()
        },
        40.0,
        8.0,
        1.8,
    );
    assert!(mon.feed(&risk_disk, 100.0).is_none());
    assert!(mon.feed(&risk_disk, 120.0).is_none());
    assert!(mon.feed(&risk_disk, 131.0).is_some());
    assert!(mon.feed(&risk_disk, 200.0).is_none());
    assert!(mon.feed(&risk_disk, 735.0).is_some());
}

#[test]
fn safety_protections_block_av_ai_installers_and_self() {
    assert_eq!(TRIM_MAX_PER_RUN, 12);
    assert!(is_protected_or_agent(std::process::id(), "test.exe", false).is_some());
    assert!(is_protected_or_agent(999999, "bdservicehost.exe", false).is_some());
    assert!(is_protected_or_agent(999999, "claude.exe", false).is_some());
    assert!(is_protected_or_agent(999999, "winget.exe", false).is_some());
    assert!(is_installer_process_name("WinOptiAI-Setup.exe"));
    assert!(is_excluded_background_process(
        "bdagent.exe",
        r"C:\Program Files\Bitdefender\bdagent.exe"
    ));
    assert!(is_excluded_background_process(
        "explorer.exe",
        r"C:\Windows\explorer.exe"
    ));
    assert!(caution_note("OneDrive.exe").contains("OneDrive"));
}

#[test]
fn live_sampler_process_tracker_and_focus_cycle_run_cleanly() {
    let mut sampler = TelemetrySampler::new();
    std::thread::sleep(std::time::Duration::from_millis(80));
    let snap = sampler.sample();
    assert!(!snap.per_core_pct.is_empty());
    assert!(snap.commit_limit_gb > 0.0);

    let mut tracker = ProcessTracker::new();
    let procs = tracker.list_top_processes(15);
    assert!(!procs.is_empty());

    let mut focus = FocusModeManager::default();
    let enter = focus.enter();
    assert!(!enter.already_active);
    assert!(focus.active);
    let _exit = focus.exit();
    assert!(!focus.active);
}

#[test]
fn foreground_process_tree_includes_all_descendants() {
    use std::collections::{HashMap, HashSet};
    use winopti_process::process_manager::process_tree_pids;

    let mut parents = HashMap::new();
    parents.insert(100, 1);
    parents.insert(200, 100);
    parents.insert(201, 200);
    parents.insert(202, 100);
    parents.insert(300, 1);
    parents.insert(301, 300);

    let tree = process_tree_pids(100, &parents);
    assert_eq!(tree, HashSet::from([100, 200, 201, 202]));
    assert!(!tree.contains(&300));
    assert!(!tree.contains(&301));
    // Un PID sin procesos vivos no arrastra a nadie mas.
    assert_eq!(process_tree_pids(999, &parents), HashSet::from([999]));
}

#[test]
fn live_stale_detector_runs_without_panicking() {
    use winopti_process::process_manager::detect_stale_processes;

    let found = detect_stale_processes();
    for stale in found {
        assert!(stale.pid > 4);
        assert!(!stale.name.trim().is_empty());
        assert!(!stale.detail.trim().is_empty());
    }
}

#[test]
fn stale_process_classifier_covers_orphans_hung_windows_and_installers() {
    use std::collections::{HashMap, HashSet};
    use winopti_process::process_manager::{classify_stale_processes, StaleCandidate, StaleKind};

    let cand = |pid: u32,
                ppid: u32,
                name: &str,
                start_time: u64,
                age_secs: u64,
                has_visible_window: bool,
                hung_window: bool| StaleCandidate {
        pid,
        ppid,
        name: name.to_string(),
        ram_mb: 100.0,
        start_time,
        age_secs,
        has_visible_window,
        hung_window,
    };

    let candidates = vec![
        // Huerfano real (caso Lenovo LSB): padre desaparecido, sin ventana ni hijos, +1 h.
        cand(10, 9, "LSB.exe", 1000, 7200, false, false),
        // Ventana visible colgada (caso Configuracion).
        cand(11, 20, "SystemSettings.exe", 2000, 600, true, true),
        // Resto de instalador con el padre muerto.
        cand(12, 9, "setup.tmp", 3000, 1200, false, false),
        // App normal con ventana y padre vivo: no se reporta.
        cand(13, 20, "notepad.exe", 4000, 7200, true, false),
        // Host normal de consola: lista blanca.
        cand(14, 9, "conhost.exe", 1500, 7200, false, false),
        // Proceso con hijo vivo: no es huerfano.
        cand(15, 9, "parent.exe", 1600, 7200, false, false),
        cand(16, 15, "child.exe", 1700, 7000, false, false),
        // PID del padre reutilizado por un proceso mas nuevo: el hijo si es huerfano.
        cand(17, 18, "old.exe", 1000, 7200, false, false),
        cand(18, 1, "explorer.exe", 5000, 3000, false, false),
        // Proceso protegido aunque cumpla la forma de huerfano.
        cand(19, 9, "lsass.exe", 1000, 7200, false, false),
    ];

    let found = classify_stale_processes(&candidates);
    let by_pid: HashMap<u32, StaleKind> = found.iter().map(|s| (s.pid, s.kind)).collect();
    assert_eq!(
        found.iter().map(|s| s.pid).collect::<HashSet<_>>(),
        HashSet::from([10, 11, 12, 17])
    );
    assert_eq!(by_pid[&10], StaleKind::Orphan);
    assert_eq!(by_pid[&11], StaleKind::HungWindow);
    assert_eq!(by_pid[&12], StaleKind::InstallerLeftover);
    assert_eq!(by_pid[&17], StaleKind::Orphan);
    assert!(found.iter().all(|s| !s.detail.is_empty()));
}

#[test]
fn boost_trim_rules_and_agent_runtimes_follow_v0610() {
    use std::time::Duration;
    use winopti_process::process_manager::{
        boost_allows_trim, boost_applies_ecoqos, BoostOrigin, TRIM_COOLDOWN_SECS,
    };

    // Solo el AI Boost manual compacta memoria, y con pausa entre compactaciones.
    assert!(boost_allows_trim(BoostOrigin::Manual, None));
    assert!(!boost_allows_trim(
        BoostOrigin::Manual,
        Some(Duration::from_secs(5))
    ));
    assert!(boost_allows_trim(
        BoostOrigin::Manual,
        Some(Duration::from_secs(TRIM_COOLDOWN_SECS))
    ));
    assert!(!boost_allows_trim(BoostOrigin::Auto, None));
    assert!(!boost_allows_trim(BoostOrigin::Cool, None));

    // EcoQoS: AI Boost y el alivio automatico siguen la opcion de Configuracion; Enfriar siempre.
    assert!(boost_applies_ecoqos(BoostOrigin::Manual, true));
    assert!(!boost_applies_ecoqos(BoostOrigin::Manual, false));
    assert!(!boost_applies_ecoqos(BoostOrigin::Auto, false));
    assert!(boost_applies_ecoqos(BoostOrigin::Cool, false));

    // Runtimes de agentes IA y herramientas de desarrollo: nunca se cierran ni se tocan.
    for name in ["node.exe", "bash.exe", "git.exe", "agy.exe", "codex.exe"] {
        assert!(
            is_protected_or_agent(999_999, name, false).is_some(),
            "{name}"
        );
        assert!(
            is_excluded_background_process(name, &format!(r"C:\Herramientas\{name}")),
            "{name}"
        );
    }
}
