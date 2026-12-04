//! Auditoria completa de Hardware, BIOS/UEFI, Seguridad TPM/HVCI, S.M.A.R.T. y eventos 14 dias.

use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use sysinfo::System;
use winopti_core::ps_runner::run_ps;
use winopti_core::sre_policy::{recommended_ram_threshold_gb, SREPolicyEngine};

use winopti_win32::{
    get_memory_snapshot, open_uri_or_tool, read_reg_values, run_elevated_command,
    run_elevated_command_wait, ElevatedRun, RegHive,
};

use crate::drives::optimize_volume_elevated;
use crate::thermal_controller::{
    apply_thermal_profile, get_active_power_status, ActivePowerStatus,
};

pub const SERVICING_ACTIONS: &[&str] = &["run_sfc_dism", "run_winsxs_cleanup"];
const POWER_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Power";

/// Valor actual de `HiberbootEnabled` (inicio rapido); `None` si Windows no deja leerlo.
pub fn read_hiberboot_enabled() -> Option<u32> {
    read_reg_values(RegHive::HKLM, POWER_KEY)
        .into_iter()
        .find(|v| v.name.eq_ignore_ascii_case("HiberbootEnabled"))
        .and_then(|v| v.value_str.trim().parse().ok())
}

/// Veredicto de "Desactivar inicio rapido": solo se da por hecho si el Registro lo confirma.
pub fn fast_startup_result(outcome: ElevatedRun, hiberboot_now: Option<u32>) -> (bool, String) {
    match outcome {
        ElevatedRun::NotStarted => (false, "Operacion cancelada en solicitud UAC.".to_string()),
        _ if hiberboot_now == Some(0) => (
            true,
            "Inicio rapido desactivado (aplica en el proximo apagado).".to_string(),
        ),
        ElevatedRun::Exited(0) => (
            false,
            "Windows no confirmo el cambio del inicio rapido; revisalo en Opciones de energia."
                .to_string(),
        ),
        ElevatedRun::Exited(code) => (
            false,
            format!("reg.exe no pudo desactivar el inicio rapido (codigo {code})."),
        ),
        ElevatedRun::StillRunning => (
            false,
            "El cambio del inicio rapido sigue en proceso; vuelve a auditar en un momento."
                .to_string(),
        ),
    }
}

/// Veredicto de "Reiniciar a UEFI/BIOS" segun el codigo real de `shutdown.exe /r /fw`.
pub fn uefi_restart_result(outcome: ElevatedRun) -> (bool, String) {
    match outcome {
        ElevatedRun::Exited(0) => (
            true,
            "Reinicio a configuracion UEFI/BIOS programado en 5 segundos.".to_string(),
        ),
        ElevatedRun::NotStarted => (
            false,
            "Reinicio a UEFI cancelado en solicitud UAC.".to_string(),
        ),
        ElevatedRun::Exited(code) => (
            false,
            format!(
                "Windows no programo el reinicio a UEFI (codigo {code}); este equipo puede no admitir el arranque directo al firmware."
            ),
        ),
        ElevatedRun::StillRunning => (
            true,
            "Reinicio a UEFI solicitado; Windows aun lo esta procesando.".to_string(),
        ),
    }
}
pub const SERVICING_PROCESS_NAMES: &[&str] = &["dism.exe", "dismhost.exe", "sfc.exe"];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuEntry {
    pub name: String,
    pub driver: String,
    pub driver_date: String,
    pub vram_mb: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskHealthEntry {
    pub name: String,
    pub media: String,
    pub bus: String,
    pub health: String,
    pub size_gb: i64,
    pub temp_c: i32,
    pub wear_pct: i32,
    pub read_errors: i64,
    pub write_errors: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecommendation {
    pub id: String,
    pub severity: String, // "critical" | "warning" | "info" | "ok"
    pub category: String, // "Térmica" | "BIOS" | "GPU" | "Disco" | "Seguridad" | "Sistema"
    pub title: String,
    pub detail: String,
    pub action_label: String,
    pub action_id: String,
    pub impact: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HardwareAuditReport {
    pub machine_manufacturer: String,
    pub machine_model: String,
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_release_date: String,
    pub bios_age_years: Option<f64>,
    pub tpm_present: bool,
    pub tpm_ready: bool,
    /// `false` si Windows no dejo leer el TPM (Get-Tpm exige administrador): se muestra
    /// "Requiere admin" en vez de un "NO" falso.
    #[serde(default)]
    pub tpm_checked: bool,
    pub bitlocker_active: bool,
    /// `false` si no se pudo leer el estado de BitLocker de C:.
    #[serde(default)]
    pub bitlocker_checked: bool,
    pub secure_boot_enabled: Option<bool>,
    pub hvci_enabled: Option<bool>,
    pub fast_startup_enabled: Option<bool>,
    pub cpu_name: String,
    pub cpu_vendor: String,
    pub cpu_cores: u32,
    pub cpu_logical: u32,
    pub ram_total_gb: f64,
    pub ram_slots_used: u32,
    pub ram_slots_total: u32,
    pub gpus: Vec<GpuEntry>,
    pub disks: Vec<DiskHealthEntry>,
    pub boot_drive_type: String,
    pub smart_unhealthy_disks: Vec<String>,
    pub whea_hardware_errors_14d: i64,
    pub disk_errors_14d: i64,
    pub bugcheck_count_14d: i64,
    pub battery_health_pct: Option<f64>,
    pub active_power_scheme: String,
    pub recommendations: Vec<AuditRecommendation>,
    pub raw_error: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawAuditPayload {
    machine_mfg: String,
    machine_model: String,
    bios_vendor: String,
    bios_version: String,
    bios_date: String,
    cpu_name: String,
    cpu_cores: u32,
    cpu_logical: u32,
    ram_slots_used: u32,
    ram_slots_total: u32,
    gpus: Vec<GpuEntry>,
    disks: Vec<DiskHealthEntry>,
    whea_14d: i64,
    disk_err_14d: i64,
    bugcheck_14d: i64,
    hvci: Option<i64>,
    fast_boot: Option<i64>,
    tpm_present: Option<bool>,
    tpm_ready: Option<bool>,
    bitlocker_c: Option<i64>,
    bat_design: Option<f64>,
    bat_full: Option<f64>,
    secure_boot: Option<bool>,
}

const PS_HARDWARE_AUDIT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cs = Get-CimInstance Win32_ComputerSystem
$bios = Get-CimInstance Win32_BIOS
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$memSlots = Get-CimInstance Win32_PhysicalMemory
$memArray = Get-CimInstance Win32_PhysicalMemoryArray | Select-Object -First 1

$gpus = @()
foreach ($g in (Get-CimInstance Win32_VideoController)) {
    $gpus += [PSCustomObject]@{
        name = [string]$g.Name
        driver = [string]$g.DriverVersion
        driver_date = if ($g.DriverDate) { $g.DriverDate.ToString('yyyy-MM-dd') } else { '' }
        vram_mb = if ($g.AdapterRAM) { [math]::Round($g.AdapterRAM / 1MB) } else { 0 }
    }
}

$disks = @()
foreach ($d in (Get-PhysicalDisk)) {
    $rel = $d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
    $disks += [PSCustomObject]@{
        name = [string]$d.FriendlyName
        media = [string]$d.MediaType
        bus = [string]$d.BusType
        health = [string]$d.HealthStatus
        size_gb = [math]::Round($d.Size / 1GB)
        temp_c = if ($rel -and $null -ne $rel.Temperature) { [int]$rel.Temperature } else { -1 }
        wear_pct = if ($rel -and $null -ne $rel.Wear) { [int]$rel.Wear } else { -1 }
        read_errors = if ($rel -and $null -ne $rel.ReadErrorsUncorrected) { [int64]$rel.ReadErrorsUncorrected } else { 0 }
        write_errors = if ($rel -and $null -ne $rel.WriteErrorsUncorrected) { [int64]$rel.WriteErrorsUncorrected } else { 0 }
    }
}

$since = (Get-Date).AddDays(-14)
$whea = (Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='Microsoft-Windows-WHEA-Logger'; StartTime=$since} -ErrorAction SilentlyContinue | Measure-Object).Count
$diskErr = (Get-WinEvent -FilterHashtable @{LogName='System'; ProviderName='disk'; Level=2; StartTime=$since} -ErrorAction SilentlyContinue | Measure-Object).Count
$bugchecks = (Get-WinEvent -FilterHashtable @{LogName='System'; Id=1001; ProviderName='Microsoft-Windows-WER-SystemErrorReporting'; StartTime=$since} -ErrorAction SilentlyContinue | Measure-Object).Count

$hvci = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity' -Name 'Enabled' -ErrorAction SilentlyContinue).Enabled
$fastBoot = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' -Name 'HiberbootEnabled' -ErrorAction SilentlyContinue).HiberbootEnabled
$tpm = Get-Tpm -ErrorAction SilentlyContinue
$bitlocker = (Get-BitLockerVolume -MountPoint 'C:' -ErrorAction SilentlyContinue).ProtectionStatus
if ($null -eq $bitlocker) {
    # Sin administrador: propiedad del Explorador (1 = protegido; 2 a 5 = sin proteccion activa).
    try {
        $blv = (New-Object -ComObject Shell.Application).NameSpace('C:').Self.ExtendedProperty('System.Volume.BitLockerProtection')
        if ($null -ne $blv) { $bitlocker = if ([int]$blv -eq 1) { 1 } else { 0 } }
    } catch {}
}
$bat = Get-CimInstance -Namespace root\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1
$batStatic = Get-CimInstance -Namespace root\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1

$biosDateStr = ''
if ($bios -and $bios.ReleaseDate) {
    $biosDateStr = $bios.ReleaseDate.ToString('yyyy-MM-dd')
}

$secureBoot = $null
try { $secureBoot = Confirm-SecureBootUEFI } catch {}

[PSCustomObject]@{
    machine_mfg = [string]$cs.Manufacturer
    machine_model = [string]$cs.Model
    bios_vendor = [string]$bios.Manufacturer
    bios_version = [string]$bios.SMBIOSBIOSVersion
    bios_date = $biosDateStr
    cpu_name = [string]$cpu.Name
    cpu_cores = [int]$cpu.NumberOfCores
    cpu_logical = [int]$cpu.NumberOfLogicalProcessors
    ram_slots_used = ($memSlots | Measure-Object).Count
    ram_slots_total = if ($memArray) { [int]$memArray.MemoryDevices } else { 0 }
    gpus = $gpus
    disks = $disks
    whea_14d = [int]$whea
    disk_err_14d = [int]$diskErr
    bugcheck_14d = [int]$bugchecks
    hvci = $hvci
    fast_boot = $fastBoot
    tpm_present = if ($tpm) { [bool]$tpm.TpmPresent } else { $null }
    tpm_ready = if ($tpm) { [bool]$tpm.TpmReady } else { $null }
    bitlocker_c = if ($null -ne $bitlocker) { [int]$bitlocker } else { $null }
    bat_design = if ($batStatic) { [double]$batStatic.DesignedCapacity } else { $null }
    bat_full = if ($bat) { [double]$bat.FullChargedCapacity } else { $null }
    secure_boot = $secureBoot
} | ConvertTo-Json -Depth 4 -Compress
"#;

pub fn is_servicing_running(process_names: &[String]) -> Option<String> {
    for name in process_names {
        let lower = name.trim().to_ascii_lowercase();
        if SERVICING_PROCESS_NAMES.iter().any(|&p| p == lower) {
            return Some(lower);
        }
    }
    None
}

pub fn live_servicing_running() -> Option<String> {
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let names: Vec<String> = sys
        .processes()
        .values()
        .map(|p| p.name().to_string_lossy().to_string())
        .collect();
    is_servicing_running(&names)
}

pub fn detect_cpu_vendor(cpu_name: &str) -> String {
    let low = cpu_name.to_ascii_lowercase();
    if low.contains("amd") || low.contains("ryzen") || low.contains("epyc") {
        "AMD".to_string()
    } else if low.contains("intel") || low.contains("core") || low.contains("xeon") {
        "Intel".to_string()
    } else if low.contains("arm") || low.contains("snapdragon") || low.contains("qualcomm") {
        "ARM".to_string()
    } else {
        String::new()
    }
}

pub fn detect_gpu_vendor(gpus: &[GpuEntry]) -> String {
    let joined = gpus
        .iter()
        .map(|g| g.name.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.contains("nvidia") || joined.contains("geforce") || joined.contains("rtx") {
        "NVIDIA".to_string()
    } else if joined.contains("amd") || joined.contains("radeon") {
        "AMD".to_string()
    } else if joined.contains("intel") || joined.contains("iris") || joined.contains("arc") {
        "Intel".to_string()
    } else {
        String::new()
    }
}

fn bios_age_years(bios_date: &str) -> Option<f64> {
    let d = NaiveDate::parse_from_str(bios_date.trim(), "%Y-%m-%d").ok()?;
    let today = Utc::now().date_naive();
    let days = (today - d).num_days().max(0) as f64;
    Some(((days / 365.25) * 10.0).round() / 10.0)
}

fn parse_intel_driver_major(driver: &str) -> Option<u32> {
    let trimmed = driver.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.split('.').next()?.parse::<u32>().ok()
}

pub fn parse_hardware_audit_json(
    stdout: &str,
    ram_total_gb: f64,
    power_status: &ActivePowerStatus,
) -> Result<HardwareAuditReport, String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err("Salida vacia de auditoria WMI/CIM".to_string());
    }
    let payload: RawAuditPayload = serde_json::from_str(trimmed)
        .map_err(|e| format!("JSON invalido de auditoria hardware: {e}"))?;

    let boot_drive_type = payload
        .disks
        .iter()
        .find(|d| d.size_gb > 0)
        .map(|d| {
            if !d.bus.trim().is_empty() && !d.media.trim().is_empty() {
                format!("{} ({})", d.media, d.bus)
            } else {
                d.media.clone()
            }
        })
        .unwrap_or_else(|| "Desconocido".to_string());

    let smart_unhealthy_disks = payload
        .disks
        .iter()
        .filter(|d| {
            !matches!(
                d.health.to_ascii_lowercase().as_str(),
                "healthy" | "ok" | "saludable" | ""
            )
        })
        .map(|d| d.name.clone())
        .collect();

    let battery_health_pct = match (payload.bat_design, payload.bat_full) {
        (Some(d), Some(f)) if d > 0.0 && f > 0.0 => {
            Some((((f / d) * 100.0).clamp(0.0, 100.0) * 10.0).round() / 10.0)
        }
        _ => None,
    };

    let mut report = HardwareAuditReport {
        machine_manufacturer: payload.machine_mfg.trim().to_string(),
        machine_model: payload.machine_model.trim().to_string(),
        bios_vendor: payload.bios_vendor.trim().to_string(),
        bios_version: payload.bios_version.trim().to_string(),
        bios_release_date: payload.bios_date.trim().to_string(),
        bios_age_years: bios_age_years(&payload.bios_date),
        tpm_present: payload.tpm_present.unwrap_or(false),
        tpm_ready: payload.tpm_ready.unwrap_or(false),
        tpm_checked: payload.tpm_present.is_some(),
        bitlocker_active: payload.bitlocker_c == Some(1),
        bitlocker_checked: payload.bitlocker_c.is_some(),
        secure_boot_enabled: payload.secure_boot,
        hvci_enabled: payload.hvci.map(|v| v == 1),
        fast_startup_enabled: payload.fast_boot.map(|v| v == 1),
        cpu_name: payload.cpu_name.trim().to_string(),
        cpu_vendor: detect_cpu_vendor(&payload.cpu_name),
        cpu_cores: payload.cpu_cores,
        cpu_logical: payload.cpu_logical,
        ram_total_gb,
        ram_slots_used: payload.ram_slots_used,
        ram_slots_total: payload.ram_slots_total,
        gpus: payload.gpus,
        disks: payload.disks,
        boot_drive_type,
        smart_unhealthy_disks,
        whea_hardware_errors_14d: payload.whea_14d,
        disk_errors_14d: payload.disk_err_14d,
        bugcheck_count_14d: payload.bugcheck_14d,
        battery_health_pct,
        active_power_scheme: power_status.active_scheme_name.clone(),
        recommendations: Vec::new(),
        raw_error: String::new(),
    };

    build_recommendations(&mut report, power_status);
    Ok(report)
}

fn build_recommendations(report: &mut HardwareAuditReport, power: &ActivePowerStatus) {
    let mut recs = Vec::new();
    let mfg_low = report.machine_manufacturer.to_ascii_lowercase();

    // 1. Perfil termico y EPP
    if power.epp_ac.unwrap_or(100) < 25 || power.boost_ac == Some(2) {
        recs.push(AuditRecommendation {
            id: "thermal_aggressive".to_string(),
            severity: "warning".to_string(),
            category: "Termica".to_string(),
            title: "Plan de energia muy agresivo en CA".to_string(),
            detail: format!(
                "El esquema activo ({}) empuja Turbo agresivo / EPP bajo, elevando temperatura del chasis.",
                report.active_power_scheme
            ),
            action_label: "Aplicar Frio / Silencioso".to_string(),
            action_id: "apply_cool_profile".to_string(),
            impact: "Reduce ~10-18 C y ruido de ventilador".to_string(),
        });
    }

    // 2. Salud S.M.A.R.T. / Temperatura / Desgaste SSD
    if !report.smart_unhealthy_disks.is_empty() {
        recs.push(AuditRecommendation {
            id: "disk_unhealthy".to_string(),
            severity: "critical".to_string(),
            category: "Disco".to_string(),
            title: "Disco con alerta S.M.A.R.T.".to_string(),
            detail: format!(
                "Se reporta estado no saludable en: {}. Respalda tus datos de inmediato.",
                report.smart_unhealthy_disks.join(", ")
            ),
            action_label: "Ejecutar CHKDSK C: /scan".to_string(),
            action_id: "run_chkdsk_scan".to_string(),
            impact: "Verifica integridad de sectores NTFS".to_string(),
        });
    }
    for d in &report.disks {
        if d.temp_c >= 65 {
            recs.push(AuditRecommendation {
                id: format!("disk_hot_{}", d.name),
                severity: "warning".to_string(),
                category: "Disco".to_string(),
                title: format!("SSD caliente ({} C): {}", d.temp_c, d.name),
                detail: "Temperatura de unidad por encima de 65 C sostenidos reduce vida util."
                    .to_string(),
                action_label: "Aplicar Frio / Silencioso".to_string(),
                action_id: "apply_cool_profile".to_string(),
                impact: "Baja carga termica interna".to_string(),
            });
        }
        if d.wear_pct >= 80 {
            recs.push(AuditRecommendation {
                id: format!("disk_wear_{}", d.name),
                severity: "warning".to_string(),
                category: "Disco".to_string(),
                title: format!("Desgaste SSD elevado ({}%): {}", d.wear_pct, d.name),
                detail: "La celda NAND ha superado el 80% de vida estimada.".to_string(),
                action_label: "Optimizar TRIM en C:".to_string(),
                action_id: "optimize_trim".to_string(),
                impact: "Mantiene bloques libres eficientes".to_string(),
            });
        }
    }

    // 3. Eventos criticos 14 dias
    if report.whea_hardware_errors_14d > 0 || report.bugcheck_count_14d > 0 {
        recs.push(AuditRecommendation {
            id: "system_errors_14d".to_string(),
            severity: "critical".to_string(),
            category: "Sistema".to_string(),
            title: format!(
                "Errores criticos recientes (14d): {} WHEA, {} BSOD",
                report.whea_hardware_errors_14d, report.bugcheck_count_14d
            ),
            detail: "Windows registro fallos de hardware o reinicios inesperados en los ultimos 14 dias."
                .to_string(),
            action_label: "Reparar imagen (DISM + SFC)".to_string(),
            action_id: "run_sfc_dism".to_string(),
            impact: "Restaura archivos protegidos de Windows".to_string(),
        });
    }
    if report.disk_errors_14d > 0 {
        recs.push(AuditRecommendation {
            id: "disk_events_14d".to_string(),
            severity: "warning".to_string(),
            category: "Disco".to_string(),
            title: format!(
                "{} errores de disco registrados en 14 dias",
                report.disk_errors_14d
            ),
            detail: "El Visor de eventos reporto reintentos de lectura/escritura en disco."
                .to_string(),
            action_label: "Ejecutar CHKDSK C: /scan".to_string(),
            action_id: "run_chkdsk_scan".to_string(),
            impact: "Diagnostico en linea sin reiniciar".to_string(),
        });
    }

    // 4. GPU drivers
    for g in &report.gpus {
        let low = g.name.to_ascii_lowercase();
        if low.contains("intel") {
            if let Some(major) = parse_intel_driver_major(&g.driver) {
                if major > 0 && major < 32 {
                    recs.push(AuditRecommendation {
                        id: "intel_gpu_old".to_string(),
                        severity: "info".to_string(),
                        category: "GPU".to_string(),
                        title: format!("Driver Intel GPU ({}) anterior a rama 32.x", g.driver),
                        detail: format!("Adaptador {} con version {}.", g.name, g.driver),
                        action_label: "Actualizar Intel GPU".to_string(),
                        action_id: "update_intel_gpu".to_string(),
                        impact: "Mejora estabilidad grafica y OpenCL/DX12".to_string(),
                    });
                }
            }
        }
    }

    // 5. BIOS age & OEM updater
    if let Some(age) = report.bios_age_years {
        if age >= 2.0 {
            let (oem_label, oem_action) = if mfg_low.contains("lenovo") {
                ("Abrir Lenovo Vantage / Soporte", "launch_lenovo_vantage")
            } else if mfg_low.contains("dell") {
                ("Abrir Soporte Dell", "launch_dell_command")
            } else if mfg_low.contains("hp") || mfg_low.contains("hewlett") {
                ("Abrir Soporte HP", "launch_hp_support")
            } else if mfg_low.contains("asus") {
                ("Abrir Soporte ASUS", "launch_asus_myasus")
            } else {
                ("Abrir Windows Update", "open_windows_update")
            };
            recs.push(AuditRecommendation {
                id: "bios_old".to_string(),
                severity: "info".to_string(),
                category: "BIOS".to_string(),
                title: format!("BIOS/UEFI con {:.1} anios ({})", age, report.bios_version),
                detail: format!(
                    "Fecha BIOS: {}. Verifica parches AGESA/Microcode y seguridad del fabricante.",
                    report.bios_release_date
                ),
                action_label: oem_label.to_string(),
                action_id: oem_action.to_string(),
                impact: "Parches de seguridad y curvas termicas".to_string(),
            });
        }
    }

    // 6. Fast Startup y Seguridad HVCI/TPM
    if report.fast_startup_enabled == Some(true) {
        recs.push(AuditRecommendation {
            id: "fast_startup_on".to_string(),
            severity: "info".to_string(),
            category: "Sistema".to_string(),
            title: "Inicio rapido (Fast Startup) activo".to_string(),
            detail: "Guarda estado del kernel al apagar; desactivarlo garantiza reinicios limpios tras actualizar drivers."
                .to_string(),
            action_label: "Desactivar Inicio rapido (UAC)".to_string(),
            action_id: "disable_fast_startup".to_string(),
            impact: "Arranque en frio limpio y menos bloqueo dual-boot".to_string(),
        });
    }
    if report.hvci_enabled == Some(false) {
        recs.push(AuditRecommendation {
            id: "hvci_off".to_string(),
            severity: "info".to_string(),
            category: "Seguridad".to_string(),
            title: "Integridad de memoria (HVCI) desactivada".to_string(),
            detail: "Aumenta ligeramente rendimiento en hardware antiguo pero reduce proteccion de drivers de kernel."
                .to_string(),
            action_label: "Abrir Seguridad / Windows Update".to_string(),
            action_id: "open_windows_update".to_string(),
            impact: "Proteccion contra controladores vulnerables".to_string(),
        });
    }

    // 7. RAM frente a umbral dinamico SRE
    let thresh = recommended_ram_threshold_gb();
    if report.ram_total_gb > 0.5 && report.ram_total_gb <= 8.5 {
        recs.push(AuditRecommendation {
            id: "ram_upgrade_hint".to_string(),
            severity: "info".to_string(),
            category: "Sistema".to_string(),
            title: format!("RAM total limitada ({:.1} GB)", report.ram_total_gb),
            detail: format!(
                "Slots usados {}/{}. Umbral preventivo SRE recomendado: {:.1} GB libres.",
                report.ram_slots_used, report.ram_slots_total, thresh
            ),
            action_label: "Abrir opciones de energia".to_string(),
            action_id: "open_power_settings".to_string(),
            impact: "Reduce paginacion en disco".to_string(),
        });
    }

    // 8. Bateria degradada
    if let Some(pct) = report.battery_health_pct {
        if pct < 75.0 {
            recs.push(AuditRecommendation {
                id: "battery_wear".to_string(),
                severity: "warning".to_string(),
                category: "Termica".to_string(),
                title: format!("Salud de bateria al {pct:.1}%"),
                detail: "Capacidad de carga completa por debajo del 75% de diseno original."
                    .to_string(),
                action_label: "Abrir bateria y energia".to_string(),
                action_id: "open_power_settings".to_string(),
                impact: "Ajusta ahorro energetico en DC".to_string(),
            });
        }
    }

    let _ = Utc::now().year();
    if recs.is_empty() {
        recs.push(AuditRecommendation {
            id: "hardware_healthy".to_string(),
            severity: "ok".to_string(),
            category: "Sistema".to_string(),
            title: "Hardware, BIOS y discos en estado optimo".to_string(),
            detail: "Sin errores criticos en 14 dias ni anomalias S.M.A.R.T. detectadas."
                .to_string(),
            action_label: String::new(),
            action_id: String::new(),
            impact: "Sin acciones pendientes".to_string(),
        });
    }

    report.recommendations = recs;
}

pub fn audit_hardware_and_bios() -> HardwareAuditReport {
    let mem = get_memory_snapshot();
    let power = get_active_power_status();
    match run_ps(PS_HARDWARE_AUDIT) {
        Ok(res) if res.returncode == 0 => {
            match parse_hardware_audit_json(&res.stdout, mem.total_gb, &power) {
                Ok(rep) => rep,
                Err(err) => HardwareAuditReport {
                    ram_total_gb: mem.total_gb,
                    active_power_scheme: power.active_scheme_name,
                    raw_error: err,
                    ..Default::default()
                },
            }
        }
        Ok(res) => HardwareAuditReport {
            ram_total_gb: mem.total_gb,
            active_power_scheme: power.active_scheme_name,
            raw_error: if res.stderr.trim().is_empty() {
                "PowerShell devolvio error en auditoria".to_string()
            } else {
                res.stderr.trim().chars().take(200).collect()
            },
            ..Default::default()
        },
        Err(err) => HardwareAuditReport {
            ram_total_gb: mem.total_gb,
            active_power_scheme: power.active_scheme_name,
            raw_error: format!("No se pudo lanzar auditoria WMI: {err}"),
            ..Default::default()
        },
    }
}

pub fn execute_audit_action(action_id: &str, engine: &mut SREPolicyEngine) -> (bool, String) {
    if SERVICING_ACTIONS.contains(&action_id) {
        if let Some(proc_name) = live_servicing_running() {
            return (
                false,
                format!(
                    "Ya hay un proceso de servicio Windows activo ({proc_name}). Espera a que termine antes de lanzar otro."
                ),
            );
        }
    }

    match action_id {
        "apply_cool_profile" => apply_thermal_profile("cool", engine),
        "apply_balanced_profile" => apply_thermal_profile("balanced", engine),
        "open_uefi_bios" => uefi_restart_result(run_elevated_command_wait(
            "shutdown.exe",
            "/r /fw /t 5",
            Duration::from_secs(30),
        )),
        "optimize_trim" => optimize_volume_elevated("C", "SSD"),
        "optimize_defrag" => optimize_volume_elevated("C", "HDD"),
        "update_intel_gpu" => {
            let ok =
                open_uri_or_tool("https://www.intel.com/content/www/us/en/support/detect.html");
            (
                ok,
                if ok {
                    "Abriendo pagina oficial Intel Driver & Support Assistant.".to_string()
                } else {
                    "No se pudo abrir el navegador.".to_string()
                },
            )
        }
        "update_nvidia_gpu" => {
            let ok = open_uri_or_tool("https://www.nvidia.com/Download/index.aspx");
            (
                ok,
                if ok {
                    "Abriendo descarga oficial de controladores NVIDIA.".to_string()
                } else {
                    "No se pudo abrir el navegador.".to_string()
                },
            )
        }
        "open_windows_update" => {
            let ok = open_uri_or_tool("ms-settings:windowsupdate");
            (
                ok,
                if ok {
                    "Abriendo Windows Update.".to_string()
                } else {
                    "No se pudo abrir Configuracion.".to_string()
                },
            )
        }
        "open_power_settings" => {
            let ok = open_uri_or_tool("ms-settings:powersleep");
            (
                ok,
                if ok {
                    "Abriendo Energia y bateria de Windows.".to_string()
                } else {
                    "No se pudo abrir Configuracion.".to_string()
                },
            )
        }
        "run_chkdsk_scan" => {
            let ok = run_elevated_command("chkdsk.exe", "C: /scan");
            if ok {
                (
                    true,
                    "CHKDSK C: /scan en linea lanzado con UAC.".to_string(),
                )
            } else {
                (false, "Operacion cancelada en solicitud UAC.".to_string())
            }
        }
        "run_sfc_dism" => {
            let ok = run_elevated_command("dism.exe", "/Online /Cleanup-Image /RestoreHealth");
            if ok {
                (
                    true,
                    "DISM /RestoreHealth lanzado con UAC. Luego ejecuta sfc /scannow.".to_string(),
                )
            } else {
                (false, "Operacion cancelada en solicitud UAC.".to_string())
            }
        }
        "run_winsxs_cleanup" => {
            let ok =
                run_elevated_command("dism.exe", "/Online /Cleanup-Image /StartComponentCleanup");
            if ok {
                (
                    true,
                    "Limpieza profunda WinSxS lanzada con UAC.".to_string(),
                )
            } else {
                (false, "Operacion cancelada en solicitud UAC.".to_string())
            }
        }
        "disable_fast_startup" => {
            let outcome = run_elevated_command_wait(
                "reg.exe",
                &format!(r#"add "HKLM\{POWER_KEY}" /v HiberbootEnabled /t REG_DWORD /d 0 /f"#),
                Duration::from_secs(60),
            );
            fast_startup_result(outcome, read_hiberboot_enabled())
        }
        "launch_lenovo_vantage" => {
            let ok = open_uri_or_tool("lenovo-vantage:")
                || open_uri_or_tool("https://pcsupport.lenovo.com/");
            (ok, "Abriendo Lenovo Vantage / soporte oficial.".to_string())
        }
        "launch_dell_command" => {
            let ok = open_uri_or_tool("https://www.dell.com/support/home");
            (ok, "Abriendo soporte oficial Dell.".to_string())
        }
        "launch_hp_support" => {
            let ok = open_uri_or_tool("https://support.hp.com/");
            (ok, "Abriendo soporte oficial HP.".to_string())
        }
        "launch_asus_myasus" => {
            let ok = open_uri_or_tool("https://www.asus.com/support/");
            (ok, "Abriendo soporte oficial ASUS.".to_string())
        }
        _ => (false, format!("Accion no reconocida: {action_id}")),
    }
}
