use winopti_system::{
    detect_cpu_vendor, detect_gpu_vendor, extract_command_path, is_servicing_running,
    parse_active_scheme_output, parse_driver_search, parse_hardware_audit_json,
    parse_powercfg_indices, parse_volumes, path_is_missing, ssd_health_summary,
    summarize_driver_updates, ActivePowerStatus, DriverUpdate, GpuEntry,
};

#[test]
fn parses_powercfg_scheme_and_ac_dc_indices_across_languages() {
    let es_scheme =
        "GUID de combinación de energía: 381b4222-f694-41f0-9685-ff5bb260df2e  (Equilibrado)\r\n";
    let (guid, name) = parse_active_scheme_output(es_scheme);
    assert_eq!(guid, "381b4222-f694-41f0-9685-ff5bb260df2e");
    assert_eq!(name, "Equilibrado");

    let q_out = r#"
    Índice actual de configuración de alimentación de CA: 0x00000041
    Índice actual de configuración de alimentación de CC: 0x00000050
    "#;
    let (ac, dc) = parse_powercfg_indices(q_out);
    assert_eq!(ac, Some(65));
    assert_eq!(dc, Some(80));
}

#[test]
fn parses_hardware_audit_fixture_and_flags_recommendations() {
    let json = r#"{
        "machine_mfg": "LENOVO",
        "machine_model": "82XX",
        "bios_vendor": "LENOVO",
        "bios_version": "KWCN30WW",
        "bios_date": "2020-01-15",
        "cpu_name": "Intel(R) Core(TM) i7-13620H",
        "cpu_cores": 10,
        "cpu_logical": 16,
        "ram_slots_used": 2,
        "ram_slots_total": 2,
        "gpus": [{"name": "Intel(R) UHD Graphics", "driver": "31.0.101.4502", "driver_date": "2023-06-01", "vram_mb": 1024}],
        "disks": [{"name": "Samsung NVMe", "media": "SSD", "bus": "NVMe", "health": "Healthy", "size_gb": 512, "temp_c": 68, "wear_pct": 85, "read_errors": 0, "write_errors": 0}],
        "whea_14d": 2,
        "disk_err_14d": 1,
        "bugcheck_14d": 0,
        "hvci": 0,
        "fast_boot": 1,
        "tpm_present": true,
        "tpm_ready": true,
        "bitlocker_c": 1,
        "bat_design": 60000.0,
        "bat_full": 42000.0,
        "secure_boot": true
    }"#;
    let pwr = ActivePowerStatus {
        active_scheme_name: "Alto rendimiento".to_string(),
        epp_ac: Some(10),
        boost_ac: Some(2),
        ..Default::default()
    };
    let rep = parse_hardware_audit_json(json, 16.0, &pwr).expect("parse fixture");
    assert_eq!(rep.cpu_vendor, "Intel");
    assert_eq!(rep.battery_health_pct, Some(70.0));
    assert!(rep
        .recommendations
        .iter()
        .any(|r| r.action_id == "apply_cool_profile"));
    assert!(rep
        .recommendations
        .iter()
        .any(|r| r.action_id == "run_sfc_dism"));
    assert!(rep
        .recommendations
        .iter()
        .any(|r| r.action_id == "update_intel_gpu"));
    assert!(rep
        .recommendations
        .iter()
        .any(|r| r.action_id == "launch_lenovo_vantage"));
    assert!(rep
        .recommendations
        .iter()
        .any(|r| r.action_id == "disable_fast_startup"));
}

#[test]
fn detects_vendors_and_servicing_processes() {
    assert_eq!(detect_cpu_vendor("AMD Ryzen 7 7840HS"), "AMD");
    assert_eq!(detect_cpu_vendor("Intel Core Ultra 7"), "Intel");
    let gpus = vec![
        GpuEntry {
            name: "Intel(R) UHD Graphics".to_string(),
            ..Default::default()
        },
        GpuEntry {
            name: "NVIDIA GeForce RTX 4060".to_string(),
            ..Default::default()
        },
    ];
    assert_eq!(detect_gpu_vendor(&gpus), "NVIDIA");
    assert_eq!(
        is_servicing_running(&["explorer.exe".to_string(), "Dism.exe".to_string()]),
        Some("dism.exe".to_string())
    );
    assert_eq!(is_servicing_running(&["notepad.exe".to_string()]), None);
}

#[test]
fn parses_driver_updates_and_volumes_json() {
    let single = r#"{"title":"Lenovo System Firmware 1.4","driver_class":"Firmware","date":"2026-01-01","maker":"LENOVO","size_bytes":4096}"#;
    let list = parse_driver_search(single).expect("single driver object");
    assert_eq!(list.len(), 1);
    assert!(list[0].is_firmware());
    let (fw, drv, msg) = summarize_driver_updates(&list);
    assert_eq!((fw, drv), (1, 0));
    assert!(msg.contains("1 firmware/BIOS"));

    let non_fw = DriverUpdate {
        title: "Realtek Audio".to_string(),
        driver_class: "MEDIA".to_string(),
        ..Default::default()
    };
    assert_eq!(non_fw.kind(), "Controlador");

    let vols_json = r#"[{"letter":"C","label":"Windows","fs":"NTFS","size":500000000000,"free":120000000000,"media":"SSD","bus":"NVMe","health":"Healthy","model":"WD Black","wear_pct":5,"temp_c":38,"power_on_hours":120}]"#;
    let vols = parse_volumes(vols_json).expect("volumes parse");
    assert_eq!(vols.len(), 1);
    assert!(vols[0].is_ssd());
    let (ssd_count, summary) = ssd_health_summary(&vols);
    assert_eq!(ssd_count, 1);
    assert!(summary.contains("salud normal"));
}

#[test]
fn registry_path_extraction_handles_quotes_icons_and_missing_local_paths() {
    assert_eq!(
        extract_command_path(r#""C:\Program Files\MyApp\uninstall.exe" /S"#).as_deref(),
        Some(r"C:\Program Files\MyApp\uninstall.exe")
    );
    assert_eq!(
        extract_command_path(r"C:\NonExistentDirM4\app.exe,0").as_deref(),
        Some(r"C:\NonExistentDirM4\app.exe")
    );
    assert_eq!(extract_command_path("msiexec.exe /X {1234}"), None);
    assert!(path_is_missing(
        r"C:\WinOptiAI_Does_Not_Exist_12345\ghost.exe"
    ));
    assert!(!path_is_missing(r"C:\Windows\System32\notepad.exe"));
    assert!(!path_is_missing(r"\\servidor\recurso\app.exe"));
}
