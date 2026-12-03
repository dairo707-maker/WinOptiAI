//! Auto-actualizador GitHub Releases con curl.exe TLS nativo, verificacion SHA-256 y lanzamiento visible.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use winopti_win32::{launch_installer_visible, read_reg_values, RegHive};

use crate::safety_guard::compute_sha256;

const CREATE_NO_WINDOW: u32 = 0x08000000;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_OWNER: &str = "dairo707-maker";
pub const GITHUB_REPO: &str = "WinOptiAI";
pub const REPO_WEB_URL: &str = "https://github.com/dairo707-maker/WinOptiAI";
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/dairo707-maker/WinOptiAI/releases/latest";
pub const APP_UNINSTALL_GUID: &str = "{8F9D4A1C-3E2B-49A7-9C5D-7F120A98B31E}_is1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub html_url: String,
    pub setup_url: Option<String>,
    pub checksums_url: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GhRelease {
    tag_name: String,
    body: String,
    html_url: String,
    assets: Vec<GhAsset>,
}

/// Parsea `'v1.0.0'` o `'0.6.10'` en una tupla numerica comparable.
pub fn parse_semver(version_str: &str) -> Vec<u64> {
    let base = version_str
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('-')
        .next()
        .unwrap_or("0");
    let parts: Vec<u64> = base
        .split('.')
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect();
    if parts.is_empty() {
        vec![0]
    } else {
        parts
    }
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    parse_semver(remote) > parse_semver(current)
}

pub fn parse_github_release_json(raw: &str, current_version: &str) -> Result<ReleaseInfo, String> {
    let parsed: GhRelease =
        serde_json::from_str(raw).map_err(|e| format!("JSON invalido de GitHub: {e}"))?;
    let remote_ver = parsed
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let mut setup_url = None;
    let mut checksums_url = None;
    for asset in parsed.assets {
        let low = asset.name.trim().to_ascii_lowercase();
        if low == "winoptiai-setup.exe" && !asset.browser_download_url.is_empty() {
            setup_url = Some(asset.browser_download_url);
        } else if low == "sha256sums.txt" && !asset.browser_download_url.is_empty() {
            checksums_url = Some(asset.browser_download_url);
        }
    }
    let notes = if parsed.body.trim().is_empty() {
        "Sin notas de version.".to_string()
    } else {
        parsed.body.trim().to_string()
    };
    let html_url = if parsed.html_url.trim().is_empty() {
        format!("{REPO_WEB_URL}/releases")
    } else {
        parsed.html_url.trim().to_string()
    };
    Ok(ReleaseInfo {
        tag: parsed.tag_name,
        version: remote_ver.clone(),
        notes,
        html_url,
        setup_url,
        checksums_url,
        update_available: is_newer_version(&remote_ver, current_version),
    })
}

pub fn parse_expected_sha256(checksums_text: &str, filename: &str) -> Option<String> {
    for line in checksums_text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts.last()?.eq_ignore_ascii_case(filename) {
            return Some(parts[0].to_ascii_lowercase());
        }
    }
    None
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<bool, String> {
    let actual = compute_sha256(path).map_err(|e| format!("Error SHA-256: {e}"))?;
    Ok(actual.eq_ignore_ascii_case(expected_hex.trim()))
}

pub fn detect_installed_dir() -> PathBuf {
    let subkeys = [
        format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_UNINSTALL_GUID}"),
        format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{APP_UNINSTALL_GUID}"),
        format!(
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{APP_UNINSTALL_GUID}"
        ),
    ];
    for (hive, sub) in [
        (RegHive::HKCU, &subkeys[0]),
        (RegHive::HKLM, &subkeys[1]),
        (RegHive::HKLM, &subkeys[2]),
    ] {
        for v in read_reg_values(hive, sub) {
            if v.name.eq_ignore_ascii_case("InstallLocation") && !v.value_str.trim().is_empty() {
                return PathBuf::from(v.value_str.trim());
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(par) = exe.parent() {
            return par.to_path_buf();
        }
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    PathBuf::from(local).join("Programs").join("WinOptiAI")
}

pub fn build_setup_arguments(install_dir: &Path, log_path: &Path) -> String {
    format!(
        r#"/SP- /SILENT /CURRENTUSER /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS /DIR="{}" /LOG="{}""#,
        install_dir.to_string_lossy(),
        log_path.to_string_lossy()
    )
}

fn curl_exe_path() -> PathBuf {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(windir).join("System32").join("curl.exe")
}

fn curl_get_text(url: &str, timeout_s: u32, accept: Option<&str>) -> Result<String, String> {
    let curl = curl_exe_path();
    if !curl.is_file() {
        return Err("curl.exe no esta disponible en Windows\\System32".to_string());
    }
    let mut cmd = Command::new(&curl);
    let ua = format!("WinOptiAI/{APP_VERSION}");
    let t_str = timeout_s.to_string();
    cmd.args(["-fsSL", "--max-time", &t_str, "-A", &ua]);
    if let Some(acc) = accept {
        cmd.args(["-H", &format!("Accept: {acc}")]);
    }
    cmd.arg(url).creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("Error ejecutando curl.exe: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("curl salio con codigo {:?}", out.status.code())
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn curl_download_file(url: &str, dest: &Path, timeout_s: u32) -> Result<(), String> {
    let curl = curl_exe_path();
    if !curl.is_file() {
        return Err("curl.exe no esta disponible en Windows\\System32".to_string());
    }
    let ua = format!("WinOptiAI/{APP_VERSION}");
    let t_str = timeout_s.to_string();
    let out = Command::new(&curl)
        .args([
            "-fsSL",
            "--max-time",
            &t_str,
            "-A",
            &ua,
            "-o",
            &dest.to_string_lossy(),
            url,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error descargando con curl.exe: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("Descarga fallida (codigo {:?})", out.status.code())
        } else {
            err
        });
    }
    Ok(())
}

pub fn check_for_updates(current_version: &str) -> (bool, Option<ReleaseInfo>, String) {
    let raw = match curl_get_text(RELEASES_API_URL, 12, Some("application/vnd.github+json")) {
        Ok(s) => s,
        Err(err) => {
            if err.contains("404") {
                return (
                    false,
                    None,
                    "No hay releases publicados en GitHub todavia.".to_string(),
                );
            }
            return (
                false,
                None,
                format!("No se pudo conectar con GitHub: {err}"),
            );
        }
    };
    match parse_github_release_json(&raw, current_version) {
        Ok(info) => {
            let msg = if info.update_available {
                format!("Nueva actualizacion disponible: {}", info.tag)
            } else {
                format!(
                    "No hay actualizacion disponible: ya tienes la version mas reciente (v{current_version})."
                )
            };
            (true, Some(info), msg)
        }
        Err(err) => (false, None, err),
    }
}

pub fn download_and_launch_update<F>(info: &ReleaseInfo, mut progress_cb: F) -> (bool, String)
where
    F: FnMut(u8, &str),
{
    let Some(ref setup_url) = info.setup_url else {
        return (
            false,
            "El release no contiene WinOptiAI-Setup.exe adjunto.".to_string(),
        );
    };

    let dl_dir = std::env::temp_dir().join("WinOptiAI-Update");
    if let Err(e) = fs::create_dir_all(&dl_dir) {
        return (false, format!("No se pudo crear carpeta temporal: {e}"));
    }
    let setup_path = dl_dir.join("WinOptiAI-Setup.exe");
    let log_path = dl_dir.join("install.log");

    progress_cb(10, "Conectando con GitHub Releases (TLS Windows)...");
    if let Err(err) = curl_download_file(setup_url, &setup_path, 120) {
        return (false, format!("Error descargando actualizacion: {err}"));
    }

    if let Some(ref sums_url) = info.checksums_url {
        progress_cb(88, "Verificando integridad SHA-256 del instalador...");
        match curl_get_text(sums_url, 15, None) {
            Ok(txt) => {
                if let Some(expected) = parse_expected_sha256(&txt, "WinOptiAI-Setup.exe") {
                    match verify_file_sha256(&setup_path, &expected) {
                        Ok(true) => {}
                        Ok(false) => {
                            let _ = fs::remove_file(&setup_path);
                            return (
                                false,
                                "Error de integridad SHA-256: descarga posiblemente corrupta."
                                    .to_string(),
                            );
                        }
                        Err(e) => return (false, e),
                    }
                }
            }
            Err(e) => {
                return (
                    false,
                    format!("No se pudo descargar SHA256SUMS.txt para verificar firma: {e}"),
                );
            }
        }
    }

    progress_cb(
        95,
        "Abriendo instalador oficial (cierre y relanzamiento automatico)...",
    );
    let install_dir = detect_installed_dir();
    let args = build_setup_arguments(&install_dir, &log_path);
    if !launch_installer_visible(&setup_path, &args, &dl_dir) {
        return (
            false,
            "No se pudo abrir el instalador oficial descargado.".to_string(),
        );
    }
    progress_cb(100, "Instalador iniciado.");
    (
        true,
        format!(
            "Instalador de {} iniciado. WinOptiAI se cerrara y volvera a abrir actualizado.",
            info.tag
        ),
    )
}
