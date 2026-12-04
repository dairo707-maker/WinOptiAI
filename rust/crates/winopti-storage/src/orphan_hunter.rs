//! Cazador de archivos sueltos huerfanos, instaladores antiguos, entornos inactivos y restos AppData.

use std::collections::HashSet;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use winopti_core::safety_guard::{is_protected_path, BatchQuarantineResult, QuarantineVault};
use winopti_win32::{
    attrs_is_cloud_only, attrs_is_reparse_or_system, attrs_skip_entry, get_locking_processes,
    read_uninstall_program_tokens,
};

use crate::junk_scanner::metadata_mtime_secs;
use crate::ProgressCallback;

pub const VENDOR_ALLOWLIST: &[&str] = &[
    "microsoft",
    "windows",
    "packages",
    "programs",
    "temp",
    "cache",
    "winoptiai",
    "google",
    "mozilla",
    "lenovo",
    "intel",
    "bitdefender",
    "onedrive",
    "claude",
    "antigravity",
    "vscode",
    "code",
    "uv",
    "pip",
    "npm",
    "npm-cache",
    "nuget",
    "python",
    "jetbrains",
    "nvidia",
    "amd",
    "d3dscache",
    "crashdumps",
    "iconcache",
    "fontconfig",
    "connecteddevicesplatform",
    "squirrel",
    "toast",
];

pub const LOOSE_JUNK_EXTENSIONS: &[&str] =
    &[".tmp", ".bak", ".old", ".dmp", ".part", ".crdownload"];
pub const INSTALLER_EXTENSIONS: &[&str] = &[".msi", ".exe", ".msix", ".appxbundle", ".iso"];

#[derive(Debug, Clone)]
pub struct OrphanCandidate {
    pub path: PathBuf,
    pub kind: String,
    pub confidence: String,
    pub size_bytes: u64,
    pub last_modified: String,
    pub in_use_by: String,
    pub is_dir: bool,
    pub last_used_ts: f64,
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let ep = entry.path();
            // Datos del propio listado (FindNextFileW): sin abrir cada archivo ni seguir enlaces.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let is_dir = meta.file_type().is_dir();
            if attrs_skip_entry(Some(meta.file_attributes()), is_dir) {
                continue;
            }
            if is_dir {
                stack.push(ep);
            } else if meta.file_type().is_file() {
                total += meta.len();
            }
        }
    }
    total
}

fn format_ts_date(secs: f64) -> String {
    DateTime::from_timestamp(secs.max(0.0) as i64, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "desconocida".to_string())
}

fn user_home_dir() -> PathBuf {
    std::env::var("USERPROFILE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"))
}

pub fn scan_orphan_artifacts(
    extra_roots: Option<&[PathBuf]>,
    stale_days: u64,
    cancel: Option<&AtomicBool>,
    progress: Option<ProgressCallback<'_>>,
) -> Vec<OrphanCandidate> {
    if let Some(cb) = progress {
        cb(12, "Escaneando archivos sueltos y entornos inactivos...");
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let cutoff_stale = now - (stale_days as f64) * 86_400.0;
    let cutoff_installer = now - 30.0 * 86_400.0;
    let cutoff_loose = now - 86_400.0;

    let downloads = user_home_dir().join("Downloads");
    let mut scan_roots: Vec<PathBuf> = extra_roots.map(|r| r.to_vec()).unwrap_or_default();
    if downloads.exists() && !scan_roots.contains(&downloads) {
        scan_roots.push(downloads.clone());
    }

    let mut candidates = Vec::new();
    for root in &scan_roots {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return candidates;
        }
        if !root.exists() || is_protected_path(root, false) {
            continue;
        }
        let mut stack = vec![root.clone()];
        while let Some(current) = stack.pop() {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return candidates;
            }
            if is_protected_path(&current, false) {
                continue;
            }
            let Ok(rd) = fs::read_dir(&current) else {
                continue;
            };
            for entry in rd.flatten() {
                let ep = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let attrs = Some(meta.file_attributes());
                if meta.file_type().is_symlink() || attrs_is_reparse_or_system(attrs) {
                    continue;
                }
                if meta.file_type().is_dir() {
                    let dname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if matches!(dname.as_str(), ".venv" | "venv" | "node_modules") {
                        let mtime = metadata_mtime_secs(&meta);
                        if mtime <= cutoff_stale {
                            let sz = dir_size(&ep);
                            if sz > 10 * 1024 * 1024 {
                                candidates.push(OrphanCandidate {
                                    path: ep,
                                    kind: "Entorno inactivo".to_string(),
                                    confidence: "REVISAR".to_string(),
                                    size_bytes: sz,
                                    last_modified: format_ts_date(mtime),
                                    in_use_by: String::new(),
                                    is_dir: true,
                                    last_used_ts: mtime,
                                });
                            }
                        }
                    } else {
                        stack.push(ep);
                    }
                } else if meta.file_type().is_file() {
                    if attrs_is_cloud_only(attrs) {
                        continue;
                    }
                    let ext = ep
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| format!(".{}", e.to_ascii_lowercase()))
                        .unwrap_or_default();
                    let mtime = metadata_mtime_secs(&meta);
                    let is_loose =
                        LOOSE_JUNK_EXTENSIONS.contains(&ext.as_str()) && mtime <= cutoff_loose;
                    let is_old_inst = current == downloads
                        && INSTALLER_EXTENSIONS.contains(&ext.as_str())
                        && mtime <= cutoff_installer;
                    if is_loose || is_old_inst {
                        let lockers = get_locking_processes(&[ep.as_path()]);
                        let in_use_by = lockers
                            .iter()
                            .map(|l| l.app_name.as_str())
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let confidence = if lockers.is_empty() {
                            if is_loose {
                                "SEGURO"
                            } else {
                                "REVISAR"
                            }
                        } else {
                            "EN_USO"
                        };
                        candidates.push(OrphanCandidate {
                            path: ep,
                            kind: if is_loose {
                                "Archivo suelto temporal".to_string()
                            } else {
                                "Instalador antiguo".to_string()
                            },
                            confidence: confidence.to_string(),
                            size_bytes: meta.len(),
                            last_modified: format_ts_date(mtime),
                            in_use_by,
                            is_dir: false,
                            last_used_ts: mtime,
                        });
                    }
                }
            }
        }
    }

    // Residuos AppData solo cuando se realiza escaneo completo del usuario (`extra_roots.is_none()`).
    if extra_roots.is_none() && !cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        if let Some(cb) = progress {
            cb(
                60,
                "Verificando residuos en AppData contra registro de Windows...",
            );
        }
        let mut installed_tokens: HashSet<String> =
            VENDOR_ALLOWLIST.iter().map(|s| (*s).to_string()).collect();
        installed_tokens.extend(read_uninstall_program_tokens());

        for env_key in ["LOCALAPPDATA", "APPDATA"] {
            let Ok(base_raw) = std::env::var(env_key) else {
                continue;
            };
            let base = PathBuf::from(base_raw);
            if !base.exists() {
                continue;
            }
            let Ok(rd) = fs::read_dir(&base) else {
                continue;
            };
            for entry in rd.flatten() {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    break;
                }
                let ep = entry.path();
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.file_type().is_dir()
                    || is_protected_path(&ep, false)
                    || attrs_is_reparse_or_system(Some(meta.file_attributes()))
                {
                    continue;
                }
                let name_low = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name_low.len() < 3 {
                    continue;
                }
                let normalized = name_low.replace(['-', '_', ' '], "");
                let matched = installed_tokens
                    .iter()
                    .any(|t| name_low.contains(t) || t.contains(&normalized));
                if matched {
                    continue;
                }
                let mtime = metadata_mtime_secs(&meta);
                if mtime > cutoff_stale {
                    continue;
                }
                let sz = dir_size(&ep);
                if sz >= 5 * 1024 * 1024 {
                    candidates.push(OrphanCandidate {
                        path: ep,
                        kind: "Posible residuo AppData".to_string(),
                        confidence: "REVISAR".to_string(),
                        size_bytes: sz,
                        last_modified: format_ts_date(mtime),
                        in_use_by: String::new(),
                        is_dir: true,
                        last_used_ts: mtime,
                    });
                }
            }
        }
    }

    candidates.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    if let Some(cb) = progress {
        cb(100, "Analisis de residuos completado");
    }
    candidates
}

pub fn quarantine_orphans(
    candidates: &[OrphanCandidate],
    vault: &QuarantineVault,
    cancel: Option<&AtomicBool>,
    progress: Option<&dyn Fn(usize, usize)>,
) -> BatchQuarantineResult {
    let entries: Vec<(PathBuf, String)> = candidates
        .iter()
        .filter(|c| c.confidence != "EN_USO")
        .map(|c| (c.path.clone(), format!("Huerfano:{}", c.kind)))
        .collect();
    vault.quarantine_many(&entries, false, cancel, progress)
}
