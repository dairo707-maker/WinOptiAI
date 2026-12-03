//! Consulta de controladores y firmware opcionales via Windows Update Agent (WUA).

use serde::{Deserialize, Serialize};
use winopti_core::ps_runner::run_ps;
use winopti_win32::open_uri_or_tool;

pub const OPTIONAL_UPDATES_URI: &str = "ms-settings:windowsupdate-optionalupdates";

const PS_DRIVER_SEARCH: &str = r#"
$ErrorActionPreference = 'Stop'
$session = New-Object -ComObject Microsoft.Update.Session
$searcher = $session.CreateUpdateSearcher()
$res = $searcher.Search("IsInstalled=0 and Type='Driver' and IsHidden=0")
$items = @()
foreach ($u in $res.Updates) {
    $dateStr = ''
    try { $dateStr = $u.DriverVerDate.ToString('yyyy-MM-dd') } catch {}
    $items += [PSCustomObject]@{
        title = [string]$u.Title
        driver_class = [string]$u.DriverClass
        date = $dateStr
        maker = [string]$u.DriverManufacturer
        size_bytes = [int64]$u.MaxDownloadSize
    }
}
if ($items.Count -eq 0) { '[]' } else { $items | ConvertTo-Json -Compress }
"#;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriverUpdate {
    pub title: String,
    pub driver_class: String,
    pub date: String,
    pub maker: String,
    pub size_bytes: u64,
}

impl DriverUpdate {
    pub fn is_firmware(&self) -> bool {
        let text = format!("{} {}", self.driver_class, self.title).to_ascii_lowercase();
        ["firmware", "bios", "uefi", "system firmware"]
            .iter()
            .any(|k| text.contains(k))
    }

    pub fn kind(&self) -> &'static str {
        if self.is_firmware() {
            "BIOS / Firmware"
        } else {
            "Controlador"
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriverCheckResult {
    pub ok: bool,
    pub status_text: String,
    pub items: Vec<DriverUpdate>,
}

/// Parsea el JSON emitido por WUA (`ConvertTo-Json`, puede ser objeto unico o arreglo).
pub fn parse_driver_search(stdout: &str) -> Result<Vec<DriverUpdate>, String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<DriverUpdate>>(trimmed)
            .map_err(|e| format!("JSON invalido de WUA: {e}"))
    } else if trimmed.starts_with('{') {
        let single: DriverUpdate =
            serde_json::from_str(trimmed).map_err(|e| format!("JSON invalido de WUA: {e}"))?;
        Ok(vec![single])
    } else {
        Err("Respuesta inesperada del servicio Windows Update".to_string())
    }
}

pub fn summarize_driver_updates(items: &[DriverUpdate]) -> (usize, usize, String) {
    let firmware = items.iter().filter(|x| x.is_firmware()).count();
    let drivers = items.len().saturating_sub(firmware);
    let msg = if items.is_empty() {
        "Windows Update no reporta controladores ni firmware opcionales pendientes.".to_string()
    } else {
        let mut parts = Vec::new();
        if firmware > 0 {
            parts.push(format!("{firmware} firmware/BIOS"));
        }
        if drivers > 0 {
            parts.push(format!("{drivers} controlador(es)"));
        }
        format!(
            "Pendiente en Actualizaciones opcionales: {}.",
            parts.join(" y ")
        )
    };
    (firmware, drivers, msg)
}

pub fn check_pending_driver_updates() -> DriverCheckResult {
    match run_ps(PS_DRIVER_SEARCH) {
        Ok(res) if res.returncode == 0 => match parse_driver_search(&res.stdout) {
            Ok(items) => {
                let (_, _, summary) = summarize_driver_updates(&items);
                DriverCheckResult {
                    ok: true,
                    status_text: summary,
                    items,
                }
            }
            Err(err) => DriverCheckResult {
                ok: false,
                status_text: err,
                items: Vec::new(),
            },
        },
        Ok(res) => DriverCheckResult {
            ok: false,
            status_text: if res.stderr.trim().is_empty() {
                "Windows Update no respondio a la consulta de controladores.".to_string()
            } else {
                res.stderr.trim().chars().take(180).collect()
            },
            items: Vec::new(),
        },
        Err(err) => DriverCheckResult {
            ok: false,
            status_text: format!("Error ejecutando consulta WUA: {err}"),
            items: Vec::new(),
        },
    }
}

pub fn open_optional_updates_settings() -> bool {
    open_uri_or_tool(OPTIONAL_UPDATES_URI)
}
