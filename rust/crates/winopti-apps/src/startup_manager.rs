//! Escaner de Inicio de Windows (Run/Run32, Startup carpetas, tareas programadas, servicios 3ros) y palanca reversible StartupApproved.

use std::collections::HashSet;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use sysinfo::System;
use winopti_core::ps_runner::run_ps;
use winopti_core::safety_guard::PreOpBackupManager;
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_win32::{
    is_user_admin, read_reg_raw_values, read_reg_values, run_elevated_command_wait,
    set_reg_binary_value, RegHive,
};

use crate::usage_telemetry::{
    get_running_ram_by_exe, lookup_usage_ts, now_epoch_f64, read_windows_app_usage_map,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const EPOCH_DIFF_1601_1970: f64 = 116_444_736_000_000_000.0;

const CRITICAL_STARTUP_KEYWORDS: &[&str] = &[
    "securityhealth",
    "windows defender",
    "msmpeng",
    "bitdefender",
    "bdagent",
    "seccenter",
    "onedrive",
    "realtek",
    "rtkaud",
    "igfx",
    "intel",
    "nvidia",
    "nvcontainer",
    "amd",
    "synaptics",
    "elan",
    "touchpad",
    "audio",
    "winoptiai",
];

const DEV_ACTIVE_KEYWORDS: &[&str] = &[
    "claude",
    "antigravity",
    "code",
    "cursor",
    "docker",
    "wsl",
    "ollama",
];

const OPTIONAL_HEAVY_KEYWORDS: &[&str] = &[
    "spotify",
    "steam",
    "epicgames",
    "discord",
    "teams",
    "ms-teams",
    "zoom",
    "skype",
    "adobe",
    "ccxprocess",
    "ccleaner",
    "xbox",
    "cortana",
    "overwolf",
    "riotclient",
    "battlenet",
    "edgeupdate",
    "googleupdater",
    "dropbox",
];

const LOGON_TRIGGERS: &[&str] = &[
    "al iniciar",
    "at logon",
    "at startup",
    "iniciar sesion",
    "na inicializacao",
    "ao fazer logon",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartupItem {
    pub item_id: String,
    pub name: String,
    pub command: String,
    pub location_kind: String, // "HKCU_RUN" | "HKLM_RUN" | ... | "SCHTASK" | "SERVICE"
    pub scope: String,         // "Usuario" | "Sistema" | "Tarea" | "Servicio"
    pub entry_name: String,
    pub enabled: bool,
    pub last_used_ts: f64,
    pub ram_mb: f64,
    pub publisher: String,
    pub recommendation: String, // "DESACTIVAR" | "REACTIVAR" | "PAUSAR" | "MANTENER" | "LISTO"
    pub rec_tone: String,       // "ok" | "warn" | "risk"
    pub reason: String,
    pub protected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BootSummary {
    pub uptime_sec: u64,
    pub uptime_label: String,
    pub boot_ms: Option<u64>,
    pub boot_label: String,
    pub requires_admin: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ServiceRow {
    #[serde(alias = "Name")]
    pub name: String,
    #[serde(alias = "DisplayName")]
    pub display_name: String,
    #[serde(alias = "PathName")]
    pub path_name: String,
    #[serde(alias = "StartMode")]
    pub start_mode: String,
}

/// Clasifica un elemento de inicio en `(recomendacion, tono, motivo, protegido)`.
pub fn classify_startup_item(
    name: &str,
    command: &str,
    last_used_ts: f64,
    ram_mb: f64,
    publisher: &str,
    scope: &str,
    now: Option<f64>,
) -> (&'static str, &'static str, String, bool) {
    let cur = now.unwrap_or_else(now_epoch_f64);
    let blob = format!("{name} {command} {publisher}").to_ascii_lowercase();

    if CRITICAL_STARTUP_KEYWORDS.iter().any(|k| blob.contains(k)) {
        return (
            "MANTENER",
            "ok",
            "Servicio esencial de seguridad, hardware o nube".to_string(),
            true,
        );
    }

    let age_days = if last_used_ts > 0.0 {
        (cur - last_used_ts) / 86_400.0
    } else {
        999.0
    };

    if DEV_ACTIVE_KEYWORDS.iter().any(|k| blob.contains(k)) && age_days <= 14.0 {
        return (
            "MANTENER",
            "ok",
            format!("Herramienta IA/dev usada recientemente (RAM {ram_mb:.0} MB)"),
            false,
        );
    }

    let is_optional_bloat = OPTIONAL_HEAVY_KEYWORDS.iter().any(|k| blob.contains(k));

    if last_used_ts <= 0.0 {
        if is_optional_bloat || scope == "Usuario" {
            return (
                "DESACTIVAR",
                "risk",
                "Sin uso reciente registrado; alarga el arranque".to_string(),
                false,
            );
        }
        return (
            "PAUSAR",
            "warn",
            "Sin actividad reciente; pausable si no lo usas a diario".to_string(),
            false,
        );
    }

    if age_days >= 30.0 {
        return (
            "DESACTIVAR",
            "risk",
            format!(
                "Inactiva hace {} días; consume arranque sin uso",
                age_days as i64
            ),
            false,
        );
    }

    if is_optional_bloat && (age_days > 7.0 || ram_mb >= 100.0) {
        let extra = if ram_mb > 0.0 {
            format!(" | {ram_mb:.0} MB RAM")
        } else {
            String::new()
        };
        return (
            "DESACTIVAR",
            "risk",
            format!("App opcional de ocio/updater ({}d{extra})", age_days as i64),
            false,
        );
    }

    if ram_mb >= 120.0 || age_days > 7.0 {
        return (
            "PAUSAR",
            "warn",
            format!(
                "Uso moderado ({}d, {ram_mb:.0} MB RAM): abrir bajo demanda",
                age_days as i64
            ),
            false,
        );
    }

    (
        "MANTENER",
        "ok",
        format!("Uso frecuente reciente ({ram_mb:.0} MB RAM)"),
        false,
    )
}

/// Ajusta la recomendacion al estado actual del elemento.
///
/// Lo que ya no arranca con Windows no se vuelve a sugerir para desactivar: queda "LISTO".
/// Si es esencial (seguridad, hardware o nube) y alguien lo desactivo, se sugiere "REACTIVAR".
/// Un servicio esencial en inicio manual no: asi lo dejo Windows o su fabricante.
pub fn apply_enabled_state(item: &mut StartupItem) {
    if item.enabled {
        return;
    }
    if item.protected && item.location_kind == "SERVICE" {
        // Un servicio sin activar esta en inicio manual (los deshabilitados no se listan) y la
        // app nunca pausa lo protegido. Caso real (04/12/2026): con Bitdefender como antivirus,
        // Windows deja en manual los servicios de Microsoft Defender; sugerir REACTIVAR era una
        // falsa alarma, tambien en la Prueba rapida.
        item.recommendation = "MANTENER".to_string();
        item.rec_tone = "ok".to_string();
        item.reason =
            "Servicio esencial con inicio manual: Windows lo abre cuando hace falta. No hay que cambiarlo"
                .to_string();
    } else if item.protected {
        item.recommendation = "REACTIVAR".to_string();
        item.rec_tone = "warn".to_string();
        item.reason =
            "Esencial (seguridad, hardware o nube) y no arranca con Windows: conviene reactivarlo"
                .to_string();
    } else {
        item.recommendation = "LISTO".to_string();
        item.rec_tone = "ok".to_string();
        item.reason = if item.location_kind == "SERVICE" {
            "Inicio manual: no arranca con Windows; se abre solo si un programa lo pide"
        } else {
            "Ya no arranca con Windows; reactívalo solo si lo necesitas al iniciar"
        }
        .to_string();
    }
}

/// Recalcula la recomendacion de un elemento con sus datos actuales (tras activarlo o
/// desactivarlo): lo reactivado vuelve a su semaforo normal y lo desactivado queda "LISTO".
pub fn refresh_startup_recommendation(item: &mut StartupItem, now: Option<f64>) {
    let (rec, tone, reason, protected) = classify_startup_item(
        &item.name,
        &item.command,
        item.last_used_ts,
        item.ram_mb,
        &item.publisher,
        &item.scope,
        now,
    );
    item.recommendation = rec.to_string();
    item.rec_tone = tone.to_string();
    item.reason = reason;
    item.protected = protected;
    apply_enabled_state(item);
}

/// Orden de la tabla: primero lo que pide una accion, al final lo que ya esta resuelto.
pub fn recommendation_rank(recommendation: &str) -> u8 {
    match recommendation {
        "DESACTIVAR" => 0,
        "REACTIVAR" => 1,
        "PAUSAR" => 2,
        "MANTENER" => 3,
        "LISTO" => 4,
        _ => 9,
    }
}

fn approved_spec(location_kind: &str) -> Option<(RegHive, &'static str)> {
    match location_kind {
        "HKCU_RUN" => Some((
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        )),
        "HKCU_RUN32" => Some((
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        )),
        "HKLM_RUN" => Some((
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        )),
        "HKLM_RUN32" => Some((
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        )),
        "STARTUP_USER" => Some((
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        )),
        "STARTUP_COMMON" => Some((
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
        )),
        _ => None,
    }
}

fn read_approved_map(location_kind: &str) -> std::collections::HashMap<String, bool> {
    let mut out = std::collections::HashMap::new();
    let Some((hive, sub)) = approved_spec(location_kind) else {
        return out;
    };
    for val in read_reg_raw_values(hive, sub) {
        if !val.data.is_empty() {
            // Par (0x02/0x06) = habilitado; impar (0x03/0x07) = deshabilitado.
            out.insert(val.name.to_ascii_lowercase(), (val.data[0] % 2) == 0);
        }
    }
    out
}

fn extract_exe_name(command: &str) -> String {
    let mut raw = command.trim().trim_matches(['"', '\'']).to_string();
    let low = raw.to_ascii_lowercase();
    if let Some(idx) = low.find(".exe") {
        raw.truncate(idx + 4);
    }
    raw.replace('/', "\\")
        .rsplit('\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Construye el payload binario de 12 bytes para `StartupApproved` (0x02 activado / 0x03+FILETIME desactivado).
pub fn startup_approved_payload(enable: bool, now: Option<f64>) -> [u8; 12] {
    if enable {
        let mut buf = [0u8; 12];
        buf[0] = 0x02;
        return buf;
    }
    let ts = now.unwrap_or_else(now_epoch_f64);
    let ft = ((ts * 10_000_000.0) + EPOCH_DIFF_1601_1970) as u64;
    let mut buf = [0u8; 12];
    buf[0] = 0x03;
    buf[4..12].copy_from_slice(&ft.to_le_bytes());
    buf
}

/// Lee Uptime real de Windows y duracion EventID 100 BootTime cuando hay privilegios de Administrador.
pub fn read_last_boot_summary() -> BootSummary {
    let uptime_sec = System::uptime();
    let days = uptime_sec / 86_400;
    let rem = uptime_sec % 86_400;
    let hours = rem / 3600;
    let mins = (rem % 3600) / 60;
    let uptime_label = if days > 0 {
        format!("{days}d {hours}h {mins:02}m")
    } else {
        format!("{hours}h {mins:02}m")
    };

    let mut summary = BootSummary {
        uptime_sec,
        uptime_label,
        boot_ms: None,
        boot_label: String::new(),
        requires_admin: !is_user_admin(),
    };
    if summary.requires_admin {
        return summary;
    }

    let ps = r#"$e = Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-Diagnostics-Performance/Operational'; ID=100} -MaxEvents 1 -EA SilentlyContinue; if ($e) { $x = [xml]$e.ToXml(); $bt = ($x.Event.EventData.Data | Where-Object { $_.Name -eq 'BootTime' }).'#text'; if ($bt) { Write-Output $bt } }"#;
    if let Ok(res) = run_ps(ps) {
        let trimmed = res.stdout.trim();
        if let Ok(ms) = trimmed.parse::<u64>() {
            summary.boot_ms = Some(ms);
            summary.boot_label = format!("{:.1} s", ms as f64 / 1000.0);
        }
    }
    summary
}

fn parse_csv_records(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    field.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' => in_quotes = true,
                ',' => {
                    row.push(field.clone());
                    field.clear();
                }
                '\r' => {}
                '\n' => {
                    row.push(field.clone());
                    field.clear();
                    if !row.iter().all(|c| c.is_empty()) {
                        rows.push(row.clone());
                    }
                    row.clear();
                }
                _ => field.push(ch),
            }
        }
        i += 1;
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if !row.iter().all(|c| c.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

/// Parsea `schtasks /query /fo CSV /v` para tareas de inicio/logon fuera de `\Microsoft\`.
pub fn parse_schtasks_logon_csv(
    csv_text: &str,
    usage_map: &std::collections::HashMap<String, f64>,
    ram_map: &std::collections::HashMap<String, f64>,
    now: Option<f64>,
) -> Vec<StartupItem> {
    if csv_text.trim().is_empty() {
        return Vec::new();
    }
    let cur = now.unwrap_or_else(now_epoch_f64);
    let mut records = parse_csv_records(csv_text);
    if records.is_empty() || records[0].len() < 9 {
        return Vec::new();
    }
    let headers: Vec<String> = records
        .remove(0)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let find_col = |candidates: &[&str], fallback: usize| -> usize {
        for (i, h) in headers.iter().enumerate() {
            if candidates.iter().any(|c| h.contains(c)) {
                return i;
            }
        }
        fallback
    };

    let i_name = find_col(&["nombre de tarea", "taskname", "nome da tarefa"], 1);
    let i_status = find_col(&["estado", "status"], 3);
    let i_cmd = find_col(
        &[
            "tarea que se ejecutara",
            "tarea que se ejecutará",
            "task to run",
            "tarefa a ser executada",
        ],
        8,
    );
    let i_author = find_col(&["autor", "author"], 7);
    let i_sched = find_col(
        &[
            "tipo de programacion",
            "tipo de programación",
            "schedule type",
            "tipo de agendamento",
        ],
        if headers.len() > 17 {
            17
        } else {
            headers.len() - 1
        },
    );

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for row in records {
        if row.len() <= i_name.max(i_status).max(i_cmd) {
            continue;
        }
        let task_path = row[i_name].trim().to_string();
        let low_path = task_path.to_ascii_lowercase();
        if !task_path.starts_with('\\') || low_path.starts_with(r"\microsoft\") {
            continue;
        }
        if !seen.insert(low_path) {
            continue;
        }
        let sched = row
            .get(i_sched)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !LOGON_TRIGGERS.iter().any(|t| sched.contains(t)) {
            continue;
        }
        let short_name = task_path.rsplit('\\').next().unwrap_or("").to_string();
        let cmd = row[i_cmd].trim().to_string();
        let author = row
            .get(i_author)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let st_low = row[i_status].trim().to_ascii_lowercase();
        let enabled = !["deshabilit", "disabled", "desativ"]
            .iter()
            .any(|w| st_low.contains(w));
        let ts = lookup_usage_ts(usage_map, &short_name, &cmd, "");
        let exe_base = extract_exe_name(&cmd);
        let ram_mb = (ram_map
            .get(&exe_base)
            .or_else(|| ram_map.get(exe_base.strip_suffix(".exe").unwrap_or(&exe_base)))
            .copied()
            .unwrap_or(0.0)
            * 10.0)
            .round()
            / 10.0;
        let (rec, tone, reason, protected) = classify_startup_item(
            &short_name,
            &cmd,
            ts,
            ram_mb,
            &author,
            "Tarea prog.",
            Some(cur),
        );
        out.push(StartupItem {
            item_id: format!("SCHTASK:{task_path}"),
            name: short_name,
            command: cmd,
            location_kind: "SCHTASK".to_string(),
            scope: "Tarea".to_string(),
            entry_name: task_path,
            enabled,
            last_used_ts: ts,
            ram_mb,
            publisher: author,
            recommendation: rec.to_string(),
            rec_tone: tone.to_string(),
            reason,
            protected,
        });
    }
    out
}

pub fn scan_scheduled_logon_tasks(
    usage_map: &std::collections::HashMap<String, f64>,
    ram_map: &std::collections::HashMap<String, f64>,
    now: f64,
) -> Vec<StartupItem> {
    let Ok(out) = Command::new("schtasks.exe")
        .args(["/query", "/fo", "CSV", "/v"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    parse_schtasks_logon_csv(&text, usage_map, ram_map, Some(now))
}

pub fn classify_third_party_services(
    rows: &[ServiceRow],
    usage_map: &std::collections::HashMap<String, f64>,
    ram_map: &std::collections::HashMap<String, f64>,
    now: Option<f64>,
) -> Vec<StartupItem> {
    let cur = now.unwrap_or_else(now_epoch_f64);
    let mut out = Vec::new();
    for row in rows {
        let svc_name = row.name.trim();
        let disp = if row.display_name.trim().is_empty() {
            svc_name
        } else {
            row.display_name.trim()
        };
        let path_cmd = row.path_name.trim();
        let start_mode = row.start_mode.trim().to_ascii_lowercase();
        if svc_name.is_empty() || path_cmd.is_empty() {
            continue;
        }
        let low_path = path_cmd.to_ascii_lowercase();
        if low_path.contains("svchost.exe")
            || low_path.contains(r"\windows\system32\")
            || low_path.contains(r"\windows\servicing\")
        {
            continue;
        }
        if start_mode != "auto" && start_mode != "manual" {
            continue;
        }
        let enabled = start_mode == "auto";
        let ts = lookup_usage_ts(usage_map, disp, path_cmd, "");
        let exe_base = extract_exe_name(path_cmd);
        let ram_mb = (ram_map
            .get(&exe_base)
            .or_else(|| ram_map.get(exe_base.strip_suffix(".exe").unwrap_or(&exe_base)))
            .copied()
            .unwrap_or(0.0)
            * 10.0)
            .round()
            / 10.0;
        let (rec, tone, reason, protected) =
            classify_startup_item(disp, path_cmd, ts, ram_mb, "", "Servicio", Some(cur));
        out.push(StartupItem {
            item_id: format!("SERVICE:{svc_name}"),
            name: disp.to_string(),
            command: path_cmd.to_string(),
            location_kind: "SERVICE".to_string(),
            scope: "Servicio".to_string(),
            entry_name: svc_name.to_string(),
            enabled,
            last_used_ts: ts,
            ram_mb,
            publisher: String::new(),
            recommendation: rec.to_string(),
            rec_tone: tone.to_string(),
            reason,
            protected,
        });
    }
    out
}

pub fn scan_third_party_services(
    usage_map: &std::collections::HashMap<String, f64>,
    ram_map: &std::collections::HashMap<String, f64>,
    now: f64,
) -> Vec<StartupItem> {
    let ps = r#"Get-CimInstance Win32_Service -EA SilentlyContinue | Where-Object { $_.StartMode -in 'Auto','Manual' -and $_.PathName -notlike '*svchost.exe*' -and $_.PathName -notlike '*\Windows\System32\*' } | Select-Object Name, DisplayName, PathName, StartMode | ConvertTo-Json -Compress"#;
    let Ok(res) = run_ps(ps) else {
        return Vec::new();
    };
    let trimmed = res.stdout.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let rows: Vec<ServiceRow> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else if trimmed.starts_with('{') {
        serde_json::from_str::<ServiceRow>(trimmed)
            .map(|r| vec![r])
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    classify_third_party_services(&rows, usage_map, ram_map, Some(now))
}

/// Escanea Run/Run32, carpetas Startup, tareas programadas de logon y servicios de terceros.
pub fn scan_startup_items<F>(mut progress_cb: F) -> Vec<StartupItem>
where
    F: FnMut(u8, &str),
{
    progress_cb(15, "Escaneando entradas de inicio de Windows...");
    let usage_map = read_windows_app_usage_map();
    let ram_map = get_running_ram_by_exe();
    let now = now_epoch_f64();
    let mut items = Vec::new();

    let reg_sources = [
        (
            "HKCU_RUN",
            "Usuario",
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
        ),
        (
            "HKCU_RUN32",
            "Usuario",
            RegHive::HKCU,
            r"Software\Microsoft\Windows\CurrentVersion\WOW6432Node\Run",
        ),
        (
            "HKLM_RUN",
            "Sistema",
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        ),
        (
            "HKLM_RUN32",
            "Sistema",
            RegHive::HKLM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WOW6432Node\Run",
        ),
    ];

    for (loc_kind, scope, hive, sub) in reg_sources {
        let approved = read_approved_map(loc_kind);
        for val in read_reg_values(hive, sub) {
            let name = val.name.trim().to_string();
            let cmd = val.value_str.trim().to_string();
            if name.is_empty() || cmd.is_empty() {
                continue;
            }
            let enabled = approved
                .get(&name.to_ascii_lowercase())
                .copied()
                .unwrap_or(true);
            let ts = lookup_usage_ts(&usage_map, &name, &cmd, "");
            let exe_base = extract_exe_name(&cmd);
            let ram_mb = (ram_map
                .get(&exe_base)
                .or_else(|| ram_map.get(exe_base.strip_suffix(".exe").unwrap_or(&exe_base)))
                .copied()
                .unwrap_or(0.0)
                * 10.0)
                .round()
                / 10.0;
            let (rec, tone, reason, protected) =
                classify_startup_item(&name, &cmd, ts, ram_mb, "", scope, Some(now));
            items.push(StartupItem {
                item_id: format!("{loc_kind}:{name}"),
                name: name.clone(),
                command: cmd,
                location_kind: loc_kind.to_string(),
                scope: scope.to_string(),
                entry_name: name,
                enabled,
                last_used_ts: ts,
                ram_mb,
                publisher: String::new(),
                recommendation: rec.to_string(),
                rec_tone: tone.to_string(),
                reason,
                protected,
            });
        }
    }

    progress_cb(65, "Inspeccionando carpetas de Inicio...");
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let progdata = std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".into());
    let startup_dirs = [
        (
            "STARTUP_USER",
            "Usuario",
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup"),
        ),
        (
            "STARTUP_COMMON",
            "Sistema",
            PathBuf::from(progdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup"),
        ),
    ];

    for (loc_kind, scope, folder) in startup_dirs {
        let Ok(rd) = fs::read_dir(&folder) else {
            continue;
        };
        let approved = read_approved_map(loc_kind);
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&fname)
                .to_string();
            let cmd = p.to_string_lossy().to_string();
            let enabled = approved
                .get(&fname.to_ascii_lowercase())
                .copied()
                .unwrap_or(true);
            let ts = lookup_usage_ts(&usage_map, &name, &cmd, "");
            let ram_mb = (ram_map
                .get(&name.to_ascii_lowercase())
                .copied()
                .unwrap_or(0.0)
                * 10.0)
                .round()
                / 10.0;
            let (rec, tone, reason, protected) =
                classify_startup_item(&name, &cmd, ts, ram_mb, "", scope, Some(now));
            items.push(StartupItem {
                item_id: format!("{loc_kind}:{fname}"),
                name,
                command: cmd,
                location_kind: loc_kind.to_string(),
                scope: scope.to_string(),
                entry_name: fname,
                enabled,
                last_used_ts: ts,
                ram_mb,
                publisher: String::new(),
                recommendation: rec.to_string(),
                rec_tone: tone.to_string(),
                reason,
                protected,
            });
        }
    }

    progress_cb(75, "Consultando tareas programadas de inicio...");
    items.extend(scan_scheduled_logon_tasks(&usage_map, &ram_map, now));

    progress_cb(90, "Consultando servicios automáticos de terceros...");
    items.extend(scan_third_party_services(&usage_map, &ram_map, now));

    for item in &mut items {
        apply_enabled_state(item);
    }
    items.sort_by(|a, b| {
        recommendation_rank(&a.recommendation)
            .cmp(&recommendation_rank(&b.recommendation))
            .then_with(|| (!a.enabled).cmp(&(!b.enabled)))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
    progress_cb(
        100,
        &format!("{} entradas de inicio analizadas", items.len()),
    );
    items
}

/// Espera maxima de sc/schtasks/reg abiertos con UAC (terminan en menos de un segundo).
const ELEVATED_TOOL_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Argumentos de `sc.exe config <servicio> start= <modo>`: "start=" y el modo van separados.
pub fn sc_config_start_args<'a>(service: &'a str, mode: &'a str) -> [&'a str; 4] {
    ["config", service, "start=", mode]
}

/// Activa o desactiva un elemento de inicio (reversible) y actualiza su recomendacion.
pub fn set_startup_item_enabled(
    item: &mut StartupItem,
    enable: bool,
    engine: &SREPolicyEngine,
    backup_mgr: Option<&PreOpBackupManager>,
) -> (bool, String) {
    let result = apply_startup_toggle(item, enable, engine, backup_mgr);
    if result.0 {
        // La tabla no repite la sugerencia ya aplicada: lo desactivado pasa a "LISTO".
        refresh_startup_recommendation(item, None);
    }
    result
}

fn apply_startup_toggle(
    item: &mut StartupItem,
    enable: bool,
    engine: &SREPolicyEngine,
    backup_mgr: Option<&PreOpBackupManager>,
) -> (bool, String) {
    if !enable && item.protected {
        return (
            false,
            format!(
                "'{}' está protegida (seguridad/hardware/nube) y no debe desactivarse.",
                item.name
            ),
        );
    }

    if let Some(bm) = backup_mgr {
        let snap = serde_json::json!({
            "item_id": item.item_id,
            "name": item.name,
            "location_kind": item.location_kind,
            "previous_enabled": item.enabled,
            "new_enabled": enable,
        });
        let _ = bm.create_operation_snapshot("startup_toggle", &[snap]);
        bm.prune_operation_snapshots("startup_toggle", 20);
    }

    if item.location_kind == "SCHTASK" {
        let flag = if enable { "/enable" } else { "/disable" };
        let action_lbl = if enable { "reactivada" } else { "pausada" };
        let ok_direct = Command::new("schtasks.exe")
            .args(["/change", "/tn", &item.entry_name, flag])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok_direct
            || (!is_user_admin()
                && run_elevated_command_wait(
                    "schtasks.exe",
                    &format!(r#"/change /tn "{}" {flag}"#, item.entry_name),
                    ELEVATED_TOOL_WAIT,
                )
                .succeeded())
        {
            item.enabled = enable;
            let _ = engine.record_audit_event(
                "USER",
                "STARTUP_TOGGLE",
                &format!("Tarea '{}' {action_lbl}", item.name),
                0.0,
            );
            return (
                true,
                format!("Tarea '{}' {action_lbl} (100% reversible).", item.name),
            );
        }
        return (
            false,
            format!(
                "No se pudo cambiar la tarea '{}' (intenta con Administrador UAC).",
                item.name
            ),
        );
    }

    if item.location_kind == "SERVICE" {
        let mode_str = if enable { "auto" } else { "demand" };
        // sc.exe exige "start=" y el valor como argumentos separados: "start= auto" en un solo
        // argumento (Rust lo entrecomilla) fallaba siempre con el codigo 1639.
        let ok_direct = Command::new("sc.exe")
            .args(sc_config_start_args(&item.entry_name, mode_str))
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok_direct
            || (!is_user_admin()
                && run_elevated_command_wait(
                    "sc.exe",
                    &format!(r#"config "{}" start= {mode_str}"#, item.entry_name),
                    ELEVATED_TOOL_WAIT,
                )
                .succeeded())
        {
            item.enabled = enable;
            let _ = engine.record_audit_event(
                "USER",
                "STARTUP_TOGGLE",
                &format!("Servicio '{}' -> start={mode_str}", item.name),
                0.0,
            );
            return (
                true,
                format!(
                    "Servicio '{}' configurado en '{mode_str}' (100% reversible).",
                    item.name
                ),
            );
        }
        return (
            false,
            format!(
                "Permiso denegado modificando servicio '{}' (requiere Admin UAC).",
                item.name
            ),
        );
    }

    let Some((hive, sub)) = approved_spec(&item.location_kind) else {
        return (false, "Ubicación de inicio no soportada.".to_string());
    };
    let payload = startup_approved_payload(enable, None);
    let action_lbl = if enable { "reactivada" } else { "desactivada" };
    match set_reg_binary_value(hive, sub, &item.entry_name, &payload) {
        Ok(()) => {
            item.enabled = enable;
            let _ = engine.record_audit_event(
                "USER",
                "STARTUP_TOGGLE",
                &format!("'{}' {action_lbl}", item.name),
                0.0,
            );
            (
                true,
                format!("'{}' {action_lbl} (100% reversible).", item.name),
            )
        }
        Err(err) => {
            if err == "ACCESS_DENIED" && hive == RegHive::HKLM && !is_user_admin() {
                let hex_str: String = payload.iter().map(|b| format!("{b:02X}")).collect();
                let args = format!(
                    r#"add "HKLM\{sub}" /v "{}" /t REG_BINARY /d {hex_str} /f"#,
                    item.entry_name
                );
                if run_elevated_command_wait("reg.exe", &args, ELEVATED_TOOL_WAIT).succeeded() {
                    item.enabled = enable;
                    let _ = engine.record_audit_event(
                        "USER",
                        "STARTUP_TOGGLE",
                        &format!("'{}' {action_lbl} (Admin UAC)", item.name),
                        0.0,
                    );
                    return (
                        true,
                        format!(
                            "'{}' {action_lbl} con permisos de Administrador.",
                            item.name
                        ),
                    );
                }
            }
            (
                false,
                format!("Error actualizando inicio de '{}': {err}", item.name),
            )
        }
    }
}
