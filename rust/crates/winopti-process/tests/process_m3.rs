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
