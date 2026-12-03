//! Proteccion de programas, entornos de desarrollo y carpetas copiadas (regla v0.5.9).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const PROGRAM_DIR_NAMES: &[&str] = &[
    "appdata",
    "program files",
    "program files (x86)",
    "programdata",
    "windows",
    "drivers",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "msocache",
    "intel",
    "amd",
    "nvidia",
    "site-packages",
    "dist-packages",
    "node_modules",
    "bower_components",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    "virtualenv",
    ".tox",
    ".nox",
    "anaconda3",
    "miniconda3",
    "miniforge3",
    "mambaforge",
    "conda",
    "pkgs",
    "envs",
    "scoop",
    "chocolatey",
    "winget",
    "steamapps",
    "epic games",
    "riot games",
];

pub const INSTALL_MARKERS: &[&str] = &[
    "pyvenv.cfg",
    "conda-meta",
    "python.exe",
    "unins000.exe",
    "uninstall.exe",
];

const LIB_EXTS: &[&str] = &[".dll", ".pyd", ".so", ".node", ".sys"];

pub fn is_program_dir_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    PROGRAM_DIR_NAMES.contains(&low.as_str())
        || (low.starts_with('.') && low.len() > 1)
        || low.starts_with("_mei")
}

fn path_segments_lower(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            Component::Prefix(p) => Some(p.as_os_str().to_string_lossy().to_ascii_lowercase()),
            Component::RootDir | Component::CurDir | Component::ParentDir => None,
        })
        .collect()
}

fn segments_below(path: &Path, base: Option<&Path>) -> Vec<String> {
    let parts = path_segments_lower(path);
    if let Some(b) = base {
        let base_parts = path_segments_lower(b);
        if parts.len() >= base_parts.len() && parts[..base_parts.len()] == base_parts[..] {
            return parts[base_parts.len()..].to_vec();
        }
    }
    if parts.len() > 1 {
        parts[1..].to_vec()
    } else {
        Vec::new()
    }
}

pub fn program_dir_reason(
    path: &Path,
    entry_names: Option<&[String]>,
    base: Option<&Path>,
) -> Option<String> {
    for seg in segments_below(path, base) {
        if PROGRAM_DIR_NAMES.contains(&seg.as_str()) || seg.starts_with("_mei") {
            return Some(format!("carpeta de programa/sistema ({seg})"));
        }
        if seg.starts_with('.') && seg.len() > 1 {
            return Some(format!("carpeta de configuracion ({seg})"));
        }
    }
    if let Some(names) = entry_names {
        let lower_names: HashSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        for marker in INSTALL_MARKERS {
            if lower_names.contains(*marker) {
                return Some(format!("instalacion ({marker})"));
            }
        }
        let has_exe = lower_names.iter().any(|n| n.ends_with(".exe"));
        let has_lib = lower_names
            .iter()
            .any(|n| LIB_EXTS.iter().any(|ext| n.ends_with(ext)));
        if has_exe && has_lib {
            return Some("programa instalado (ejecutable con bibliotecas)".to_string());
        }
    }
    None
}

/// Detecta pares de carpetas que comparten muchos archivos identicos (copias completas).
pub fn find_mirrored_parents(
    groups_paths: &[Vec<PathBuf>],
    min_shared: usize,
    min_ratio: f64,
) -> HashSet<(String, String)> {
    let mut pair_count: HashMap<(String, String), usize> = HashMap::new();
    for paths in groups_paths {
        let mut parents: Vec<String> = paths
            .iter()
            .filter_map(|p| p.parent())
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .collect();
        parents.sort();
        parents.dedup();
        if parents.len() < 2 || parents.len() > 12 {
            continue;
        }
        for i in 0..parents.len() {
            for j in (i + 1)..parents.len() {
                let key = (parents[i].clone(), parents[j].clone());
                *pair_count.entry(key).or_insert(0) += 1;
            }
        }
    }

    let mut file_counts: HashMap<String, usize> = HashMap::new();
    let mut count_files = |dir: &str| -> usize {
        if let Some(&c) = file_counts.get(dir) {
            return c;
        }
        let c = fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                    .count()
            })
            .unwrap_or(0);
        file_counts.insert(dir.to_string(), c);
        c
    };

    let mut mirrored = HashSet::new();
    for ((a, b), shared) in pair_count {
        if shared < min_shared {
            continue;
        }
        let ca = count_files(&a);
        let cb = count_files(&b);
        let smaller = ca.min(cb).max(1) as f64;
        if (shared as f64) / smaller >= min_ratio {
            mirrored.insert((a, b));
        }
    }
    mirrored
}
