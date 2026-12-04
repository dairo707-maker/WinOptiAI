//! Limpieza del Registro SOLO de entradas rotas (decision del propietario, v0.6.9).
//!
//! Una entrada se considera rota unicamente si apunta a un programa que NO existe en un disco
//! interno (fijo). Nunca se tocan rutas de red o de unidades extraibles (podrian estar
//! desconectadas), entradas de Windows Installer (MSI), componentes del sistema, ni nada fuera de
//! estas 4 listas:
//! 1. Desinstaladores de apps ya borradas (Uninstall: el desinstalador Y la carpeta no existen).
//! 2. Rutas de programas (App Paths) cuyo .exe ya no existe.
//! 3. Inicio automatico (Run) que apunta a un .exe inexistente.
//! 4. "Abrir con" de programas borrados (`HKCU\Software\Classes\Applications\<exe>`).
//!
//! Antes de borrar se exporta cada clave a un .reg (`reg export`) y se puede restaurar.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use chrono::Local;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use winopti_core::safety_guard::{atomic_write_text, default_app_data_dir};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_win32::{
    cmd_shell_line, is_fixed_drive_path, list_reg_subkeys, read_reg_values, reg_entry_exists,
    run_elevated_command_wait, ElevatedRun, RegHive,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Espera maxima de la consola UAC que borra o importa claves (reg.exe tarda segundos).
const ELEVATED_REG_WAIT: Duration = Duration::from_secs(120);

/// Comandos del sistema que se resuelven por PATH: nunca son "rotos".
const WRAPPER_EXES: &[&str] = &[
    "rundll32.exe",
    "msiexec.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "explorer.exe",
    "regsvr32.exe",
    "wscript.exe",
    "cscript.exe",
];

/// Extensiones con las que el Registro lanza programas (mismas reglas que la v0.6.9).
const COMMAND_EXTS: [&str; 4] = [".exe", ".com", ".bat", ".cmd"];

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokenEntry {
    pub hive: String, // "HKCU" | "HKLM"
    pub key_path: String,
    pub value_name: String, // vacio => subclave completa (Uninstall / App Paths)
    pub value_data: String,
    pub category: String,
    pub reason: String,
    pub is_hklm: bool,
}

impl BrokenEntry {
    pub fn full_key(&self) -> String {
        format!("{}\\{}", self.hive, self.key_path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupMeta {
    pub name: String,
    pub path: String,
    pub created_at: String,
    pub entry_count: usize,
    pub reg_files: Vec<String>,
    /// Claves exportadas (`HKLM\...`), en el mismo orden que `reg_files`.
    #[serde(default)]
    pub keys: Vec<String>,
    /// SHA-256 de cada `.reg` al exportarlo, en el mismo orden que `reg_files`.
    #[serde(default)]
    pub reg_sha256: Vec<String>,
}

/// Unicas claves de HKLM que la limpieza puede respaldar (y por tanto restaurar con UAC).
const HKLM_RESTORE_ROOTS: &[&str] = &[
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\",
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\",
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\",
];
/// Claves Run de HKLM: se respaldan enteras (las entradas son valores de la propia clave).
const HKLM_RESTORE_EXACT: &[&str] = &[
    r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
];

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `true` si `key` (forma corta `HKLM\...`) es una de las claves que la limpieza respalda.
fn is_restorable_hklm_key(key: &str) -> bool {
    let up = key.to_ascii_uppercase();
    HKLM_RESTORE_EXACT
        .iter()
        .any(|k| up == k.to_ascii_uppercase())
        || HKLM_RESTORE_ROOTS.iter().any(|root| {
            let r = root.to_ascii_uppercase();
            up.len() > r.len() && up.starts_with(&r)
        })
}

/// Texto de un `.reg` exportado por `reg.exe` (UTF-16 LE con BOM) o escrito en UTF-8.
fn decode_reg_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        if rest.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16(&units).ok();
    }
    let text = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(text.to_vec()).ok()
}

/// Revisa un `.reg` de HKLM antes de importarlo con permisos de administrador: solo puede
/// escribir dentro de las claves que se respaldaron (`allowed`, de su manifiesto) y esas claves
/// deben ser de las que limpia esta vista. Nada de borrar claves (`[-...]`) ni valores (`=-`).
pub fn validate_hklm_reg_import(text: &str, allowed: &[String]) -> Result<(), String> {
    let allowed_up: Vec<String> = allowed
        .iter()
        .filter(|k| is_restorable_hklm_key(k))
        .map(|k| k.to_ascii_uppercase())
        .collect();
    if allowed_up.is_empty() {
        return Err("el respaldo no indica claves del sistema restaurables".to_string());
    }
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if lines.next() != Some("Windows Registry Editor Version 5.00") {
        return Err("no es un archivo .reg exportado por Windows".to_string());
    }
    let mut keys = 0usize;
    let mut prev_continues = false;
    for line in lines {
        let continuation = prev_continues;
        prev_continues = line.ends_with('\\');
        if continuation {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[') {
            let Some(key) = inner.strip_suffix(']') else {
                return Err(format!("clave mal formada: {line}"));
            };
            if key.starts_with('-') {
                return Err("el archivo intenta borrar claves".to_string());
            }
            let upper = key.to_ascii_uppercase();
            let Some(rest) = upper.strip_prefix("HKEY_LOCAL_MACHINE\\") else {
                return Err(format!("clave fuera de HKLM: {key}"));
            };
            let short = format!("HKLM\\{rest}");
            let inside = allowed_up
                .iter()
                .any(|a| short == *a || short.starts_with(&format!("{a}\\")));
            if !inside {
                return Err(format!("clave que no estaba en el respaldo: {key}"));
            }
            keys += 1;
        } else if line.ends_with("=-") {
            return Err("el archivo intenta borrar valores".to_string());
        }
    }
    if keys == 0 {
        return Err("el archivo no contiene claves".to_string());
    }
    Ok(())
}

/// Quita el prefijo `\\?\` que agrega `fs::canonicalize` (para reg.exe y cmd.exe).
fn plain_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

/// `.reg` de HKLM listos para importarse con UAC, cada uno abierto sin permitir que otro
/// programa lo cambie o lo reemplace hasta que termine la importacion.
struct VerifiedHklmImport {
    _locks: Vec<fs::File>,
    paths: Vec<String>,
}

/// Comprueba que los `.reg` de HKLM sean del respaldo propio y no hayan cambiado: la carpeta
/// esta dentro de `registry_backups`, el SHA-256 coincide con el del manifiesto y el contenido
/// solo escribe en las claves respaldadas. Un programa de la misma cuenta podria editar el
/// `.reg` para que la persona apruebe, sin saberlo, cambios de administrador en otras claves.
fn verify_hklm_import(backup_dir: &Path, files: &[PathBuf]) -> Result<VerifiedHklmImport, String> {
    let root = fs::canonicalize(backups_root())
        .map_err(|_| "no se encontro la carpeta de respaldos".to_string())?;
    let dir = fs::canonicalize(backup_dir)
        .map_err(|_| "no se encontro la carpeta del respaldo".to_string())?;
    if dir.parent() != Some(root.as_path()) {
        return Err("el respaldo no esta en la carpeta de respaldos de WinOptiAI".to_string());
    }
    let raw = fs::read_to_string(dir.join("manifest.json"))
        .map_err(|_| "el respaldo no tiene manifiesto".to_string())?;
    let meta: BackupMeta =
        serde_json::from_str(&raw).map_err(|_| "manifiesto del respaldo ilegible".to_string())?;
    if meta.reg_sha256.len() != meta.reg_files.len() || meta.keys.is_empty() {
        return Err(
            "es un respaldo de una version anterior, sin huella de seguridad: abre su .reg con doble clic si quieres restaurarlo"
                .to_string(),
        );
    }
    let mut locks = Vec::new();
    let mut paths = Vec::new();
    for file in files {
        let canon = fs::canonicalize(file).map_err(|_| "falta un archivo .reg".to_string())?;
        if canon.parent() != Some(dir.as_path()) {
            return Err("un .reg no esta dentro de la carpeta del respaldo".to_string());
        }
        let name = canon
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some(idx) = meta
            .reg_files
            .iter()
            .position(|f| f.eq_ignore_ascii_case(&name))
        else {
            return Err(format!("{name} no figura en el manifiesto"));
        };
        let plain = plain_path(&canon);
        // Dentro de comillas, cmd.exe solo interpreta `%` (variables) y `"`.
        if plain.contains('%') || plain.contains('"') {
            return Err("la ruta del respaldo tiene caracteres no permitidos".to_string());
        }
        // FILE_SHARE_READ: reg.exe puede leerlo, pero nadie puede escribirlo, renombrarlo ni
        // borrarlo mientras este abierto (sin carrera entre la revision y la importacion).
        let mut handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(0x0000_0001)
            .open(&canon)
            .map_err(|_| format!("no se pudo abrir {name} en exclusiva"))?;
        let mut bytes = Vec::new();
        handle
            .read_to_end(&mut bytes)
            .map_err(|_| format!("no se pudo leer {name}"))?;
        if !sha256_hex(&bytes).eq_ignore_ascii_case(&meta.reg_sha256[idx]) {
            return Err(format!("{name} cambio despues de crear el respaldo"));
        }
        let text = decode_reg_text(&bytes).ok_or_else(|| format!("{name} no es texto valido"))?;
        validate_hklm_reg_import(&text, &meta.keys).map_err(|e| format!("{name}: {e}"))?;
        locks.push(handle);
        paths.push(plain);
    }
    Ok(VerifiedHklmImport {
        _locks: locks,
        paths,
    })
}

fn expand_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + rel_end;
                let var_name: String = chars[i + 1..end].iter().collect();
                if let Ok(val) = std::env::var(&var_name) {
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

/// Ruta del ejecutable de un comando del Registro (`None` si no se puede determinar con
/// seguridad). Mismas reglas que la v0.6.9: ruta entre comillas terminada en .exe/.com/.bat/.cmd,
/// primer token sin comillas con esa extension (admite `app.exe,0`), o ruta sin comillas con
/// espacios hasta el primer .exe/.com. Nunca adivina: una carpeta o una DLL devuelven `None`.
pub fn extract_command_path(raw_value: &str) -> Option<String> {
    let expanded = expand_env_vars(raw_value.trim());
    let mut s = expanded.trim();
    if let Some(stripped) = s.strip_prefix(r"\??\") {
        s = stripped.trim_start();
    }
    if s.is_empty() {
        return None;
    }
    let found = if let Some(rest) = s.strip_prefix('"') {
        // 1) "C:\ruta con espacios\app.exe" /argumentos
        let inner = rest[..rest.find('"')?].trim();
        let low = inner.to_ascii_lowercase();
        COMMAND_EXTS
            .iter()
            .any(|e| low.ends_with(e))
            .then(|| inner.to_string())
    } else {
        first_token_command(s).or_else(|| unquoted_spaced_command(s))
    }?;
    let base = Path::new(&found)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if base.is_empty() || WRAPPER_EXES.contains(&base.as_str()) {
        return None;
    }
    Some(found)
}

/// Caso 2: token inicial sin espacios ni comillas que contiene `.exe/.com/.bat/.cmd` seguido de
/// un limite de palabra (como `\b` en la expresion de Python): `C:\x\app.exe,0` da `C:\x\app.exe`.
fn first_token_command(s: &str) -> Option<String> {
    let end = s
        .find(|c: char| c.is_whitespace() || c == '"')
        .unwrap_or(s.len());
    let token = &s[..end];
    let low = token.to_ascii_lowercase();
    // La expresion de Python es codiciosa: gana la ultima coincidencia valida del token.
    let mut best: Option<usize> = None;
    for (dot, _) in low.match_indices('.') {
        if dot == 0 {
            continue;
        }
        for ext in COMMAND_EXTS {
            if low[dot..].starts_with(ext) {
                let stop = dot + ext.len();
                let boundary = token[stop..]
                    .chars()
                    .next()
                    .is_none_or(|c| !is_word_char(c));
                if boundary {
                    best = Some(stop);
                }
            }
        }
    }
    best.map(|stop| token[..stop].to_string())
}

/// Caso 3: `C:\Program Files\App\app.exe /S`, ruta sin comillas con espacios hasta el primer
/// `.exe` o `.com` seguido de espacio o fin.
fn unquoted_spaced_command(s: &str) -> Option<String> {
    let b = s.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let low = s.to_ascii_lowercase();
    for (dot, _) in low.match_indices('.') {
        if dot <= 3 {
            continue;
        }
        for ext in [".exe", ".com"] {
            if low[dot..].starts_with(ext) {
                let stop = dot + ext.len();
                if s[stop..].chars().next().is_none_or(char::is_whitespace) {
                    return Some(s[..stop].trim().to_string());
                }
            }
        }
    }
    None
}

/// `true` solo si la ruta es de un disco interno (fijo), su unidad existe y el archivo o carpeta
/// no. Las rutas de red, USB o unidades desconectadas nunca cuentan como rotas.
pub fn path_is_missing(raw_path: &str) -> bool {
    let p = raw_path.trim().trim_matches('"');
    if p.is_empty() || p.starts_with("\\\\") || p.starts_with("//") || !is_fixed_drive_path(p) {
        return false;
    }
    let root = format!("{}:\\", &p[..1]);
    if !Path::new(&root).exists() {
        return false;
    }
    let base = Path::new(p)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if WRAPPER_EXES.contains(&base.as_str()) {
        return false;
    }
    !Path::new(p).exists()
}

/// Subclave con forma de codigo de producto MSI (`{8-4-4-4-12}`): la gestiona Windows Installer.
fn is_msi_product_code(sub: &str) -> bool {
    let b = sub.as_bytes();
    b.len() == 38
        && b[0] == b'{'
        && b[37] == b'}'
        && b[1..37].iter().all(|c| c.is_ascii_hexdigit() || *c == b'-')
}

fn scan_uninstall_hive(hive: RegHive, base_key: &str, out: &mut Vec<BrokenEntry>) {
    for sub in list_reg_subkeys(hive, base_key) {
        let full_sub = format!("{base_key}\\{sub}");
        let vals = read_reg_values(hive, &full_sub);
        let find_val = |name: &str| -> String {
            vals.iter()
                .find(|v| v.name.eq_ignore_ascii_case(name))
                .map(|v| v.value_str.clone())
                .unwrap_or_default()
        };
        let display_name = find_val("DisplayName").trim().to_string();
        if display_name.is_empty()
            || find_val("SystemComponent") == "1"
            || find_val("WindowsInstaller") == "1"
            || is_msi_product_code(&sub)
        {
            continue;
        }
        let quiet = find_val("QuietUninstallString");
        let cmd = if quiet.trim().is_empty() {
            find_val("UninstallString")
        } else {
            quiet
        };
        if cmd.to_ascii_lowercase().contains("msiexec") {
            continue;
        }
        let Some(exe) = extract_command_path(&cmd) else {
            continue;
        };
        if !path_is_missing(&exe) {
            continue;
        }
        // Si la carpeta de la app sigue ahi, no es seguro: el programa puede estar instalado.
        let loc = find_val("InstallLocation");
        let loc = loc.trim().trim_matches('"').trim_end_matches(['\\', '/']);
        if !loc.is_empty() && !path_is_missing(loc) {
            continue;
        }
        out.push(BrokenEntry {
            hive: hive.prefix().to_string(),
            key_path: full_sub,
            value_name: String::new(),
            value_data: exe.clone(),
            category: "Desinstalador de app borrada".to_string(),
            reason: format!("{display_name}: no existe {exe}"),
            is_hklm: hive == RegHive::HKLM,
        });
    }
}

fn scan_app_paths_hive(hive: RegHive, base_key: &str, out: &mut Vec<BrokenEntry>) {
    for sub in list_reg_subkeys(hive, base_key) {
        let full_sub = format!("{base_key}\\{sub}");
        let vals = read_reg_values(hive, &full_sub);
        let Some(def_val) = vals.iter().find(|v| v.name.is_empty()) else {
            continue;
        };
        // Algunos programas guardan la ruta sin comillas y con espacios ("C:\Program Files\x.exe").
        let raw = expand_env_vars(def_val.value_str.trim());
        let unquoted = raw.trim().trim_matches('"');
        let low = unquoted.to_ascii_lowercase();
        let exe = if low.ends_with(".exe") || low.ends_with(".com") {
            Some(unquoted.to_string())
        } else {
            extract_command_path(&raw)
        };
        if let Some(p) = exe.filter(|p| path_is_missing(p)) {
            out.push(BrokenEntry {
                hive: hive.prefix().to_string(),
                key_path: full_sub,
                value_name: String::new(),
                value_data: p.clone(),
                category: "Ruta de programa inexistente".to_string(),
                reason: format!("{sub}: ejecutable inexistente {p}"),
                is_hklm: hive == RegHive::HKLM,
            });
        }
    }
}

fn scan_run_hive(hive: RegHive, key_path: &str, out: &mut Vec<BrokenEntry>) {
    for val in read_reg_values(hive, key_path) {
        if val.name.is_empty() {
            continue;
        }
        if let Some(p) = extract_command_path(&val.value_str) {
            if path_is_missing(&p) {
                out.push(BrokenEntry {
                    hive: hive.prefix().to_string(),
                    key_path: key_path.to_string(),
                    value_name: val.name.clone(),
                    value_data: p.clone(),
                    category: "Inicio automatico roto".to_string(),
                    reason: format!("{}: falta {p}", val.name),
                    is_hklm: hive == RegHive::HKLM,
                });
            }
        }
    }
}

/// "Abrir con" de programas borrados: `HKCU\Software\Classes\Applications\<exe>` cuyo comando
/// `shell\open\command` apunta a un ejecutable inexistente (se borra la subclave completa).
fn scan_open_with(out: &mut Vec<BrokenEntry>) {
    let base = r"Software\Classes\Applications";
    for sub in list_reg_subkeys(RegHive::HKCU, base) {
        let cmd_vals = read_reg_values(
            RegHive::HKCU,
            &format!("{base}\\{sub}\\shell\\open\\command"),
        );
        let Some(cmd) = cmd_vals.iter().find(|v| v.name.is_empty()) else {
            continue;
        };
        if let Some(p) = extract_command_path(&cmd.value_str).filter(|p| path_is_missing(p)) {
            out.push(BrokenEntry {
                hive: "HKCU".to_string(),
                key_path: format!("{base}\\{sub}"),
                value_name: String::new(),
                value_data: p.clone(),
                category: "'Abrir con' de programa borrado".to_string(),
                reason: format!("{sub}: no existe {p}"),
                is_hklm: false,
            });
        }
    }
}

/// Escanea claves de usuario/sistema buscando punteros locales muertos (solo lectura).
pub fn scan_registry<F>(mut progress_cb: F) -> Vec<BrokenEntry>
where
    F: FnMut(u8, &str),
{
    let mut out = Vec::new();
    progress_cb(15, "Escaneando claves Uninstall (HKLM/HKCU)...");
    scan_uninstall_hive(
        RegHive::HKLM,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        &mut out,
    );
    scan_uninstall_hive(
        RegHive::HKLM,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        &mut out,
    );
    scan_uninstall_hive(
        RegHive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        &mut out,
    );

    progress_cb(45, "Escaneando App Paths...");
    scan_app_paths_hive(
        RegHive::HKLM,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
        &mut out,
    );
    scan_app_paths_hive(
        RegHive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\App Paths",
        &mut out,
    );

    progress_cb(70, "Escaneando entradas Run muertas...");
    scan_run_hive(
        RegHive::HKCU,
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        &mut out,
    );
    scan_run_hive(
        RegHive::HKLM,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        &mut out,
    );
    scan_run_hive(
        RegHive::HKLM,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        &mut out,
    );

    progress_cb(88, "Escaneando asociaciones Abrir con...");
    scan_open_with(&mut out);

    progress_cb(100, "Escaneo del Registro completado.");
    out
}

pub fn backups_root() -> PathBuf {
    default_app_data_dir().join("registry_backups")
}

/// Exporta claves afectadas a archivos `.reg` y verifica tamaño > 0 antes de permitir eliminaciones.
pub fn backup_entries(entries: &[BrokenEntry]) -> Result<PathBuf, String> {
    if entries.is_empty() {
        return Err("No hay entradas seleccionadas para respaldar.".to_string());
    }
    let root = backups_root();
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let dir = root.join(format!("regbackup_{stamp}"));
    fs::create_dir_all(&dir).map_err(|e| format!("No se pudo crear respaldo: {e}"))?;

    let mut unique_keys = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let fk = entry.full_key();
        if seen.insert(fk.clone()) {
            unique_keys.push(fk);
        }
    }

    let mut exported_files = Vec::new();
    let mut exported_hashes = Vec::new();
    for (idx, fk) in unique_keys.iter().enumerate() {
        let reg_path = dir.join(format!("key_{idx:03}.reg"));
        let status = Command::new("reg.exe")
            .args(["export", fk, &reg_path.to_string_lossy(), "/y"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Error ejecutando reg export: {e}"))?;
        if !status.status.success() {
            return Err(format!("Fallo respaldo de clave {fk}: abortando limpieza."));
        }
        let meta =
            fs::metadata(&reg_path).map_err(|e| format!("No se pudo verificar .reg {idx}: {e}"))?;
        if meta.len() == 0 {
            return Err(format!("Archivo .reg vacio para {fk}: abortando limpieza."));
        }
        let bytes =
            fs::read(&reg_path).map_err(|e| format!("No se pudo leer el .reg {idx}: {e}"))?;
        exported_hashes.push(sha256_hex(&bytes));
        exported_files.push(
            reg_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
        );
    }

    let manifest = BackupMeta {
        name: dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        path: dir.to_string_lossy().to_string(),
        created_at: Local::now().to_rfc3339(),
        entry_count: entries.len(),
        reg_files: exported_files,
        keys: unique_keys.clone(),
        reg_sha256: exported_hashes,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Error serializando manifest: {e}"))?;
    atomic_write_text(&dir.join("manifest.json"), &json)
        .map_err(|e| format!("Error escribiendo manifest.json: {e}"))?;

    Ok(dir)
}

/// Respalda primero de forma obligatoria; elimina HKCU directamente y separa HKLM para lote elevado.
pub fn clean_entries(
    entries: &[BrokenEntry],
    engine: &mut SREPolicyEngine,
) -> (usize, usize, Vec<BrokenEntry>, String) {
    if entries.is_empty() {
        return (
            0,
            0,
            Vec::new(),
            "No hay entradas seleccionadas.".to_string(),
        );
    }
    let backup_dir = match backup_entries(entries) {
        Ok(d) => d,
        Err(err) => return (0, entries.len(), Vec::new(), err),
    };

    let mut deleted = 0usize;
    let mut failed = 0usize;
    let mut pending_hklm = Vec::new();

    for entry in entries {
        if entry.is_hklm {
            pending_hklm.push(entry.clone());
            continue;
        }
        let fk = entry.full_key();
        let mut cmd = Command::new("reg.exe");
        cmd.arg("delete").arg(&fk);
        if entry.value_name.is_empty() {
            cmd.arg("/f");
        } else {
            cmd.arg("/v").arg(&entry.value_name).arg("/f");
        }
        match cmd.creation_flags(CREATE_NO_WINDOW).output() {
            Ok(out) if out.status.success() => deleted += 1,
            _ => failed += 1,
        }
    }

    if deleted > 0 {
        let _ = engine.record_audit_event(
            "USER",
            "REGISTRY_CLEAN",
            &format!(
                "Eliminadas {deleted} entradas HKCU huerfanas (respaldo: {})",
                backup_dir.file_name().unwrap_or_default().to_string_lossy()
            ),
            0.0,
        );
    }

    let summary = format!(
        "Respaldo verificado en {}. HKCU eliminadas: {}, errores: {}, HKLM pendientes (requieren UAC): {}.",
        backup_dir.file_name().unwrap_or_default().to_string_lossy(),
        deleted,
        failed,
        pending_hklm.len()
    );
    (deleted, failed, pending_hklm, summary)
}

pub fn elevated_delete_command(entries: &[BrokenEntry]) -> Option<(&'static str, String)> {
    let cmds: Vec<String> = entries
        .iter()
        .map(|e| {
            let fk = e.full_key().replace('"', "");
            if e.value_name.is_empty() {
                format!(r#"reg.exe delete "{fk}" /f"#)
            } else {
                let vn = e.value_name.replace('"', "");
                format!(r#"reg.exe delete "{fk}" /v "{vn}" /f"#)
            }
        })
        .collect();
    if cmds.is_empty() {
        None
    } else {
        // " & ": una clave que falle no impide borrar las demas (cada una se confirma despues).
        Some(("cmd.exe", cmd_shell_line(&cmds.join(" & "))))
    }
}

fn entry_hive(entry: &BrokenEntry) -> RegHive {
    if entry.hive.eq_ignore_ascii_case("HKLM") {
        RegHive::HKLM
    } else {
        RegHive::HKCU
    }
}

/// `true` si la clave (o el valor) de la entrada sigue en el Registro.
pub fn entry_still_present(entry: &BrokenEntry) -> bool {
    let value = (!entry.value_name.is_empty()).then_some(entry.value_name.as_str());
    reg_entry_exists(entry_hive(entry), &entry.key_path, value)
}

/// Borra en una sola consola UAC las entradas HKLM (ya respaldadas por `clean_entries`), espera a
/// que termine y confirma una por una. Devuelve (borradas, las que siguen, resumen).
pub fn clean_hklm_entries_elevated(
    entries: &[BrokenEntry],
    engine: Option<&mut SREPolicyEngine>,
) -> (usize, Vec<BrokenEntry>, String) {
    let Some((exe, args)) = elevated_delete_command(entries) else {
        return (
            0,
            Vec::new(),
            "No hay entradas HKLM pendientes.".to_string(),
        );
    };
    if run_elevated_command_wait(exe, &args, ELEVATED_REG_WAIT) == ElevatedRun::NotStarted {
        return (
            0,
            entries.to_vec(),
            "Solicitud UAC cancelada: las entradas HKLM siguen pendientes.".to_string(),
        );
    }
    let remaining: Vec<BrokenEntry> = entries
        .iter()
        .filter(|e| entry_still_present(e))
        .cloned()
        .collect();
    let deleted = entries.len() - remaining.len();
    if deleted > 0 {
        if let Some(eng) = engine {
            let _ = eng.record_audit_event(
                "USER",
                "REGISTRY_CLEAN",
                &format!("Eliminadas {deleted} entradas HKLM rotas con UAC (respaldo .reg previo)"),
                0.0,
            );
        }
    }
    let summary = if remaining.is_empty() {
        format!("HKLM: {deleted} entrada(s) eliminadas con permisos de administrador (respaldo .reg guardado).")
    } else {
        format!(
            "HKLM: {deleted} eliminadas; {} siguen en el Registro porque Windows no permitio borrarlas.",
            remaining.len()
        )
    };
    (deleted, remaining, summary)
}

/// `true` si el .reg exportado contiene claves de HKEY_LOCAL_MACHINE (requiere UAC al importar).
pub fn reg_file_targets_hklm(path: &Path) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    // `reg export` escribe UTF-16 LE con BOM; se acepta tambien texto de 8 bits.
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    text.lines()
        .map(str::trim)
        .find(|l| l.starts_with('['))
        .is_some_and(|l| l.to_ascii_uppercase().starts_with("[HKEY_LOCAL_MACHINE"))
}

pub fn list_backups() -> Vec<BackupMeta> {
    let root = backups_root();
    let Ok(rd) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let mpath = entry.path().join("manifest.json");
        if let Ok(raw) = fs::read_to_string(&mpath) {
            if let Ok(meta) = serde_json::from_str::<BackupMeta>(&raw) {
                out.push(meta);
            }
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

pub fn restore_backup(backup_dir: &Path) -> (bool, String) {
    let Ok(rd) = fs::read_dir(backup_dir) else {
        return (false, "Carpeta de respaldo no encontrada.".to_string());
    };
    let mut reg_files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("reg"))
        .collect();
    reg_files.sort();
    if reg_files.is_empty() {
        return (false, "No hay archivos .reg en el respaldo.".to_string());
    }
    // Las claves del usuario (HKCU) se importan sin UAC: elevado, HKCU podria ser el de otra
    // cuenta administradora. Solo las de HKLM van en una consola UAC.
    let (hklm_files, user_files): (Vec<PathBuf>, Vec<PathBuf>) = reg_files
        .into_iter()
        .partition(|p| reg_file_targets_hklm(p));
    let mut restored = 0usize;
    let mut failed = 0usize;
    for file in &user_files {
        let ok = Command::new("reg.exe")
            .arg("import")
            .arg(file)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            restored += 1;
        } else {
            failed += 1;
        }
    }
    let mut uac_note = String::new();
    if !hklm_files.is_empty() {
        match verify_hklm_import(backup_dir, &hklm_files) {
            Err(why) => {
                uac_note = format!(
                    " {} archivo(s) de HKLM sin restaurar: {why}.",
                    hklm_files.len()
                );
            }
            Ok(verified) => {
                let cmds: Vec<String> = verified
                    .paths
                    .iter()
                    .map(|p| format!(r#"reg.exe import "{p}""#))
                    .collect();
                match run_elevated_command_wait(
                    "cmd.exe",
                    &cmd_shell_line(&cmds.join(" && ")),
                    ELEVATED_REG_WAIT,
                ) {
                    ElevatedRun::Exited(0) => restored += hklm_files.len(),
                    ElevatedRun::NotStarted => {
                        uac_note = format!(
                            " {} archivo(s) de HKLM sin restaurar: se cancelo el UAC.",
                            hklm_files.len()
                        );
                    }
                    ElevatedRun::Exited(_) | ElevatedRun::StillRunning => {
                        failed += hklm_files.len()
                    }
                }
                // Los .reg siguen bloqueados hasta aqui: la importacion elevada ya termino.
                drop(verified);
            }
        }
    }
    let ok = failed == 0 && uac_note.is_empty() && restored > 0;
    let msg = if failed == 0 {
        format!("Restaurados {restored} archivo(s) .reg.{uac_note}")
    } else {
        format!("Restaurados {restored} archivo(s) .reg; {failed} fallaron.{uac_note}")
    };
    (ok, msg)
}
