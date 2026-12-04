//! Estado real de unidades (TRIM / Defrag / Salud SSD) y espacio del sistema Windows.

use std::fs;

use serde::{Deserialize, Serialize};
use winopti_core::ps_runner::run_ps;
use winopti_win32::{
    is_user_admin, open_uri_or_tool, run_elevated_command, run_elevated_command_wait, ElevatedRun,
};

const PS_VOLUMES: &str = r#"
$vols = Get-Volume | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' }
$parts = Get-Partition | Where-Object { $_.DriveLetter }
$disks = Get-PhysicalDisk
$counters = @{}
foreach ($d in $disks) {
    try {
        $c = $d | Get-StorageReliabilityCounter -ErrorAction Stop
        $counters[$d.DeviceId] = $c
    } catch {}
}
$out = @()
foreach ($v in $vols) {
    $dl = [string]$v.DriveLetter
    $p = $parts | Where-Object { $_.DriveLetter -eq $dl } | Select-Object -First 1
    $disk = if ($p) { $disks | Where-Object { $_.DeviceId -eq [string]$p.DiskNumber } | Select-Object -First 1 } else { $null }
    $ctr = if ($disk -and $counters.ContainsKey($disk.DeviceId)) { $counters[$disk.DeviceId] } else { $null }
    $out += [PSCustomObject]@{
        letter = $dl
        label = [string]$v.FileSystemLabel
        fs = [string]$v.FileSystem
        size = [int64]$v.Size
        free = [int64]$v.SizeRemaining
        media = if ($disk) { [string]$disk.MediaType } else { 'Desconocido' }
        bus = if ($disk) { [string]$disk.BusType } else { '' }
        health = if ($disk) { [string]$disk.HealthStatus } else { [string]$v.HealthStatus }
        model = if ($disk) { [string]$disk.FriendlyName } else { '' }
        wear_pct = if ($ctr -and $null -ne $ctr.Wear) { [int]$ctr.Wear } else { -1 }
        temp_c = if ($ctr -and $null -ne $ctr.Temperature) { [int]$ctr.Temperature } else { -1 }
        power_on_hours = if ($ctr -and $null -ne $ctr.PowerOnHours) { [int]$ctr.PowerOnHours } else { -1 }
    }
}
if ($out.Count -eq 0) { '[]' } else { $out | ConvertTo-Json -Compress }
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeInfo {
    pub letter: String,
    pub label: String,
    pub fs: String,
    pub size: u64,
    pub free: u64,
    pub media: String,
    pub bus: String,
    pub health: String,
    pub model: String,
    pub wear_pct: i32,
    pub temp_c: i32,
    pub power_on_hours: i32,
}

impl Default for VolumeInfo {
    fn default() -> Self {
        Self {
            letter: String::new(),
            label: String::new(),
            fs: String::new(),
            size: 0,
            free: 0,
            media: "Desconocido".to_string(),
            bus: String::new(),
            health: "Desconocido".to_string(),
            model: String::new(),
            wear_pct: -1,
            temp_c: -1,
            power_on_hours: -1,
        }
    }
}

impl VolumeInfo {
    pub fn is_ssd(&self) -> bool {
        self.media.to_ascii_uppercase().contains("SSD")
            || self.bus.to_ascii_uppercase().contains("NVME")
    }

    pub fn used_pct(&self) -> f64 {
        if self.size == 0 {
            0.0
        } else {
            ((self.size.saturating_sub(self.free)) as f64 / self.size as f64) * 100.0
        }
    }

    pub fn optimization_label(&self) -> &'static str {
        if self.is_ssd() {
            "Optimizar TRIM (SSD)"
        } else if self.media.to_ascii_uppercase().contains("HDD") {
            "Desfragmentar (HDD)"
        } else {
            "Optimizar unidad"
        }
    }
}

pub fn parse_volumes(stdout: &str) -> Result<Vec<VolumeInfo>, String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<VolumeInfo>>(trimmed)
            .map_err(|e| format!("JSON invalido de volumenes: {e}"))
    } else if trimmed.starts_with('{') {
        let single: VolumeInfo = serde_json::from_str(trimmed)
            .map_err(|e| format!("JSON invalido de volumenes: {e}"))?;
        Ok(vec![single])
    } else {
        Err("Salida inesperada al leer unidades fijas".to_string())
    }
}

pub fn list_volumes() -> Result<Vec<VolumeInfo>, String> {
    let res = run_ps(PS_VOLUMES).map_err(|e| format!("Error consultando unidades: {e}"))?;
    if res.returncode != 0 {
        return Err(if res.stderr.trim().is_empty() {
            "Get-Volume devolvio error".to_string()
        } else {
            res.stderr.trim().chars().take(180).collect()
        });
    }
    parse_volumes(&res.stdout)
}

pub fn ssd_health_summary(volumes: &[VolumeInfo]) -> (usize, String) {
    let ssds: Vec<&VolumeInfo> = volumes.iter().filter(|v| v.is_ssd()).collect();
    if ssds.is_empty() {
        return (
            0,
            "No se detectaron SSD fijos con contadores de fiabilidad.".to_string(),
        );
    }
    let unhealthy: Vec<&str> = ssds
        .iter()
        .filter(|v| {
            !matches!(
                v.health.to_ascii_lowercase().as_str(),
                "healthy" | "ok" | "saludable" | ""
            )
        })
        .map(|v| v.letter.as_str())
        .collect();
    let worn: Vec<String> = ssds
        .iter()
        .filter(|v| v.wear_pct >= 80)
        .map(|v| format!("{}: ({}% desgaste)", v.letter, v.wear_pct))
        .collect();

    if !unhealthy.is_empty() || !worn.is_empty() {
        let mut alerts = Vec::new();
        if !unhealthy.is_empty() {
            alerts.push(format!("estado no saludable en {}", unhealthy.join(", ")));
        }
        if !worn.is_empty() {
            alerts.push(format!("desgaste elevado: {}", worn.join(", ")));
        }
        return (ssds.len(), format!("Atencion SSD: {}.", alerts.join("; ")));
    }
    (
        ssds.len(),
        format!(
            "{} SSD monitoreado(s): salud normal segun StorageReliabilityCounter.",
            ssds.len()
        ),
    )
}

pub fn optimize_volume_elevated(letter: &str, media: &str) -> (bool, String) {
    let ch = letter
        .trim()
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic());
    let Some(dl) = ch else {
        return (false, "Letra de unidad invalida.".to_string());
    };
    let dl_up = dl.to_ascii_uppercase();
    let is_ssd =
        media.to_ascii_uppercase().contains("SSD") || media.to_ascii_uppercase().contains("NVME");
    let flag = if is_ssd { "/L" } else { "/O" };
    let args = format!("{dl_up}: {flag} /U /V");
    let ok = run_elevated_command("defrag.exe", &args);
    if ok {
        let mode = if is_ssd { "reTRIM SSD" } else { "optimizacion" };
        (true, format!("Lanzado {mode} en unidad {dl_up}: (UAC)."))
    } else {
        (false, "Operacion cancelada en solicitud UAC.".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceItem {
    pub id: String,
    pub title: String,
    pub size_bytes: u64,
    pub detail: String,
    pub action_label: String,
    pub action_supported: bool,
}

fn root_file_size(name: &str) -> u64 {
    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let p = format!("{sys_drive}\\{name}");
    fs::metadata(&p).map(|m| m.len()).unwrap_or(0)
}

pub fn system_space_items() -> Vec<SpaceItem> {
    let hib = root_file_size("hiberfil.sys");
    let page = root_file_size("pagefile.sys");
    let mut items = Vec::new();
    if hib > 0 {
        items.push(SpaceItem {
            id: "hiber_off".to_string(),
            title: "Archivo de hibernacion (hiberfil.sys)".to_string(),
            size_bytes: hib,
            detail: "Permite hibernar y el Inicio rapido. Desactivarlo libera este espacio, pero ya no podras hibernar y el arranque en frio puede tardar unos segundos mas. Se puede reactivar.".to_string(),
            action_label: "Desactivar hibernacion (UAC)".to_string(),
            action_supported: true,
        });
    } else {
        items.push(SpaceItem {
            id: "hiber_on".to_string(),
            title: "Hibernacion desactivada".to_string(),
            size_bytes: 0,
            detail:
                "La hibernacion y el Inicio rapido estan apagados. Reactivalos si quieres hibernar."
                    .to_string(),
            action_label: "Reactivar hibernacion (UAC)".to_string(),
            action_supported: true,
        });
    }
    items.push(SpaceItem {
        id: "winsxs".to_string(),
        title: "Componentes viejos de actualizaciones de Windows (WinSxS)".to_string(),
        size_bytes: 0,
        detail: "Windows guarda versiones anteriores de sus componentes tras cada actualizacion. Limpiarlas libera espacio y no afecta nada (solo impide desinstalar actualizaciones ya instaladas).".to_string(),
        action_label: "Limpiar componentes (UAC)".to_string(),
        action_supported: true,
    });
    items.push(SpaceItem {
        id: "restore".to_string(),
        title: "Puntos de restauracion".to_string(),
        size_bytes: 0,
        detail: "Abre 'Proteccion del sistema' de Windows: en Configurar puedes ajustar cuanto espacio usan. WinOptiAI no manipula instantaneas de volumen directamente.".to_string(),
        action_label: "Abrir Proteccion del sistema".to_string(),
        action_supported: true,
    });
    if page > 0 {
        items.push(SpaceItem {
            id: "pagefile".to_string(),
            title: "Memoria virtual (pagefile.sys)".to_string(),
            size_bytes: page,
            detail: "Windows lo agranda cuando falta RAM. No conviene borrarlo: si ya no lo necesita, se reduce solo al reiniciar.".to_string(),
            action_label: String::new(),
            action_supported: false,
        });
    }
    items
}

pub fn run_space_action(item_id: &str) -> (bool, String) {
    match item_id {
        "winsxs" => {
            let ok =
                run_elevated_command("dism.exe", "/Online /Cleanup-Image /StartComponentCleanup");
            if ok {
                (
                    true,
                    "Limpieza de componentes WinSxS iniciada con UAC (puede tardar varios minutos)."
                        .to_string(),
                )
            } else {
                (false, "Operacion cancelada (UAC).".to_string())
            }
        }
        "restore" => {
            let ok = open_uri_or_tool("SystemPropertiesProtection.exe");
            if ok {
                (
                    true,
                    "Se abrio 'Proteccion del sistema': pulsa Configurar para ajustar el espacio."
                        .to_string(),
                )
            } else {
                (
                    false,
                    "No se pudo abrir 'Proteccion del sistema'.".to_string(),
                )
            }
        }
        "hiber_off" => hibernation_result(
            run_elevated_command_wait("powercfg.exe", "/hibernate off", POWERCFG_WAIT),
            false,
        ),
        "hiber_on" => hibernation_result(
            run_elevated_command_wait("powercfg.exe", "/hibernate on", POWERCFG_WAIT),
            true,
        ),
        _ => (false, "Elemento solo informativo.".to_string()),
    }
}

/// Espera maxima de `powercfg /hibernate` abierto con UAC (termina en un par de segundos).
const POWERCFG_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Mensaje honesto de `powercfg /hibernate on|off` segun su codigo de salida real.
pub fn hibernation_result(outcome: ElevatedRun, enable: bool) -> (bool, String) {
    match outcome {
        ElevatedRun::NotStarted => (false, "Operacion cancelada (UAC).".to_string()),
        ElevatedRun::Exited(0) if enable => (
            true,
            "Hibernacion reactivada: Windows volvio a crear hiberfil.sys.".to_string(),
        ),
        ElevatedRun::Exited(0) => (
            true,
            "Hibernacion desactivada: Windows borro hiberfil.sys y libero ese espacio.".to_string(),
        ),
        ElevatedRun::Exited(code) => (
            false,
            format!("Windows no pudo cambiar la hibernacion (powercfg termino con codigo {code})."),
        ),
        ElevatedRun::StillRunning => (
            false,
            "powercfg sigue trabajando: revisa de nuevo en unos segundos.".to_string(),
        ),
    }
}

pub fn admin_hint() -> &'static str {
    if is_user_admin() {
        ""
    } else {
        "Algunas lecturas (desgaste/temperatura NVMe/SSD) requieren permisos de Administrador."
    }
}
