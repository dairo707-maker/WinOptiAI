//! Vista nativa M3 homologada: Procesos y Optimizacion IA con tablas estructuradas y Modo Enfoque sincronizado.

use egui::{Rounding, Stroke, Vec2};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_process::background_apps::{
    close_background_app, list_closable_background_apps, BackgroundApp, MIN_BG_CPU_PCT,
    MIN_BG_RAM_MB,
};
use winopti_process::process_manager::{
    boost_applies_ecoqos, detect_stale_processes, run_ai_boost_for, terminate_stale_tree,
    terminate_zombie_worker, AiBoostReport, BoostOrigin, FocusModeManager, ProcessEntry,
    ProcessTracker, StaleKind, StaleProcess, ZombieWorker,
};
use winopti_win32::purge_standby_memory_list;

use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::task_queue::{TaskMessage, ViewTasks};
use crate::theme::{TagTone, TrodaiPalette};
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, icon_button, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomSubTab {
    BgApps,
    Zombies,
    Stales,
}

#[derive(Debug, Clone)]
enum ConfirmCloseTarget {
    BgApps(Vec<BackgroundApp>),
    Zombies(Vec<ZombieWorker>),
    Stales(Vec<StaleProcess>),
}

/// EcoQoS y compactacion de memoria: un AI Boost a la vez.
const MEMORY_LANE: Option<&str> = Some("memoria");

/// Sus tareas no informan porcentaje: se ven con barra animada y tiempo transcurrido.
impl TaskMessage for ProcBgMsg {}

enum ProcBgMsg {
    AiBoostDone {
        msg: String,
        origin: BoostOrigin,
        freed_mb: f64,
    },
    BgAppsScanned(Vec<BackgroundApp>),
    BgAppClosed(String),
    ZombiesScanned(Vec<ZombieWorker>),
    ZombieClosed(String),
    StalesScanned(Vec<StaleProcess>),
    StaleClosed(String),
}

const PROC_COLUMNS: &[TableColumn] = &[
    TableColumn::new("PID", 76.0, CellAlign::Right).min_width(58.0),
    TableColumn::new("PROCESO", 230.0, CellAlign::Left).min_width(120.0),
    TableColumn::new("CLASIFICACIÓN", 150.0, CellAlign::Center).min_width(96.0),
    TableColumn::new("CPU (%)", 86.0, CellAlign::Right).min_width(64.0),
    TableColumn::new("E/S MB/s", 94.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("RAM (MB)", 96.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("ECOQOS / E/S", 136.0, CellAlign::Center).min_width(90.0),
];

const BG_COLUMNS: &[TableColumn] = &[
    TableColumn::new("APP", 260.0, CellAlign::Left).min_width(130.0),
    TableColumn::new("PROCESOS", 92.0, CellAlign::Right).min_width(64.0),
    TableColumn::new("RAM (MB)", 98.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("CPU %", 78.0, CellAlign::Right).min_width(56.0),
    TableColumn::new("AL CERRAR", 360.0, CellAlign::Left).min_width(150.0),
];

const ZOMBIE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("PID", 82.0, CellAlign::Right).min_width(60.0),
    TableColumn::new("PROCESO", 180.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("RAM (MB)", 96.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("COMANDO", 480.0, CellAlign::Left).min_width(180.0),
];

const STALE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("PID", 76.0, CellAlign::Right).min_width(58.0),
    TableColumn::new("PROCESO", 190.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("TIPO", 150.0, CellAlign::Center).min_width(92.0),
    TableColumn::new("RAM (MB)", 92.0, CellAlign::Right).min_width(66.0),
    TableColumn::new("DETALLE", 470.0, CellAlign::Left).min_width(160.0),
];

pub struct ProcessesViewState {
    tracker: ProcessTracker,
    focus: FocusModeManager,
    processes: Vec<ProcessEntry>,
    proc_table: DataTableState,
    bg_table: DataTableState,
    zombie_table: DataTableState,
    stale_table: DataTableState,
    search: String,
    loaded_once: bool,
    guide_expanded: bool,
    bottom_tab: BottomSubTab,
    bg_apps: Vec<BackgroundApp>,
    zombies: Vec<ZombieWorker>,
    stales: Vec<StaleProcess>,
    status_banner: String,
    tasks: ViewTasks<ProcBgMsg>,
    confirm_modal: Option<ConfirmCloseTarget>,
    /// RAM libre que reporto el ultimo alivio automatico SRE, para retroalimentar la pausa.
    auto_relief_outcome: Option<f64>,
    pub audit_dirty: bool,
    /// Opcion de Configuracion "Modo eficiencia (EcoQoS) para programas de segundo plano": la
    /// siguen AI Boost y el alivio automatico (Enfriar siempre lo aplica).
    pub ecoqos_background: bool,
}

impl Default for ProcessesViewState {
    fn default() -> Self {
        // RAM (MB) de mayor a menor por defecto.
        let proc_table = DataTableState::sorted_by(5, false);
        Self {
            tracker: ProcessTracker::new(),
            focus: FocusModeManager::default(),
            processes: Vec::new(),
            proc_table,
            bg_table: DataTableState::default(),
            zombie_table: DataTableState::default(),
            stale_table: DataTableState::default(),
            search: String::new(),
            loaded_once: false,
            guide_expanded: false,
            bottom_tab: BottomSubTab::BgApps,
            bg_apps: Vec::new(),
            zombies: Vec::new(),
            stales: Vec::new(),
            status_banner: "Telemetría PDH de procesos activa (EcoQoS, Standby y Cazador MCP)."
                .to_string(),
            tasks: ViewTasks::new("Procesos"),
            confirm_modal: None,
            auto_relief_outcome: None,
            audit_dirty: false,
            ecoqos_background: true,
        }
    }
}

impl ProcessesViewState {
    pub fn busy_label(&self) -> Option<String> {
        self.tasks.busy_label()
    }

    /// Hay un AI Boost (manual, automatico o Enfriar) en marcha o en cola.
    pub fn boost_pending(&self) -> bool {
        self.tasks.has("boost")
    }

    pub fn focus_active(&self) -> bool {
        self.focus.active
    }

    /// MB liberados por el ultimo alivio automatico SRE terminado, si aun no se consumieron.
    pub fn take_auto_relief_outcome(&mut self) -> Option<f64> {
        self.auto_relief_outcome.take()
    }

    pub fn cleanup_on_exit(&mut self) {
        if self.focus.active {
            let _ = self.focus.exit();
        }
    }

    pub fn refresh_processes(&mut self) {
        self.processes = self.tracker.list_top_processes(60);
        self.loaded_once = true;
    }

    /// AI Boost manual (boton o bandeja): EcoQoS + compactacion acotada, con pausa de 2 min.
    pub fn trigger_ai_boost(&mut self) {
        self.trigger_boost(BoostOrigin::Manual);
    }

    /// Alivio automatico SRE por RAM baja: solo EcoQoS, sin compactar (regla antivirus v0.6.10).
    pub fn trigger_auto_relief(&mut self) {
        self.trigger_boost(BoostOrigin::Auto);
    }

    /// Modo Enfriar: solo EcoQoS en apps de segundo plano (sin compactar memoria).
    pub fn trigger_cool_boost(&mut self) {
        self.trigger_boost(BoostOrigin::Cool);
    }

    fn trigger_boost(&mut self, origin: BoostOrigin) {
        let ecoqos = boost_applies_ecoqos(origin, self.ecoqos_background);
        let title = match origin {
            BoostOrigin::Manual if ecoqos => "Aplicando AI Boost (RAM + EcoQoS)...",
            BoostOrigin::Manual => "Aplicando AI Boost (RAM)...",
            BoostOrigin::Auto => "Alivio automático de RAM (EcoQoS)...",
            BoostOrigin::Cool => "Enfriar: EcoQoS en apps de segundo plano...",
        };
        let setting = self.ecoqos_background;
        self.tasks
            .spawn("boost", title, MEMORY_LANE, false, move |tx| {
                let rep = run_ai_boost_for(origin, setting);
                let msg = boost_summary(origin, &rep, ecoqos);
                let (actor, action) = match origin {
                    BoostOrigin::Manual => ("IA Boost", "ai_boost"),
                    BoostOrigin::Auto => ("SRE Auto", "sre_auto"),
                    BoostOrigin::Cool => ("Enfriar", "cool_ecoqos"),
                };
                record_proc_audit(actor, action, &msg, rep.freed_mb);
                let _ = tx.send(ProcBgMsg::AiBoostDone {
                    msg,
                    origin,
                    freed_mb: rep.freed_mb,
                });
            });
    }

    /// Cambia el estado reversible de Modo Enfoque (EcoQoS + KeepAwake).
    pub fn toggle_focus_mode(&mut self) -> bool {
        if self.focus.active {
            let rep = self.focus.exit();
            let msg = format!(
                "Modo Enfoque desactivado: {} procesos restaurados a prioridad normal.",
                rep.restored_ecoqos
            );
            record_proc_audit("Modo Enfoque", "focus_exit", &msg, 0.0);
            self.status_banner = msg;
        } else {
            let rep = self.focus.enter();
            let msg = format!(
                "Modo Enfoque activado: {} apps secundarias en EcoQoS | KeepAwake={}.",
                rep.ecoqos_count,
                if rep.keep_awake { "SI" } else { "NO" }
            );
            record_proc_audit("Modo Enfoque", "focus_enter", &msg, 0.0);
            self.status_banner = msg;
        }
        self.audit_dirty = true;
        self.refresh_processes();
        self.focus.active
    }

    pub fn poll_bg(&mut self) {
        let mut need_proc_refresh = false;
        for msg in self.tasks.drain() {
            match msg {
                ProcBgMsg::AiBoostDone {
                    msg,
                    origin,
                    freed_mb,
                } => {
                    if origin == BoostOrigin::Auto {
                        self.auto_relief_outcome = Some(freed_mb);
                    }
                    self.status_banner = msg;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                }
                ProcBgMsg::BgAppsScanned(apps) => {
                    self.status_banner = format!(
                        "Apps en segundo plano sin ventana detectadas: {}.",
                        apps.len()
                    );
                    self.bg_apps = apps;
                    self.bg_table.clear_selection();
                }
                ProcBgMsg::BgAppClosed(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                }
                ProcBgMsg::ZombiesScanned(list) => {
                    self.status_banner =
                        format!("Workers IA huérfanos detectados: {}.", list.len());
                    self.zombies = list;
                }
                ProcBgMsg::ZombieClosed(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                }
                ProcBgMsg::StalesScanned(list) => {
                    self.status_banner = format!(
                        "Huérfanos, ventanas colgadas o restos detectados: {}.",
                        list.len()
                    );
                    self.stales = list;
                    self.stale_table.clear_selection();
                }
                ProcBgMsg::StaleClosed(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                }
            }
        }
        if need_proc_refresh {
            self.refresh_processes();
        }
    }

    fn proc_by_pid(&self, pid: usize) -> Option<&ProcessEntry> {
        self.processes.iter().find(|p| p.pid as usize == pid)
    }

    /// Cierra varias apps de segundo plano en una sola tarea de la cola.
    fn spawn_close_bg_apps(&mut self, apps: Vec<BackgroundApp>) {
        if apps.is_empty() {
            return;
        }
        let names: Vec<String> = apps.iter().map(|a| a.name.clone()).collect();
        self.bg_apps.retain(|a| !names.contains(&a.name));
        self.bg_table.clear_selection();
        let label = match apps.as_slice() {
            [one] => format!("Cerrando {}...", one.display),
            many => format!("Cerrando {} apps en segundo plano...", many.len()),
        };
        self.tasks.spawn(
            format!("cerrar:{}", names.join("|")),
            label,
            None,
            false,
            move |tx| {
                let mut ok_n = 0usize;
                let mut last = String::new();
                for app in &apps {
                    let (ok, msg) = close_background_app(app);
                    if ok {
                        ok_n += 1;
                        record_proc_audit("Procesos", "close_bg_app", &msg, app.ram_mb);
                    }
                    last = msg;
                }
                let summary = if apps.len() == 1 {
                    last
                } else {
                    format!("{ok_n} de {} apps en segundo plano cerradas.", apps.len())
                };
                let _ = tx.send(ProcBgMsg::BgAppClosed(summary));
            },
        );
    }

    /// Finaliza varios workers huerfanos en una sola tarea de la cola.
    fn spawn_close_zombies(&mut self, workers: Vec<ZombieWorker>) {
        if workers.is_empty() {
            return;
        }
        let pids: Vec<u32> = workers.iter().map(|z| z.pid).collect();
        self.zombies.retain(|z| !pids.contains(&z.pid));
        let key = format!(
            "finalizar:{}",
            pids.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("|")
        );
        let label = match workers.as_slice() {
            [one] => format!("Finalizando {} (PID {})...", one.name, one.pid),
            many => format!("Finalizando {} workers huérfanos...", many.len()),
        };
        self.tasks.spawn(key, label, None, false, move |tx| {
            let mut ok_n = 0usize;
            let mut last = String::new();
            for z in &workers {
                let (ok, msg) = terminate_zombie_worker(z.pid);
                if ok {
                    ok_n += 1;
                    record_proc_audit("Procesos", "terminate_zombie", &msg, z.ram_mb);
                }
                last = msg;
            }
            let summary = if workers.len() == 1 {
                last
            } else {
                format!("{ok_n} de {} workers huérfanos finalizados.", workers.len())
            };
            let _ = tx.send(ProcBgMsg::ZombieClosed(summary));
        });
    }

    /// Finaliza varios procesos residuales, cada uno con todo su arbol de hijos.
    fn spawn_close_stales(&mut self, items: Vec<StaleProcess>) {
        if items.is_empty() {
            return;
        }
        let pids: Vec<u32> = items.iter().map(|s| s.pid).collect();
        self.stales.retain(|s| !pids.contains(&s.pid));
        self.stale_table.clear_selection();
        let key = format!(
            "cerrar-arbol:{}",
            pids.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("|")
        );
        let label = match items.as_slice() {
            [one] => format!("Cerrando el árbol de {} (PID {})...", one.name, one.pid),
            many => format!("Cerrando {} árboles de procesos...", many.len()),
        };
        self.tasks.spawn(key, label, None, false, move |tx| {
            let mut ok_n = 0usize;
            let mut last = String::new();
            for s in &items {
                let (ok, msg) = terminate_stale_tree(s.pid);
                if ok {
                    ok_n += 1;
                    record_proc_audit("Procesos", "terminate_stale", &msg, s.ram_mb);
                }
                last = msg;
            }
            let summary = if items.len() == 1 {
                last
            } else {
                format!(
                    "{ok_n} de {} árboles de procesos residuales cerrados.",
                    items.len()
                )
            };
            let _ = tx.send(ProcBgMsg::StaleClosed(summary));
        });
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        if !self.loaded_once {
            self.refresh_processes();
        }

        draw_view_header(
            ui,
            pal,
            "Procesos y Optimización IA",
            "EcoQoS, compactación acotada (máx. 12 apps), Modo Enfoque reversible y cazador MCP.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "AI Boost (RAM + EcoQoS)",
                    Some(IconId::Process),
                    ActionRole::Primary,
                    !self.boost_pending(),
                )
                .clicked()
                {
                    self.trigger_ai_boost();
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Qué mejora esta vista (Procesos y Optimización IA)",
            &[
                "Aplica Modo Eficiencia Windows 11 (EcoQoS) y compresión segura sin tocar ventanas activas ni agentes en curso.",
                "Modo Enfoque suspende temporalmente procesos secundarios en segundo plano y mantiene el equipo despierto de forma reversible.",
                "Detecta apps sin ventana, workers Node/Python/uv huérfanos, ventanas colgadas y restos de instaladores; los cierra solo con confirmación.",
            ],
            &mut self.guide_expanded,
        );

        // Las filas de procesos se identifican por PID: la seleccion sobrevive al refresco.
        let selected_procs: Vec<ProcessEntry> = self
            .proc_table
            .selected_ids()
            .into_iter()
            .filter_map(|pid| self.proc_by_pid(pid).cloned())
            .collect();
        let mut ecoqos_targets: Vec<(ProcessEntry, bool)> = Vec::new();

        ui.horizontal_wrapped(|ui| {
            let focus_role = if self.focus.active {
                ActionRole::Restore
            } else {
                ActionRole::Ghost
            };
            let focus_lbl = if self.focus.active {
                "Modo Enfoque: ACTIVO"
            } else {
                "Modo Enfoque"
            };
            if trodai_button(
                ui,
                icons,
                pal,
                focus_lbl,
                Some(IconId::Power),
                focus_role,
                true,
            )
            .clicked()
            {
                let _ = self.toggle_focus_mode();
            }

            if trodai_button(
                ui,
                icons,
                pal,
                "Purgar Standby (Admin)",
                None,
                ActionRole::Move,
                true,
            )
            .clicked()
            {
                let (ok, msg) = purge_standby_memory_list();
                if ok {
                    record_proc_audit("Memoria", "purge_standby", &msg, 0.0);
                    self.audit_dirty = true;
                }
                self.status_banner = msg;
            }

            // Si todas las elegidas ya tienen EcoQoS se quita; si no, se aplica a las que faltan.
            let all_eco =
                !selected_procs.is_empty() && selected_procs.iter().all(|p| p.ecoqos_active);
            let eco_count = if all_eco {
                selected_procs.len()
            } else {
                selected_procs.iter().filter(|p| !p.ecoqos_active).count()
            };
            let eco_lbl = match (all_eco, eco_count) {
                (true, n) if n > 1 => format!("Quitar EcoQoS ({n})"),
                (true, _) => "Quitar EcoQoS Sel.".to_string(),
                (false, n) if n > 1 => format!("Aplicar EcoQoS ({n})"),
                (false, _) => "Aplicar EcoQoS Sel.".to_string(),
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &eco_lbl,
                None,
                ActionRole::Move,
                eco_count > 0,
            )
            .clicked()
            {
                ecoqos_targets = selected_procs
                    .iter()
                    .filter(|p| all_eco || !p.ecoqos_active)
                    .map(|p| (p.clone(), !all_eco))
                    .collect();
            }

            if icon_button(
                ui,
                icons,
                pal,
                IconId::Refresh,
                "Actualizar",
                ActionRole::Analyze,
                true,
            )
            .clicked()
            {
                self.refresh_processes();
            }

            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(180.0)
                    .hint_text("Filtrar proceso o PID..."),
            );
        });
        ui.add_space(6.0);

        let sum_tone = if self.focus.active {
            TagTone::Ok
        } else {
            TagTone::Neutral
        };
        let busy_lbl = self.busy_label();
        draw_summary_bar(
            ui,
            pal,
            sum_tone,
            &format!(
                "{} procesos visibles | {}",
                self.processes.len(),
                self.status_banner
            ),
            busy_lbl.as_deref(),
            "Procesos",
        );

        let needle = self.search.trim().to_ascii_lowercase();
        let mut filtered_indices: Vec<usize> = self
            .processes
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                needle.is_empty()
                    || p.name.to_ascii_lowercase().contains(&needle)
                    || p.pid.to_string().contains(&needle)
                    || p.role.to_ascii_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect();

        if let Some(col) = self.proc_table.sort_col {
            let asc = self.proc_table.sort_asc;
            filtered_indices.sort_by(|&ia, &ib| {
                let a = &self.processes[ia];
                let b = &self.processes[ib];
                let ord = match col {
                    0 => a.pid.cmp(&b.pid),
                    1 => a
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase()),
                    2 => a.role.cmp(b.role),
                    3 => a.cpu_pct.total_cmp(&b.cpu_pct),
                    4 => a.io_mb_s.total_cmp(&b.io_mb_s),
                    5 => a.ram_mb.total_cmp(&b.ram_mb),
                    _ => a.ecoqos_active.cmp(&b.ecoqos_active),
                };
                if asc {
                    ord
                } else {
                    ord.reverse()
                }
            });
        }

        let proc_rows: Vec<TableRow> = filtered_indices
            .iter()
            .map(|&idx| {
                let p = &self.processes[idx];
                let role_tone = match p.role {
                    "AGENTE_IA" => TagTone::Ok,
                    "SEGUNDO_PLANO" => TagTone::Warn,
                    _ => TagTone::Neutral,
                };
                let eco_txt = if p.ecoqos_active {
                    "ECOQOS ACTIVO"
                } else {
                    "Normal"
                };
                let eco_col = if p.ecoqos_active {
                    pal.tag_ok
                } else {
                    pal.text_muted
                };
                TableRow {
                    id: p.pid as usize,
                    cells: vec![
                        TableCell::mono(p.pid.to_string()).with_color(pal.text_secondary),
                        TableCell::text(&p.name),
                        TableCell::badge(p.role, role_tone),
                        TableCell::mono(format!("{:.1}%", p.cpu_pct)),
                        TableCell::mono(format!("{:.2}", p.io_mb_s)),
                        TableCell::mono(format!("{:.1}", p.ram_mb)),
                        TableCell::mono(eco_txt).with_color(eco_col),
                    ],
                }
            })
            .collect();

        let proc_avail_h = ui.available_height();
        let bottom_box_h = (proc_avail_h * 0.36).clamp(132.0, 224.0);
        let top_h = (proc_avail_h - bottom_box_h - 14.0).max(115.0);
        let bottom_tbl_h = (bottom_box_h - 52.0).max(78.0);
        draw_data_table(
            ui,
            "processes_main_table",
            pal,
            PROC_COLUMNS,
            &proc_rows,
            &mut self.proc_table,
            175.0,
            Some(top_h),
            "No hay procesos que coincidan con el filtro.",
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    let picked: Vec<ProcessEntry> = sel
                        .iter()
                        .filter_map(|pid| self.processes.iter().find(|p| p.pid as usize == *pid))
                        .cloned()
                        .collect();
                    let without: Vec<(ProcessEntry, bool)> = picked
                        .iter()
                        .filter(|p| !p.ecoqos_active)
                        .map(|p| (p.clone(), true))
                        .collect();
                    let with: Vec<(ProcessEntry, bool)> = picked
                        .iter()
                        .filter(|p| p.ecoqos_active)
                        .map(|p| (p.clone(), false))
                        .collect();
                    if !without.is_empty()
                        && crate::widgets::button(
                            menu_ui,
                            format!("Activar EcoQoS ({})", without.len()),
                        )
                        .clicked()
                    {
                        ecoqos_targets = without;
                        menu_ui.close_menu();
                    }
                    if !with.is_empty()
                        && crate::widgets::button(
                            menu_ui,
                            format!("Quitar EcoQoS ({})", with.len()),
                        )
                        .clicked()
                    {
                        ecoqos_targets = with;
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(
                        menu_ui,
                        format!("Copiar {} PID y nombres", picked.len()),
                    )
                    .clicked()
                    {
                        let text = picked
                            .iter()
                            .map(|p| format!("{} (PID {})", p.name, p.pid))
                            .collect::<Vec<_>>()
                            .join("\n");
                        menu_ui.ctx().copy_text(text);
                        menu_ui.close_menu();
                    }
                    return;
                }
                let Some(p) = self
                    .processes
                    .iter()
                    .find(|p| p.pid as usize == row_id)
                    .cloned()
                else {
                    return;
                };
                let lbl = if p.ecoqos_active {
                    "Quitar EcoQoS"
                } else {
                    "Activar EcoQoS (Eficiencia)"
                };
                if crate::widgets::button(menu_ui, lbl).clicked() {
                    let enable = !p.ecoqos_active;
                    ecoqos_targets = vec![(p.clone(), enable)];
                    menu_ui.close_menu();
                }
                if crate::widgets::button(menu_ui, "Copiar PID y nombre").clicked() {
                    menu_ui
                        .ctx()
                        .copy_text(format!("{} (PID {})", p.name, p.pid));
                    menu_ui.close_menu();
                }
            },
        );

        if !ecoqos_targets.is_empty() {
            let total = ecoqos_targets.len();
            let mut ok_n = 0usize;
            let mut last = String::new();
            for (p, enable) in &ecoqos_targets {
                let (ok, msg) = self.tracker.apply_manual_ecoqos(p.pid, &p.name, *enable);
                if ok {
                    ok_n += 1;
                }
                last = msg;
            }
            self.status_banner = if total == 1 {
                last
            } else {
                format!("EcoQoS cambiado en {ok_n} de {total} procesos.")
            };
            self.refresh_processes();
        }

        ui.add_space(6.0);

        // Panel inferior: Apps en segundo plano + Workers IA huerfanos (MCP)
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(8.0))
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (tab, lbl) in [
                        (BottomSubTab::BgApps, "Apps en segundo plano"),
                        (BottomSubTab::Zombies, "Workers IA huérfanos (MCP)"),
                        (BottomSubTab::Stales, "Huérfanos y colgados"),
                    ] {
                        let role = ActionRole::ModeTab {
                            selected: self.bottom_tab == tab,
                        };
                        if trodai_button(ui, icons, pal, lbl, None, role, true).clicked() {
                            self.bottom_tab = tab;
                        }
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| match self.bottom_tab {
                            BottomSubTab::BgApps => {
                                let sel_bg: Vec<BackgroundApp> = self
                                    .bg_table
                                    .selected_ids()
                                    .into_iter()
                                    .filter_map(|id| self.bg_apps.get(id).cloned())
                                    .collect();
                                let close_lbl = match sel_bg.len() {
                                    0 | 1 => "Cerrar Seleccionado".to_string(),
                                    n => format!("Cerrar Seleccionadas ({n})"),
                                };
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    &close_lbl,
                                    Some(IconId::Close),
                                    ActionRole::Risk,
                                    !sel_bg.is_empty(),
                                )
                                .clicked()
                                {
                                    self.confirm_modal = Some(ConfirmCloseTarget::BgApps(sel_bg));
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Buscar Apps 2do Plano",
                                    Some(IconId::Search),
                                    ActionRole::Analyze,
                                    !self.tasks.has("buscar-2do-plano"),
                                )
                                .clicked()
                                {
                                    self.tasks.spawn(
                                        "buscar-2do-plano",
                                        "Buscando apps sin ventana en segundo plano...",
                                        None,
                                        false,
                                        |tx| {
                                            let apps = list_closable_background_apps(
                                                MIN_BG_RAM_MB,
                                                MIN_BG_CPU_PCT,
                                            );
                                            let _ = tx.send(ProcBgMsg::BgAppsScanned(apps));
                                        },
                                    );
                                }
                            }
                            BottomSubTab::Stales => {
                                let sel_s: Vec<StaleProcess> = self
                                    .stale_table
                                    .selected_ids()
                                    .into_iter()
                                    .filter_map(|pid| {
                                        self.stales.iter().find(|s| s.pid as usize == pid).cloned()
                                    })
                                    .collect();
                                let fin_lbl = match sel_s.len() {
                                    0 | 1 => "Finalizar Árbol Sel.".to_string(),
                                    n => format!("Finalizar Árboles ({n})"),
                                };
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    &fin_lbl,
                                    Some(IconId::Close),
                                    ActionRole::Risk,
                                    !sel_s.is_empty(),
                                )
                                .clicked()
                                {
                                    self.confirm_modal = Some(ConfirmCloseTarget::Stales(sel_s));
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Buscar Huérfanos",
                                    Some(IconId::Search),
                                    ActionRole::Analyze,
                                    !self.tasks.has("buscar-huerfanos"),
                                )
                                .clicked()
                                {
                                    self.tasks.spawn(
                                        "buscar-huerfanos",
                                        "Buscando huérfanos, ventanas colgadas y restos...",
                                        None,
                                        false,
                                        |tx| {
                                            let list = detect_stale_processes();
                                            let _ = tx.send(ProcBgMsg::StalesScanned(list));
                                        },
                                    );
                                }
                            }
                            BottomSubTab::Zombies => {
                                let sel_z: Vec<ZombieWorker> = self
                                    .zombie_table
                                    .selected_ids()
                                    .into_iter()
                                    .filter_map(|pid| {
                                        self.zombies.iter().find(|z| z.pid as usize == pid).cloned()
                                    })
                                    .collect();
                                let fin_lbl = match sel_z.len() {
                                    0 | 1 => "Finalizar Worker Sel.".to_string(),
                                    n => format!("Finalizar Workers ({n})"),
                                };
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    &fin_lbl,
                                    Some(IconId::Close),
                                    ActionRole::Risk,
                                    !sel_z.is_empty(),
                                )
                                .clicked()
                                {
                                    self.confirm_modal = Some(ConfirmCloseTarget::Zombies(sel_z));
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Buscar Workers MCP",
                                    Some(IconId::Search),
                                    ActionRole::Analyze,
                                    !self.tasks.has("buscar-workers"),
                                )
                                .clicked()
                                {
                                    self.tasks.spawn(
                                        "buscar-workers",
                                        "Buscando workers Node/Python/uv huérfanos...",
                                        None,
                                        false,
                                        |tx| {
                                            let mut trk = ProcessTracker::new();
                                            let z = trk.detect_orphan_ai_workers(35.0);
                                            let _ = tx.send(ProcBgMsg::ZombiesScanned(z));
                                        },
                                    );
                                }
                            }
                        },
                    );
                });
                ui.add_space(6.0);

                match self.bottom_tab {
                    BottomSubTab::BgApps => {
                        let bg_rows: Vec<TableRow> = self
                            .bg_apps
                            .iter()
                            .enumerate()
                            .map(|(idx, app)| TableRow {
                                id: idx,
                                cells: vec![
                                    TableCell::text(&app.display),
                                    TableCell::mono(app.pids.len().to_string()),
                                    TableCell::mono(format!("{:.0} MB", app.ram_mb)),
                                    TableCell::mono(format!("{:.1}%", app.cpu_pct)),
                                    TableCell::text(app.caution).with_color(pal.text_secondary),
                                ],
                            })
                            .collect();
                        let mut ctx_bg: Vec<BackgroundApp> = Vec::new();
                        draw_data_table(
                            ui,
                            "proc_bg_table",
                            pal,
                            BG_COLUMNS,
                            &bg_rows,
                            &mut self.bg_table,
                            88.0,
                            Some(bottom_tbl_h),
                            "Pulsa 'Buscar Apps 2do Plano' para detectar programas sin ventana.",
                            |menu_ui, _row_id, sel: &[usize]| {
                                let picked: Vec<BackgroundApp> = sel
                                    .iter()
                                    .filter_map(|id| self.bg_apps.get(*id).cloned())
                                    .collect();
                                let lbl = match picked.len() {
                                    0 => return,
                                    1 => "Cerrar app...".to_string(),
                                    n => format!("Cerrar {n} apps..."),
                                };
                                if crate::widgets::button(menu_ui, lbl).clicked() {
                                    ctx_bg = picked;
                                    menu_ui.close_menu();
                                }
                            },
                        );
                        if !ctx_bg.is_empty() {
                            self.confirm_modal = Some(ConfirmCloseTarget::BgApps(ctx_bg));
                        }
                    }
                    BottomSubTab::Zombies => {
                        let z_rows: Vec<TableRow> = self
                            .zombies
                            .iter()
                            .map(|z| TableRow {
                                id: z.pid as usize,
                                cells: vec![
                                    TableCell::mono(z.pid.to_string()),
                                    TableCell::text(&z.name),
                                    TableCell::mono(format!("{:.1} MB", z.ram_mb)),
                                    TableCell::mono(&z.cmdline)
                                        .with_color(pal.text_secondary)
                                        .with_tooltip(&z.cmdline),
                                ],
                            })
                            .collect();
                        let mut ctx_z: Vec<ZombieWorker> = Vec::new();
                        draw_data_table(
                            ui,
                            "proc_zombie_table",
                            pal,
                            ZOMBIE_COLUMNS,
                            &z_rows,
                            &mut self.zombie_table,
                            88.0,
                            Some(bottom_tbl_h),
                            "Sin workers Node/Python/uv huérfanos detectados.",
                            |menu_ui, _row_id, sel: &[usize]| {
                                let picked: Vec<ZombieWorker> = sel
                                    .iter()
                                    .filter_map(|pid| {
                                        self.zombies
                                            .iter()
                                            .find(|z| z.pid as usize == *pid)
                                            .cloned()
                                    })
                                    .collect();
                                let lbl = match picked.len() {
                                    0 => return,
                                    1 => "Finalizar worker...".to_string(),
                                    n => format!("Finalizar {n} workers..."),
                                };
                                if crate::widgets::button(menu_ui, lbl).clicked() {
                                    ctx_z = picked;
                                    menu_ui.close_menu();
                                }
                            },
                        );
                        if !ctx_z.is_empty() {
                            self.confirm_modal = Some(ConfirmCloseTarget::Zombies(ctx_z));
                        }
                    }
                    BottomSubTab::Stales => {
                        let s_rows: Vec<TableRow> = self
                            .stales
                            .iter()
                            .map(|s| {
                                let tone = match s.kind {
                                    StaleKind::HungWindow => TagTone::Risk,
                                    StaleKind::Orphan => TagTone::Warn,
                                    StaleKind::InstallerLeftover => TagTone::Neutral,
                                };
                                TableRow {
                                    id: s.pid as usize,
                                    cells: vec![
                                        TableCell::mono(s.pid.to_string()),
                                        TableCell::text(&s.name),
                                        TableCell::badge(s.kind.label(), tone),
                                        TableCell::mono(format!("{:.1} MB", s.ram_mb)),
                                        TableCell::text(&s.detail)
                                            .with_color(pal.text_secondary)
                                            .with_tooltip(&s.detail),
                                    ],
                                }
                            })
                            .collect();
                        let mut ctx_s: Vec<StaleProcess> = Vec::new();
                        draw_data_table(
                            ui,
                            "proc_stale_table",
                            pal,
                            STALE_COLUMNS,
                            &s_rows,
                            &mut self.stale_table,
                            88.0,
                            Some(bottom_tbl_h),
                            "Sin huérfanos, ventanas colgadas ni restos de instaladores detectados.",
                            |menu_ui, _row_id, sel: &[usize]| {
                                let picked: Vec<StaleProcess> = sel
                                    .iter()
                                    .filter_map(|pid| {
                                        self.stales
                                            .iter()
                                            .find(|s| s.pid as usize == *pid)
                                            .cloned()
                                    })
                                    .collect();
                                let lbl = match picked.len() {
                                    0 => return,
                                    1 => "Finalizar árbol...".to_string(),
                                    n => format!("Finalizar {n} árboles..."),
                                };
                                if crate::widgets::button(menu_ui, lbl).clicked() {
                                    ctx_s = picked;
                                    menu_ui.close_menu();
                                }
                            },
                        );
                        if !ctx_s.is_empty() {
                            self.confirm_modal = Some(ConfirmCloseTarget::Stales(ctx_s));
                        }
                    }
                }
            });

        self.draw_confirm_modal(ctx, pal);
    }

    fn draw_confirm_modal(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let Some(target) = self.confirm_modal.clone() else {
            return;
        };
        let mut close = false;
        egui::Window::new("Confirmar cierre de proceso")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let text = match &target {
                    ConfirmCloseTarget::BgApps(apps) => match apps.as_slice() {
                        [app] => format!(
                            "Se cerrará '{}' ({} procesos, ~{:.0} MB).\n{}",
                            app.display,
                            app.pids.len(),
                            app.ram_mb,
                            app.caution
                        ),
                        many => {
                            let ram: f64 = many.iter().map(|a| a.ram_mb).sum();
                            let names: Vec<&str> =
                                many.iter().map(|a| a.display.as_str()).collect();
                            format!(
                                "Se cerrarán {} apps en segundo plano (~{ram:.0} MB):\n{}",
                                many.len(),
                                names.join(", ")
                            )
                        }
                    },
                    ConfirmCloseTarget::Zombies(list) => match list.as_slice() {
                        [z] => format!(
                            "Se finalizará el worker huérfano '{}' (PID {}, {:.1} MB).\n{}",
                            z.name, z.pid, z.ram_mb, z.cmdline
                        ),
                        many => {
                            let ram: f64 = many.iter().map(|z| z.ram_mb).sum();
                            format!(
                                "Se finalizarán {} workers huérfanos (~{ram:.0} MB).",
                                many.len()
                            )
                        }
                    },
                    ConfirmCloseTarget::Stales(list) => match list.as_slice() {
                        [s] => format!(
                            "Se cerrará el árbol de '{}' (PID {}, {:.1} MB).\n{}\nTambién se cerrarán sus procesos hijos.",
                            s.name, s.pid, s.ram_mb, s.detail
                        ),
                        many => {
                            let ram: f64 = many.iter().map(|s| s.ram_mb).sum();
                            let names: Vec<&str> = many.iter().map(|s| s.name.as_str()).collect();
                            format!(
                                "Se cerrarán {} árboles de procesos (~{ram:.0} MB):\n{}",
                                many.len(),
                                names.join(", ")
                            )
                        }
                    },
                };
                ui.label(egui::RichText::new(text).color(pal.text_primary));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Confirmar cierre").color(pal.tag_risk),
                            )
                            .fill(pal.tag_risk_bg)
                            .rounding(Rounding::ZERO),
                        )
                        .help("Confirmar cierre")
                        .clicked()
                    {
                        match &target {
                            ConfirmCloseTarget::BgApps(apps) => {
                                self.spawn_close_bg_apps(apps.clone());
                            }
                            ConfirmCloseTarget::Zombies(list) => {
                                self.spawn_close_zombies(list.clone());
                            }
                            ConfirmCloseTarget::Stales(list) => {
                                self.spawn_close_stales(list.clone());
                            }
                        }
                        close = true;
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .help("Cancelar")
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if close {
            self.confirm_modal = None;
        }
    }
}

fn boost_summary(origin: BoostOrigin, rep: &AiBoostReport, ecoqos: bool) -> String {
    match origin {
        // Con el modo eficiencia apagado en Configuracion no se menciona EcoQoS.
        BoostOrigin::Manual if !ecoqos && rep.trim_paused => {
            "AI Boost: compactación en pausa, la última fue hace menos de 2 min (protección antivirus). El modo eficiencia está apagado en Configuración.".to_string()
        }
        BoostOrigin::Manual if !ecoqos => format!(
            "AI Boost: {:.1} MB liberados | {} compactados (modo eficiencia apagado en Configuración).",
            rep.freed_mb, rep.trimmed_processes
        ),
        BoostOrigin::Manual if rep.trim_paused => format!(
            "AI Boost: EcoQoS en {} apps nuevas ({} ya estaban) | compactación en pausa: la última fue hace menos de 2 min (protección antivirus).",
            rep.ecoqos_applied, rep.ecoqos_already
        ),
        BoostOrigin::Manual => format!(
            "AI Boost: {:.1} MB liberados | EcoQoS en {} apps nuevas ({} ya estaban) | {} compactados.",
            rep.freed_mb, rep.ecoqos_applied, rep.ecoqos_already, rep.trimmed_processes
        ),
        BoostOrigin::Auto => {
            let effect = if rep.freed_mb < 1.0 {
                "sin efecto medible en RAM".to_string()
            } else {
                format!("{:.1} MB liberados", rep.freed_mb)
            };
            format!(
                "Alivio automático: EcoQoS en {} apps nuevas ({} ya estaban) | {}.",
                rep.ecoqos_applied, rep.ecoqos_already, effect
            )
        }
        BoostOrigin::Cool => {
            let effect = if rep.freed_mb < 1.0 {
                "sin efecto medible en RAM".to_string()
            } else {
                format!("{:.1} MB liberados", rep.freed_mb)
            };
            format!(
                "Enfriar: EcoQoS en {} apps nuevas ({} ya estaban) | {}.",
                rep.ecoqos_applied, rep.ecoqos_already, effect
            )
        }
    }
}

fn record_proc_audit(actor: &str, action: &str, detail: &str, freed_mb: f64) {
    if let Ok(policy) = SREPolicyEngine::new(None) {
        let _ = policy.record_audit_event(actor, action, detail, freed_mb);
    }
}
