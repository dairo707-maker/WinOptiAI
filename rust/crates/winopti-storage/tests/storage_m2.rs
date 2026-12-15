use std::fs::{self, File};
use std::io::Write;
use tempfile::tempdir;

use winopti_core::safety_guard::QuarantineVault;
use winopti_storage::duplicate_finder::{
    deduplicate_group_via_hardlink, find_duplicates, select_duplicates_by_rule, AutoCleanRule,
    HashCache,
};
use winopti_storage::junk_scanner::{clean_junk_target, scan_junk_targets, JunkTarget};
use winopti_storage::onedrive_optimizer::{scan_local_onedrive_candidates, OneDriveRoot};
use winopti_storage::orphan_hunter::scan_orphan_artifacts;
use winopti_storage::tree_analyzer::{analyze_storage_hierarchy, subtract_moved_from_tree};
use winopti_win32::{create_ntfs_hardlink, file_volume_and_index};

fn write_bytes(path: &std::path::Path, data: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut f = File::create(path).unwrap();
    f.write_all(data).unwrap();
}

#[test]
fn junk_scanner_quarantines_bundle_and_restores_cleanly() {
    let dir = tempdir().unwrap();
    let app_dir = dir.path().join("app");
    let vault = QuarantineVault::new(Some(&app_dir)).unwrap();

    let tmp_dir = dir.path().join("temp_target");
    let f1 = tmp_dir.join("sub").join("old1.tmp");
    let f2 = tmp_dir.join("old2.log");
    write_bytes(&f1, b"junk-one-123456");
    write_bytes(&f2, b"junk-two-abcdef");

    let target = JunkTarget::new(
        "test_tmp",
        "Temporales test",
        "Sistema",
        tmp_dir.clone(),
        false,
        0,
        false,
    );
    let mut scanned = scan_junk_targets(Some(vec![target]), None, None);
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].file_count, 2);
    assert_eq!(scanned[0].reclaimable_bytes, 30);

    let rep = clean_junk_target(&mut scanned[0], &vault, true, None, None);
    assert_eq!(rep.removed, 2);
    assert_eq!(rep.freed_bytes, 30);
    assert!(!f1.exists());
    assert!(!f2.exists());

    let items = vault.list_items();
    assert_eq!(items.len(), 1);
    assert!(items[0].sha256.starts_with("BATCH:2"));

    let (ok, _) = vault.restore_item(&items[0].item_id);
    assert!(ok);
    assert!(f1.exists());
    assert!(f2.exists());
    assert!(vault.list_items().is_empty());
}

#[test]
fn duplicate_finder_protects_envs_mirrored_dirs_hardlinks_and_cache() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("scan");
    let payload_a = vec![b'A'; 12_000];
    let payload_b = vec![b'B'; 10_000];

    // 1. Duplicado real de usuario
    let u1 = root.join("docs").join("report.bin");
    let u2 = root.join("downloads").join("report_copy.bin");
    write_bytes(&u1, &payload_a);
    write_bytes(&u2, &payload_a);

    // 2. Hardlink previo al mismo archivo (no debe contar como otro duplicado)
    let hl = root.join("docs").join("report_hl.bin");
    assert!(create_ntfs_hardlink(&hl, &u1));

    // 3. Entorno Python protegido (.venv con pyvenv.cfg)
    let venv_copy = root.join("proj").join(".venv").join("lib.bin");
    write_bytes(
        &root.join("proj").join(".venv").join("pyvenv.cfg"),
        b"home=C:\\py",
    );
    write_bytes(&venv_copy, &payload_a);

    // 4. Carpetas copiadas (3 archivos identicos compartidos entre dir_x y dir_y)
    for i in 1..=3 {
        let mut content = payload_b.clone();
        content[0] = i as u8;
        write_bytes(&root.join("copy_x").join(format!("f{i}.dat")), &content);
        write_bytes(&root.join("copy_y").join(format!("f{i}.dat")), &content);
    }

    let cache_path = dir.path().join("hash_cache.sqlite");
    let mut cache = HashCache::open(Some(&cache_path), 50).unwrap();
    let res1 = find_duplicates(
        std::slice::from_ref(&root),
        1024,
        true,
        Some(&mut cache),
        None,
        None,
    );

    assert!(res1.protected_dirs >= 1);
    assert_eq!(res1.structural_groups, 3);

    let safe_groups: Vec<_> = res1
        .groups
        .iter()
        .filter(|g| g.protected_reason.is_empty())
        .collect();
    assert_eq!(safe_groups.len(), 1);
    assert_eq!(safe_groups[0].paths.len(), 2);

    let plan = select_duplicates_by_rule(&res1.groups, AutoCleanRule::KeepOutsideDownloads);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].1, u1);
    assert_eq!(plan[0].2, vec![u2.clone()]);

    // Cache hit en segunda pasada
    let prev_hits = cache.hits;
    let res2 = find_duplicates(&[root], 1024, true, Some(&mut cache), None, None);
    assert!(cache.hits > prev_hits);
    assert_eq!(res2.groups.len(), res1.groups.len());

    // Reemplazo seguro por hardlink NTFS y verificacion de inodo
    let hl_rep = deduplicate_group_via_hardlink(safe_groups[0], &u1);
    assert_eq!(hl_rep.linked, 1);
    assert_eq!(file_volume_and_index(&u1), file_volume_and_index(&u2));

    // Mutacion posterior: debe rechazar crear hardlink sobre archivo cambiado
    write_bytes(&u2, &vec![b'Z'; 12_000]);
    let mut stale_group = safe_groups[0].clone();
    stale_group.paths = vec![u1.clone(), u2.clone()];
    let bad_rep = deduplicate_group_via_hardlink(&stale_group, &u1);
    assert_eq!(bad_rep.linked, 0);
    assert_eq!(bad_rep.skipped, 1);
}

#[test]
fn tree_analyzer_and_subtract_moved_work_consistently() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("tree");
    let v1 = root.join("videos").join("clip.mp4");
    let d1 = root.join("docs").join("notes.pdf");
    write_bytes(&v1, &vec![1u8; 4096]);
    write_bytes(&d1, &vec![2u8; 1024]);

    let mut report = analyze_storage_hierarchy(&root, 4, 20, 40, None, None);
    assert_eq!(report.root_node.size_bytes, 5120);
    assert_eq!(report.root_node.file_count, 2);
    assert_eq!(report.formats[0].extension, ".mp4");
    assert_eq!(report.heaviest_files.len(), 2);

    subtract_moved_from_tree(&mut report, &[v1]);
    assert_eq!(report.root_node.size_bytes, 1024);
    assert_eq!(report.root_node.file_count, 1);
    assert_eq!(report.heaviest_files.len(), 1);
}

#[test]
fn orphan_hunter_and_onedrive_respect_safety_guards() {
    let dir = tempdir().unwrap();
    let app_dir = dir.path().join("app");
    let vault = QuarantineVault::new(Some(&app_dir)).unwrap();

    // Orphans sobre raiz personalizada con archivo .tmp modificado hace >2 dias
    let extra = dir.path().join("custom");
    let tmp = extra.join("stale.tmp");
    write_bytes(&tmp, b"old-temp-data");
    let old_time = filetime_two_days_ago();
    {
        let f = fs::OpenOptions::new().write(true).open(&tmp).unwrap();
        let times = fs::FileTimes::new().set_modified(old_time);
        f.set_times(times).unwrap();
    }

    // El escaneo tambien revisa la carpeta Downloads real del equipo; se comprueba solo el
    // candidato de la raiz temporal para que la prueba no dependa de archivos del usuario.
    let found = scan_orphan_artifacts(Some(std::slice::from_ref(&extra)), 45, None, None);
    let ours: Vec<_> = found
        .iter()
        .filter(|c| c.path.starts_with(&extra))
        .collect();
    assert_eq!(ours.len(), 1);
    assert_eq!(ours[0].confidence, "SEGURO");

    let (ok, _, rec) = vault.quarantine_path(&tmp, "Huerfano", false, false);
    assert!(ok);
    let rec = rec.unwrap();
    let (del_ok, _) = vault.delete_item(&rec.item_id);
    assert!(del_ok);
    assert!(vault.list_items().is_empty());

    // OneDrive local protege repositorios con .git y detecta archivos grandes fuera de .git
    let od = dir.path().join("od_mock");
    let git_big = od.join("repo").join("big.bin");
    write_bytes(
        &od.join("repo").join(".git").join("HEAD"),
        b"ref: refs/heads/main",
    );
    write_bytes(&git_big, &vec![7u8; 64 * 1024]);
    let safe_big = od.join("archive").join("video.bin");
    write_bytes(&safe_big, &vec![9u8; 64 * 1024]);
    for p in [&git_big, &safe_big] {
        let fh = fs::OpenOptions::new().write(true).open(p).unwrap();
        fh.set_times(fs::FileTimes::new().set_modified(old_time))
            .unwrap();
    }

    let roots = vec![OneDriveRoot {
        label: "MockOD".to_string(),
        path: od,
        email: String::new(),
        is_business: false,
    }];
    let od_cands = scan_local_onedrive_candidates(Some(&roots), 0.01, 1, true, None, None);
    assert_eq!(od_cands.len(), 1);
    assert_eq!(od_cands[0].name, "video.bin");
}

fn filetime_two_days_ago() -> std::time::SystemTime {
    std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400)
}
