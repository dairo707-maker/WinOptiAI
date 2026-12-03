//! Escaneo seguro y respaldo previo de entradas huerfanas del Registro Windows (100 % Win32).

use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Local;
use serde::{Deserialize, Serialize};
use winopti_core::safety_guard::{atomic_write_text, default_app_data_dir};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_win32::{
    is_local_disk_path, list_reg_subkeys, read_reg_values, run_elevated_command, RegHive,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

const WRAPPER_EXES: &[&str] = &[
    "msiexec.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "explorer.exe",
    "regsvr32.exe",
    "wscript.exe",
    "cscript.exe",
];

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

/// Extrae la ruta real de ejecutable/icono/DLL desde una linea de comando del Registro.
pub fn extract_command_path(raw_value: &str) -> Option<String> {
    let mut s = raw_value.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(stripped) = s.strip_prefix(r"\??\") {
        s = stripped.trim();
    }
    let lower_s = s.to_ascii_lowercase();
    if lower_s.starts_with("http://")
        || lower_s.starts_with("https://")
        || lower_s.starts_with("ms-settings:")
        || lower_s.starts_with("shell:")
        || s.starts_with('@')
    {
        return None;
    }

    let candidate = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim().to_string()
    } else {
        // Buscar la primera extension ejecutable/icono seguida de fin o delimitador
        let exts = [".exe", ".dll", ".msc", ".cpl", ".bat", ".cmd", ".ico"];
        let mut found = None;
        for ext in exts {
            if let Some(idx) = lower_s.find(ext) {
                let end = idx + ext.len();
                let next_ch = s.as_bytes().get(end).copied();
                if next_ch.is_none() || matches!(next_ch, Some(b' ' | b',' | b'"' | b'/' | b'-')) {
                    found = Some(s[..end].trim().to_string());
                    break;
                }
            }
        }
        found.unwrap_or_else(|| {
            s.split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches('"')
                .to_string()
        })
    };

    // Quitar indice de icono `,0` o `,-101` al final
    let cleaned = if let Some(comma) = candidate.rfind(',') {
        let after = candidate[comma + 1..].trim();
        if after
            .trim_start_matches('-')
            .chars()
            .all(|c| c.is_ascii_digit())
        {
            candidate[..comma].trim().to_string()
        } else {
            candidate
        }
    } else {
        candidate
    };

    let expanded = expand_env_vars(&cleaned);
    let base_name = Path::new(&expanded)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if base_name.is_empty() || WRAPPER_EXES.contains(&base_name.as_str()) {
        return None;
    }
    if base_name == "rundll32.exe" {
        return None;
    }

    Some(expanded)
}

/// Determina si una ruta extraida apunta a un archivo local inexistente en disco fijo.
pub fn path_is_missing(raw_path: &str) -> bool {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    if trimmed.starts_with("\\\\")
        || trimmed.starts_with("//")
        || low.starts_with("http")
        || low.starts_with("shell:")
        || low.starts_with("ms-settings:")
    {
        return false;
    }
    if !is_local_disk_path(trimmed) {
        return false;
    }
    !Path::new(trimmed).exists()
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
        let is_win_inst = find_val("WindowsInstaller") == "1";
        let is_sys_comp = find_val("SystemComponent") == "1";
        if is_win_inst || is_sys_comp {
            continue;
        }
        let uninstall_str = find_val("UninstallString");
        let display_icon = find_val("DisplayIcon");
        let display_name = find_val("DisplayName");

        let mut missing_target: Option<String> = None;
        if let Some(p) = extract_command_path(&uninstall_str) {
            if path_is_missing(&p) {
                missing_target = Some(p);
            }
        } else if let Some(p) = extract_command_path(&display_icon) {
            if path_is_missing(&p) {
                missing_target = Some(p);
            }
        }
        if let Some(missing) = missing_target {
            let label = if display_name.is_empty() {
                sub.clone()
            } else {
                display_name
            };
            out.push(BrokenEntry {
                hive: hive.prefix().to_string(),
                key_path: full_sub,
                value_name: String::new(),
                value_data: missing.clone(),
                category: "Desinstalador roto".to_string(),
                reason: format!("{label}: no existe {missing}"),
                is_hklm: hive == RegHive::HKLM,
            });
        }
    }
}

fn scan_app_paths_hive(hive: RegHive, base_key: &str, out: &mut Vec<BrokenEntry>) {
    for sub in list_reg_subkeys(hive, base_key) {
        let full_sub = format!("{base_key}\\{sub}");
        let vals = read_reg_values(hive, &full_sub);
        if let Some(def_val) = vals.iter().find(|v| v.name.is_empty()) {
            if let Some(p) = extract_command_path(&def_val.value_str) {
                if path_is_missing(&p) {
                    out.push(BrokenEntry {
                        hive: hive.prefix().to_string(),
                        key_path: full_sub,
                        value_name: String::new(),
                        value_data: p.clone(),
                        category: "Ruta de aplicacion (App Paths)".to_string(),
                        reason: format!("{sub}: ejecutable inexistente {p}"),
                        is_hklm: hive == RegHive::HKLM,
                    });
                }
            }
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

fn scan_open_with(out: &mut Vec<BrokenEntry>) {
    let base = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
    for ext in list_reg_subkeys(RegHive::HKCU, base) {
        let open_with_key = format!("{base}\\{ext}\\OpenWithList");
        for val in read_reg_values(RegHive::HKCU, &open_with_key) {
            if val.name.eq_ignore_ascii_case("MRUList") || val.name.is_empty() {
                continue;
            }
            let app_exe = val.value_str.trim();
            if !app_exe.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let cmd_sub = format!("Applications\\{app_exe}\\shell\\open\\command");
            let cmd_vals = read_reg_values(RegHive::HKCR, &cmd_sub);
            if let Some(cmd) = cmd_vals.iter().find(|v| v.name.is_empty()) {
                if let Some(p) = extract_command_path(&cmd.value_str) {
                    if path_is_missing(&p) {
                        out.push(BrokenEntry {
                            hive: "HKCU".to_string(),
                            key_path: open_with_key.clone(),
                            value_name: val.name.clone(),
                            value_data: p.clone(),
                            category: "Menu Abrir con (OpenWith)".to_string(),
                            reason: format!("{ext} -> {app_exe} inexistente ({p})"),
                            is_hklm: false,
                        });
                    }
                }
            }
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
        Some(("cmd.exe", format!("/c {}", cmds.join(" && "))))
    }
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
    let cmds: Vec<String> = reg_files
        .iter()
        .map(|p| format!(r#"reg.exe import "{}""#, p.to_string_lossy()))
        .collect();
    let ok = run_elevated_command("cmd.exe", &format!("/c {}", cmds.join(" && ")));
    if ok {
        (
            true,
            format!(
                "Importacion UAC lanzada para {} archivo(s) .reg.",
                reg_files.len()
            ),
        )
    } else {
        (
            false,
            "Restauracion cancelada en solicitud UAC.".to_string(),
        )
    }
}
