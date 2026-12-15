use std::fs;
use std::path::Path;

use chrono::{Local, TimeZone};
use tempfile::tempdir;
use winopti_core::daily_watch::{
    build_digest, digest_signature, due_slot, sanitize_hours, should_send, WatchFindings,
    JUNK_MIN_BYTES,
};
use winopti_core::i18n::{tr, Lang};
use winopti_core::notifications::{NotificationCenter, PeriodicAdvisor};
use winopti_core::safety_guard::compute_sha256;
use winopti_core::updater::{
    build_setup_arguments, is_newer_version, parse_expected_sha256, parse_github_release_json,
    parse_semver, verify_file_sha256,
};

#[test]
fn i18n_supports_es_en_pt_consistently() {
    assert_eq!(Lang::from_code("pt_BR"), Lang::Pt);
    assert_eq!(Lang::from_code("en-US"), Lang::En);
    assert_eq!(Lang::from_code("es"), Lang::Es);
    assert_eq!(tr(Lang::Es, "nav_storage"), "Almacenamiento");
    assert_eq!(tr(Lang::En, "nav_storage"), "Storage");
    assert_eq!(tr(Lang::Pt, "nav_storage"), "Armazenamento");
    assert_eq!(Lang::Es.next().next().next(), Lang::Es);
}

#[test]
fn notification_center_persists_and_advisor_throttles() {
    let dir = tempdir().unwrap();
    let mut center = NotificationCenter::new(Some(dir.path()), 2).unwrap();
    center
        .add("AVISO", "Titulo 1", "Detalle 1", Some(1))
        .unwrap();
    center
        .add("COMPLETADO", "Titulo 2", "Detalle 2", Some(0))
        .unwrap();
    center
        .add("SUGERENCIA", "Titulo 3", "Detalle 3", Some(4))
        .unwrap();
    assert_eq!(center.list_items().len(), 2);
    assert_eq!(center.unread_count(), 2);

    let ro = NotificationCenter::open_readonly(Some(dir.path()));
    assert_eq!(ro.list_items()[0].title, "Titulo 3");
    center.mark_all_read().unwrap();
    assert_eq!(center.unread_count(), 0);

    let mut adv = PeriodicAdvisor::new(7200.0);
    let s1 = adv.evaluate(1.1, 1.8, 2.0, 3, 250.0, 1000.0);
    assert_eq!(s1.len(), 3);
    let s2 = adv.evaluate(1.1, 1.8, 2.0, 3, 250.0, 1200.0);
    assert!(s2.is_empty());
    let s3 = adv.evaluate(1.1, 1.8, 2.0, 3, 250.0, 9000.0);
    assert_eq!(s3.len(), 3);
}

#[test]
fn daily_watch_slot_digest_and_repeat_window_work() {
    assert_eq!(sanitize_hours(&[19, 9, 99, 14]), vec![9, 14, 19]);
    let noon = Local.with_ymd_and_hms(2026, 12, 3, 14, 5, 0).unwrap();
    assert_eq!(
        due_slot(noon, &[9, 14, 19], "").as_deref(),
        Some("2026-12-03@14")
    );
    assert_eq!(due_slot(noon, &[9, 14, 19], "2026-12-03@14"), None);

    let findings = WatchFindings {
        app_updates: vec!["Git".into(), "VS Code".into()],
        manual_updates: 1,
        junk_bytes: JUNK_MIN_BYTES + 1024,
        junk_files: 42,
        stale_processes: vec![],
        errors: vec![],
    };
    let digest = build_digest(&findings, JUNK_MIN_BYTES);
    assert_eq!(digest.len(), 2);
    let sig = digest_signature(&digest);
    assert_eq!(sig.len(), 16);
    assert!(should_send(&sig, "", 0.0, 100.0));
    assert!(!should_send(&sig, &sig, 100.0, 200.0));
    assert!(should_send(&sig, &sig, 100.0, 100.0 + 21.0 * 3600.0));

    // Los procesos residuales llegan como un solo aviso del Vigia, con acceso a su pestaña.
    let with_stale = WatchFindings {
        stale_processes: vec![
            "LSB.exe (PID 10)".into(),
            "SystemSettings.exe (PID 11)".into(),
        ],
        ..findings.clone()
    };
    let digest = build_digest(&with_stale, JUNK_MIN_BYTES);
    let stale = digest.iter().find(|it| it.key == "stale").unwrap();
    assert_eq!(stale.action_tab, 2);
    assert!(stale.title.contains("2 proceso(s)"));
}

#[test]
fn updater_semver_release_json_sha256_and_setup_args() {
    assert_eq!(parse_semver("v1.0.0"), vec![1, 0, 0]);
    assert!(is_newer_version("v1.0.1", "1.0.0"));
    assert!(!is_newer_version("v0.6.10", "1.0.0"));

    let json = r#"{
        "tag_name": "v1.0.1",
        "body": "Release notes M6",
        "html_url": "https://github.com/dairo707-maker/WinOptiAI/releases/tag/v1.0.1",
        "assets": [
            {"name": "WinOptiAI-Setup.exe", "browser_download_url": "https://example.com/WinOptiAI-Setup.exe"},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
        ]
    }"#;
    let info = parse_github_release_json(json, "1.0.0").unwrap();
    assert!(info.update_available);
    assert_eq!(
        info.setup_url.as_deref(),
        Some("https://example.com/WinOptiAI-Setup.exe")
    );

    let dir = tempdir().unwrap();
    let sample = dir.path().join("WinOptiAI-Setup.exe");
    fs::write(&sample, b"WinOptiAI-M6-Test-Installer").unwrap();
    let real_hash = compute_sha256(&sample).unwrap();
    let sums = format!("{real_hash}  WinOptiAI-Setup.exe\n");
    let expected = parse_expected_sha256(&sums, "WinOptiAI-Setup.exe").unwrap();
    assert!(verify_file_sha256(&sample, &expected).unwrap());
    assert!(!verify_file_sha256(&sample, &"0".repeat(64)).unwrap());

    let args = build_setup_arguments(
        Path::new(r"C:\Apps\WinOptiAI"),
        Path::new(r"C:\Temp\install.log"),
    );
    assert!(args.contains("/CLOSEAPPLICATIONS"));
    assert!(args.contains("/RESTARTAPPLICATIONS"));
}

#[test]
fn updater_requires_a_consistent_published_sha256() {
    use winopti_core::updater::{parse_asset_digest, resolve_expected_sha256};

    let hex = "a".repeat(64);
    let other = "b".repeat(64);
    assert_eq!(
        parse_asset_digest(&format!("sha256:{}", hex.to_uppercase())),
        Some(hex.clone())
    );
    assert_eq!(parse_asset_digest("sha256:1234"), None);
    assert_eq!(parse_asset_digest(&format!("md5:{hex}")), None);
    assert_eq!(parse_asset_digest(""), None);

    assert_eq!(
        resolve_expected_sha256(Some(hex.clone()), Some(hex.to_uppercase())),
        Ok(hex.clone())
    );
    assert_eq!(
        resolve_expected_sha256(Some(hex.clone()), None),
        Ok(hex.clone())
    );
    assert_eq!(
        resolve_expected_sha256(None, Some(other.clone())),
        Ok(other.clone())
    );
    // Huellas distintas o ninguna huella publicada: nunca se instala.
    assert!(resolve_expected_sha256(Some(hex), Some(other)).is_err());
    assert!(resolve_expected_sha256(None, None).is_err());
}
