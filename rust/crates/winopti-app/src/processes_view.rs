//! Vista nativa M3 homologada: Procesos y Optimizacion IA con tablas estructuradas y Modo Enfoque sincronizado.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Color32, Rounding, Stroke, Vec2};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_process::background_apps::{
    close_background_app, list_closable_background_apps, BackgroundApp, MIN_BG_CPU_PCT,
    MIN_BG_RAM_MB,
};
use winopti_process::process_manager::{
    run_ai_boost, terminate_zombie_worker, FocusModeManager, ProcessEntry, ProcessTracker,
    ZombieWorker,
};
use winopti_win32::purge_standby_memory_list;

use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{TagTone, TrodaiPalette};
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomSubTab {
    BgApps,
    Zombies,
}

#[derive(Debug, Clone)]
enum ConfirmCloseTarget {
    BgApp(BackgroundApp),
    Zombie(ZombieWorker),
}

enum ProcBgMsg {
    AiBoostDone(String),
    BgAppsScanned(Vec<BackgroundApp>),
    BgAppClosed(String),
    ZombiesScanned(Vec<ZombieWorker>),
    ZombieClosed(String),
}

const PROC_COLUMNS: &[TableColumn] = &[
    TableColumn::new("PID", 76.0, CellAlign::Right).min_width(58.0),
    TableColumn::new("PROCESO", 230.0, CellAlign::Left).min_width(120.0),
    TableColumn::new("CLASIFICACION", 150.0, CellAlign::Center).min_width(96.0),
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

pub struct ProcessesViewState {
    tracker: ProcessTracker,
    focus: FocusModeManager,
    processes: Vec<ProcessEntry>,
    proc_table: DataTableState,
    bg_table: DataTableState,
    zombie_table: DataTableState,
    search: String,
    loaded_once: bool,
    guide_expanded: bool,
    bottom_tab: BottomSubTab,
    bg_apps: Vec<BackgroundApp>,
    zombies: Vec<ZombieWorker>,
    status_banner: String,
    bg_rx: Option<(String, Receiver<ProcBgMsg>)>,
    confirm_modal: Option<ConfirmCloseTarget>,
    pub audit_dirty: bool,
}

impl Default for ProcessesViewState {
    fn default() -> Self {
        let proc_table = DataTableState {
            sort_col: Some(5), // RAM (MB) desc por defecto
            sort_asc: false,
            ..Default::default()
        };
        Self {
            tracker: ProcessTracker::new(),
            focus: FocusModeManager::default(),
            processes: Vec::new(),
            proc_table,
            bg_table: DataTableState::default(),
            zombie_table: DataTableState::default(),
            search: String::new(),
            loaded_once: false,
            guide_expanded: false,
            bottom_tab: BottomSubTab::BgApps,
            bg_apps: Vec::new(),
            zombies: Vec::new(),
            status_banner: "Telemetria PDH de procesos activa (EcoQoS, Standby y Cazador MCP)."
                .to_string(),
            bg_rx: None,
            confirm_modal: None,
            audit_dirty: false,
        }
    }
}

impl ProcessesViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn busy_label(&self) -> Option<&str> {
        self.bg_rx.as_ref().map(|(lbl, _)| lbl.as_str())
    }

    pub fn focus_active(&self) -> bool {
        self.focus.active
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

    pub fn trigger_ai_boost(&mut self) {
        if self.bg_rx.is_some() {
            return;
        }
        self.start_bg("Aplicando AI Boost (RAM + EcoQoS)...", |tx| {
            let rep = run_ai_boost(true, true, 120.0);
            let msg = format!(
                "AI Boost: {:.1} MB liberados | EcoQoS en {} apps | {} compactados.",
                rep.freed_mb, rep.ecoqos_applied, rep.trimmed_processes
            );
            record_proc_audit("IA Boost", "ai_boost", &msg, rep.freed_mb);
            let _ = tx.send(ProcBgMsg::AiBoostDone(msg));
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
        let Some((_, rx)) = self.bg_rx.as_ref() else {
            return;
        };
        let mut done = false;
        let mut need_proc_refresh = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ProcBgMsg::AiBoostDone(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                    done = true;
                }
                ProcBgMsg::BgAppsScanned(apps) => {
                    self.status_banner = format!(
                        "Apps en segundo plano sin ventana detectadas: {}.",
                        apps.len()
                    );
                    self.bg_apps = apps;
                    done = true;
                }
                ProcBgMsg::BgAppClosed(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                    done = true;
                }
                ProcBgMsg::ZombiesScanned(list) => {
                    self.status_banner =
                        format!("Workers IA huerfanos detectados: {}.", list.len());
                    self.zombies = list;
                    done = true;
                }
                ProcBgMsg::ZombieClosed(m) => {
                    self.status_banner = m;
                    self.audit_dirty = true;
                    need_proc_refresh = true;
                    done = true;
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
        if need_proc_refresh {
            self.refresh_processes();
        }
    }

    fn start_bg<F>(&mut self, title: &str, f: F)
    where
        F: FnOnce(mpsc::Sender<ProcBgMsg>) + Send + 'static,
    {
        if self.bg_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.status_banner = title.to_string();
        self.bg_rx = Some((title.to_string(), rx));
        thread::spawn(move || f(tx));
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
        let busy = self.is_busy();

        draw_view_header(
            ui,
            pal,
            "Procesos y Optimizacion IA",
            "EcoQoS, compactacion acotada (max. 12 apps), Modo Enfoque reversible y cazador MCP.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "AI Boost (RAM + EcoQoS)",
                    Some(IconId::Process),
                    ActionRole::Primary,
                    !busy,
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
            "Que mejora esta vista (Procesos y Optimizacion IA)",
            &[
                "Aplica Modo Eficiencia Windows 11 (EcoQoS) y compresion segura sin tocar ventanas activas ni agentes en curso.",
                "Modo Enfoque suspende temporalmente procesos secundarios en segundo plano y mantiene el equipo despierto de forma reversible.",
                "Detecta aplicaciones en segundo plano sin ventana y workers Node/Python/uv huerfanos (PPID muerto).",
            ],
            &mut self.guide_expanded,
        );

        let selected_proc = self
            .proc_table
            .selected_row
            .and_then(|id| self.processes.get(id).cloned());
        let mut toggle_ecoqos_target: Option<ProcessEntry> = None;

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
                ActionRole::Ghost,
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

            let eco_lbl = match &selected_proc {
                Some(p) if p.ecoqos_active => "Quitar EcoQoS Sel.",
                _ => "Aplicar EcoQoS Sel.",
            };
            if trodai_button(
                ui,
                icons,
                pal,
                eco_lbl,
                None,
                ActionRole::Move,
                selected_proc.is_some(),
            )
            .clicked()
            {
                toggle_ecoqos_target = selected_proc.clone();
            }

            if trodai_button(
                ui,
                icons,
                pal,
                "Actualizar",
                Some(IconId::Refresh),
                ActionRole::Ghost,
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
        draw_summary_bar(
            ui,
            pal,
            sum_tone,
            &format!(
                "{} procesos visibles | {}",
                self.processes.len(),
                self.status_banner
            ),
            self.busy_label(),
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
                    id: idx,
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
            |menu_ui, row_id| {
                let Some(p) = self.processes.get(row_id).cloned() else {
                    return;
                };
                let lbl = if p.ecoqos_active {
                    "Quitar EcoQoS"
                } else {
                    "Activar EcoQoS (Eficiencia)"
                };
                if menu_ui.button(lbl).clicked() {
                    toggle_ecoqos_target = Some(p.clone());
                    menu_ui.close_menu();
                }
                if menu_ui.button("Copiar PID y nombre").clicked() {
                    menu_ui
                        .ctx()
                        .copy_text(format!("{} (PID {})", p.name, p.pid));
                    menu_ui.close_menu();
                }
            },
        );

        if let Some(p) = toggle_ecoqos_target {
            let enable = !p.ecoqos_active;
            let (_, msg) = self.tracker.apply_manual_ecoqos(p.pid, &p.name, enable);
            self.status_banner = msg;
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
                        (BottomSubTab::Zombies, "Workers IA huerfanos (MCP)"),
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
                                let sel_bg = self
                                    .bg_table
                                    .selected_row
                                    .and_then(|id| self.bg_apps.get(id).cloned());
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Cerrar Seleccionado",
                                    Some(IconId::Close),
                                    ActionRole::Risk,
                                    !busy && sel_bg.is_some(),
                                )
                                .clicked()
                                {
                                    if let Some(app) = sel_bg {
                                        self.confirm_modal = Some(ConfirmCloseTarget::BgApp(app));
                                    }
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Buscar Apps 2do Plano",
                                    Some(IconId::Refresh),
                                    ActionRole::Ghost,
                                    !busy,
                                )
                                .clicked()
                                {
                                    self.start_bg(
                                        "Buscando apps sin ventana en segundo plano...",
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
                            BottomSubTab::Zombies => {
                                let sel_z = self
                                    .zombie_table
                                    .selected_row
                                    .and_then(|id| self.zombies.get(id).cloned());
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Finalizar Worker Sel.",
                                    Some(IconId::Close),
                                    ActionRole::Risk,
                                    !busy && sel_z.is_some(),
                                )
                                .clicked()
                                {
                                    if let Some(z) = sel_z {
                                        self.confirm_modal = Some(ConfirmCloseTarget::Zombie(z));
                                    }
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Buscar Workers MCP",
                                    Some(IconId::Refresh),
                                    ActionRole::Ghost,
                                    !busy,
                                )
                                .clicked()
                                {
                                    self.start_bg(
                                        "Buscando workers Node/Python/uv huerfanos...",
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
                        let mut ctx_bg: Option<BackgroundApp> = None;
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
                            |menu_ui, row_id| {
                                if let Some(app) = self.bg_apps.get(row_id).cloned() {
                                    if menu_ui
                                        .add_enabled(!busy, egui::Button::new("Cerrar app..."))
                                        .clicked()
                                    {
                                        ctx_bg = Some(app);
                                        menu_ui.close_menu();
                                    }
                                }
                            },
                        );
                        if let Some(app) = ctx_bg {
                            self.confirm_modal = Some(ConfirmCloseTarget::BgApp(app));
                        }
                    }
                    BottomSubTab::Zombies => {
                        let z_rows: Vec<TableRow> = self
                            .zombies
                            .iter()
                            .enumerate()
                            .map(|(idx, z)| TableRow {
                                id: idx,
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
                        let mut ctx_z: Option<ZombieWorker> = None;
                        draw_data_table(
                            ui,
                            "proc_zombie_table",
                            pal,
                            ZOMBIE_COLUMNS,
                            &z_rows,
                            &mut self.zombie_table,
                            88.0,
                            Some(bottom_tbl_h),
                            "Sin workers Node/Python/uv huerfanos detectados.",
                            |menu_ui, row_id| {
                                if let Some(z) = self.zombies.get(row_id).cloned() {
                                    if menu_ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new("Finalizar worker..."),
                                        )
                                        .clicked()
                                    {
                                        ctx_z = Some(z);
                                        menu_ui.close_menu();
                                    }
                                }
                            },
                        );
                        if let Some(z) = ctx_z {
                            self.confirm_modal = Some(ConfirmCloseTarget::Zombie(z));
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
                    ConfirmCloseTarget::BgApp(app) => format!(
                        "Se cerrara '{}' ({} procesos, ~{:.0} MB).\n{}",
                        app.display,
                        app.pids.len(),
                        app.ram_mb,
                        app.caution
                    ),
                    ConfirmCloseTarget::Zombie(z) => format!(
                        "Se finalizara el worker huerfano '{}' (PID {}, {:.1} MB).\n{}",
                        z.name, z.pid, z.ram_mb, z.cmdline
                    ),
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
                            .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        match &target {
                            ConfirmCloseTarget::BgApp(app) => {
                                let app_c = app.clone();
                                self.bg_apps.retain(|a| a.name != app_c.name);
                                self.start_bg("Cerrando app en segundo plano...", move |tx| {
                                    let (ok, msg) = close_background_app(&app_c);
                                    if ok {
                                        record_proc_audit(
                                            "Procesos",
                                            "close_bg_app",
                                            &msg,
                                            app_c.ram_mb,
                                        );
                                    }
                                    let _ = tx.send(ProcBgMsg::BgAppClosed(msg));
                                });
                            }
                            ConfirmCloseTarget::Zombie(z) => {
                                let z_c = z.clone();
                                self.zombies.retain(|it| it.pid != z_c.pid);
                                self.start_bg("Finalizando worker huerfano...", move |tx| {
                                    let (ok, msg) = terminate_zombie_worker(z_c.pid);
                                    if ok {
                                        record_proc_audit(
                                            "Procesos",
                                            "terminate_zombie",
                                            &msg,
                                            z_c.ram_mb,
                                        );
                                    }
                                    let _ = tx.send(ProcBgMsg::ZombieClosed(msg));
                                });
                            }
                        }
                        close = true;
                    }
                    if ui
                        .add(
                            egui::Button::new("Cancelar")
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::ZERO),
                        )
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

fn record_proc_audit(actor: &str, action: &str, detail: &str, freed_mb: f64) {
    if let Ok(policy) = SREPolicyEngine::new(None) {
        let _ = policy.record_audit_event(actor, action, detail, freed_mb);
    }
}
