//! Optimizador de procesos, AI Boost acotado (anti-Bitdefender v0.6.10), Modo Enfoque reversible y cazador MCP.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use winopti_core::safety_guard::is_protected_process_name;
use winopti_win32::{
    get_foreground_pid, get_memory_snapshot, hung_window_pids, is_process_ecoqos,
    set_focus_keep_awake, set_process_ecoqos, terminate_process_pid, trim_process_working_set,
    visible_window_pids,
};

pub const AI_FOREGROUND_AGENTS: &[&str] = &[
    "antigravity.exe",
    "claude.exe",
    "code.exe",
    "cursor.exe",
    "language_server.exe",
    "ollama.exe",
    "ollama_app.exe",
    "lm studio.exe",
    "python.exe",
    "uv.exe",
    // v1.0.0 (decision del propietario): runtimes de agentes IA y herramientas de desarrollo.
    // Cerrarlos corta Claude Code (node), Git Bash, Antigravity CLI (agy) o servidores locales.
    // Los procesos huerfanos de Node/Python siguen en el Cazador de workers (ZOMBIE_AI_WORKER_NAMES).
    "node.exe",
    "bash.exe",
    "sh.exe",
    "git.exe",
    "agy.exe",
    "php.exe",
    "codex.exe",
    "gemini.exe",
    "opencode.exe",
    "bun.exe",
    "deno.exe",
];

pub const ECOQOS_ELIGIBLE_NAMES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "teams.exe",
    "ms-teams.exe",
    "slack.exe",
    "discord.exe",
    "spotify.exe",
    "searchindexer.exe",
    "searchhost.exe",
    "widgetservice.exe",
    "widgets.exe",
    "phoneexperiencehost.exe",
    "yourphone.exe",
    "adobeipcbroker.exe",
    "ccxprocess.exe",
    "lenovovantage.exe",
    "onedrive.standaloneupdater.exe",
];

/// Procesos normales que viven sin ventana ni padre vivo (arranque de Windows, hosts de
/// navegador en segundo plano y apps Electron). No se reportan como huerfanos.
pub const STALE_ALLOWLIST_NAMES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "msedgewebview2.exe",
    "webviewhost.exe",
    "teams.exe",
    "ms-teams.exe",
    "slack.exe",
    "discord.exe",
    "spotify.exe",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "telegram.exe",
    "zoom.exe",
    "explorer.exe",
    "runtimebroker.exe",
    "dllhost.exe",
    "conhost.exe",
    "searchhost.exe",
    "searchindexer.exe",
    "widgets.exe",
    "widgetservice.exe",
    "applicationframehost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    // Actualizadores persistentes conocidos: viven solos sin que sea un resto huerfano.
    "onedrive.standaloneupdater.exe",
    "googleupdate.exe",
    "microsoftedgeupdate.exe",
    "adobeupdater.exe",
    "ccxprocess.exe",
    "adobeipcbroker.exe",
];

/// Edad minima de un proceso sin ventana ni padre vivo para reportarlo como huerfano.
pub const ORPHAN_MIN_AGE_SECS: u64 = 3600;
/// Edad minima de un resto de instalador para no marcar instalaciones que acaban de empezar.
pub const INSTALLER_LEFTOVER_MIN_AGE_SECS: u64 = 600;

const INSTALLER_MARKERS: &[&str] = &["setup", "install", "update", "upgrade", "unins"];
const INSTALLER_EXACT_NAMES: &[&str] = &[
    "winget.exe",
    "msiexec.exe",
    "appinstaller.exe",
    "appinstallercli.exe",
    "trustedinstaller.exe",
];

/// v0.6.10: unicas apps cuya memoria inactiva se compacta (tope TRIM_MAX_PER_RUN por pasada).
pub const TRIM_ELIGIBLE_NAMES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "teams.exe",
    "ms-teams.exe",
    "slack.exe",
    "discord.exe",
    "spotify.exe",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "telegram.exe",
    "zoom.exe",
];

pub const TRIM_MAX_PER_RUN: usize = 12;

/// v1.0.0: pausa minima entre compactaciones (EmptyWorkingSet). Bitdefender ATC marco la app el
/// 30/11/2026 tras 3 AI Boost seguidos; dentro de esta pausa el AI Boost manual solo aplica EcoQoS.
pub const TRIM_COOLDOWN_SECS: u64 = 120;

/// Quien pide el AI Boost: solo el boton manual compacta memoria de otros programas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoostOrigin {
    /// Boton "AI Boost" o menu de la bandeja: EcoQoS + compactacion acotada (con pausa).
    Manual,
    /// Alivio automatico SRE por RAM baja: solo EcoQoS, nunca compacta (regla v0.6.10).
    Auto,
    /// Modo Enfriar: solo EcoQoS (en Python `run_ai_boost(trim_heavy_apps=False)`).
    Cool,
}

static LAST_TRIM_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// Decide si este AI Boost puede compactar memoria segun su origen y la ultima compactacion.
pub fn boost_allows_trim(origin: BoostOrigin, since_last_trim: Option<Duration>) -> bool {
    match origin {
        BoostOrigin::Manual => since_last_trim.is_none_or(|d| d.as_secs() >= TRIM_COOLDOWN_SECS),
        BoostOrigin::Auto | BoostOrigin::Cool => false,
    }
}

/// Si este AI Boost pone en modo eficiencia (EcoQoS) los programas de segundo plano. Enfriar
/// siempre lo hace (es su razon de ser); el manual y el automatico siguen la opcion "Modo
/// eficiencia (EcoQoS) para programas de segundo plano" de Configuracion, como en la v0.6.x.
pub fn boost_applies_ecoqos(origin: BoostOrigin, ecoqos_setting: bool) -> bool {
    match origin {
        BoostOrigin::Cool => true,
        BoostOrigin::Manual | BoostOrigin::Auto => ecoqos_setting,
    }
}

/// AI Boost segun su origen: aplica las reglas antivirus (v0.6.10), la pausa entre compactaciones
/// y la opcion de EcoQoS de Configuracion.
pub fn run_ai_boost_for(origin: BoostOrigin, ecoqos_setting: bool) -> AiBoostReport {
    let since = LAST_TRIM_AT
        .lock()
        .ok()
        .and_then(|g| g.map(|t| t.elapsed()));
    let allow_trim = boost_allows_trim(origin, since);
    let apply_ecoqos = boost_applies_ecoqos(origin, ecoqos_setting);
    let mut rep = run_ai_boost(allow_trim, apply_ecoqos, 120.0);
    rep.trim_paused = origin == BoostOrigin::Manual && !allow_trim;
    if rep.trimmed_processes > 0 {
        if let Ok(mut g) = LAST_TRIM_AT.lock() {
            *g = Some(Instant::now());
        }
    }
    rep
}

pub const ZOMBIE_AI_WORKER_NAMES: &[&str] = &["node.exe", "python.exe", "uv.exe", "npx.exe"];

pub fn is_installer_process_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    if INSTALLER_EXACT_NAMES.contains(&low.as_str()) || low.ends_with(".tmp") {
        return true;
    }
    INSTALLER_MARKERS.iter().any(|m| low.contains(m))
}

pub fn is_protected_or_agent(pid: u32, name: &str, respect_foreground: bool) -> Option<String> {
    let low = name.trim().to_ascii_lowercase();
    if pid <= 4 || pid == std::process::id() {
        return Some("Proceso propio o del nucleo protegido.".to_string());
    }
    if is_protected_process_name(&low) {
        return Some(format!(
            "Proceso del sistema o seguridad protegido ({name})."
        ));
    }
    if AI_FOREGROUND_AGENTS.contains(&low.as_str()) {
        return Some(format!("Herramienta IA o IDE protegida ({name})."));
    }
    if is_installer_process_name(&low) {
        return Some(format!(
            "Instalador o actualizador activo protegido ({name})."
        ));
    }
    if respect_foreground && get_foreground_pid() == Some(pid) {
        return Some(format!(
            "Ventana activa en primer plano protegida ({name})."
        ));
    }
    None
}

#[derive(Debug, Clone)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub ram_mb: f64,
    pub cpu_pct: f64,
    pub role: &'static str,
    pub ecoqos_eligible: bool,
    pub io_mb_s: f64,
    pub ecoqos_active: bool,
    pub started_ts: u64,
}

#[derive(Debug, Clone)]
pub struct ZombieWorker {
    pub pid: u32,
    pub name: String,
    pub ppid: u32,
    pub ram_mb: f64,
    pub cmdline: String,
}

/// Clase de proceso residual que encontro el detector generico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleKind {
    /// Sin ventana, sin hijos vivos y con el padre muerto durante al menos una hora.
    Orphan,
    /// Ventana visible que Windows marca como no respondiendo.
    HungWindow,
    /// Resto de instalador o actualizador cuyo proceso padre ya no existe.
    InstallerLeftover,
}

impl StaleKind {
    pub fn label(self) -> &'static str {
        match self {
            StaleKind::Orphan => "HUERFANO",
            StaleKind::HungWindow => "VENTANA COLGADA",
            StaleKind::InstallerLeftover => "RESTO DE INSTALADOR",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StaleProcess {
    pub pid: u32,
    pub name: String,
    pub ppid: u32,
    pub ram_mb: f64,
    pub kind: StaleKind,
    pub detail: String,
}

/// Datos minimos de un proceso para clasificarlo sin tocar el sistema (pruebas incluidas).
#[derive(Debug, Clone)]
pub struct StaleCandidate {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub ram_mb: f64,
    pub start_time: u64,
    pub age_secs: u64,
    pub has_visible_window: bool,
    pub hung_window: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AiBoostReport {
    pub free_before_gb: f64,
    pub free_after_gb: f64,
    pub freed_mb: f64,
    /// Procesos a los que se les puso EcoQoS en esta pasada (no lo tenian).
    pub ecoqos_applied: usize,
    /// Procesos elegibles que ya estaban en EcoQoS y no se volvieron a tocar.
    pub ecoqos_already: usize,
    pub trimmed_processes: usize,
    /// El AI Boost manual no compacto porque la ultima compactacion fue hace menos de 2 min.
    pub trim_paused: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FocusEnterReport {
    pub already_active: bool,
    pub ecoqos_count: usize,
    pub keep_awake: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FocusExitReport {
    pub restored_ecoqos: usize,
}

pub struct ProcessTracker {
    sys: System,
    io_prev: HashMap<u32, (Instant, u64)>,
    manual_ecoqos_pids: HashSet<u32>,
}

impl Default for ProcessTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessTracker {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_disk_usage(),
        );
        Self {
            sys,
            io_prev: HashMap::new(),
            manual_ecoqos_pids: HashSet::new(),
        }
    }

    pub fn list_top_processes(&mut self, limit: usize) -> Vec<ProcessEntry> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_disk_usage(),
        );
        let cores = self.sys.cpus().len().max(1) as f64;
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut out = Vec::new();

        for (pid_obj, proc_ref) in self.sys.processes() {
            let pid = pid_obj.as_u32();
            if pid <= 4 {
                continue;
            }
            let name = proc_ref.name().to_string_lossy().trim().to_string();
            if name.is_empty() {
                continue;
            }
            seen.insert(pid);
            let ram_mb = ((proc_ref.memory() as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
            let cpu_pct =
                (((proc_ref.cpu_usage() as f64) / cores).clamp(0.0, 100.0) * 10.0).round() / 10.0;

            let du = proc_ref.disk_usage();
            let total_io = du.total_read_bytes.saturating_add(du.total_written_bytes);
            let io_mb_s = if let Some(&(prev_t, prev_bytes)) = self.io_prev.get(&pid) {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.15 {
                    ((total_io.saturating_sub(prev_bytes) as f64 / dt / (1024.0 * 1024.0)) * 100.0)
                        .round()
                        / 100.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            self.io_prev.insert(pid, (now, total_io));

            let lname = name.to_ascii_lowercase();
            let (role, eligible) = if is_protected_process_name(&lname) {
                ("SISTEMA", false)
            } else if AI_FOREGROUND_AGENTS.contains(&lname.as_str()) {
                ("AGENTE_IA", false)
            } else if ECOQOS_ELIGIBLE_NAMES.contains(&lname.as_str()) {
                ("SEGUNDO_PLANO", true)
            } else {
                ("USUARIO", ram_mb >= 80.0)
            };

            out.push(ProcessEntry {
                pid,
                name,
                ram_mb,
                cpu_pct,
                role,
                ecoqos_eligible: eligible,
                io_mb_s,
                ecoqos_active: self.manual_ecoqos_pids.contains(&pid),
                started_ts: proc_ref.start_time(),
            });
        }

        self.io_prev.retain(|pid, _| seen.contains(pid));
        self.manual_ecoqos_pids.retain(|pid| seen.contains(pid));
        out.sort_by_key(|e| std::cmp::Reverse((e.ram_mb * 10.0) as u64));
        if out.len() > limit {
            out.truncate(limit);
        }
        out
    }

    pub fn apply_manual_ecoqos(&mut self, pid: u32, name: &str, enable: bool) -> (bool, String) {
        if enable {
            if let Some(reason) = is_protected_or_agent(pid, name, false) {
                return (false, reason);
            }
        }
        if set_process_ecoqos(pid, enable) {
            if enable {
                self.manual_ecoqos_pids.insert(pid);
            } else {
                self.manual_ecoqos_pids.remove(&pid);
            }
            (
                true,
                format!(
                    "EcoQoS {} en {} (PID {}).",
                    if enable { "activado" } else { "restaurado" },
                    name,
                    pid
                ),
            )
        } else {
            (
                false,
                format!("No se pudo cambiar EcoQoS en {name} (PID {pid})."),
            )
        }
    }

    pub fn detect_orphan_ai_workers(&mut self, min_ram_mb: f64) -> Vec<ZombieWorker> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cpu()
                .with_cmd(UpdateKind::OnlyIfNotSet),
        );
        let live_pids: HashSet<u32> = self.sys.processes().keys().map(|p| p.as_u32()).collect();
        let mut zombies = Vec::new();

        for (pid_obj, proc_ref) in self.sys.processes() {
            let pid = pid_obj.as_u32();
            if pid <= 4 {
                continue;
            }
            let name = proc_ref.name().to_string_lossy().trim().to_string();
            let lname = name.to_ascii_lowercase();
            if !ZOMBIE_AI_WORKER_NAMES.contains(&lname.as_str()) {
                continue;
            }
            let ppid = proc_ref.parent().map(|p| p.as_u32()).unwrap_or(0);
            if ppid <= 4 || live_pids.contains(&ppid) {
                continue;
            }
            let ram_mb = ((proc_ref.memory() as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
            if ram_mb < min_ram_mb || proc_ref.cpu_usage() >= 1.0 {
                continue;
            }
            let mut cmd = proc_ref
                .cmd()
                .iter()
                .map(|s| s.to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join(" ");
            if cmd.len() > 140 {
                cmd.truncate(137);
                cmd.push_str("...");
            }
            zombies.push(ZombieWorker {
                pid,
                name: if cmd.is_empty() { lname } else { name },
                ppid,
                ram_mb,
                cmdline: if cmd.is_empty() {
                    lname_fallback(&proc_ref.name().to_string_lossy())
                } else {
                    cmd
                },
            });
        }
        zombies.sort_by_key(|z| std::cmp::Reverse((z.ram_mb * 10.0) as u64));
        zombies
    }
}

fn lname_fallback(s: &str) -> String {
    s.trim().to_string()
}

/// Ejecuta compactacion acotada (solo navegadores/chat) + EcoQoS en segundo plano.
pub fn run_ai_boost(
    trim_heavy_apps: bool,
    apply_ecoqos: bool,
    min_ram_mb_to_trim: f64,
) -> AiBoostReport {
    let before = get_memory_snapshot().free_gb;
    let fg_pid = get_foreground_pid();
    let self_pid = std::process::id();

    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );

    // El arbol completo de la ventana activa queda protegido: el navegador en primer plano tiene
    // decenas de renderizadores hijos y bajarles la velocidad afecta justo lo que se esta usando.
    let parents: HashMap<u32, u32> = sys
        .processes()
        .iter()
        .map(|(pid, p)| (pid.as_u32(), p.parent().map(|pp| pp.as_u32()).unwrap_or(0)))
        .collect();
    let foreground_tree = fg_pid
        .map(|root| process_tree_pids(root, &parents))
        .unwrap_or_default();

    let mut ecoqos_applied = 0usize;
    let mut ecoqos_already = 0usize;
    let mut trimmed_processes = 0usize;

    for (pid_obj, proc_ref) in sys.processes() {
        let pid = pid_obj.as_u32();
        let name = proc_ref
            .name()
            .to_string_lossy()
            .trim()
            .to_ascii_lowercase();
        if name.is_empty()
            || pid <= 4
            || pid == self_pid
            || foreground_tree.contains(&pid)
            || is_protected_process_name(&name)
            || AI_FOREGROUND_AGENTS.contains(&name.as_str())
            || is_installer_process_name(&name)
        {
            continue;
        }

        let ram_mb = (proc_ref.memory() as f64) / (1024.0 * 1024.0);
        if apply_ecoqos && ECOQOS_ELIGIBLE_NAMES.contains(&name.as_str()) {
            if is_process_ecoqos(pid) {
                ecoqos_already += 1;
            } else if set_process_ecoqos(pid, true) {
                ecoqos_applied += 1;
            }
        }
        if trim_heavy_apps
            && ram_mb >= min_ram_mb_to_trim
            && TRIM_ELIGIBLE_NAMES.contains(&name.as_str())
            && trimmed_processes < TRIM_MAX_PER_RUN
            && trim_process_working_set(pid)
        {
            trimmed_processes += 1;
        }
    }

    let after = get_memory_snapshot().free_gb;
    let freed_mb = (((after - before) * 1024.0).max(0.0) * 10.0).round() / 10.0;
    AiBoostReport {
        free_before_gb: before,
        free_after_gb: after,
        freed_mb,
        ecoqos_applied,
        ecoqos_already,
        trimmed_processes,
        trim_paused: false,
    }
}

/// Devuelve el PID raiz y todos sus descendientes (hijos, nietos, etc.) segun el mapa
/// PID a PID padre. Un proceso sin padre o con padre inexistente no arrastra a nadie mas.
pub fn process_tree_pids(root: u32, parents: &HashMap<u32, u32>) -> HashSet<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, &ppid) in parents {
        if ppid > 0 && ppid != pid {
            children.entry(ppid).or_default().push(pid);
        }
    }
    let mut tree = HashSet::new();
    let mut stack = vec![root];
    while let Some(pid) = stack.pop() {
        if tree.insert(pid) {
            if let Some(kids) = children.get(&pid) {
                stack.extend(kids.iter().copied());
            }
        }
    }
    tree
}

/// Un padre solo cuenta como vivo si su PID existe y su hora de creacion es anterior (o casi
/// igual) a la del hijo. Windows reutiliza PID: si el padre actual nacio despues, es un falso vivo.
fn parent_is_alive(c: &StaleCandidate, starts: &HashMap<u32, u64>) -> bool {
    c.ppid > 4
        && starts
            .get(&c.ppid)
            .is_some_and(|parent_start| *parent_start <= c.start_time.saturating_add(2))
}

/// Clasifica una lista de procesos vivos en huerfanos, ventanas colgadas y restos de instaladores.
/// No toca el sistema: recibe la foto y devuelve solo los casos con accion posible.
pub fn classify_stale_processes(candidates: &[StaleCandidate]) -> Vec<StaleProcess> {
    let starts: HashMap<u32, u64> = candidates.iter().map(|c| (c.pid, c.start_time)).collect();
    let mut child_count: HashMap<u32, usize> = HashMap::new();
    for c in candidates {
        if parent_is_alive(c, &starts) {
            *child_count.entry(c.ppid).or_default() += 1;
        }
    }
    let self_pid = std::process::id();
    let mut out = Vec::new();
    for c in candidates {
        if c.pid <= 4 || c.pid == self_pid {
            continue;
        }
        let lname = c.name.trim().to_ascii_lowercase();
        if lname.is_empty()
            || is_protected_process_name(&lname)
            || AI_FOREGROUND_AGENTS.contains(&lname.as_str())
            || STALE_ALLOWLIST_NAMES.contains(&lname.as_str())
        {
            continue;
        }
        let parent_alive = parent_is_alive(c, &starts);
        let has_children = child_count.get(&c.pid).copied().unwrap_or(0) > 0;

        let (kind, detail) = if c.hung_window && c.has_visible_window {
            (
                StaleKind::HungWindow,
                "La ventana visible no responde a Windows; el programa puede estar bloqueado."
                    .to_string(),
            )
        } else if is_installer_process_name(&lname)
            && !parent_alive
            && c.age_secs >= INSTALLER_LEFTOVER_MIN_AGE_SECS
        {
            (
                StaleKind::InstallerLeftover,
                "Instalador o actualizador que quedo abierto sin su proceso padre.".to_string(),
            )
        } else if !c.has_visible_window
            && !parent_alive
            && !has_children
            && c.age_secs >= ORPHAN_MIN_AGE_SECS
        {
            let h = c.age_secs / 3600;
            (
                StaleKind::Orphan,
                format!(
                    "Sin ventana ni procesos hijos; su padre ya no existe (abierto hace {h} h)."
                ),
            )
        } else {
            continue;
        };
        out.push(StaleProcess {
            pid: c.pid,
            name: c.name.trim().to_string(),
            ppid: c.ppid,
            ram_mb: c.ram_mb,
            kind,
            detail,
        });
    }
    out.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb));
    out
}

/// Foto real del sistema: cruza procesos vivos, ventana visible, ventana colgada y edad.
pub fn detect_stale_processes() -> Vec<StaleProcess> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let visible = visible_window_pids();
    let hung = hung_window_pids();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let candidates: Vec<StaleCandidate> = sys
        .processes()
        .iter()
        .map(|(pid_obj, p)| {
            let pid = pid_obj.as_u32();
            let start = p.start_time();
            let ram_mb = ((p.memory() as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
            StaleCandidate {
                pid,
                ppid: p.parent().map(|pp| pp.as_u32()).unwrap_or(0),
                name: p.name().to_string_lossy().trim().to_string(),
                ram_mb,
                start_time: start,
                age_secs: now.saturating_sub(start),
                has_visible_window: visible.contains(&pid),
                hung_window: hung.contains(&pid),
            }
        })
        .collect();
    classify_stale_processes(&candidates)
}

/// Cierra un proceso residual y todos sus descendientes. Rechaza el arbol completo si incluye
/// procesos del sistema, agentes IA o el propio WinOptiAI. La vista siempre pide confirmacion.
pub fn terminate_stale_tree(pid: u32) -> (bool, String) {
    if pid <= 4 || pid == std::process::id() {
        return (false, "Proceso propio o del nucleo protegido.".to_string());
    }
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let Some(root) = sys.process(Pid::from_u32(pid)) else {
        return (false, format!("PID {pid} ya no existe."));
    };
    let root_name = root.name().to_string_lossy().trim().to_string();
    let parents: HashMap<u32, u32> = sys
        .processes()
        .iter()
        .map(|(p, r)| (p.as_u32(), r.parent().map(|pp| pp.as_u32()).unwrap_or(0)))
        .collect();
    let tree = process_tree_pids(pid, &parents);
    for p in &tree {
        if *p == std::process::id() {
            return (
                false,
                "El arbol incluye a WinOptiAI; no se cierra.".to_string(),
            );
        }
        if let Some(r) = sys.process(Pid::from_u32(*p)) {
            let lname = r.name().to_string_lossy().trim().to_ascii_lowercase();
            if is_protected_process_name(&lname) || AI_FOREGROUND_AGENTS.contains(&lname.as_str()) {
                return (
                    false,
                    format!("El arbol incluye un proceso protegido ({lname}); no se cierra."),
                );
            }
        }
    }
    let total = tree.len();
    let mut failed = 0usize;
    for p in tree.iter().filter(|p| **p != pid) {
        if !terminate_process_pid(*p, 1500) {
            failed += 1;
        }
    }
    let root_ok = terminate_process_pid(pid, 3000);
    if root_ok {
        let closed = total.saturating_sub(failed);
        if total == 1 {
            (true, format!("Proceso {root_name} (PID {pid}) finalizado."))
        } else {
            (
                true,
                format!("Árbol de {root_name} cerrado: {closed} de {total} procesos finalizados."),
            )
        }
    } else {
        (
            false,
            format!("No se pudo finalizar {root_name} (PID {pid}); {failed} hijos fallaron."),
        )
    }
}

pub fn terminate_zombie_worker(pid: u32) -> (bool, String) {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let Some(proc_ref) = sys.process(Pid::from_u32(pid)) else {
        return (false, format!("PID {pid} ya no existe."));
    };
    let lname = proc_ref
        .name()
        .to_string_lossy()
        .trim()
        .to_ascii_lowercase();
    if is_protected_process_name(&lname) || !ZOMBIE_AI_WORKER_NAMES.contains(&lname.as_str()) {
        return (false, "Proceso protegido no elegible".to_string());
    }
    if terminate_process_pid(pid, 3000) {
        (true, format!("Proceso {lname} ({pid}) finalizado."))
    } else {
        (false, format!("No se pudo finalizar PID {pid}."))
    }
}

#[derive(Default)]
pub struct FocusModeManager {
    pub active: bool,
    ecoqos_pids: HashSet<u32>,
}

/// PIDs con EcoQoS puesto por Modo Enfoque, visibles para el cierre de emergencia desde la bandeja
/// (el hilo de salida no tiene acceso al estado de la vista).
static FOCUS_ECOQOS_PIDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Devuelve a prioridad normal lo que Modo Enfoque puso en EcoQoS y suelta el "mantener despierto".
/// Se llama al salir de la app aunque la ventana este oculta. Devuelve cuantos procesos restauro.
pub fn emergency_restore_focus() -> usize {
    let pids: Vec<u32> = FOCUS_ECOQOS_PIDS
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();
    let restored = pids
        .into_iter()
        .filter(|&pid| set_process_ecoqos(pid, false))
        .count();
    let _ = set_focus_keep_awake(false);
    restored
}

fn publish_focus_pids(pids: &HashSet<u32>) {
    if let Ok(mut g) = FOCUS_ECOQOS_PIDS.lock() {
        *g = pids.iter().copied().collect();
    }
}

impl FocusModeManager {
    pub fn enter(&mut self) -> FocusEnterReport {
        if self.active {
            return FocusEnterReport {
                already_active: true,
                ecoqos_count: self.ecoqos_pids.len(),
                keep_awake: true,
            };
        }
        let fg_pid = get_foreground_pid();
        let self_pid = std::process::id();
        let mut sys = System::new();
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        for (pid_obj, proc_ref) in sys.processes() {
            let pid = pid_obj.as_u32();
            let name = proc_ref
                .name()
                .to_string_lossy()
                .trim()
                .to_ascii_lowercase();
            if name.is_empty() || pid <= 4 || pid == self_pid || fg_pid == Some(pid) {
                continue;
            }
            if !ECOQOS_ELIGIBLE_NAMES.contains(&name.as_str())
                || is_protected_or_agent(pid, &name, false).is_some()
            {
                continue;
            }
            if set_process_ecoqos(pid, true) {
                self.ecoqos_pids.insert(pid);
            }
        }
        publish_focus_pids(&self.ecoqos_pids);
        let keep_awake = set_focus_keep_awake(true);
        self.active = true;
        FocusEnterReport {
            already_active: false,
            ecoqos_count: self.ecoqos_pids.len(),
            keep_awake,
        }
    }

    pub fn exit(&mut self) -> FocusExitReport {
        let mut restored_ecoqos = 0usize;
        for pid in self.ecoqos_pids.drain() {
            if set_process_ecoqos(pid, false) {
                restored_ecoqos += 1;
            }
        }
        publish_focus_pids(&self.ecoqos_pids);
        let _ = set_focus_keep_awake(false);
        self.active = false;
        FocusExitReport { restored_ecoqos }
    }
}
