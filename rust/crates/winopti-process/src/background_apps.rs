//! Detector y cierre seguro de programas del usuario sin ventana visible (v0.6.9).

use std::collections::{HashMap, HashSet};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use winopti_core::safety_guard::is_protected_process_name;
use winopti_win32::{terminate_process_pid, visible_window_pids};

use crate::process_manager::{is_installer_process_name, AI_FOREGROUND_AGENTS};

pub const MIN_BG_RAM_MB: f64 = 40.0;
pub const MIN_BG_CPU_PCT: f64 = 2.0;

pub const DESKTOP_SHELL_NAMES: &[&str] = &[
    "explorer.exe",
    "sihost.exe",
    "ctfmon.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "dllhost.exe",
    "conhost.exe",
    "openconsole.exe",
    "windowsterminal.exe",
    "widgets.exe",
    "widgetservice.exe",
    "smartscreen.exe",
    "securityhealthsystray.exe",
    "applicationframehost.exe",
    "systemsettings.exe",
    "lockapp.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "audiodg.exe",
    "crossdeviceresume.exe",
    "phoneexperiencehost.exe",
    "useroobebroker.exe",
    "backgroundtaskhost.exe",
    "msedgewebview2.exe",
    "nissrv.exe",
    "msmpeng.exe",
    "mpdefendercoreservice.exe",
    "winoptiai.exe",
    "winoptiai-portable.exe",
    "winopti-app.exe",
    "python.exe",
    "pythonw.exe",
];

pub const SECURITY_MARKERS: &[&str] = &[
    "bitdefender",
    "bdservice",
    "bdagent",
    "vsserv",
    "avast",
    "avg",
    "kaspersky",
    "eset",
    "norton",
    "mcafee",
    "defender",
    "malwarebytes",
    "sophos",
];

#[derive(Debug, Clone)]
pub struct BackgroundApp {
    pub name: String,
    pub display: String,
    pub exe: String,
    pub pids: Vec<u32>,
    pub ram_mb: f64,
    pub cpu_pct: f64,
    pub caution: &'static str,
}

pub fn caution_note(name: &str) -> &'static str {
    let low = name.trim().to_ascii_lowercase().replace(' ', "");
    if low.contains("onedrive") {
        "Detiene la sincronización de OneDrive hasta que se vuelva a abrir."
    } else if low.contains("whatsapp") {
        "Dejaras de recibir notificaciones de WhatsApp hasta abrirlo."
    } else if low.contains("teams") {
        "Dejaras de recibir llamadas y chats de Teams hasta abrirlo."
    } else if low.contains("dropbox") {
        "Detiene la sincronización de Dropbox."
    } else if low.contains("googledrive") {
        "Detiene la sincronización de Google Drive."
    } else {
        "Sin ventana abierta: se puede cerrar sin perder trabajo."
    }
}

pub fn is_excluded_background_process(name: &str, exe: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    let exe_low = exe.trim().to_ascii_lowercase();
    if low.is_empty()
        || is_protected_process_name(&low)
        || AI_FOREGROUND_AGENTS.contains(&low.as_str())
        || DESKTOP_SHELL_NAMES.contains(&low.as_str())
        || is_installer_process_name(&low)
    {
        return true;
    }
    if SECURITY_MARKERS
        .iter()
        .any(|m| low.contains(m) || exe_low.contains(m))
    {
        return true;
    }
    let windir = std::env::var("WINDIR")
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .to_ascii_lowercase();
    !exe_low.is_empty() && exe_low.starts_with(&windir)
}

pub fn list_closable_background_apps(min_ram_mb: f64, min_cpu_pct: f64) -> Vec<BackgroundApp> {
    let visible = visible_window_pids();
    let self_pid = std::process::id();

    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_user(UpdateKind::OnlyIfNotSet),
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory().with_cpu(),
    );

    let self_uid = sys
        .process(Pid::from_u32(self_pid))
        .and_then(|p| p.user_id().cloned());
    let cores = sys.cpus().len().max(1) as f64;
    let mut groups: HashMap<String, BackgroundApp> = HashMap::new();
    let mut with_window: HashSet<String> = HashSet::new();

    for (pid_obj, proc_ref) in sys.processes() {
        let pid = pid_obj.as_u32();
        if pid <= 4 || pid == self_pid {
            continue;
        }
        if let Some(ref suid) = self_uid {
            if proc_ref.user_id() != Some(suid) {
                continue;
            }
        }
        let display = proc_ref.name().to_string_lossy().trim().to_string();
        let low = display.to_ascii_lowercase();
        let exe = proc_ref
            .exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_excluded_background_process(&low, &exe) {
            continue;
        }
        if visible.contains(&pid) {
            with_window.insert(low);
            continue;
        }
        let ram_mb = (proc_ref.memory() as f64) / (1024.0 * 1024.0);
        let cpu_pct = ((proc_ref.cpu_usage() as f64) / cores).max(0.0);
        let grp = groups.entry(low.clone()).or_insert_with(|| BackgroundApp {
            name: low,
            display,
            exe,
            pids: Vec::new(),
            ram_mb: 0.0,
            cpu_pct: 0.0,
            caution: caution_note(proc_ref.name().to_string_lossy().as_ref()),
        });
        grp.pids.push(pid);
        grp.ram_mb += ram_mb;
        grp.cpu_pct += cpu_pct;
    }

    let mut out: Vec<BackgroundApp> = groups
        .into_iter()
        .filter(|(k, g)| {
            !with_window.contains(k) && (g.ram_mb >= min_ram_mb || g.cpu_pct >= min_cpu_pct)
        })
        .map(|(_, mut g)| {
            g.ram_mb = (g.ram_mb * 10.0).round() / 10.0;
            g.cpu_pct = (g.cpu_pct * 10.0).round() / 10.0;
            g
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse((g.ram_mb * 10.0) as u64));
    out
}

pub fn close_background_app(app: &BackgroundApp) -> (bool, String) {
    let mut sys = System::new();
    let pids: Vec<Pid> = app.pids.iter().map(|&p| Pid::from_u32(p)).collect();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );

    let mut closed = 0usize;
    for &pid in &app.pids {
        let Some(p) = sys.process(Pid::from_u32(pid)) else {
            continue;
        };
        let name = p.name().to_string_lossy().to_string();
        let exe = p
            .exe()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_excluded_background_process(&name, &exe) {
            continue;
        }
        if terminate_process_pid(pid, 2500) {
            closed += 1;
        }
    }
    if closed == 0 {
        (
            false,
            format!("{}: ya estaba cerrada o protegida.", app.display),
        )
    } else {
        (
            true,
            format!(
                "{} cerrada ({closed} proceso(s), ~{:.0} MB liberados).",
                app.display, app.ram_mb
            ),
        )
    }
}
