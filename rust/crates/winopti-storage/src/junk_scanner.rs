//! Escaner y limpiador seguro de archivos temporales y caches (paridad v0.6.10).

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use winopti_core::safety_guard::{is_protected_path, QuarantineVault};
use winopti_win32::{attrs_skip_entry, get_locking_processes};

use crate::ProgressCallback;

pub const BULK_SKIP_RM_THRESHOLD: usize = 400;

#[derive(Debug, Clone)]
pub struct JunkTarget {
    pub target_id: String,
    pub label: String,
    pub category: String,
    pub path: PathBuf,
    pub allow_system_temp: bool,
    pub min_age_days: u64,
    pub requires_admin: bool,
    pub file_count: usize,
    pub reclaimable_bytes: u64,
    pub locked_skipped: usize,
    pub last_used_ts: f64,
    pub cached_eligible: Vec<(PathBuf, u64)>,
}

impl JunkTarget {
    pub fn new(
        target_id: &str,
        label: &str,
        category: &str,
        path: PathBuf,
        allow_system_temp: bool,
        min_age_days: u64,
        requires_admin: bool,
    ) -> Self {
        Self {
            target_id: target_id.to_string(),
            label: label.to_string(),
            category: category.to_string(),
            path,
            allow_system_temp,
            min_age_days,
            requires_admin,
            file_count: 0,
            reclaimable_bytes: 0,
            locked_skipped: 0,
            last_used_ts: 0.0,
            cached_eligible: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct JunkCleanReport {
    pub removed: usize,
    pub skipped_locked: usize,
    pub permission_denied: usize,
    pub freed_bytes: u64,
    pub canceled: bool,
}

fn env_path(var: &str, fallback: PathBuf) -> PathBuf {
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(fallback)
}

pub fn build_default_targets() -> Vec<JunkTarget> {
    let profile = env_path("USERPROFILE", PathBuf::from(r"C:\Users\Default"));
    let local_app = env_path("LOCALAPPDATA", profile.join("AppData").join("Local"));
    let roaming_app = env_path("APPDATA", profile.join("AppData").join("Roaming"));
    let user_temp = env_path("TEMP", local_app.join("Temp"));
    let win_root = env_path("WINDIR", PathBuf::from(r"C:\Windows"));
    let prog_data = env_path("PROGRAMDATA", PathBuf::from(r"C:\ProgramData"));

    let candidates = vec![
        JunkTarget::new(
            "user_temp",
            "Temporales de usuario",
            "Sistema",
            user_temp,
            false,
            1,
            false,
        ),
        JunkTarget::new(
            "win_temp",
            "Temporales residuales de Windows",
            "Sistema",
            win_root.join("Temp"),
            true,
            2,
            true,
        ),
        JunkTarget::new(
            "win_update_dl",
            "Cache descargas Windows Update",
            "Sistema",
            win_root.join("SoftwareDistribution").join("Download"),
            true,
            7,
            true,
        ),
        JunkTarget::new(
            "win_delivery_opt",
            "Cache Delivery Optimization",
            "Sistema",
            win_root
                .join("SoftwareDistribution")
                .join("DeliveryOptimization"),
            true,
            7,
            true,
        ),
        JunkTarget::new(
            "win_minidump",
            "Volcados de error Minidump",
            "Registros Error",
            win_root.join("Minidump"),
            true,
            7,
            true,
        ),
        JunkTarget::new(
            "wer_archive",
            "Informes residuales de errores (WER)",
            "Registros Error",
            prog_data
                .join("Microsoft")
                .join("Windows")
                .join("WER")
                .join("ReportArchive"),
            true,
            7,
            true,
        ),
        JunkTarget::new(
            "crash_dumps",
            "Volcados de fallos usuario",
            "Registros Error",
            local_app.join("CrashDumps"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "d3d_cache",
            "Cache de sombreadores DirectX",
            "GPU",
            local_app.join("D3DSCache"),
            false,
            3,
            false,
        ),
        JunkTarget::new(
            "uv_cache",
            "Cache de paquetes uv",
            "IA y Dev",
            local_app.join("uv").join("cache"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "pip_cache",
            "Cache de paquetes pip",
            "IA y Dev",
            local_app.join("pip").join("Cache"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "npm_cache",
            "Cache de paquetes npm",
            "IA y Dev",
            local_app.join("npm-cache"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "nuget_cache",
            "Cache HTTP NuGet",
            "IA y Dev",
            local_app.join("NuGet").join("v3-cache"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "vscode_cached",
            "Cache compilado VS Code",
            "IA y Dev",
            roaming_app.join("Code").join("CachedData"),
            false,
            14,
            false,
        ),
        JunkTarget::new(
            "hf_locks",
            "Bloqueos temporales HuggingFace",
            "IA y Dev",
            profile
                .join(".cache")
                .join("huggingface")
                .join("hub")
                .join(".locks"),
            false,
            7,
            false,
        ),
        JunkTarget::new(
            "chrome_cache",
            "Cache temporal de Chrome (sin sesiones)",
            "Navegador",
            local_app
                .join("Google")
                .join("Chrome")
                .join("User Data")
                .join("Default")
                .join("Cache")
                .join("Cache_Data"),
            false,
            1,
            false,
        ),
        JunkTarget::new(
            "edge_cache",
            "Cache temporal de Edge (sin sesiones)",
            "Navegador",
            local_app
                .join("Microsoft")
                .join("Edge")
                .join("User Data")
                .join("Default")
                .join("Cache")
                .join("Cache_Data"),
            false,
            1,
            false,
        ),
    ];

    candidates.into_iter().filter(|t| t.path.exists()).collect()
}

pub(crate) fn metadata_mtime_secs(meta: &fs::Metadata) -> f64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn scan_eligible_with_sizes(
    target: &mut JunkTarget,
    now_ts: f64,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> Vec<(PathBuf, u64)> {
    if !target.path.exists() || is_protected_path(&target.path, target.allow_system_temp) {
        return Vec::new();
    }
    let cutoff = now_ts - (target.min_age_days as f64) * 86_400.0;
    let mut eligible = Vec::new();
    let mut latest_ts = 0.0_f64;
    let mut stack = vec![target.path.clone()];
    let mut visited = 0usize;

    while let Some(cur) = stack.pop() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let ep = entry.path();
            // Datos del propio listado (FindNextFileW): sin abrir cada archivo ni seguir enlaces.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let is_dir = meta.file_type().is_dir();
            if attrs_skip_entry(Some(meta.file_attributes()), is_dir)
                || meta.file_type().is_symlink()
            {
                continue;
            }
            if is_dir {
                stack.push(ep);
            } else if meta.file_type().is_file() {
                visited += 1;
                let mtime = metadata_mtime_secs(&meta);
                if mtime > latest_ts {
                    latest_ts = mtime;
                }
                if target.min_age_days == 0 || mtime <= cutoff {
                    eligible.push((ep, meta.len()));
                }
                if visited.is_multiple_of(1000) {
                    if let Some(cb) = progress {
                        cb(
                            18,
                            &format!(
                                "Indexando {} ({} elegibles)...",
                                target.label,
                                eligible.len()
                            ),
                        );
                    }
                }
            }
        }
    }
    target.last_used_ts = latest_ts;
    eligible
}

pub fn filter_unlocked_binary(items: &[(PathBuf, u64)]) -> (Vec<(PathBuf, u64)>, usize) {
    fn inspect(batch: &[(PathBuf, u64)], unlocked: &mut Vec<(PathBuf, u64)>, locked: &mut usize) {
        if batch.is_empty() {
            return;
        }
        let refs: Vec<&Path> = batch.iter().map(|(p, _)| p.as_path()).collect();
        if get_locking_processes(&refs).is_empty() {
            unlocked.extend_from_slice(batch);
            return;
        }
        if batch.len() == 1 {
            *locked += 1;
            return;
        }
        let mid = batch.len() / 2;
        inspect(&batch[..mid], unlocked, locked);
        inspect(&batch[mid..], unlocked, locked);
    }

    let mut unlocked = Vec::with_capacity(items.len());
    let mut locked = 0usize;
    for chunk in items.chunks(256) {
        inspect(chunk, &mut unlocked, &mut locked);
    }
    (unlocked, locked)
}

fn prune_empty_dirs(root: &Path) {
    fn visit(dir: &Path, is_root: bool) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                visit(&p, false);
            }
        }
        if !is_root {
            let _ = fs::remove_dir(dir);
        }
    }
    if root.exists() {
        visit(root, true);
    }
}

pub fn scan_junk_targets(
    targets: Option<Vec<JunkTarget>>,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> Vec<JunkTarget> {
    let mut resolved = targets.unwrap_or_else(build_default_targets);
    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let total = resolved.len().max(1);
    for (idx, target) in resolved.iter_mut().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        if let Some(cb) = progress {
            let pct = ((idx * 90) / total).clamp(6, 95) as u8;
            cb(pct, &format!("Analizando {}...", target.label));
        }
        let files = scan_eligible_with_sizes(target, now_ts, cancel, progress);
        target.file_count = files.len();
        target.reclaimable_bytes = files.iter().map(|(_, s)| *s).sum();
        target.locked_skipped = 0;
        target.cached_eligible = files;
    }
    if let Some(cb) = progress {
        cb(100, "Temporales analizados");
    }
    resolved
}

pub fn clean_junk_target(
    target: &mut JunkTarget,
    vault: &QuarantineVault,
    use_quarantine: bool,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> JunkCleanReport {
    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let files = if !target.cached_eligible.is_empty() {
        target
            .cached_eligible
            .iter()
            .filter(|(p, _)| p.exists())
            .cloned()
            .collect()
    } else {
        scan_eligible_with_sizes(target, now_ts, cancel, progress)
    };

    if files.is_empty() {
        target.cached_eligible.clear();
        return JunkCleanReport::default();
    }

    let (unlocked, rm_locked) = if files.len() <= BULK_SKIP_RM_THRESHOLD {
        if let Some(cb) = progress {
            cb(
                12,
                &format!("Verificando bloqueos Win32 en {} archivos...", files.len()),
            );
        }
        filter_unlocked_binary(&files)
    } else {
        if let Some(cb) = progress {
            cb(
                14,
                &format!("Limpieza directa segura en {} archivos...", files.len()),
            );
        }
        (files, 0)
    };

    if use_quarantine {
        let cat = format!("Basura:{}", target.category);
        let q_cb = |done: usize, tot: usize| {
            if let Some(cb) = progress {
                let pct = (15 + (done * 80) / tot.max(1)).min(95) as u8;
                cb(
                    pct,
                    &format!("Asegurando {} ({done}/{tot})...", target.label),
                );
            }
        };
        let res = vault.quarantine_batch_bundle(
            &unlocked,
            &target.path,
            &target.target_id,
            &cat,
            target.allow_system_temp,
            cancel,
            Some(&q_cb),
        );
        if !res.interrupted {
            prune_empty_dirs(&target.path);
            target.cached_eligible.clear();
            target.file_count = 0;
            target.reclaimable_bytes = 0;
        }
        let skipped = rm_locked + res.skipped;
        target.locked_skipped = skipped;
        return JunkCleanReport {
            removed: res.moved,
            skipped_locked: skipped,
            permission_denied: res.permission_denied,
            freed_bytes: res.freed_bytes,
            canceled: res.interrupted,
        };
    }

    let mut report = JunkCleanReport {
        skipped_locked: rm_locked,
        ..JunkCleanReport::default()
    };
    let total = unlocked.len().max(1);
    for (idx, (fpath, sz)) in unlocked.iter().enumerate() {
        if (idx == 0 || idx % 50 == 0) && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            report.canceled = true;
            break;
        }
        if let Some(cb) = progress {
            if idx == 0 || idx % 200 == 0 || idx + 1 == total {
                let pct = (15 + ((idx + 1) * 80) / total).min(95) as u8;
                cb(
                    pct,
                    &format!("Limpiando {} ({}/{total})...", target.label, idx + 1),
                );
            }
        }
        match fs::remove_file(fpath) {
            Ok(()) => {
                report.removed += 1;
                report.freed_bytes += *sz;
            }
            Err(e) => {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    report.permission_denied += 1;
                }
                report.skipped_locked += 1;
            }
        }
    }
    if !report.canceled {
        prune_empty_dirs(&target.path);
        target.cached_eligible.clear();
        target.file_count = 0;
        target.reclaimable_bytes = 0;
    }
    target.locked_skipped = report.skipped_locked;
    report
}

pub fn clean_junk_targets(
    targets: &mut [JunkTarget],
    vault: &QuarantineVault,
    use_quarantine: bool,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> JunkCleanReport {
    let mut total_rep = JunkCleanReport::default();
    let count = targets.len().max(1);
    for (idx, t) in targets.iter_mut().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            total_rep.canceled = true;
            break;
        }
        if let Some(cb) = progress {
            let pct = ((idx * 90) / count).clamp(5, 95) as u8;
            cb(pct, &format!("Limpiando {}...", t.label));
        }
        let r = clean_junk_target(t, vault, use_quarantine, cancel, progress);
        total_rep.removed += r.removed;
        total_rep.skipped_locked += r.skipped_locked;
        total_rep.permission_denied += r.permission_denied;
        total_rep.freed_bytes += r.freed_bytes;
        if r.canceled {
            total_rep.canceled = true;
            break;
        }
    }
    if let Some(cb) = progress {
        cb(
            100,
            if total_rep.canceled {
                "Limpieza cancelada"
            } else {
                "Limpieza completada"
            },
        );
    }
    total_rep
}
