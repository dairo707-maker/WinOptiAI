//! Optimizador local de OneDrive Files On-Demand (+UNPINNED -PINNED sin borrar archivos de la nube).

use std::collections::HashMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use winopti_core::safety_guard::is_protected_path;
use winopti_win32::{
    attrs_is_cloud_only, attrs_is_reparse_or_system, dehydrate_onedrive_file,
    get_locking_processes, read_onedrive_accounts,
};

use crate::junk_scanner::metadata_mtime_secs;
use crate::ProgressCallback;

pub const EXCLUDED_DEV_DIRS: &[&str] = &[
    ".git",
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
];

#[derive(Debug, Clone)]
pub struct OneDriveRoot {
    pub label: String,
    pub path: PathBuf,
    pub email: String,
    pub is_business: bool,
}

#[derive(Debug, Clone)]
pub struct OneDriveCandidate {
    pub item_id: String,
    pub name: String,
    pub location: String,
    pub size_bytes: u64,
    pub last_modified: String,
    pub reason: String,
    pub local_path: PathBuf,
    pub last_used_ts: f64,
}

#[derive(Debug, Clone, Default)]
pub struct DehydrateReport {
    pub dehydrated: usize,
    pub skipped: usize,
    pub freed_bytes: u64,
}

pub fn discover_onedrive_roots() -> Vec<OneDriveRoot> {
    let mut found: HashMap<String, OneDriveRoot> = HashMap::new();
    for acc in read_onedrive_accounts() {
        let p = PathBuf::from(&acc.user_folder);
        if p.exists() {
            let key = p.to_string_lossy().to_ascii_lowercase();
            found.insert(
                key,
                OneDriveRoot {
                    label: acc.display_name,
                    path: p,
                    email: acc.user_email,
                    is_business: acc.is_business,
                },
            );
        }
    }
    for (env_name, is_business) in [
        ("OneDriveCommercial", true),
        ("OneDriveConsumer", false),
        ("OneDrive", false),
    ] {
        let Ok(raw) = std::env::var(env_name) else {
            continue;
        };
        let p = PathBuf::from(raw.trim());
        if p.exists() {
            let key = p.to_string_lossy().to_ascii_lowercase();
            found.entry(key).or_insert_with(|| OneDriveRoot {
                label: p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("OneDrive")
                    .to_string(),
                path: p,
                email: String::new(),
                is_business,
            });
        }
    }
    found.into_values().collect()
}

pub fn scan_local_onedrive_candidates(
    roots: Option<&[OneDriveRoot]>,
    min_size_mb: f64,
    min_inactive_days: u64,
    protect_git_repos: bool,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> Vec<OneDriveCandidate> {
    let owned_roots;
    let target_roots = match roots {
        Some(r) => r,
        None => {
            owned_roots = discover_onedrive_roots();
            &owned_roots
        }
    };
    if target_roots.is_empty() {
        return Vec::new();
    }

    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let cutoff_ts = now_ts - (min_inactive_days as f64) * 86_400.0;
    let min_bytes = (min_size_mb.max(0.001) * 1024.0 * 1024.0) as u64;
    let mut candidates = Vec::new();
    let total_roots = target_roots.len().max(1);

    for (r_idx, root) in target_roots.iter().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return candidates;
        }
        if let Some(cb) = progress {
            let pct = (5 + (r_idx * 85) / total_roots).min(90) as u8;
            cb(
                pct,
                &format!("Escaneando OneDrive local ({})...", root.label),
            );
        }
        if !root.path.exists() || is_protected_path(&root.path, false) {
            continue;
        }
        let mut stack = vec![root.path.clone()];
        let mut visited_dirs = 0usize;
        while let Some(cur) = stack.pop() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return candidates;
            }
            if is_protected_path(&cur, false) {
                continue;
            }
            let Ok(rd) = fs::read_dir(&cur) else {
                continue;
            };
            let entries: Vec<fs::DirEntry> = rd.flatten().collect();
            if protect_git_repos
                && entries.iter().any(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    (n == ".git" || n == ".venv")
                        && e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                })
            {
                continue;
            }
            visited_dirs += 1;
            if let Some(cb) = progress {
                if visited_dirs.is_multiple_of(80) {
                    let pct = (10 + (r_idx * 75) / total_roots + (visited_dirs / 40).min(60))
                        .min(92) as u8;
                    cb(
                        pct,
                        &format!(
                            "Inspeccionando {}...",
                            cur.file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("carpeta")
                        ),
                    );
                }
            }

            for entry in entries {
                let ep = entry.path();
                // Datos del propio listado (FindNextFileW): sin abrir cada archivo (nunca
                // hidrata) ni seguir enlaces.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let attrs = Some(meta.file_attributes());
                if attrs_is_reparse_or_system(attrs) {
                    continue;
                }
                if meta.file_type().is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !EXCLUDED_DEV_DIRS.contains(&name.as_str()) {
                        stack.push(ep);
                    }
                } else if meta.file_type().is_file() {
                    if attrs_is_cloud_only(attrs) {
                        continue;
                    }
                    let sz = meta.len();
                    if sz < min_bytes {
                        continue;
                    }
                    let mtime = metadata_mtime_secs(&meta);
                    if mtime > cutoff_ts {
                        continue;
                    }
                    let days_idle = ((now_ts - mtime) / 86_400.0).max(0.0) as u64;
                    let date_str = DateTime::from_timestamp(mtime.max(0.0) as i64, 0)
                        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d").to_string())
                        .unwrap_or_default();
                    candidates.push(OneDriveCandidate {
                        item_id: ep.to_string_lossy().to_string(),
                        name: entry.file_name().to_string_lossy().to_string(),
                        location: ep.to_string_lossy().to_string(),
                        size_bytes: sz,
                        last_modified: date_str,
                        reason: format!("En disco ({days_idle}d sin uso)"),
                        local_path: ep,
                        last_used_ts: mtime,
                    });
                }
            }
        }
    }

    candidates.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    if let Some(cb) = progress {
        cb(100, "Analisis OneDrive local completado");
    }
    candidates
}

pub fn dehydrate_local_onedrive_files(
    candidates: &[OneDriveCandidate],
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> DehydrateReport {
    let mut rep = DehydrateReport::default();
    let total = candidates.len().max(1);
    for (idx, item) in candidates.iter().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        if let Some(cb) = progress {
            let pct = (10 + ((idx + 1) * 88) / total).min(98) as u8;
            cb(pct, &format!("Deshidratando {}...", item.name));
        }
        if !item.local_path.exists()
            || is_protected_path(&item.local_path, false)
            || !get_locking_processes(&[item.local_path.as_path()]).is_empty()
        {
            rep.skipped += 1;
            continue;
        }
        if dehydrate_onedrive_file(&item.local_path) {
            rep.dehydrated += 1;
            rep.freed_bytes += item.size_bytes;
        } else {
            rep.skipped += 1;
        }
    }
    if let Some(cb) = progress {
        cb(100, "Deshidratacion OneDrive completada");
    }
    rep
}
