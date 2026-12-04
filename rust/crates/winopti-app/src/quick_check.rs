//! Prueba rapida del equipo (paso 8 del Tour): verificacion de solo lectura que tarda unos
//! segundos. Equivale a `core/onboarding_check.py` de la v0.6.x: lee memoria, sensores, disco,
//! BIOS y seguridad, OneDrive, %TEMP%, la Boveda, winget e Inicio, y no cambia nada del equipo.
//! El umbral de RAM calibrado y la fecha de la prueba los guarda la ventana principal.

use std::path::Path;
use std::time::Duration;

use chrono::Local;
use winopti_apps::app_manager::is_winget_available;
use winopti_apps::startup_manager::{scan_startup_items, StartupItem};
use winopti_core::safety_guard::QuarantineVault;
use winopti_core::sre_policy::recommended_ram_threshold_gb;
use winopti_process::telemetry::TelemetrySampler;
use winopti_storage::onedrive_optimizer::discover_onedrive_roots;
use winopti_system::bios_auditor::{audit_hardware_and_bios, HardwareAuditReport};
use winopti_win32::{
    active_power_scheme, disk_usage_gb, get_memory_snapshot, pending_windows_reboot,
    read_reg_values, PendingReboot, RegHive,
};

use crate::treemap::format_bytes;

/// Entradas de %TEMP% que se miran como maximo (solo el primer nivel), como en la v0.6.x.
pub const TEMP_SAMPLE_MAX_ENTRIES: usize = 1200;
/// Por debajo de este porcentaje de espacio libre en el disco del sistema, se avisa.
pub const LOW_DISK_FREE_PCT: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Aviso,
    Info,
}

impl CheckStatus {
    pub fn label(self) -> &'static str {
        match self {
            CheckStatus::Ok => "OK",
            CheckStatus::Aviso => "AVISO",
            CheckStatus::Info => "INFO",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickCheckItem {
    pub category: &'static str,
    pub status: CheckStatus,
    pub summary: String,
    /// Que conviene hacer; vacio si no hace falta nada.
    pub recommendation: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickCheckReport {
    /// `%Y-%m-%d %H:%M:%S`, el mismo formato de `last_quick_check_at`.
    pub checked_at: String,
    pub device_line: String,
    /// Umbral de RAM recomendado para este equipo (se guarda en la configuracion).
    pub threshold_gb: f64,
    pub items: Vec<QuickCheckItem>,
}

impl QuickCheckReport {
    pub fn warning_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == CheckStatus::Aviso)
            .count()
    }

    /// Una linea para el historial de auditoria y el aviso de la campana.
    pub fn outcome_line(&self) -> String {
        let warned: Vec<&str> = self
            .items
            .iter()
            .filter(|i| i.status == CheckStatus::Aviso)
            .map(|i| i.category)
            .collect();
        let total = self.items.len();
        match warned.len() {
            0 => format!("{total} verificaciones sin avisos."),
            1 => format!("1 aviso de {total}: {}.", warned[0]),
            n => format!("{n} avisos de {total}: {}.", warned.join("; ")),
        }
    }
}

/// Muestra del primer nivel de una carpeta (sin entrar en subcarpetas ni abrir archivos).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirSample {
    pub entries: usize,
    /// Habia mas entradas que el maximo mirado.
    pub capped: bool,
    /// Suma del tamano de los archivos del primer nivel.
    pub file_bytes: u64,
}

/// Programas de inicio segun la sugerencia de la pestana Inicio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StartupCounts {
    pub total: usize,
    pub enabled: usize,
    /// Activos con sugerencia PAUSAR o DESACTIVAR.
    pub suggested: usize,
    /// Esenciales que quedaron desactivados (sugerencia REACTIVAR).
    pub reactivate: usize,
}

/// Lo leido del equipo, separado del texto para poder probar el armado sin tocar el sistema.
#[derive(Debug, Clone, Default)]
pub struct QuickCheckInputs {
    pub ram_total_gb: f64,
    pub ram_free_gb: f64,
    pub threshold_gb: f64,
    pub pdh_ok: bool,
    pub cpu_pct: f64,
    pub cpu_mhz: f64,
    pub turbo_pct: f64,
    pub power_plan: Option<String>,
    /// Unidad del sistema ("C:") y su espacio libre y total en GB.
    pub system_drive: String,
    pub system_drive_gb: Option<(f64, f64)>,
    pub audit: HardwareAuditReport,
    pub reboot: PendingReboot,
    pub onedrive: Vec<String>,
    pub temp: DirSample,
    pub vault_items: usize,
    pub winget_ok: bool,
    pub startup: StartupCounts,
    pub windows: String,
}

/// "1 aviso" / "3 avisos".
fn count_word(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn joined(recs: Vec<String>) -> String {
    recs.into_iter()
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn memory_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let low = i.ram_free_gb < i.threshold_gb;
    QuickCheckItem {
        category: "Memoria y guardia SRE",
        status: if low {
            CheckStatus::Aviso
        } else {
            CheckStatus::Ok
        },
        summary: format!(
            "RAM total {:.1} GB · libre ahora {:.2} GB · umbral calibrado {:.1} GB",
            i.ram_total_gb, i.ram_free_gb, i.threshold_gb
        ),
        recommendation: if low {
            "La RAM libre está bajo el umbral: cierra lo que no uses o pulsa AI Boost en Procesos e IA."
                .to_string()
        } else {
            String::new()
        },
    }
}

fn telemetry_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let plan = i.power_plan.as_deref().unwrap_or("sin leer");
    if i.pdh_ok {
        QuickCheckItem {
            category: "Telemetría y energía",
            status: CheckStatus::Ok,
            summary: format!(
                "CPU al {:.0} % a {:.2} GHz · turbo {:.0} % · plan de energía: {plan}",
                i.cpu_pct,
                i.cpu_mhz / 1000.0,
                i.turbo_pct
            ),
            recommendation: "Para bajar temperatura o ruido, cambia de perfil en Térmica / BIOS."
                .to_string(),
        }
    } else {
        QuickCheckItem {
            category: "Telemetría y energía",
            status: CheckStatus::Aviso,
            summary: format!(
                "Los contadores de rendimiento de Windows (PDH) no respondieron · CPU al {:.0} % (lectura de respaldo) · plan de energía: {plan}",
                i.cpu_pct
            ),
            recommendation: "Las gráficas usan una lectura de respaldo. Si sigue así tras reiniciar, esos contadores se reparan con «lodctr /R» en una consola como administrador."
                .to_string(),
        }
    }
}

/// Estado S.M.A.R.T. en palabras.
fn health_words(health: &str) -> String {
    match health.trim().to_ascii_lowercase().as_str() {
        "healthy" | "ok" | "saludable" => "salud buena".to_string(),
        "warning" => "salud en advertencia".to_string(),
        "unhealthy" => "salud mala".to_string(),
        "" | "unknown" => "salud sin leer".to_string(),
        _ => format!("salud: {}", health.trim()),
    }
}

fn describe_disks(audit: &HardwareAuditReport) -> String {
    let disks: Vec<String> = audit
        .disks
        .iter()
        .filter(|d| d.size_gb > 0)
        .map(|d| {
            let kind = format!("{} {}", d.media.trim(), d.bus.trim());
            let kind = kind.trim();
            let mut text = d.name.trim().to_string();
            if !kind.is_empty() {
                text.push_str(&format!(" · {kind}"));
            }
            text.push_str(&format!(
                " · {} GB · {}",
                d.size_gb,
                health_words(&d.health)
            ));
            text
        })
        .collect();
    if disks.is_empty() {
        "Discos sin leer".to_string()
    } else {
        disks.join("; ")
    }
}

fn disk_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let audit = &i.audit;
    let audit_failed = audit.disks.is_empty() && !audit.raw_error.trim().is_empty();
    let unhealthy = &audit.smart_unhealthy_disks;
    let errors = audit.disk_errors_14d;
    let drive = if i.system_drive.is_empty() {
        "C:"
    } else {
        i.system_drive.as_str()
    };

    let mut parts = vec![describe_disks(audit)];
    let mut low = false;
    match i.system_drive_gb {
        Some((free, total)) if total > 0.0 => {
            let pct = free / total * 100.0;
            low = pct < LOW_DISK_FREE_PCT;
            parts.push(format!(
                "{drive} libre {free:.1} de {total:.1} GB ({pct:.0} %)"
            ));
        }
        _ => parts.push(format!("espacio de {drive} sin leer")),
    }
    if !audit_failed {
        parts.push(format!("errores de disco en 14 días: {errors}"));
    }

    let mut recs = Vec::new();
    if !unhealthy.is_empty() {
        recs.push(format!(
            "Respalda tus archivos: {} reporta mala salud.",
            unhealthy.join(", ")
        ));
    }
    if low {
        recs.push(format!(
            "Queda poco espacio en {drive}; revisa Almacenamiento (Temporales o Árbol)."
        ));
    }
    if errors > 0 {
        recs.push(
            "Windows registró errores de disco: revisa Térmica / BIOS y, si siguen, un CHKDSK en modo análisis."
                .to_string(),
        );
    }
    if audit_failed {
        let why: String = audit.raw_error.trim().chars().take(120).collect();
        recs.push(format!(
            "No se pudo leer el hardware ({why}); repite la prueba o usa Térmica / BIOS."
        ));
    }

    let status = if low || errors > 0 || !unhealthy.is_empty() {
        CheckStatus::Aviso
    } else if audit_failed {
        CheckStatus::Info
    } else {
        CheckStatus::Ok
    };
    QuickCheckItem {
        category: "Disco y salud S.M.A.R.T.",
        status,
        summary: parts.join(" · "),
        recommendation: joined(recs),
    }
}

fn security_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let a = &i.audit;
    let bios = if a.bios_version.trim().is_empty() {
        "BIOS sin leer".to_string()
    } else {
        let maker = if a.machine_manufacturer.trim().is_empty() {
            a.bios_vendor.trim()
        } else {
            a.machine_manufacturer.trim()
        };
        let extra: Vec<&str> = [a.bios_release_date.trim(), maker]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if extra.is_empty() {
            format!("BIOS {}", a.bios_version.trim())
        } else {
            format!("BIOS {} ({})", a.bios_version.trim(), extra.join(", "))
        }
    };
    let tpm = if !a.tpm_checked {
        "TPM: requiere administrador"
    } else if a.tpm_ready {
        "TPM listo"
    } else if a.tpm_present {
        "TPM presente, no listo"
    } else {
        "sin TPM"
    };
    let bitlocker = if !a.bitlocker_checked {
        "BitLocker: sin leer"
    } else if a.bitlocker_active {
        "BitLocker activo"
    } else {
        "BitLocker apagado"
    };
    let secure_boot = match a.secure_boot_enabled {
        Some(true) => "arranque seguro activo",
        Some(false) => "arranque seguro apagado",
        None => "arranque seguro: sin leer",
    };
    let mut parts = vec![
        bios,
        tpm.to_string(),
        bitlocker.to_string(),
        secure_boot.to_string(),
    ];

    let r = i.reboot;
    let mut reasons = Vec::new();
    if r.windows_update {
        reasons.push("Windows Update");
    }
    if r.component_servicing {
        reasons.push("componentes de Windows");
    }
    if r.file_renames {
        reasons.push("archivos de programas");
    }
    if !reasons.is_empty() {
        parts.push(format!("reinicio pendiente ({})", reasons.join(", ")));
    }
    let recommendation = if r.windows_update || r.component_servicing {
        "Windows espera un reinicio para terminar de instalar actualizaciones: reinicia antes de usar DISM, SFC o la limpieza de WinSxS."
    } else if r.file_renames {
        "Un programa dejó archivos para reemplazar al reiniciar: reinicia cuando puedas, sobre todo antes de usar DISM o SFC."
    } else {
        ""
    };
    QuickCheckItem {
        category: "BIOS, seguridad y reinicio",
        status: if r.any() {
            CheckStatus::Aviso
        } else {
            CheckStatus::Ok
        },
        summary: parts.join(" · "),
        recommendation: recommendation.to_string(),
    }
}

fn storage_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let onedrive = if i.onedrive.is_empty() {
        "OneDrive no detectado".to_string()
    } else {
        format!("OneDrive: {}", i.onedrive.join(", "))
    };
    let t = i.temp;
    let temp = format!(
        "%TEMP%: {}{} en el primer nivel ({} en archivos)",
        if t.capped { "más de " } else { "" },
        count_word(t.entries, "elemento", "elementos"),
        format_bytes(t.file_bytes)
    );
    let vault = match i.vault_items {
        0 => "Bóveda vacía".to_string(),
        n => format!("{} en la Bóveda", count_word(n, "elemento", "elementos")),
    };
    QuickCheckItem {
        category: "Almacenamiento, OneDrive y Bóveda",
        status: CheckStatus::Info,
        summary: [onedrive, temp, vault].join(" · "),
        recommendation: "Para un análisis completo usa Almacenamiento (Temporales o Árbol)."
            .to_string(),
    }
}

fn apps_item(i: &QuickCheckInputs) -> QuickCheckItem {
    let s = i.startup;
    let mut parts = vec![
        if i.winget_ok {
            "winget disponible".to_string()
        } else {
            "winget no detectado".to_string()
        },
        format!(
            "{} de {} programas arrancan con Windows",
            s.enabled, s.total
        ),
        format!(
            "{} para pausar o desactivar",
            count_word(s.suggested, "sugerido", "sugeridos")
        ),
    ];
    if s.reactivate > 0 {
        parts.push(count_word(
            s.reactivate,
            "esencial desactivado",
            "esenciales desactivados",
        ));
    }
    let mut recs = Vec::new();
    if s.suggested > 0 {
        recs.push(
            "En Inicio puedes pausar o desactivar los sugeridos; se puede revertir.".to_string(),
        );
    }
    if s.reactivate > 0 {
        recs.push(
            "Reactiva en Inicio lo esencial que quedó apagado (seguridad, hardware o nube)."
                .to_string(),
        );
    }
    if !i.winget_ok {
        recs.push(
            "Instala «Instalador de aplicación» (winget) desde Microsoft Store para actualizar programas desde WinOptiAI."
                .to_string(),
        );
    }
    QuickCheckItem {
        category: "Aplicaciones e Inicio de Windows",
        status: if recs.is_empty() {
            CheckStatus::Ok
        } else {
            CheckStatus::Aviso
        },
        summary: parts.join(" · "),
        recommendation: joined(recs),
    }
}

/// Las seis verificaciones, en el orden de la v0.6.x.
pub fn build_quick_check_items(i: &QuickCheckInputs) -> Vec<QuickCheckItem> {
    vec![
        memory_item(i),
        telemetry_item(i),
        disk_item(i),
        security_item(i),
        storage_item(i),
        apps_item(i),
    ]
}

/// "Lenovo 82FE · Intel i5-1135G7 · Intel Iris Xe · Windows 11 25H2 (compilación 26200)".
pub fn device_line(i: &QuickCheckInputs) -> String {
    let a = &i.audit;
    let machine = format!(
        "{} {}",
        a.machine_manufacturer.trim(),
        a.machine_model.trim()
    );
    let gpus = a
        .gpus
        .iter()
        .map(|g| g.name.trim())
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(" + ");
    [
        machine.trim(),
        a.cpu_name.trim(),
        gpus.as_str(),
        i.windows.trim(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// Windows 11 desde la compilacion 22000 (ProductName sigue diciendo "Windows 10").
pub fn format_windows_version(current_build: &str, display_version: &str) -> String {
    let build: u32 = current_build.trim().parse().unwrap_or(0);
    let name = if build >= 22000 {
        "Windows 11"
    } else if build > 0 {
        "Windows 10"
    } else {
        return "Windows".to_string();
    };
    let display = display_version.trim();
    if display.is_empty() {
        format!("{name} (compilación {build})")
    } else {
        format!("{name} {display} (compilación {build})")
    }
}

fn windows_version_label() -> String {
    let vals = read_reg_values(
        RegHive::HKLM,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
    );
    let get = |name: &str| {
        vals.iter()
            .find(|v| v.name.eq_ignore_ascii_case(name))
            .map(|v| v.value_str.clone())
            .unwrap_or_default()
    };
    format_windows_version(&get("CurrentBuild"), &get("DisplayVersion"))
}

/// Cuenta las entradas del primer nivel de `dir` (hasta `max_entries`) y suma el tamano de sus
/// archivos con los datos del listado: no abre archivos ni sigue enlaces.
pub fn sample_dir_first_level(dir: &Path, max_entries: usize) -> DirSample {
    let mut out = DirSample::default();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in read.flatten() {
        if out.entries >= max_entries {
            out.capped = true;
            break;
        }
        out.entries += 1;
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            if let Ok(meta) = entry.metadata() {
                out.file_bytes = out.file_bytes.saturating_add(meta.len());
            }
        }
    }
    out
}

pub fn startup_counts(items: &[StartupItem]) -> StartupCounts {
    StartupCounts {
        total: items.len(),
        enabled: items.iter().filter(|i| i.enabled).count(),
        suggested: items
            .iter()
            .filter(|i| i.enabled && matches!(i.recommendation.as_str(), "PAUSAR" | "DESACTIVAR"))
            .count(),
        reactivate: items
            .iter()
            .filter(|i| !i.enabled && i.recommendation == "REACTIVAR")
            .count(),
    }
}

/// Corre la prueba completa (unos segundos; la auditoria de hardware es lo mas lento).
pub fn run_new_pc_quick_check(mut progress: impl FnMut(u8, &str)) -> QuickCheckReport {
    progress(10, "Revisando memoria y umbral SRE...");
    let mem = get_memory_snapshot();
    let threshold_gb = recommended_ram_threshold_gb();

    progress(25, "Probando sensores (PDH) y plan de energía...");
    let mut sampler = TelemetrySampler::new();
    // Los contadores de uso necesitan dos lecturas separadas para dar un valor.
    std::thread::sleep(Duration::from_millis(1000));
    let live = sampler.sample();
    let power_plan = active_power_scheme()
        .map(|(_, name)| name)
        .filter(|name| !name.trim().is_empty());
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .filter(|d| d.len() == 2 && d.ends_with(':'))
        .unwrap_or_else(|| "C:".to_string());
    let system_drive_gb = disk_usage_gb(&format!("{system_drive}\\"));

    progress(45, "Consultando hardware, BIOS y S.M.A.R.T. ...");
    let audit = audit_hardware_and_bios();
    let reboot = pending_windows_reboot();

    progress(75, "Revisando OneDrive, %TEMP% y la Bóveda...");
    let mut onedrive: Vec<String> = Vec::new();
    for root in discover_onedrive_roots() {
        let label = root.label.trim().to_string();
        if !label.is_empty() && !onedrive.contains(&label) {
            onedrive.push(label);
        }
    }
    let temp = std::env::var_os("TEMP")
        .map(|t| sample_dir_first_level(Path::new(&t), TEMP_SAMPLE_MAX_ENTRIES))
        .unwrap_or_default();
    let vault_items = QuarantineVault::open_readonly(None).list_items().len();

    progress(88, "Revisando winget y los programas de inicio...");
    let winget_ok = is_winget_available();
    let startup = startup_counts(&scan_startup_items(|_, _| {}));

    let inputs = QuickCheckInputs {
        ram_total_gb: mem.total_gb,
        ram_free_gb: mem.free_gb,
        threshold_gb,
        pdh_ok: live.pdh_ok,
        cpu_pct: live.cpu_utility_pct,
        cpu_mhz: live.cpu_freq_mhz,
        turbo_pct: live.cpu_turbo_pct,
        power_plan,
        system_drive,
        system_drive_gb,
        audit,
        reboot,
        onedrive,
        temp,
        vault_items,
        winget_ok,
        startup,
        windows: windows_version_label(),
    };
    let report = QuickCheckReport {
        checked_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        device_line: device_line(&inputs),
        threshold_gb,
        items: build_quick_check_items(&inputs),
    };
    progress(100, "Prueba rápida terminada");
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use winopti_system::bios_auditor::{DiskHealthEntry, GpuEntry};

    fn healthy_inputs() -> QuickCheckInputs {
        QuickCheckInputs {
            ram_total_gb: 15.7,
            ram_free_gb: 6.2,
            threshold_gb: 1.8,
            pdh_ok: true,
            cpu_pct: 12.0,
            cpu_mhz: 2400.0,
            turbo_pct: 96.0,
            power_plan: Some("Equilibrado".to_string()),
            system_drive: "C:".to_string(),
            system_drive_gb: Some((120.0, 475.0)),
            audit: HardwareAuditReport {
                machine_manufacturer: "LENOVO".to_string(),
                machine_model: "82FE".to_string(),
                bios_vendor: "LENOVO".to_string(),
                bios_version: "FKCN51WW".to_string(),
                bios_release_date: "2023-05-10".to_string(),
                tpm_present: true,
                tpm_ready: true,
                tpm_checked: true,
                secure_boot_enabled: Some(true),
                cpu_name: "Intel Core i5-1135G7".to_string(),
                gpus: vec![GpuEntry {
                    name: "Intel Iris Xe Graphics".to_string(),
                    ..Default::default()
                }],
                disks: vec![DiskHealthEntry {
                    name: "KINGSTON OM8PDP3512B".to_string(),
                    media: "SSD".to_string(),
                    bus: "NVMe".to_string(),
                    health: "Healthy".to_string(),
                    size_gb: 477,
                    ..Default::default()
                }],
                ..Default::default()
            },
            onedrive: vec!["OneDrive - Fundación Mamonal".to_string()],
            temp: DirSample {
                entries: 834,
                capped: false,
                file_bytes: 3 * 1024 * 1024,
            },
            vault_items: 1,
            winget_ok: true,
            startup: StartupCounts {
                total: 22,
                enabled: 14,
                suggested: 0,
                reactivate: 0,
            },
            windows: format_windows_version("26200", "25H2"),
            ..Default::default()
        }
    }

    fn by_category<'a>(items: &'a [QuickCheckItem], category: &str) -> &'a QuickCheckItem {
        items
            .iter()
            .find(|i| i.category == category)
            .unwrap_or_else(|| panic!("falta {category}"))
    }

    #[test]
    fn healthy_pc_gives_six_checks_without_warnings() {
        let inputs = healthy_inputs();
        let items = build_quick_check_items(&inputs);
        assert_eq!(items.len(), 6);
        assert!(
            items.iter().all(|i| i.status != CheckStatus::Aviso),
            "{items:#?}"
        );
        let disk = by_category(&items, "Disco y salud S.M.A.R.T.");
        assert!(disk
            .summary
            .contains("KINGSTON OM8PDP3512B · SSD NVMe · 477 GB · salud buena"));
        assert!(disk.summary.contains("C: libre 120.0 de 475.0 GB (25 %)"));
        assert!(disk.recommendation.is_empty());
        let storage = by_category(&items, "Almacenamiento, OneDrive y Bóveda");
        assert_eq!(storage.status, CheckStatus::Info);
        assert!(storage.summary.contains("834 elementos en el primer nivel"));
        assert!(storage.summary.contains("1 elemento en la Bóveda"));
        let security = by_category(&items, "BIOS, seguridad y reinicio");
        assert!(security
            .summary
            .starts_with("BIOS FKCN51WW (2023-05-10, LENOVO) · TPM listo"));
        assert!(security.summary.contains("BitLocker: sin leer"));
        assert_eq!(
            device_line(&inputs),
            "LENOVO 82FE · Intel Core i5-1135G7 · Intel Iris Xe Graphics · Windows 11 25H2 (compilación 26200)"
        );

        let report = QuickCheckReport {
            checked_at: "2026-12-04 10:00:00".to_string(),
            device_line: String::new(),
            threshold_gb: 1.8,
            items,
        };
        assert_eq!(report.warning_count(), 0);
        assert_eq!(report.outcome_line(), "6 verificaciones sin avisos.");
    }

    #[test]
    fn real_problems_become_warnings_with_advice() {
        let mut inputs = healthy_inputs();
        inputs.ram_free_gb = 0.9;
        inputs.system_drive_gb = Some((30.0, 475.0));
        inputs.audit.disk_errors_14d = 2;
        inputs.reboot = PendingReboot {
            windows_update: true,
            ..Default::default()
        };
        inputs.winget_ok = false;
        inputs.startup.suggested = 3;
        inputs.startup.reactivate = 1;
        let items = build_quick_check_items(&inputs);

        let memory = by_category(&items, "Memoria y guardia SRE");
        assert_eq!(memory.status, CheckStatus::Aviso);
        assert!(memory.recommendation.contains("AI Boost"));

        let disk = by_category(&items, "Disco y salud S.M.A.R.T.");
        assert_eq!(disk.status, CheckStatus::Aviso);
        assert!(disk.summary.contains("(6 %)"));
        assert!(disk.recommendation.contains("poco espacio en C:"));
        assert!(disk.recommendation.contains("CHKDSK"));

        let security = by_category(&items, "BIOS, seguridad y reinicio");
        assert_eq!(security.status, CheckStatus::Aviso);
        assert!(security
            .summary
            .ends_with("reinicio pendiente (Windows Update)"));
        assert!(security.recommendation.contains("actualizaciones"));

        let apps = by_category(&items, "Aplicaciones e Inicio de Windows");
        assert_eq!(apps.status, CheckStatus::Aviso);
        assert!(apps.summary.contains("winget no detectado"));
        assert!(apps
            .summary
            .contains("3 sugeridos para pausar o desactivar"));
        assert!(apps.summary.contains("1 esencial desactivado"));
        assert!(apps.recommendation.contains("Microsoft Store"));

        let report = QuickCheckReport {
            checked_at: String::new(),
            device_line: String::new(),
            threshold_gb: 1.8,
            items,
        };
        assert_eq!(report.warning_count(), 4);
        assert!(report
            .outcome_line()
            .starts_with("4 avisos de 6: Memoria y guardia SRE;"));
    }

    #[test]
    fn unreadable_hardware_is_info_not_a_false_ok() {
        let mut inputs = healthy_inputs();
        inputs.audit = HardwareAuditReport {
            raw_error: "PowerShell devolvio error en auditoria".to_string(),
            ..Default::default()
        };
        inputs.pdh_ok = false;
        inputs.reboot = PendingReboot {
            file_renames: true,
            ..Default::default()
        };
        let items = build_quick_check_items(&inputs);

        let disk = by_category(&items, "Disco y salud S.M.A.R.T.");
        assert_eq!(disk.status, CheckStatus::Info);
        assert!(disk.summary.starts_with("Discos sin leer"));
        assert!(!disk.summary.contains("errores de disco"));
        assert!(disk.recommendation.contains("No se pudo leer el hardware"));

        let telemetry = by_category(&items, "Telemetría y energía");
        assert_eq!(telemetry.status, CheckStatus::Aviso);
        assert!(telemetry.summary.contains("PDH"));

        let security = by_category(&items, "BIOS, seguridad y reinicio");
        assert!(security
            .summary
            .starts_with("BIOS sin leer · TPM: requiere administrador"));
        assert!(security
            .summary
            .ends_with("reinicio pendiente (archivos de programas)"));
        assert!(security
            .recommendation
            .starts_with("Un programa dejó archivos"));
        assert_eq!(device_line(&inputs), "Windows 11 25H2 (compilación 26200)");
    }

    #[test]
    fn windows_version_and_counts_read_well() {
        assert_eq!(
            format_windows_version("26200", "25H2"),
            "Windows 11 25H2 (compilación 26200)"
        );
        assert_eq!(
            format_windows_version("19045", ""),
            "Windows 10 (compilación 19045)"
        );
        assert_eq!(format_windows_version("", "25H2"), "Windows");
        assert_eq!(count_word(1, "aviso", "avisos"), "1 aviso");
        assert_eq!(count_word(0, "aviso", "avisos"), "0 avisos");

        let item = |enabled: bool, rec: &str| StartupItem {
            item_id: String::new(),
            name: String::new(),
            command: String::new(),
            location_kind: "HKCU_RUN".to_string(),
            scope: "Usuario".to_string(),
            entry_name: String::new(),
            enabled,
            last_used_ts: 0.0,
            ram_mb: 0.0,
            publisher: String::new(),
            recommendation: rec.to_string(),
            rec_tone: String::new(),
            reason: String::new(),
            protected: false,
        };
        let counts = startup_counts(&[
            item(true, "DESACTIVAR"),
            item(true, "PAUSAR"),
            item(true, "MANTENER"),
            item(false, "LISTO"),
            item(false, "REACTIVAR"),
        ]);
        assert_eq!(
            counts,
            StartupCounts {
                total: 5,
                enabled: 3,
                suggested: 2,
                reactivate: 1,
            }
        );
    }

    #[test]
    fn temp_sample_counts_only_the_first_level_and_stops_at_the_limit() {
        let dir = std::env::temp_dir().join(format!("wo_quick_check_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).expect("carpeta temporal");
        std::fs::write(dir.join("a.tmp"), [0u8; 100]).expect("archivo a");
        std::fs::write(dir.join("b.tmp"), [0u8; 50]).expect("archivo b");
        std::fs::write(dir.join("sub").join("dentro.tmp"), [0u8; 999]).expect("archivo interno");

        let all = sample_dir_first_level(&dir, 10);
        assert_eq!(
            all,
            DirSample {
                entries: 3,
                capped: false,
                file_bytes: 150,
            }
        );
        let capped = sample_dir_first_level(&dir, 2);
        assert_eq!(capped.entries, 2);
        assert!(capped.capped);
        assert_eq!(
            sample_dir_first_level(&dir.join("no_existe"), 10),
            DirSample::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
