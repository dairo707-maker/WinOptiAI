use winopti_system::drives::hibernation_result;
use winopti_system::{
    detect_cpu_vendor, detect_gpu_vendor, elevated_delete_command, extract_command_path,
    get_profile_spec, is_servicing_running, parse_active_scheme_output, parse_driver_search,
    parse_hardware_audit_json, parse_powercfg_indices, parse_volumes, path_is_missing,
    reg_file_targets_hklm, ssd_health_summary, summarize_driver_updates, verify_profile_applied,
    ActivePowerStatus, BrokenEntry, DriverUpdate, GpuEntry,
};
use winopti_win32::ElevatedRun;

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

#[test]
fn registry_extraction_never_guesses_folders_dlls_or_wrappers() {
    // Carpeta sin ejecutable (con o sin comillas): no es una ruta de comando.
    assert_eq!(extract_command_path(r#""C:\Program Files\App""#), None);
    assert_eq!(extract_command_path(r"C:\Program Files\App"), None);
    // DLL con indice de icono y envoltorios de Windows: nunca cuentan como programa.
    assert_eq!(
        extract_command_path(r"%SystemRoot%\System32\shell32.dll,4"),
        None
    );
    assert_eq!(
        extract_command_path(r"rundll32.exe C:\Demo\lib.dll,Entrada"),
        None
    );
    // Ruta sin comillas con espacios: llega hasta el primer .exe seguido de espacio.
    assert_eq!(
        extract_command_path(r"C:\Program Files\App\app.exe /S").as_deref(),
        Some(r"C:\Program Files\App\app.exe")
    );
    // Prefijo NT y variables de entorno se resuelven antes de comprobar.
    let expanded = extract_command_path(r"\??\%SystemRoot%\System32\notepad.exe").unwrap();
    assert!(expanded
        .to_ascii_lowercase()
        .ends_with(r"\system32\notepad.exe"));
    assert!(!expanded.contains('%'));
    assert!(!path_is_missing(&expanded));
}

#[test]
fn hklm_cleanup_and_restore_use_verified_elevated_commands() {
    let entry = |key: &str, value: &str| BrokenEntry {
        hive: "HKLM".into(),
        key_path: key.into(),
        value_name: value.into(),
        value_data: String::new(),
        category: String::new(),
        reason: String::new(),
        is_hklm: true,
    };
    let (exe, line) = elevated_delete_command(&[
        entry(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\demo.exe",
            "",
        ),
        entry(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "Demo App"),
    ])
    .unwrap();
    assert_eq!(exe, "cmd.exe");
    assert_eq!(
        line,
        r#"/d /s /c "reg.exe delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\demo.exe" /f & reg.exe delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" /v "Demo App" /f""#
    );
    assert!(elevated_delete_command(&[]).is_none());

    // Las copias .reg de HKLM se detectan en UTF-16 (reg export) y en texto de 8 bits.
    let dir = tempfile::tempdir().unwrap();
    let utf16 = |text: &str| {
        let mut bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        bytes
    };
    let hklm = dir.path().join("hklm.reg");
    std::fs::write(
        &hklm,
        utf16("Windows Registry Editor Version 5.00\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Demo]\r\n\"A\"=\"1\"\r\n"),
    )
    .unwrap();
    let hkcu = dir.path().join("hkcu.reg");
    std::fs::write(
        &hkcu,
        utf16(
            "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\Demo]\r\n",
        ),
    )
    .unwrap();
    let ansi = dir.path().join("ansi.reg");
    std::fs::write(
        &ansi,
        "REGEDIT4\r\n\r\n[hkey_local_machine\\SOFTWARE\\Demo]\r\n",
    )
    .unwrap();
    assert!(reg_file_targets_hklm(&hklm));
    assert!(!reg_file_targets_hklm(&hkcu));
    assert!(reg_file_targets_hklm(&ansi));
    assert!(!reg_file_targets_hklm(&dir.path().join("no-existe.reg")));
}

#[test]
fn power_profile_and_hibernation_report_only_what_windows_confirms() {
    let spec = get_profile_spec("cool").unwrap();
    let mut status = ActivePowerStatus {
        boost_ac: Some(spec.boost_ac),
        boost_dc: Some(spec.boost_dc),
        epp_ac: Some(spec.epp_ac),
        epp_dc: Some(spec.epp_dc),
        max_ac: Some(spec.max_freq_pct_ac),
        max_dc: Some(spec.max_freq_pct_dc),
        ..Default::default()
    };
    assert!(verify_profile_applied(spec, &status).is_empty());
    status.epp_ac = Some(50);
    status.max_dc = None;
    let issues = verify_profile_applied(spec, &status);
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0], "EPP CA: 50 en vez de 65");
    assert!(issues[1].contains("sin lectura"));

    // powercfg de Windows 11 en espanol dice "corriente alterna" y "corriente continua".
    let q = "    Índice de configuración de corriente alterna actual: 0x00000002\r\n    Índice de configuración de corriente continua actual: 0x00000003\r\n";
    assert_eq!(parse_powercfg_indices(q), (Some(2), Some(3)));

    // Hibernacion: solo hay exito si powercfg termino con codigo 0.
    let (ok, msg) = hibernation_result(ElevatedRun::Exited(0), false);
    assert!(ok && msg.contains("desactivada"));
    assert!(hibernation_result(ElevatedRun::Exited(0), true)
        .1
        .contains("reactivada"));
    let (ok, msg) = hibernation_result(ElevatedRun::Exited(1), false);
    assert!(!ok && msg.contains("codigo 1"));
    assert!(!hibernation_result(ElevatedRun::NotStarted, false).0);
    assert!(!hibernation_result(ElevatedRun::StillRunning, true).0);
}

#[test]
fn fast_startup_and_uefi_verdicts_follow_what_windows_confirms() {
    use winopti_system::bios_auditor::{fast_startup_result, uefi_restart_result};
    assert!(!fast_startup_result(ElevatedRun::NotStarted, Some(0)).0);
    assert!(fast_startup_result(ElevatedRun::Exited(0), Some(0)).0);
    assert!(!fast_startup_result(ElevatedRun::Exited(0), Some(1)).0);
    assert!(!fast_startup_result(ElevatedRun::Exited(0), None).0);
    let (ok, msg) = fast_startup_result(ElevatedRun::Exited(5), Some(1));
    assert!(!ok && msg.contains("codigo 5"));
    assert!(!fast_startup_result(ElevatedRun::StillRunning, Some(1)).0);
    assert!(uefi_restart_result(ElevatedRun::Exited(0)).0);
    assert!(!uefi_restart_result(ElevatedRun::NotStarted).0);
    let (ok, msg) = uefi_restart_result(ElevatedRun::Exited(1));
    assert!(!ok && msg.contains("codigo 1"));
}

/// Un .reg de HKLM solo se importa con UAC si escribe dentro de las claves que se respaldaron.
#[test]
fn hklm_restore_only_writes_inside_the_backed_up_keys() {
    use winopti_system::registry_cleaner::validate_hklm_reg_import;
    let allowed =
        vec![r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AppVieja".to_string()];
    let ok = "Windows Registry Editor Version 5.00\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AppVieja]\r\n\
\"DisplayName\"=\"App Vieja\"\r\n\
\"Blob\"=hex:01,02,\\\r\n  5b,03\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AppVieja\\Sub]\r\n\
@=\"x\"\r\n";
    assert!(validate_hklm_reg_import(ok, &allowed).is_ok());

    // Otra clave del sistema (por ejemplo un servicio): se rechaza aunque el resto sea valido.
    let other = format!(
        "{ok}\r\n[HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\Malo]\r\n\"ImagePath\"=\"c:\\\\malo.exe\"\r\n"
    );
    assert!(validate_hklm_reg_import(&other, &allowed).is_err());

    // Un manifiesto editado que "permite" otra rama del Registro no sirve: solo cuentan las
    // claves que la limpieza respalda (Uninstall, App Paths y Run).
    let ifeo = vec![
        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\x.exe"
            .to_string(),
    ];
    let ifeo_reg = "Windows Registry Editor Version 5.00\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\x.exe]\r\n\
\"Debugger\"=\"malo.exe\"\r\n";
    assert!(validate_hklm_reg_import(ifeo_reg, &ifeo).is_err());

    // Borrar claves o valores, claves de HKCU o un archivo que no es .reg: rechazados.
    let delete_key = "Windows Registry Editor Version 5.00\r\n\
[-HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AppVieja]\r\n";
    assert!(validate_hklm_reg_import(delete_key, &allowed).is_err());
    let delete_value = format!("{ok}\"DisplayName\"=-\r\n");
    assert!(validate_hklm_reg_import(&delete_value, &allowed).is_err());
    let hkcu = "Windows Registry Editor Version 5.00\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AppVieja]\r\n";
    assert!(validate_hklm_reg_import(hkcu, &allowed).is_err());
    assert!(validate_hklm_reg_import("cualquier cosa", &allowed).is_err());

    // La clave Run se respalda entera (sus entradas son valores).
    let run = vec![r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run".to_string()];
    let run_reg = "Windows Registry Editor Version 5.00\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run]\r\n\
\"AppVieja\"=\"c:\\\\app\\\\vieja.exe\"\r\n";
    assert!(validate_hklm_reg_import(run_reg, &run).is_ok());
}
