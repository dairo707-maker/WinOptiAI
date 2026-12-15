//! Inventario de aplicaciones, actualizaciones winget (silencioso/UAC/interactivo), info de paquete y desinstalacion segura.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessesToUpdate, System};
use winopti_core::safety_guard::{
    atomic_write_text, default_app_data_dir, is_internal_app_path, is_protected_path,
};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_core::task_control::TaskControl;
pub use winopti_win32::cmd_shell_line;
use winopti_win32::{
    is_cloud_only_file, is_local_disk_path, is_user_admin, list_reg_subkeys, read_reg_values,
    run_elevated_command_wait, split_icon_spec, ElevatedRun, RegHive,
};

use crate::usage_telemetry::{
    lookup_usage_ts, norm_alnum, read_windows_app_usage_map, resolve_lnk_target,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const CREATE_NEW_CONSOLE: u32 = 0x00000010;

pub const WINGET_UPGRADE_MAX_WAIT_SECS: u64 = 45 * 60;
const WINGET_UPDATE_NOT_APPLICABLE: u32 = 0x8A15_002B;
const WINGET_ADMIN_REQUIRED: u32 = 0x8007_3D28;
const WINGET_TLS_INVALID_CA: u32 = 0x8007_2F0D;
const WINGET_REBOOT_REQUIRED_CODES: &[u32] = &[3010, 0x8007_0BC2];

const PROTECTED_NAME_KEYWORDS: &[&str] = &[
    "winoptiai",
    "windows defender",
    "microsoft defender",
    "bitdefender",
    "microsoft visual c++",
    "microsoft .net",
    "windows sdk",
    "windows software development",
    "update for windows",
    "security update",
    "realtek",
    "intel(r) graphics",
    "intel(r) management",
    "intel(r) wireless",
    "nvidia graphics driver",
    "amd chipset",
    "onedrive",
];

const PROTECTED_PREFIXES: &[&str] = &["kb", "windows driver package", "microsoft edge webview2"];

const UPGRADE_OK_PROTECTED: &[&str] = &[
    "microsoft visual c++",
    "microsoft .net",
    "microsoft windows desktop runtime",
    "microsoft asp.net core",
];

const RETIRED_PACKAGES: &[(&str, &str)] = &[
    (
        "teams machine-wide installer",
        "Teams clásico fue retirado por Microsoft: ya no recibe actualizaciones. El Teams nuevo no lo necesita; puedes desinstalarlo.",
    ),
    (
        "microsoft.teams.classic",
        "Teams clásico fue retirado por Microsoft: ya no recibe actualizaciones. El Teams nuevo no lo necesita; puedes desinstalarlo.",
    ),
];

const BULK_SKIP_KEYWORDS: &[&str] = &[
    "anaconda",
    "miniconda",
    "python",
    "rtools",
    "r for windows",
    "node.js",
    "nodejs",
    "java",
    "jdk",
    "runtime",
    ".net",
    "dotnet",
    "asp.net",
    "visual c++",
    "wsl",
    "subsistema de windows para linux",
    "machine-wide installer",
    "php",
];

const GIT_CLI_PROCS: &[&str] = &[
    "git.exe",
    "bash.exe",
    "sh.exe",
    "mintty.exe",
    "ssh-agent.exe",
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub app_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub size_bytes: u64,
    pub install_location: String,
    pub uninstall_command: String,
    pub quiet_uninstall: String,
    pub winget_id: String,
    pub available_version: String,
    pub last_used_ts: f64,
    pub protected_reason: String,
    pub scope: String, // "Usuario" | "Sistema" | "winget"
    pub install_date_ts: f64,
    pub icon_path: String,
    pub upgrade_status: String,
    pub upgrade_note: String,
    pub upgrade_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WingetUpgradeRow {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WingetPackageInfo {
    pub description: String,
    pub short_description: String,
    pub publisher: String,
    pub homepage: String,
    pub license: String,
    pub author: String,
}

pub fn retired_reason(app: &InstalledApp) -> String {
    let low = format!("{} {}", app.name, app.winget_id).to_ascii_lowercase();
    for &(key, reason) in RETIRED_PACKAGES {
        if low.contains(key) {
            return reason.to_string();
        }
    }
    String::new()
}

/// Cadena vacia si se puede actualizar; de lo contrario el motivo (protegida, retirada o solo editor).
pub fn upgrade_block_reason(app: &InstalledApp) -> String {
    let retired = retired_reason(app);
    if !retired.is_empty() {
        return retired;
    }
    if !app.protected_reason.is_empty() {
        let low = app.name.to_ascii_lowercase();
        if !UPGRADE_OK_PROTECTED.iter().any(|k| low.contains(k)) {
            return app.protected_reason.clone();
        }
    }
    if app.upgrade_status == "editor_only" {
        return "No se puede actualizar con winget: usa el actualizador propio del editor."
            .to_string();
    }
    String::new()
}

pub fn can_upgrade(app: &InstalledApp) -> bool {
    !app.available_version.is_empty() && upgrade_block_reason(app).is_empty()
}

pub fn is_protected_application(name: &str, publisher: &str, install_location: &str) -> String {
    let low = name.trim().to_ascii_lowercase();
    let pub_low = publisher.trim().to_ascii_lowercase();
    let loc_low = install_location.trim().to_ascii_lowercase();
    if low.is_empty() {
        return "Entrada sin nombre".to_string();
    }
    if low.contains("winoptiai") || low.contains("trodai") {
        return "Aplicación activa de mantenimiento (WinOptiAI)".to_string();
    }
    if PROTECTED_NAME_KEYWORDS.iter().any(|k| low.contains(k)) {
        return "Componente crítico de sistema, seguridad o runtime".to_string();
    }
    if PROTECTED_PREFIXES.iter().any(|p| low.starts_with(p)) {
        return "Paquete de actualización/runtime del sistema operativo".to_string();
    }
    if pub_low.contains("bitdefender") {
        return "Software de seguridad/antivirus protegido".to_string();
    }
    if loc_low.starts_with(r"c:\windows\system32") {
        return "Ruta interna del sistema Windows".to_string();
    }
    String::new()
}

fn expand_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + rel;
                let var: String = chars[i + 1..end].iter().collect();
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                    i = end + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Ruta local valida (.exe/.ico/.dll) de `DisplayIcon` (sin rutas UNC ni comillas/indice).
pub fn parse_display_icon(display_icon: &str) -> String {
    let expanded = expand_env_vars(display_icon.trim());
    if expanded.is_empty() {
        return String::new();
    }
    let mut clean = if let Some(rest) = expanded.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim().to_string()
    } else if let Some((head, tail)) = expanded.rsplit_once(',') {
        let t = tail.trim();
        if t.trim_start_matches('-')
            .chars()
            .all(|c| c.is_ascii_digit())
        {
            head.trim().to_string()
        } else {
            expanded.clone()
        }
    } else {
        expanded.clone()
    };
    clean = clean.trim().trim_matches('\'').to_string();
    let ext = Path::new(&clean)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "exe" | "ico" | "dll") {
        return String::new();
    }
    if !is_local_disk_path(&clean) {
        return String::new();
    }
    clean
}

fn split_quoted_or_indexed_icon(raw: &str) -> (String, Option<i32>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some((inside, after)) = rest.split_once('"') {
            let after_idx = after
                .trim()
                .strip_prefix(',')
                .and_then(|n| n.trim().parse::<i32>().ok());
            if after_idx.is_some() {
                let clean_path = inside.trim().trim_matches('\'').to_string();
                return (clean_path, after_idx);
            }
            let (path, idx) = split_icon_spec(inside);
            return (path.trim().trim_matches('\'').to_string(), idx);
        }
    }
    let (path, idx) = split_icon_spec(trimmed);
    (path.trim().trim_matches('\'').to_string(), idx)
}

fn repair_icon_file_path(clean_path: &str) -> Option<String> {
    if clean_path.is_empty() || !is_local_disk_path(clean_path) {
        return None;
    }
    let p = Path::new(clean_path);
    if p.is_file() && !is_cloud_only_file(p) {
        return Some(clean_path.to_string());
    }
    // Repara rutas versionadas desactualizadas (p. ej. Edge `...\Application\158.0...\msedge.exe`
    // o OneDrive `...\Microsoft OneDrive\26.213...\OneDriveSetup.exe`).
    let file_name = p.file_name()?;
    let parent = p.parent()?;
    let parent_name = parent.file_name()?.to_str()?;
    let looks_versioned =
        parent_name.contains('.') && parent_name.chars().any(|c| c.is_ascii_digit());
    if !looks_versioned {
        return None;
    }
    let grandparent = parent.parent()?;
    let direct = grandparent.join(file_name);
    if direct.is_file() && !is_cloud_only_file(&direct) {
        return Some(direct.to_string_lossy().into_owned());
    }
    if let Ok(rd) = fs::read_dir(grandparent) {
        for entry in rd.flatten().take(24) {
            let sub = entry.path();
            if sub.is_dir() {
                let cand = sub.join(file_name);
                if cand.is_file() && !is_cloud_only_file(&cand) {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

/// Parsea un `DisplayIcon` o `ProductIcon` local existente (reparando carpetas versionadas y
/// conservando el indice `,N` y archivos sin extension como `NodeIcon`).
pub fn parse_display_icon_spec(display_icon: &str) -> String {
    let expanded = expand_env_vars(display_icon.trim());
    if expanded.is_empty() {
        return String::new();
    }
    let (raw_path, idx) = split_quoted_or_indexed_icon(&expanded);
    let Some(existing) = repair_icon_file_path(&raw_path) else {
        return String::new();
    };
    let ext = Path::new(&existing)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !(ext.is_empty() || matches!(ext.as_str(), "exe" | "ico" | "dll" | "cpl")) {
        return String::new();
    }
    match idx {
        Some(n) => format!("{existing},{n}"),
        None => existing,
    }
}

fn is_uninstaller_exe_name(path: &str) -> bool {
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "uninstall" | "unins000" | "uninst" | "setup" | "update"
    ) || stem.starts_with("unins")
        || stem.contains("uninstall")
        || stem.contains("desinstalar")
        || stem.contains("crashhandler")
}

fn extract_msi_guid(sub: &str, uninstall_cmd: &str) -> Option<String> {
    for src in [sub, uninstall_cmd] {
        let mut rest = src;
        while let Some(start) = rest.find('{') {
            let after = &rest[start..];
            if after.len() >= 38 {
                let candidate = &after[..38];
                if candidate.ends_with('}') && !msi_packed_guid(candidate).is_empty() {
                    return Some(candidate.to_string());
                }
            }
            rest = &after[1..];
        }
    }
    None
}

fn find_msi_product_icon(sub: &str, uninstall_cmd: &str) -> String {
    let Some(guid) = extract_msi_guid(sub, uninstall_cmd) else {
        return String::new();
    };
    let packed = msi_packed_guid(&guid);
    if packed.is_empty() {
        return String::new();
    }
    let locations = [
        (
            RegHive::HKLM,
            format!(r"SOFTWARE\Classes\Installer\Products\{packed}"),
        ),
        (
            RegHive::HKCU,
            format!(r"Software\Microsoft\Installer\Products\{packed}"),
        ),
        (
            RegHive::HKCU,
            format!(r"Software\Installer\Products\{packed}"),
        ),
    ];
    for (hive, key) in locations {
        for v in read_reg_values(hive, &key) {
            if v.name.eq_ignore_ascii_case("ProductIcon") {
                let resolved = parse_display_icon_spec(&v.value_str);
                if !resolved.is_empty() {
                    return resolved;
                }
            }
        }
    }
    String::new()
}

fn build_app_paths_index() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let roots = [
        (
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        ),
        (
            RegHive::HKLM,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
        ),
        (
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\App Paths",
        ),
    ];
    for (hive, base) in roots {
        for sub in list_reg_subkeys(hive, base) {
            let stem = Path::new(&sub)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&sub);
            let key = norm_alnum(stem);
            if key.is_empty() || map.contains_key(&key) {
                continue;
            }
            let full = format!("{base}\\{sub}");
            for v in read_reg_values(hive, &full) {
                if v.name.is_empty() {
                    let resolved = parse_display_icon_spec(&v.value_str);
                    if !resolved.is_empty() {
                        map.insert(key, resolved);
                        break;
                    }
                }
            }
        }
    }
    map
}

fn build_start_menu_icon_index() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut stack: Vec<(PathBuf, u8)> = roots
        .into_iter()
        .filter(|p| p.is_dir() && is_local_disk_path(&p.to_string_lossy()))
        .map(|p| (p, 0))
        .collect();
    let mut visited_dirs = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if visited_dirs >= 120 {
            break;
        }
        visited_dirs += 1;
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if depth < 2 && !is_cloud_only_file(&p) {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let is_lnk = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("lnk"))
                .unwrap_or(false);
            if !is_lnk || is_cloud_only_file(&p) {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let key = norm_alnum(stem);
            if key.is_empty()
                || map.contains_key(&key)
                || stem.to_ascii_lowercase().contains("uninstall")
                || stem.to_ascii_lowercase().contains("desinstalar")
            {
                continue;
            }
            let target = resolve_lnk_target(&p);
            if target.is_empty() || !is_local_disk_path(&target) || is_uninstaller_exe_name(&target)
            {
                continue;
            }
            let tp = Path::new(&target);
            if tp.is_file() && !is_cloud_only_file(tp) {
                map.insert(key, target);
            }
        }
    }
    map
}

fn find_best_exe_in_dir(dir: &Path, app_name: &str) -> Option<String> {
    let dir_str = dir.to_string_lossy();
    if !is_local_disk_path(&dir_str) || !dir.is_dir() || is_cloud_only_file(dir) {
        return None;
    }
    let norm_app = norm_alnum(app_name);
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    let mut candidates: Vec<(u8, String)> = Vec::new();
    for entry in rd.flatten().take(48) {
        let p = entry.path();
        if !p.is_file() || is_cloud_only_file(&p) {
            continue;
        }
        let is_exe = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false);
        if !is_exe {
            continue;
        }
        let path_s = p.to_string_lossy().into_owned();
        if is_uninstaller_exe_name(&path_s) {
            continue;
        }
        let stem_norm = p
            .file_stem()
            .and_then(|s| s.to_str())
            .map(norm_alnum)
            .unwrap_or_default();
        let rank = if !stem_norm.is_empty() && !norm_app.is_empty() && norm_app == stem_norm {
            0
        } else if stem_norm.len() >= 4
            && !norm_app.is_empty()
            && (norm_app.contains(&stem_norm) || stem_norm.contains(&norm_app))
        {
            1
        } else {
            2
        };
        candidates.push((rank, path_s));
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates.into_iter().next().map(|(_, p)| p)
}

fn resolve_app_icon_path(
    name: &str,
    sub: &str,
    icon_raw: &str,
    loc: &str,
    uninstall_cmd: &str,
    app_paths: &HashMap<String, String>,
    start_menu_icons: &HashMap<String, String>,
) -> String {
    if !icon_raw.is_empty() {
        let spec = parse_display_icon_spec(icon_raw);
        if !spec.is_empty() {
            return spec;
        }
    }
    let msi = find_msi_product_icon(sub, uninstall_cmd);
    if !msi.is_empty() {
        return msi;
    }
    let norm_name = norm_alnum(name);
    if !norm_name.is_empty() {
        if let Some(p) = app_paths.get(&norm_name) {
            return p.clone();
        }
        if let Some((_, p)) = app_paths
            .iter()
            .filter(|(k, _)| k.len() >= 5 && norm_name.contains(k.as_str()))
            .max_by_key(|(k, _)| k.len())
        {
            return p.clone();
        }
    }
    if !loc.is_empty() {
        if let Some(p) = find_best_exe_in_dir(Path::new(loc), name) {
            return p;
        }
    }
    if !norm_name.is_empty() {
        if let Some(p) = start_menu_icons.get(&norm_name) {
            return p.clone();
        }
        if let Some((_, p)) = start_menu_icons
            .iter()
            .filter(|(k, _)| {
                k.len() >= 6 && (norm_name.starts_with(k.as_str()) || k.starts_with(&norm_name))
            })
            .max_by_key(|(k, _)| k.len())
        {
            return p.clone();
        }
    }
    String::new()
}

/// Convierte un GUID MSI (`{XXXXXXXX-XXXX-...}`) al formato empaquetado de `Installer\Products`.
pub fn msi_packed_guid(guid: &str) -> String {
    let clean: String = guid
        .trim()
        .trim_matches(['{', '}'])
        .replace('-', "")
        .to_ascii_uppercase();
    if clean.len() != 32 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    let bytes: Vec<char> = clean.chars().collect();
    let mut out = String::with_capacity(32);
    for ch in bytes[0..8].iter().rev() {
        out.push(*ch);
    }
    for ch in bytes[8..12].iter().rev() {
        out.push(*ch);
    }
    for ch in bytes[12..16].iter().rev() {
        out.push(*ch);
    }
    for pair in bytes[16..32].as_chunks::<2>().0 {
        out.push(pair[1]);
        out.push(pair[0]);
    }
    out
}

fn extract_icon_dir(display_icon: &str) -> String {
    let mut raw = display_icon.trim();
    if raw.is_empty() {
        return String::new();
    }
    if let Some((head, _)) = raw.split_once(',') {
        raw = head;
    }
    let clean = raw.trim().trim_matches(['"', '\'']);
    if clean.is_empty() {
        return String::new();
    }
    let p = Path::new(clean);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "exe" | "ico" | "dll") {
        p.parent()
            .map(|par| par.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        clean.to_string()
    }
}

fn extract_uninstall_dir(uninstall_cmd: &str) -> String {
    let raw = uninstall_cmd.trim();
    if raw.is_empty() || raw.to_ascii_lowercase().contains("msiexec") {
        return String::new();
    }
    let low = raw.to_ascii_lowercase();
    let Some(idx) = low.find(".exe") else {
        return String::new();
    };
    let slice = &raw[..idx + 4];
    let exe_str = slice.rsplit(['"', '\'']).next().unwrap_or(slice).trim();
    if exe_str.len() < 4 || exe_str.as_bytes()[1] != b':' {
        return String::new();
    }
    let p = Path::new(exe_str);
    let parent = p
        .parent()
        .map(|par| par.to_string_lossy().to_string())
        .unwrap_or_default();
    let low_par = parent.to_ascii_lowercase();
    if low_par.starts_with(r"c:\windows\system32") || low_par.contains("package cache") {
        return String::new();
    }
    parent
}

fn parse_install_date(raw: &str) -> f64 {
    let clean = raw.trim();
    if clean.len() != 8 || !clean.chars().all(|c| c.is_ascii_digit()) {
        return 0.0;
    }
    let Ok(d) = NaiveDate::parse_from_str(clean, "%Y%m%d") else {
        return 0.0;
    };
    d.and_hms_opt(0, 0, 0)
        .and_then(|ndt| Local.from_local_datetime(&ndt).single())
        .map(|dt| dt.timestamp() as f64)
        .unwrap_or(0.0)
}

/// Enumera aplicaciones instaladas desde Uninstall (HKCU/HKLM/WOW6432Node) enriquecidas con uso real.
pub fn list_installed_apps<F>(mut progress_cb: F) -> Vec<InstalledApp>
where
    F: FnMut(u8, &str),
{
    progress_cb(12, "Leyendo registro de aplicaciones instaladas...");
    let usage_map = read_windows_app_usage_map();
    let app_paths = build_app_paths_index();
    let start_menu_icons = build_start_menu_icon_index();
    let roots = [
        (
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            "Usuario",
        ),
        (
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "Sistema",
        ),
        (
            RegHive::HKLM,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            "Sistema",
        ),
    ];
    let mut seen: HashMap<String, InstalledApp> = HashMap::new();

    for (hive, base, scope) in roots {
        for sub in list_reg_subkeys(hive, base) {
            let full = format!("{base}\\{sub}");
            let vals = read_reg_values(hive, &full);
            let get_str = |k: &str| -> String {
                vals.iter()
                    .find(|v| v.name.eq_ignore_ascii_case(k))
                    .map(|v| v.value_str.clone())
                    .unwrap_or_default()
            };
            if get_str("SystemComponent") == "1" || !get_str("ParentKeyName").is_empty() {
                continue;
            }
            let rel_ty = get_str("ReleaseType");
            if matches!(
                rel_ty.as_str(),
                "Security Update" | "Update Rollup" | "Hotfix"
            ) {
                continue;
            }
            let name = get_str("DisplayName").trim().to_string();
            let uninstall_cmd = get_str("UninstallString").trim().to_string();
            let quiet_cmd = get_str("QuietUninstallString").trim().to_string();
            if name.is_empty() || (uninstall_cmd.is_empty() && quiet_cmd.is_empty()) {
                continue;
            }
            let version = {
                let v = get_str("DisplayVersion").trim().to_string();
                if v.is_empty() {
                    "--".to_string()
                } else {
                    v
                }
            };
            let publisher = get_str("Publisher").trim().to_string();
            let icon_raw = get_str("DisplayIcon").trim().to_string();
            let mut loc = get_str("InstallLocation")
                .trim()
                .trim_matches(['"', '\''])
                .to_string();
            if loc.is_empty() && !icon_raw.is_empty() {
                loc = extract_icon_dir(&icon_raw);
            }
            if loc.is_empty() && !uninstall_cmd.is_empty() {
                loc = extract_uninstall_dir(&uninstall_cmd);
            }
            let est_kb: u64 = get_str("EstimatedSize").parse().unwrap_or(0);
            let size_bytes = est_kb.saturating_mul(1024);

            let ts = lookup_usage_ts(&usage_map, &name, &icon_raw, &loc);
            let install_ts = parse_install_date(&get_str("InstallDate"));
            let prot = is_protected_application(&name, &publisher, &loc);
            let icon_path = resolve_app_icon_path(
                &name,
                &sub,
                &icon_raw,
                &loc,
                &uninstall_cmd,
                &app_paths,
                &start_menu_icons,
            );
            let candidate = InstalledApp {
                app_id: format!("{scope}:{sub}"),
                name: name.clone(),
                version,
                publisher,
                size_bytes,
                install_location: loc,
                uninstall_command: uninstall_cmd,
                quiet_uninstall: quiet_cmd,
                winget_id: String::new(),
                available_version: String::new(),
                last_used_ts: ts,
                protected_reason: prot,
                scope: scope.to_string(),
                install_date_ts: install_ts,
                icon_path,
                upgrade_status: String::new(),
                upgrade_note: String::new(),
                upgrade_url: String::new(),
            };
            let norm_k = name.to_ascii_lowercase();
            let replace = match seen.get(&norm_k) {
                None => true,
                Some(ex) => {
                    candidate.last_used_ts > ex.last_used_ts
                        || (candidate.last_used_ts == ex.last_used_ts
                            && candidate.install_date_ts > ex.install_date_ts)
                        || (candidate.size_bytes > ex.size_bytes && ex.size_bytes == 0)
                }
            };
            if replace {
                seen.insert(norm_k, candidate);
            }
        }
    }

    let mut apps: Vec<InstalledApp> = seen.into_values().collect();
    sort_installed_apps(&mut apps);
    progress_cb(100, &format!("{} aplicaciones detectadas", apps.len()));
    apps
}

fn sort_installed_apps(apps: &mut [InstalledApp]) {
    apps.sort_by(|a, b| {
        let a_upd = usize::from(a.available_version.is_empty());
        let b_upd = usize::from(b.available_version.is_empty());
        let a_rec = if a.last_used_ts > 0.0 {
            a.last_used_ts
        } else {
            a.install_date_ts
        };
        let b_rec = if b.last_used_ts > 0.0 {
            b.last_used_ts
        } else {
            b.install_date_ts
        };
        a_upd
            .cmp(&b_upd)
            .then_with(|| b_rec.total_cmp(&a_rec))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
}

fn local_winget_alias() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    PathBuf::from(local)
        .join("Microsoft")
        .join("WindowsApps")
        .join("winget.exe")
}

pub fn is_winget_available() -> bool {
    if local_winget_alias().is_file() {
        return true;
    }
    Command::new("where.exe")
        .arg("winget")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn winget_exe() -> String {
    let alias = local_winget_alias();
    if alias.is_file() {
        alias.to_string_lossy().to_string()
    } else {
        "winget".to_string()
    }
}

/// Parsea de forma segura (por desplazamiento de caracteres Unicode) la tabla `winget upgrade` en ES/EN/PT.
pub fn parse_winget_upgrade_output(text: &str) -> Vec<WingetUpgradeRow> {
    let lines: Vec<String> = text.lines().map(|ln| ln.replace('\r', "")).collect();
    let mut hdr_idx: Option<usize> = None;
    for (i, ln) in lines.iter().enumerate() {
        let clean = ln.trim_start_matches([' ', '-', '\\', '|', '/']);
        let has_id = clean.contains("Id");
        let has_ver =
            clean.contains("Version") || clean.contains("Versi") || clean.contains("Vers");
        let has_avail = clean.contains("Available") || clean.contains("Dispon");
        if has_id && has_ver && has_avail {
            hdr_idx = Some(i);
            break;
        }
    }
    let Some(h_idx) = hdr_idx else {
        return Vec::new();
    };

    let hdr = &lines[h_idx];
    let header_specs: &[(&str, &[&str])] = &[
        ("name", &["Name", "Nombre", "Nome"]),
        ("id", &["Id"]),
        (
            "version",
            &["Version", "Versión", "Versao", "Versão", "Version"],
        ),
        ("available", &["Available", "Disponible", "Disponível"]),
        ("source", &["Source", "Origen", "Fonte"]),
    ];
    let mut col_specs: Vec<(&str, usize)> = Vec::new();
    for &(key, pats) in header_specs {
        for pat in pats {
            if let Some(byte_pos) = hdr.find(pat) {
                let char_pos = hdr[..byte_pos].chars().count();
                col_specs.push((key, char_pos));
                break;
            }
        }
    }
    col_specs.sort_by_key(|c| c.1);
    if !col_specs.iter().any(|c| c.0 == "id") || !col_specs.iter().any(|c| c.0 == "available") {
        return Vec::new();
    }

    let mut results = Vec::new();
    for ln in &lines[h_idx + 1..] {
        let s = ln.trim();
        if s.is_empty() || s.chars().all(|c| c == '-' || c == '=') {
            continue;
        }
        let low = s.to_ascii_lowercase();
        if low.starts_with("0 ")
            || low.starts_with("no installed")
            || low.starts_with("no se encontr")
            || low.contains("upgrades available")
            || low.contains("actualizaciones disponibles")
        {
            if !results.is_empty() {
                break;
            }
            continue;
        }
        let chars: Vec<char> = ln.chars().collect();
        let last_start = col_specs.last().map(|c| c.1).unwrap_or(0);
        if chars.len() < last_start {
            continue;
        }
        let mut row = WingetUpgradeRow::default();
        for (c_i, &(k, start)) in col_specs.iter().enumerate() {
            let end = if c_i + 1 < col_specs.len() {
                col_specs[c_i + 1].1.min(chars.len())
            } else {
                chars.len()
            };
            if start >= chars.len() || start >= end {
                continue;
            }
            let val: String = chars[start..end]
                .iter()
                .collect::<String>()
                .trim()
                .to_string();
            match k {
                "name" => row.name = val,
                "id" => row.id = val,
                "version" => row.version = val,
                "available" => row.available = val,
                "source" => row.source = val,
                _ => {}
            }
        }
        if !row.id.is_empty() && !row.available.is_empty() && row.available != row.version {
            results.push(row);
        }
    }
    results
}

pub fn check_app_updates_winget(apps: &mut Vec<InstalledApp>) -> (usize, String) {
    if !is_winget_available() {
        return (
            0,
            "winget no está disponible en este equipo (solo listado del Registro).".to_string(),
        );
    }
    let out = Command::new(winget_exe())
        .args([
            "upgrade",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let rows = match out {
        Ok(o) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            parse_winget_upgrade_output(&combined)
        }
        Err(e) => return (0, format!("No se pudo consultar winget ({e}).")),
    };

    let mut matched = 0usize;
    let mut new_entries = Vec::new();
    for row in rows {
        let nk = norm_alnum(&row.name);
        let mut found_idx = None;
        if !nk.is_empty() {
            found_idx = apps.iter().position(|a| norm_alnum(&a.name) == nk);
            if found_idx.is_none() && nk.len() >= 4 {
                found_idx = apps.iter().position(|a| {
                    let ak = norm_alnum(&a.name);
                    !ak.is_empty() && (nk.contains(&ak) || ak.contains(&nk))
                });
            }
        }
        if let Some(idx) = found_idx {
            apps[idx].winget_id = row.id;
            apps[idx].available_version = row.available;
            matched += 1;
        } else {
            let publisher = row
                .id
                .split('.')
                .next()
                .filter(|_| row.id.contains('.'))
                .unwrap_or("winget")
                .to_string();
            let app_name = if row.name.is_empty() {
                row.id.clone()
            } else {
                row.name.clone()
            };
            let prot = is_protected_application(&app_name, "", "");
            new_entries.push(InstalledApp {
                app_id: format!("winget:{}", row.id),
                name: app_name,
                version: if row.version.is_empty() {
                    "--".to_string()
                } else {
                    row.version
                },
                publisher,
                winget_id: row.id,
                available_version: row.available,
                protected_reason: prot,
                scope: "winget".to_string(),
                ..Default::default()
            });
            matched += 1;
        }
    }
    apps.extend(new_entries);
    sort_installed_apps(apps);

    let msg = if matched > 0 {
        format!("Se encontraron {matched} actualización(es) disponible(s) vía winget.")
    } else {
        "Todas las aplicaciones compatibles están al día según winget.".to_string()
    };
    (matched, msg)
}

pub fn winget_settings_path() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    PathBuf::from(local)
        .join("Packages")
        .join("Microsoft.DesktopAppInstaller_8wekyb3d8bbwe")
        .join("LocalState")
        .join("settings.json")
}

/// Activa descarga directa WinINet en winget (evita esperas de 60s de Delivery Optimization) sin romper JSON existente.
pub fn ensure_winget_direct_download(path: Option<&Path>) -> String {
    let default_p = winget_settings_path();
    let p = path.unwrap_or(&default_p);
    let mut root_obj = serde_json::Map::new();

    if p.exists() {
        let Ok(raw) = fs::read_to_string(p) else {
            return "omitido: no se pudo leer la configuración de winget".to_string();
        };
        let stripped = raw.trim_start_matches('\u{feff}');
        let no_comments: String = stripped
            .lines()
            .filter(|ln| !ln.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed: serde_json::Value =
            match serde_json::from_str(if no_comments.trim().is_empty() {
                "{}"
            } else {
                &no_comments
            }) {
                Ok(v) => v,
                Err(_) => return "omitido: no se pudo parsear JSON de winget".to_string(),
            };
        let Some(m) = parsed.as_object() else {
            return "omitido: formato inesperado".to_string();
        };
        root_obj = m.clone();
    } else if !p.parent().map(|par| par.exists()).unwrap_or(false) {
        return "omitido: winget no está instalado para este usuario".to_string();
    }

    let already = root_obj
        .get("network")
        .and_then(|v| v.get("downloader"))
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("wininet"));
    if already {
        return "ok".to_string();
    }

    if p.exists() {
        let backup = p.with_file_name("settings.json.winoptiai.bak");
        if !backup.exists() {
            if let Ok(bytes) = fs::read(p) {
                let _ = fs::write(&backup, bytes);
            }
        }
    }
    if !root_obj.contains_key("$schema") {
        root_obj.insert(
            "$schema".to_string(),
            serde_json::Value::String("https://aka.ms/winget-settings.schema.json".to_string()),
        );
    }
    let mut net_map = root_obj
        .get("network")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    net_map.insert(
        "downloader".to_string(),
        serde_json::Value::String("wininet".to_string()),
    );
    root_obj.insert("network".to_string(), serde_json::Value::Object(net_map));

    match serde_json::to_string_pretty(&serde_json::Value::Object(root_obj)) {
        Ok(text) => match atomic_write_text(p, &format!("{text}\n")) {
            Ok(()) => "aplicado".to_string(),
            Err(e) => format!("omitido: {e}"),
        },
        Err(e) => format!("omitido: {e}"),
    }
}

pub fn winget_phase(output_tail: &str) -> &'static str {
    let low = output_tail.replace('\r', "\n").to_ascii_lowercase();
    let idx_inst = [
        low.rfind("starting package install"),
        low.rfind("iniciando la instalaci"),
        low.rfind("instalando"),
    ]
    .into_iter()
    .flatten()
    .max();
    let idx_down = [low.rfind("downloading"), low.rfind("descargando")]
        .into_iter()
        .flatten()
        .max();
    match (idx_inst, idx_down) {
        (None, None) => "",
        (Some(_), None) => "instalando",
        (None, Some(_)) => "descargando",
        (Some(i), Some(d)) => {
            if i > d {
                "instalando"
            } else {
                "descargando"
            }
        }
    }
}

pub fn extract_safe_https_url(output: &str) -> String {
    let lower = output.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("https://") {
        let start = search_from + rel;
        let rest = &output[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
            .unwrap_or(rest.len());
        let clean = rest[..end].trim_end_matches(['.', ',', ';', ':', ')']);
        if clean.to_ascii_lowercase().starts_with("https://") {
            return clean.to_string();
        }
        search_from = start + 8;
    }
    String::new()
}

fn read_tail(path: &Path, max_bytes: usize) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let Ok(len) = f.seek(SeekFrom::End(0)) else {
        return String::new();
    };
    let start = len.saturating_sub(max_bytes as u64);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&buf).to_string()
}

pub fn installer_blocking_processes(winget_output: &str) -> Vec<String> {
    let low = winget_output.to_ascii_lowercase();
    let marker = if let Some(pos) = low.find("installer log is available at") {
        pos
    } else if let Some(pos) = low.find("registro del instalador") {
        pos
    } else {
        return Vec::new();
    };
    let after = &winget_output[marker..];
    let Some(log_end) = after.to_ascii_lowercase().find(".log") else {
        return Vec::new();
    };
    let slice = &after[..log_end + 4];
    let Some(colon_rel) = slice.rfind(":\\").or_else(|| slice.rfind(":/")) else {
        return Vec::new();
    };
    if colon_rel == 0 {
        return Vec::new();
    }
    let log_path = slice[colon_rel - 1..].trim().trim_matches('"');
    if !is_local_disk_path(log_path) || !Path::new(log_path).is_file() {
        return Vec::new();
    }
    let tail = read_tail(Path::new(log_path), 65536);
    let mut names = Vec::new();
    for ln in tail.lines() {
        let t = ln.trim();
        let tlow = t.to_ascii_lowercase();
        if let Some(pid_pos) = tlow.find(" (pid ") {
            let exe = t[..pid_pos].trim();
            if exe.to_ascii_lowercase().ends_with(".exe")
                && !exe.contains('\\')
                && !exe.contains('/')
                && !names.iter().any(|n: &String| n.eq_ignore_ascii_case(exe))
            {
                names.push(exe.to_string());
                if names.len() >= 6 {
                    break;
                }
            }
        }
    }
    names
}

pub fn classify_winget_failure(returncode: i32, output: &str) -> (&'static str, String, String) {
    let low = output.to_ascii_lowercase();
    let code = returncode as u32;
    let url = extract_safe_https_url(output);

    let ok_texts = [
        "successfully installed",
        "instalado correctamente",
        "instaló correctamente",
        "instalo correctamente",
        "reinicie la aplicaci",
        "restart the application",
    ];
    if code == 0 || ok_texts.iter().any(|t| low.contains(t)) {
        if WINGET_REBOOT_REQUIRED_CODES.contains(&code)
            || low.contains("reinicie")
            || low.contains("restart")
        {
            return (
                "ok_restart",
                "Actualización completada (reinicia la app o el equipo si lo pide).".to_string(),
                url,
            );
        }
        return ("ok", "ok".to_string(), url);
    }
    if WINGET_REBOOT_REQUIRED_CODES.contains(&code) {
        return (
            "ok_restart",
            "Actualización completada (requiere reiniciar la aplicación o el equipo).".to_string(),
            url,
        );
    }
    let editor_texts = [
        "no se puede actualizar con winget",
        "cannot be upgraded using winget",
        "use el metodo proporcionado por el editor",
        "use el método proporcionado por el editor",
        "use the method provided by the publisher",
    ];
    if editor_texts.iter().any(|t| low.contains(t)) {
        return (
            "editor_only",
            "Este paquete no se puede actualizar con winget: usa el actualizador propio del editor."
                .to_string(),
            url,
        );
    }
    let not_app_texts = [
        "no applicable upgrade",
        "no newer package versions",
        "ninguna actualizaci",
        "no se encontraron versiones",
    ];
    if code == WINGET_UPDATE_NOT_APPLICABLE || not_app_texts.iter().any(|t| low.contains(t)) {
        return ("al_dia", "al_dia".to_string(), url);
    }
    if code == WINGET_ADMIN_REQUIRED
        || low.contains("administrator privileges are required")
        || low.contains("se requieren privilegios de administrador")
        || low.contains("0x80073d28")
    {
        return (
            "needs_admin",
            "Requiere permisos de Administrador (0x80073D28). Reintenta elevando con UAC."
                .to_string(),
            url,
        );
    }
    if code == WINGET_TLS_INVALID_CA
        || low.contains("0x80072f0d")
        || low.contains("internetopenurl() failed")
        || low.contains("sec_e_untrusted_root")
    {
        return (
            "tls_error",
            "Windows rechazó el certificado HTTPS del servidor (0x80072F0D). Revisa tu red o actualiza desde el sitio oficial."
                .to_string(),
            url,
        );
    }
    let blocking = installer_blocking_processes(output);
    if !blocking.is_empty() {
        return (
            "blocked",
            format!(
                "Estaban abiertos {}. Ciérralos y vuelve a intentar.",
                blocking.join(", ")
            ),
            url,
        );
    }
    if (low.contains("desinstalaci") || low.contains("uninstall")) && low.contains("1603") {
        return (
            "uninstall_failed",
            "No se pudo quitar la versión anterior (1603). Desinstálala y luego instala la nueva, o usa el modo interactivo."
                .to_string(),
            url,
        );
    }
    if (low.contains("instalador") || low.contains("installer")) && low.contains("1603") {
        return (
            "needs_interactive",
            "El instalador necesita completarse en su propia ventana (licencia o pasos). Usa 'Actualizar en modo interactivo'."
                .to_string(),
            url,
        );
    }
    let snippet: String = output
        .replace('\r', "\n")
        .lines()
        .rev()
        .map(str::trim)
        .find(|ln| !ln.is_empty())
        .unwrap_or("")
        .chars()
        .take(160)
        .collect();
    ("failed", format!("código 0x{code:08X}: {snippet}"), url)
}

pub fn running_app_processes(app: &InstalledApp) -> Vec<String> {
    let raw_loc = app.install_location.trim().trim_matches('"');
    let valid_loc = if raw_loc.len() >= 8 {
        let p = Path::new(raw_loc);
        !is_protected_path(p, false)
    } else {
        false
    };
    let is_git_app = app.winget_id.to_ascii_lowercase().contains("git")
        || app.name.trim().eq_ignore_ascii_case("git");
    if !valid_loc && !is_git_app {
        return Vec::new();
    }
    let loc_prefix = format!("{}\\", raw_loc.to_ascii_lowercase().trim_end_matches('\\'));
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut names = HashSet::new();
    for proc_ in sys.processes().values() {
        let Some(exe_path) = proc_.exe() else {
            continue;
        };
        let exe_low = exe_path.to_string_lossy().to_ascii_lowercase();
        let pname = proc_.name().to_string_lossy().trim().to_string();
        if (valid_loc && exe_low.starts_with(&loc_prefix))
            || (is_git_app
                && exe_low.contains("\\git\\")
                && GIT_CLI_PROCS.contains(&pname.to_ascii_lowercase().as_str()))
        {
            names.insert(pname);
        }
    }
    let mut list: Vec<String> = names.into_iter().collect();
    list.sort();
    list
}

fn winget_log_path(app: &InstalledApp) -> PathBuf {
    let base = default_app_data_dir().join("logs");
    let _ = fs::create_dir_all(&base);
    let src = if app.winget_id.is_empty() {
        &app.name
    } else {
        &app.winget_id
    };
    let safe: String = src
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let tag = if safe.is_empty() { "app" } else { &safe };
    base.join(format!("winget-upgrade-{tag}.log"))
}

/// Actualiza una app en silencio con log local en disco (nunca mata un instalador en curso).
pub fn upgrade_app_winget<F>(
    app: &mut InstalledApp,
    control: Option<&TaskControl>,
    mut on_progress: F,
) -> (bool, String)
where
    F: FnMut(u8, &str),
{
    let block = upgrade_block_reason(app);
    if !block.is_empty() {
        return (false, format!("{}: {block}", app.name));
    }
    if !is_winget_available() {
        return (
            false,
            "winget no está disponible en este equipo.".to_string(),
        );
    }
    ensure_winget_direct_download(None);
    let target = if app.available_version.is_empty() {
        "la última versión".to_string()
    } else {
        format!("la versión {}", app.available_version)
    };
    on_progress(5, &format!("Actualizando {} a {target}...", app.name));

    let log_path = winget_log_path(app);
    let log_file = match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
    {
        Ok(f) => f,
        Err(e) => {
            app.upgrade_status = "failed".to_string();
            app.upgrade_note = e.to_string();
            return (
                false,
                format!("No se pudo crear log de winget para {}: {e}", app.name),
            );
        }
    };
    let err_file = log_file.try_clone().ok();

    let mut args = vec!["upgrade"];
    if !app.winget_id.is_empty() {
        args.extend(["--id", &app.winget_id, "--exact"]);
    } else {
        args.extend(["--name", &app.name, "--exact"]);
    }
    args.extend([
        "--silent",
        "--accept-source-agreements",
        "--accept-package-agreements",
        "--disable-interactivity",
    ]);

    let mut cmd = Command::new(winget_exe());
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .creation_flags(CREATE_NO_WINDOW);
    if let Some(ef) = err_file {
        cmd.stderr(Stdio::from(ef));
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            app.upgrade_status = "failed".to_string();
            app.upgrade_note = e.to_string();
            return (
                false,
                format!("No se pudo iniciar winget para {}: {e}", app.name),
            );
        }
    };

    let started = Instant::now();
    let mut last_msg = String::new();
    let rc = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code().unwrap_or(-1),
            Ok(None) => {}
            Err(e) => {
                app.upgrade_status = "failed".to_string();
                app.upgrade_note = e.to_string();
                return (false, format!("Error esperando winget: {e}"));
            }
        }
        let elapsed = started.elapsed().as_secs();
        if control.is_some_and(TaskControl::is_canceled) {
            return (
                false,
                format!(
                    "{}: la actualización ya iniciada sigue en segundo plano hasta terminar (no se interrumpe para no romper la instalación).",
                    app.name
                ),
            );
        }
        if elapsed >= WINGET_UPGRADE_MAX_WAIT_SECS {
            return (
                false,
                format!(
                    "{} lleva {} min instalándose: sigue en segundo plano. Busca actualizaciones de nuevo en unos minutos.",
                    app.name,
                    elapsed / 60
                ),
            );
        }
        let tail = read_tail(&log_path, 8192);
        let phase = {
            let p = winget_phase(&tail);
            if p.is_empty() {
                "preparando"
            } else {
                p
            }
        };
        let msg = format!(
            "{}: {phase} ({}:{:02})",
            app.name,
            elapsed / 60,
            elapsed % 60
        );
        if msg != last_msg {
            last_msg = msg.clone();
            let pct = (10 + (elapsed / 6).min(85)) as u8;
            on_progress(pct, &msg);
        }
        thread::sleep(Duration::from_secs(1));
    };

    let tail = read_tail(&log_path, 32768);
    let (category, detail, url) = classify_winget_failure(rc, &tail);
    if !url.is_empty() {
        app.upgrade_url = url;
    }
    match category {
        "ok" | "ok_restart" => {
            app.upgrade_status.clear();
            app.upgrade_note.clear();
            on_progress(100, &format!("{} actualizado", app.name));
            let msg = if category == "ok_restart" {
                format!(
                    "{} actualizado correctamente a {target} (reinicia la app o el PC si lo solicita).",
                    app.name
                )
            } else {
                format!("{} actualizado correctamente a {target}.", app.name)
            };
            (true, msg)
        }
        "al_dia" => {
            app.upgrade_status.clear();
            app.upgrade_note.clear();
            on_progress(100, &format!("{} al día", app.name));
            (
                true,
                format!("{} ya estaba en la última versión.", app.name),
            )
        }
        _ => {
            app.upgrade_status = category.to_string();
            app.upgrade_note = detail.clone();
            (false, format!("{}: {detail}", app.name))
        }
    }
}

/// ID de winget que se puede pasar a una consola con permisos de administrador: solo letras,
/// digitos y `._+-`. Sin comillas, barras ni espacios no hay forma de colar otros argumentos
/// (por ejemplo `--override`) en el `winget upgrade` elevado.
pub fn is_safe_winget_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

pub fn upgrade_app_winget_elevated(app: &mut InstalledApp) -> (bool, String) {
    let block = upgrade_block_reason(app);
    if !block.is_empty() {
        return (false, format!("{}: {block}", app.name));
    }
    // Con UAC solo va un ID de winget validado. El nombre sale del Registro, donde cualquier
    // programa de la cuenta puede escribir, y podria colar argumentos en la consola elevada.
    if !is_safe_winget_id(&app.winget_id) {
        return (
            false,
            format!(
                "{}: sin un ID de winget válido no se actualiza con permisos de administrador. Usa Actualizar o el instalador interactivo.",
                app.name
            ),
        );
    }
    if !is_winget_available() {
        return (
            false,
            "winget no está disponible en este equipo.".to_string(),
        );
    }
    let args = format!(
        r#"upgrade --id "{}" --exact --silent --accept-source-agreements --accept-package-agreements --disable-interactivity"#,
        app.winget_id
    );
    // Se espera el resultado real (codigo de salida de winget): nunca se da por hecho.
    let outcome = run_elevated_command_wait(
        &winget_exe(),
        &args,
        Duration::from_secs(WINGET_UPGRADE_MAX_WAIT_SECS),
    );
    elevated_upgrade_verdict(app, outcome)
}

/// Resultado honesto de `winget upgrade` abierto con UAC segun su codigo de salida.
pub fn elevated_upgrade_verdict(app: &mut InstalledApp, outcome: ElevatedRun) -> (bool, String) {
    match outcome {
        ElevatedRun::NotStarted => (
            false,
            format!("Elevación UAC cancelada o rechazada para {}.", app.name),
        ),
        ElevatedRun::StillRunning => {
            app.upgrade_note = "Instalación elevada UAC en curso.".to_string();
            (
                false,
                format!(
                    "{} lleva más de {} min instalándose con permisos de Administrador: sigue en segundo plano.",
                    app.name,
                    WINGET_UPGRADE_MAX_WAIT_SECS / 60
                ),
            )
        }
        ElevatedRun::Exited(code) => {
            let (category, detail, _) = classify_winget_failure(code as i32, "");
            match category {
                "ok" | "ok_restart" => {
                    app.upgrade_status.clear();
                    app.upgrade_note.clear();
                    (
                        true,
                        format!("{} actualizado con permisos de Administrador.", app.name),
                    )
                }
                "al_dia" => {
                    app.upgrade_status.clear();
                    app.upgrade_note.clear();
                    (
                        true,
                        format!("{} ya estaba en la última versión.", app.name),
                    )
                }
                _ => {
                    app.upgrade_status = category.to_string();
                    app.upgrade_note = detail.clone();
                    (false, format!("{}: {detail}", app.name))
                }
            }
        }
    }
}

pub fn upgrade_app_winget_interactive(app: &mut InstalledApp) -> (bool, String) {
    let block = upgrade_block_reason(app);
    if !block.is_empty() {
        return (false, format!("{}: {block}", app.name));
    }
    if !is_winget_available() {
        return (
            false,
            "winget no está disponible en este equipo.".to_string(),
        );
    }
    let mut args = vec!["upgrade"];
    if !app.winget_id.is_empty() {
        args.extend(["--id", &app.winget_id, "--exact"]);
    } else {
        args.extend(["--name", &app.name, "--exact"]);
    }
    args.extend([
        "--interactive",
        "--accept-source-agreements",
        "--accept-package-agreements",
    ]);
    match Command::new(winget_exe())
        .args(&args)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
    {
        Ok(_) => {
            app.upgrade_status.clear();
            app.upgrade_note =
                "Instalador interactivo abierto: completa los pasos en su ventana.".to_string();
            (
                true,
                format!(
                    "{}: se abrió su instalador. Completa los pasos en esa ventana.",
                    app.name
                ),
            )
        }
        Err(e) => (
            false,
            format!("No se pudo abrir el instalador de {}: {e}", app.name),
        ),
    }
}

fn major_version(text: &str) -> Option<u64> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u64>().ok()
}

pub fn bulk_upgrade_skip_reason(app: &InstalledApp) -> String {
    let block = upgrade_block_reason(app);
    if !block.is_empty() {
        return block;
    }
    if app.available_version.is_empty() {
        return "Sin nueva versión".to_string();
    }
    let low = format!("{} {}", app.name, app.winget_id).to_ascii_lowercase();
    if BULK_SKIP_KEYWORDS.iter().any(|k| low.contains(k)) {
        return "Entorno o componente de desarrollo: actualizar a mano".to_string();
    }
    if let (Some(cur), Some(new)) = (
        major_version(&app.version),
        major_version(&app.available_version),
    ) {
        if cur < 1000 && new > cur {
            return format!("Salto de versión mayor (de {cur} a {new}): revisar antes");
        }
    }
    String::new()
}

pub fn upgrade_apps_winget<F>(
    apps: &mut [InstalledApp],
    control: Option<&TaskControl>,
    mut on_progress: F,
) -> Vec<(String, bool, String)>
where
    F: FnMut(u8, &str),
{
    let total = apps.len().max(1);
    let mut results = Vec::with_capacity(apps.len());
    for (i, app) in apps.iter_mut().enumerate() {
        if control.is_some_and(TaskControl::is_canceled) {
            results.push((
                app.app_id.clone(),
                false,
                "Cancelado antes de empezar".to_string(),
            ));
            continue;
        }
        let prefix = format!("({}/{})", i + 1, total);
        on_progress(
            (5 + (90 * i) / total) as u8,
            &format!("{prefix} Actualizando {}...", app.name),
        );
        let (ok, msg) = upgrade_app_winget(app, control, |sub_pct, text| {
            let overall = 5 + (90 * (i * 100 + sub_pct as usize)) / (total * 100);
            on_progress(overall.min(99) as u8, &format!("{prefix} {text}"));
        });
        if ok {
            if !app.available_version.is_empty() {
                app.version = app.available_version.clone();
            }
            app.available_version.clear();
        }
        results.push((app.app_id.clone(), ok, msg));
    }
    let ok_count = results.iter().filter(|r| r.1).count();
    on_progress(100, &format!("{ok_count}/{} actualizadas", apps.len()));
    results
}

fn fold_accents_lower(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

pub fn parse_winget_show(text: &str) -> WingetPackageInfo {
    let mut info = WingetPackageInfo::default();
    let mut last_field = "";
    for raw in text.lines() {
        if raw.trim().is_empty() {
            last_field = "";
            continue;
        }
        if raw.starts_with(' ') || raw.starts_with('\t') {
            if last_field == "description" {
                let extra = raw.trim();
                if info.description.is_empty() {
                    info.description = extra.to_string();
                } else {
                    info.description.push(' ');
                    info.description.push_str(extra);
                }
            }
            continue;
        }
        let Some((key, val)) = raw.split_once(':') else {
            last_field = "";
            continue;
        };
        let folded = fold_accents_lower(key.trim());
        let field = match folded.as_str() {
            "descripcion" | "description" => "description",
            "descripcion breve" | "short description" => "short_description",
            "editor" | "publisher" => "publisher",
            "pagina principal" | "homepage" => "homepage",
            "licencia" | "license" => "license",
            "autor" | "author" => "author",
            _ => "",
        };
        last_field = field;
        let v = val.trim();
        if !v.is_empty() {
            match field {
                "description" => info.description = v.to_string(),
                "short_description" => info.short_description = v.to_string(),
                "publisher" => info.publisher = v.to_string(),
                "homepage" => {
                    if v.to_ascii_lowercase().starts_with("https://") {
                        info.homepage = v.to_string();
                    }
                }
                "license" => info.license = v.to_string(),
                "author" => info.author = v.to_string(),
                _ => {}
            }
        }
    }
    info
}

pub fn winget_package_info(app: &InstalledApp) -> WingetPackageInfo {
    if app.winget_id.is_empty() || !is_winget_available() {
        return WingetPackageInfo::default();
    }
    let Ok(out) = Command::new(winget_exe())
        .args([
            "show",
            "--id",
            &app.winget_id,
            "--exact",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return WingetPackageInfo::default();
    };
    parse_winget_show(&String::from_utf8_lossy(&out.stdout))
}

/// `MsiExec.exe /I{GUID}` abre Reparar/Modificar en vez de desinstalar: se cambia por `/X{GUID}`.
pub fn normalize_uninstall_command(cmd: &str) -> String {
    let trimmed = cmd.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.contains("msiexec") {
        return trimmed.to_string();
    }
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b'/' && bytes[i + 1] == b'i' {
            let rest = lower[i + 2..].trim_start();
            if rest.starts_with('{') {
                let mut out = String::with_capacity(trimmed.len());
                out.push_str(&trimmed[..i + 1]);
                out.push('X');
                out.push_str(&trimmed[i + 2..]);
                return out;
            }
        }
    }
    trimmed.to_string()
}

pub fn uninstall_installed_app(app: &InstalledApp, engine: &mut SREPolicyEngine) -> (bool, String) {
    if !app.protected_reason.is_empty() {
        return (false, format!("Protegida: {}", app.protected_reason));
    }

    if !app.winget_id.is_empty() && is_winget_available() {
        if let Ok(out) = Command::new(winget_exe())
            .args([
                "uninstall",
                "--id",
                &app.winget_id,
                "--exact",
                "--disable-interactivity",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let _ = engine.record_audit_event(
                    "USER",
                    "APP_UNINSTALL",
                    &format!("Desinstalada '{}' vía winget", app.name),
                    0.0,
                );
                return (
                    true,
                    format!("{} desinstalado correctamente vía winget.", app.name),
                );
            }
        }
    }

    let raw_cmd = if !app.quiet_uninstall.is_empty() {
        app.quiet_uninstall.trim()
    } else {
        app.uninstall_command.trim()
    };
    let cmd_str = normalize_uninstall_command(raw_cmd);
    let cmd_str = cmd_str.as_str();
    if cmd_str.is_empty() {
        return (
            false,
            format!(
                "No hay comando de desinstalación registrado para {}.",
                app.name
            ),
        );
    }

    let outcome = if app.scope == "Sistema" && !is_user_admin() {
        // Con UAC se espera al desinstalador y se lee su codigo real (antes se anunciaba exito
        // apenas se aceptaba el UAC, aunque el desinstalador fallara o se cancelara).
        match run_elevated_command_wait("cmd.exe", &cmd_shell_line(cmd_str), UNINSTALL_MAX_WAIT) {
            ElevatedRun::NotStarted => {
                return (
                    false,
                    format!(
                        "No se pudo elevar permisos para desinstalar '{}' (UAC cancelado).",
                        app.name
                    ),
                );
            }
            ElevatedRun::Exited(code) => Some(code as i64),
            ElevatedRun::StillRunning => None,
        }
    } else {
        // raw_arg: `Command::arg` escaparia las comillas como \" y cmd.exe no lo entiende (la
        // ruta "C:\Program Files\..." fallaba con "no se reconoce como un comando").
        match Command::new("cmd.exe")
            .raw_arg(cmd_shell_line(cmd_str))
            .output()
        {
            Ok(out) => Some(out.status.code().unwrap_or(-1) as i64),
            Err(e) => return (false, format!("Error lanzando desinstalador: {e}")),
        }
    };

    if matches!(outcome, Some(1602) | Some(1223)) {
        return (
            false,
            format!("Desinstalación de '{}' cancelada por el usuario.", app.name),
        );
    }
    // Muchos desinstaladores (NSIS, Inno) se copian a %TEMP% y siguen trabajando despues de que
    // su primer proceso termina: el exito se confirma en el Registro, no solo por el codigo.
    let still_registered = app_still_registered_after(app, UNINSTALL_CONFIRM_WINDOW);
    let verdict = uninstall_verdict(&app.name, outcome, still_registered);
    if verdict.0 {
        let _ = engine.record_audit_event(
            "USER",
            "APP_UNINSTALL",
            &format!("Desinstalada '{}'", app.name),
            0.0,
        );
    }
    verdict
}

/// Espera maxima a un desinstalador abierto con UAC (algunos piden confirmacion en su ventana).
const UNINSTALL_MAX_WAIT: Duration = Duration::from_secs(30 * 60);
/// Tiempo para ver desaparecer la app del Registro despues de que termina el desinstalador.
const UNINSTALL_CONFIRM_WINDOW: Duration = Duration::from_secs(20);

/// Raices Uninstall donde puede estar registrada una app segun su `app_id` (`scope:subclave`).
fn uninstall_roots_for(app: &InstalledApp) -> Option<(&'static [(RegHive, &'static str)], String)> {
    const SYSTEM: &[(RegHive, &str)] = &[
        (
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            RegHive::HKLM,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    const USER: &[(RegHive, &str)] = &[(
        RegHive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
    )];
    let (scope, sub) = app.app_id.split_once(':')?;
    if sub.trim().is_empty() {
        return None;
    }
    match scope {
        "Sistema" => Some((SYSTEM, sub.to_string())),
        "Usuario" => Some((USER, sub.to_string())),
        _ => None,
    }
}

/// `true` si la app sigue en Uninstall al cabo de `window` (consulta cada segundo). Si no se puede
/// comprobar (apps solo de winget) responde `true`: nunca se da por desinstalado sin confirmarlo.
fn app_still_registered_after(app: &InstalledApp, window: Duration) -> bool {
    let Some((roots, sub)) = uninstall_roots_for(app) else {
        return true;
    };
    let registered = || {
        roots.iter().any(|(hive, base)| {
            winopti_win32::reg_entry_exists(*hive, &format!("{base}\\{sub}"), None)
        })
    };
    let started = Instant::now();
    loop {
        if !registered() {
            return false;
        }
        if started.elapsed() >= window {
            return true;
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// Mensaje honesto de una desinstalacion: `outcome` es el codigo del desinstalador (`None` si
/// sigue abierto al vencer la espera) y `still_registered` si la app sigue en el Registro.
pub fn uninstall_verdict(
    name: &str,
    outcome: Option<i64>,
    still_registered: bool,
) -> (bool, String) {
    if !still_registered {
        return (true, format!("{name} desinstalado correctamente."));
    }
    match outcome {
        None => (
            false,
            format!(
                "El desinstalador de '{name}' sigue abierto: terminalo en su ventana y vuelve a escanear."
            ),
        ),
        Some(0) => (
            false,
            format!(
                "El desinstalador de '{name}' terminó, pero la app sigue registrada. Si quedó una ventana del desinstalador abierta, complétala y vuelve a escanear."
            ),
        ),
        Some(code) => (
            false,
            format!("El desinstalador de '{name}' finalizó con código {code}: la app sigue instalada."),
        ),
    }
}

pub fn find_app_leftovers(app: &InstalledApp, search_bases: Option<&[PathBuf]>) -> Vec<PathBuf> {
    let skip_words = [
        "microsoft",
        "windows",
        "software",
        "edition",
        "update",
        "setup",
        "corp",
        "inc",
        "ltd",
    ];
    let mut tokens = Vec::new();
    for src in [&app.name, &app.publisher] {
        let clean: String = src
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c.is_whitespace() {
                    c.to_ascii_lowercase()
                } else {
                    ' '
                }
            })
            .collect();
        for w in clean.split_whitespace() {
            if w.len() >= 4 && !skip_words.contains(&w) {
                tokens.push(w.to_string());
            }
        }
    }
    if tokens.is_empty() {
        return Vec::new();
    }

    let default_bases: Vec<PathBuf> = ["LOCALAPPDATA", "APPDATA"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .collect();
    let bases = search_bases.unwrap_or(&default_bases);

    let mut found = Vec::new();
    for base in bases {
        let Ok(rd) = fs::read_dir(base) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            if is_internal_app_path(&p) || is_protected_path(&p, false) {
                continue;
            }
            let dlow: String = entry
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if tokens.iter().any(|tok| dlow.contains(tok)) {
                found.push(p);
            }
        }
    }
    found
}
