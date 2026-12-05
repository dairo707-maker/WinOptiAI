//! Auto-actualizador GitHub Releases: descarga HTTPS dentro del proceso (WinHTTP, sin curl.exe
//! ni consolas ocultas), verificacion SHA-256 OBLIGATORIA y apertura visible del instalador.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winopti_win32::{
    https_get, https_get_text, launch_installer_visible, read_reg_values, HttpGetOptions, RegHive,
};

use crate::safety_guard::compute_sha256;

/// Nombre exacto del instalador adjunto a cada release (lo usan tambien las versiones Python).
pub const SETUP_ASSET_NAME: &str = "WinOptiAI-Setup.exe";
/// Tamano maximo aceptado del instalador descargado.
const SETUP_MAX_BYTES: u64 = 512 * 1024 * 1024;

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
    /// Huella que GitHub publica para el instalador (`digest: "sha256:..."`), si existe.
    #[serde(default)]
    pub setup_sha256: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    digest: String,
}

/// Extrae el hexadecimal de `"sha256:<64 hex>"` (campo `digest` de GitHub).
pub fn parse_asset_digest(digest: &str) -> Option<String> {
    let hex = digest
        .trim()
        .strip_prefix("sha256:")?
        .trim()
        .to_ascii_lowercase();
    (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit())).then_some(hex)
}

/// Huella esperada del instalador: la de SHA256SUMS.txt y/o la de GitHub. Si ambas existen y no
/// coinciden, algo fue alterado y no se instala.
pub fn resolve_expected_sha256(
    from_sums: Option<String>,
    from_digest: Option<String>,
) -> Result<String, String> {
    match (from_sums, from_digest) {
        (Some(a), Some(b)) if !a.eq_ignore_ascii_case(&b) => Err(
            "Las huellas SHA-256 publicadas no coinciden entre si: por seguridad no se instala."
                .to_string(),
        ),
        (Some(a), _) => Ok(a),
        (None, Some(b)) => Ok(b),
        (None, None) => Err(
            "El release no publica la huella SHA-256 del instalador: por seguridad no se instala. Descárgalo desde la página oficial de GitHub."
                .to_string(),
        ),
    }
}

/// Identificacion que GitHub exige en cada peticion (sin datos personales).
fn user_agent() -> String {
    format!("WinOptiAI/{APP_VERSION}")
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
        serde_json::from_str(raw).map_err(|e| format!("JSON inválido de GitHub: {e}"))?;
    let remote_ver = parsed
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let mut setup_url = None;
    let mut checksums_url = None;
    let mut setup_sha256 = None;
    for asset in parsed.assets {
        let low = asset.name.trim().to_ascii_lowercase();
        if low == SETUP_ASSET_NAME.to_ascii_lowercase() && !asset.browser_download_url.is_empty() {
            setup_url = Some(asset.browser_download_url);
            setup_sha256 = parse_asset_digest(&asset.digest);
        } else if low == "sha256sums.txt" && !asset.browser_download_url.is_empty() {
            checksums_url = Some(asset.browser_download_url);
        }
    }
    let notes = if parsed.body.trim().is_empty() {
        "Sin notas de versión.".to_string()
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
        setup_sha256,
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

fn get_text(
    url: &str,
    accept: Option<&str>,
    timeout_ms: i32,
    max_bytes: u64,
) -> Result<String, String> {
    let ua = user_agent();
    https_get_text(
        url,
        HttpGetOptions {
            user_agent: &ua,
            accept,
            timeout_ms,
            max_bytes,
        },
    )
}

/// Descarga a `dest` (archivo temporal y luego renombrado) informando el porcentaje.
fn download_file<F>(url: &str, dest: &Path, mut on_pct: F) -> Result<(), String>
where
    F: FnMut(u8),
{
    let partial = dest.with_extension("part");
    let mut file = fs::File::create(&partial)
        .map_err(|e| format!("No se pudo crear el archivo temporal: {e}"))?;
    let ua = user_agent();
    let mut last_pct = 0u8;
    let mut write_err: Option<String> = None;
    let result = https_get(
        url,
        HttpGetOptions {
            user_agent: &ua,
            accept: Some("application/octet-stream"),
            timeout_ms: 60_000,
            max_bytes: SETUP_MAX_BYTES,
        },
        |chunk, received, total| {
            if let Err(e) = file.write_all(chunk) {
                write_err = Some(e.to_string());
                return false;
            }
            if let Some(t) = total.filter(|t| *t > 0) {
                let pct = ((received * 100) / t).min(100) as u8;
                if pct != last_pct {
                    last_pct = pct;
                    on_pct(pct);
                }
            }
            true
        },
    );
    let flushed = file.flush().and_then(|_| file.sync_all());
    drop(file);
    if let Some(e) = write_err {
        let _ = fs::remove_file(&partial);
        return Err(format!("No se pudo escribir la descarga: {e}"));
    }
    if let Err(e) = result {
        let _ = fs::remove_file(&partial);
        return Err(e);
    }
    if let Err(e) = flushed {
        let _ = fs::remove_file(&partial);
        return Err(format!("No se pudo guardar la descarga: {e}"));
    }
    let _ = fs::remove_file(dest);
    fs::rename(&partial, dest).map_err(|e| format!("No se pudo preparar el instalador: {e}"))
}

/// Cada cuanto busca sola una version nueva, como la v0.6.x (decision del propietario): 12 horas.
pub const AUTO_CHECK_EVERY_SECS: f64 = 12.0 * 3600.0;
/// Tras un intento fallido (por ejemplo sin Internet), cuanto esperar para reintentar.
pub const AUTO_CHECK_RETRY_SECS: f64 = 3600.0;

/// Segundos que faltan para la proxima busqueda automatica (0 = ya toca), o `None` si esta
/// apagada. Un reloj que retrocedio (ultima consulta "en el futuro") la deja tocar ya.
pub fn auto_check_wait_secs(enabled: bool, last_check_ts: f64, now_ts: f64) -> Option<f64> {
    if !enabled {
        return None;
    }
    if last_check_ts <= 0.0 || now_ts < last_check_ts {
        return Some(0.0);
    }
    Some((AUTO_CHECK_EVERY_SECS - (now_ts - last_check_ts)).max(0.0))
}

/// Avisar de una version nueva solo una vez por version (`last_notified_version`).
pub fn should_notify_update(info: &ReleaseInfo, last_notified_version: &str) -> bool {
    info.update_available && info.version.trim() != last_notified_version.trim()
}

pub fn check_for_updates(current_version: &str) -> (bool, Option<ReleaseInfo>, String) {
    let raw = match get_text(
        RELEASES_API_URL,
        Some("application/vnd.github+json"),
        15_000,
        4 * 1024 * 1024,
    ) {
        Ok(s) => s,
        Err(err) => {
            if err.contains("404") {
                return (
                    false,
                    None,
                    "No hay releases publicados en GitHub todavía.".to_string(),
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
                format!("Nueva actualización disponible: {}", info.tag)
            } else {
                format!(
                    "No hay actualización disponible: ya tienes la versión más reciente (v{current_version})."
                )
            };
            (true, Some(info), msg)
        }
        Err(err) => (false, None, err),
    }
}

/// Pasos 1 a 3 del actualizador: lee la huella publicada, descarga el instalador a `dir` y lo
/// verifica. Devuelve la ruta del instalador ya verificado; si la huella no coincide, lo borra.
/// No abre nada (eso lo hace [`download_and_launch_update`]).
pub fn download_verified_setup<F>(
    info: &ReleaseInfo,
    dir: &Path,
    mut progress_cb: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u8, &str),
{
    let Some(ref setup_url) = info.setup_url else {
        return Err("El release no contiene WinOptiAI-Setup.exe adjunto.".to_string());
    };
    fs::create_dir_all(dir).map_err(|e| format!("No se pudo crear carpeta temporal: {e}"))?;
    let setup_path = dir.join(SETUP_ASSET_NAME);

    // 1) Huella esperada ANTES de descargar: sin huella publicada no se instala nada.
    progress_cb(5, "Leyendo la huella SHA-256 publicada del instalador...");
    let from_sums = match info.checksums_url {
        Some(ref sums_url) => match get_text(sums_url, None, 15_000, 256 * 1024) {
            Ok(txt) => parse_expected_sha256(&txt, SETUP_ASSET_NAME),
            Err(e) => {
                return Err(format!(
                    "No se pudo leer SHA256SUMS.txt para verificar el instalador: {e}"
                ));
            }
        },
        None => None,
    };
    let expected = resolve_expected_sha256(from_sums, info.setup_sha256.clone())?;

    // 2) Descarga dentro del proceso (WinHTTP, TLS de Windows).
    progress_cb(10, "Descargando el instalador oficial desde GitHub...");
    download_file(setup_url, &setup_path, |pct| {
        let scaled = 10 + (pct as u32 * 75 / 100) as u8;
        progress_cb(
            scaled,
            &format!("Descargando el instalador oficial... {pct} %"),
        );
    })
    .map_err(|err| format!("Error descargando actualización: {err}"))?;

    // 3) Verificacion obligatoria.
    progress_cb(88, "Verificando integridad SHA-256 del instalador...");
    match verify_file_sha256(&setup_path, &expected) {
        Ok(true) => Ok(setup_path),
        Ok(false) => {
            let _ = fs::remove_file(&setup_path);
            Err(
                "Error de integridad SHA-256: el instalador descargado no coincide con el publicado. Se borró y no se instaló."
                    .to_string(),
            )
        }
        Err(e) => {
            let _ = fs::remove_file(&setup_path);
            Err(e)
        }
    }
}

pub fn download_and_launch_update<F>(info: &ReleaseInfo, mut progress_cb: F) -> (bool, String)
where
    F: FnMut(u8, &str),
{
    let dl_dir = std::env::temp_dir().join("WinOptiAI-Update");
    let setup_path = match download_verified_setup(info, &dl_dir, &mut progress_cb) {
        Ok(path) => path,
        Err(msg) => return (false, msg),
    };
    let log_path = dl_dir.join("install.log");

    progress_cb(
        95,
        "Abriendo instalador oficial (cierre y relanzamiento automático)...",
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
            "Instalador de {} iniciado. WinOptiAI se cerrará y volverá a abrir actualizado.",
            info.tag
        ),
    )
}

#[cfg(test)]
mod auto_check_tests {
    use super::*;

    #[test]
    fn checks_every_twelve_hours_and_never_when_turned_off() {
        let h = 3600.0;
        assert_eq!(auto_check_wait_secs(true, 0.0, 1000.0 * h), Some(0.0));
        assert_eq!(
            auto_check_wait_secs(true, 100.0 * h, 105.0 * h),
            Some(7.0 * h)
        );
        assert_eq!(auto_check_wait_secs(true, 100.0 * h, 112.0 * h), Some(0.0));
        assert_eq!(auto_check_wait_secs(true, 100.0 * h, 99.0 * h), Some(0.0));
        assert_eq!(auto_check_wait_secs(false, 0.0, 1000.0 * h), None);
    }

    #[test]
    fn notifies_each_new_version_once() {
        let mut info = ReleaseInfo {
            tag: "v1.0.1".into(),
            version: "1.0.1".into(),
            notes: String::new(),
            html_url: String::new(),
            setup_url: None,
            checksums_url: None,
            setup_sha256: None,
            update_available: true,
        };
        assert!(should_notify_update(&info, ""));
        assert!(should_notify_update(&info, "1.0.0"));
        assert!(!should_notify_update(&info, "1.0.1"));
        info.update_available = false;
        assert!(!should_notify_update(&info, ""));
    }
}
