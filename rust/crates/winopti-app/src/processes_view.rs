//! Vista nativa de Procesos, AI Boost, Modo Enfoque, Apps en segundo plano y Cazador MCP (M3).

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, Color32, FontId, Layout, Rounding, Stroke, Vec2};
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

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcSortCol {
    Ram,
    Cpu,
    Io,
    Name,
}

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

pub struct ProcessesViewState {
    tracker: ProcessTracker,
    focus: FocusModeManager,
    processes: Vec<ProcessEntry>,
    selected_pid: Option<u32>,
    search: String,
    sort_col: ProcSortCol,
    loaded_once: bool,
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
        Self {
            tracker: ProcessTracker::new(),
            focus: FocusModeManager::default(),
            processes: Vec::new(),
            selected_pid: None,
            search: String::new(),
            sort_col: ProcSortCol::Ram,
            loaded_once: false,
            bottom_tab: BottomSubTab::BgApps,
            bg_apps: Vec::new(),
            zombies: Vec::new(),
            status_banner:
                "Telemetria nativa de procesos activa (AI Boost, Modo Enfoque, EcoQoS y Cazador MCP)."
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

    pub fn focus_active(&self) -> bool {
        self.focus.active
    }

    pub fn cleanup_on_exit(&mut self) {
        if self.focus.active {
            let _ = self.focus.exit();
        }
    }

    pub fn refresh_processes(&mut self) {
        self.processes = self.tracker.list_top_processes(45);
        self.loaded_once = true;
    }

    pub fn trigger_ai_boost(&mut self) {
        if self.bg_rx.is_some() {
            return;
        }
        self.start_bg("Aplicando AI Boost...", |tx| {
            let rep = run_ai_boost(true, true, 120.0);
            let msg = format!(
                "AI Boost: {:.1} MB liberados | EcoQoS en {} apps | {} compactados.",
                rep.freed_mb, rep.ecoqos_applied, rep.trimmed_processes
            );
            record_proc_audit("IA Boost", "ai_boost", &msg, rep.freed_mb);
            let _ = tx.send(ProcBgMsg::AiBoostDone(msg));
        });
    }

    pub fn toggle_focus_mode(&mut self) {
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

    pub fn ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.loaded_once {
            self.refresh_processes();
        }
        let busy = self.is_busy();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Procesos y Optimizacion IA")
                        .size(19.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    egui::RichText::new(
                        "EcoQoS, compactacion acotada (max. 12 apps), Modo Enfoque reversible y cazador MCP",
                    )
                    .size(11.5)
                    .color(pal.text_secondary),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new("Compactar RAM y EcoQoS")
                            .fill(pal.bg_active)
                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                            .rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.trigger_ai_boost();
                }
            });
        });
        ui.add_space(6.0);

        // Barra de acciones SRE + controles por proceso
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let focus_lbl = if self.focus.active {
                        "Modo Enfoque: ACTIVO"
                    } else {
                        "Modo Enfoque (IA)"
                    };
                    if ui
                        .add(
                            egui::Button::new(focus_lbl)
                                .fill(if self.focus.active {
                                    pal.tag_ok_bg
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.focus.active {
                                        pal.tag_ok
                                    } else {
                                        pal.border_hairline
                                    },
                                )),
                        )
                        .clicked()
                    {
                        self.toggle_focus_mode();
                    }

                    if ui
                        .add(
                            egui::Button::new("Purgar Standby (Admin)")
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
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

                    let sel_proc = self
                        .selected_pid
                        .and_then(|pid| self.processes.iter().find(|p| p.pid == pid))
                        .cloned();
                    let eco_lbl = match &sel_proc {
                        Some(p) if p.ecoqos_active => "Quitar EcoQoS Sel.",
                        _ => "EcoQoS Sel.",
                    };
                    if ui
                        .add_enabled(
                            sel_proc.is_some(),
                            egui::Button::new(eco_lbl)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                        )
                        .clicked()
                    {
                        if let Some(p) = sel_proc {
                            let enable = !p.ecoqos_active;
                            let (_, msg) = self.tracker.apply_manual_ecoqos(p.pid, &p.name, enable);
                            self.status_banner = msg;
                            self.refresh_processes();
                        }
                    }

                    if ui.button("Actualizar").clicked() {
                        self.refresh_processes();
                    }

                    ui.separator();
                    ui.label("Filtrar:");
                    ui.add(egui::TextEdit::singleline(&mut self.search).desired_width(140.0));
                    for (col, lbl) in [
                        (ProcSortCol::Ram, "RAM"),
                        (ProcSortCol::Cpu, "CPU%"),
                        (ProcSortCol::Io, "E/S"),
                        (ProcSortCol::Name, "Nombre"),
                    ] {
                        let sel = self.sort_col == col;
                        if ui
                            .add(
                                egui::Button::new(lbl)
                                    .fill(if sel {
                                        pal.bg_active
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                            )
                            .clicked()
                        {
                            self.sort_col = col;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(&self.status_banner)
                        .font(FontId::monospace(10.5))
                        .color(pal.text_secondary),
                );
            });
        ui.add_space(6.0);

        // Lista de procesos activos ordenable
        let needle = self.search.trim().to_ascii_lowercase();
        let mut rows: Vec<ProcessEntry> = self
            .processes
            .iter()
            .filter(|p| needle.is_empty() || p.name.to_ascii_lowercase().contains(&needle))
            .cloned()
            .collect();
        match self.sort_col {
            ProcSortCol::Ram => rows.sort_by_key(|p| std::cmp::Reverse((p.ram_mb * 10.0) as u64)),
            ProcSortCol::Cpu => rows.sort_by_key(|p| std::cmp::Reverse((p.cpu_pct * 10.0) as u64)),
            ProcSortCol::Io => rows.sort_by_key(|p| std::cmp::Reverse((p.io_mb_s * 100.0) as u64)),
            ProcSortCol::Name => rows.sort_by(|a, b| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            }),
        }

        egui::Frame::none()
            .fill(pal.bg_table)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("proc_list_scroll")
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for p in &rows {
                            let is_sel = self.selected_pid == Some(p.pid);
                            ui.horizontal(|ui| {
                                let tone = match p.role {
                                    "SISTEMA" => TagTone::Neutral,
                                    "AGENTE_IA" => TagTone::Ok,
                                    "SEGUNDO_PLANO" => TagTone::Warn,
                                    _ => TagTone::Neutral,
                                };
                                draw_status_tag(ui, p.role, tone, pal);
                                if p.ecoqos_active {
                                    draw_status_tag(ui, "ECOQOS", TagTone::Ok, pal);
                                }
                                let row_txt = format!(
                                    "PID {:>6} | {:<24} | RAM {:>7.1} MB | CPU {:>5.1}% | E/S {:>5.2} MB/s",
                                    p.pid, p.name, p.ram_mb, p.cpu_pct, p.io_mb_s
                                );
                                if ui
                                    .selectable_label(
                                        is_sel,
                                        egui::RichText::new(row_txt)
                                            .font(FontId::monospace(10.5))
                                            .color(pal.text_primary),
                                    )
                                    .clicked()
                                {
                                    self.selected_pid = Some(p.pid);
                                }
                            });
                        }
                    });
            });
        ui.add_space(6.0);

        // Panel inferior: Apps en segundo plano + Workers IA huerfanos
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (tab, lbl) in [
                        (BottomSubTab::BgApps, "Apps en segundo plano"),
                        (BottomSubTab::Zombies, "Workers IA huerfanos (MCP)"),
                    ] {
                        let sel = self.bottom_tab == tab;
                        if ui
                            .add(
                                egui::Button::new(lbl)
                                    .fill(if sel { pal.bg_active } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                            )
                            .clicked()
                        {
                            self.bottom_tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match self.bottom_tab {
                        BottomSubTab::BgApps => {
                            if ui.add_enabled(!busy, egui::Button::new("Buscar apps 2o plano")).clicked() {
                                self.start_bg("Buscando apps sin ventana en segundo plano...", |tx| {
                                    let apps = list_closable_background_apps(MIN_BG_RAM_MB, MIN_BG_CPU_PCT);
                                    let _ = tx.send(ProcBgMsg::BgAppsScanned(apps));
                                });
                            }
                        }
                        BottomSubTab::Zombies => {
                            if ui.add_enabled(!busy, egui::Button::new("Buscar workers MCP")).clicked() {
                                self.start_bg("Buscando workers Node/Python/uv huerfanos...", |tx| {
                                    let mut trk = ProcessTracker::new();
                                    let z = trk.detect_orphan_ai_workers(35.0);
                                    let _ = tx.send(ProcBgMsg::ZombiesScanned(z));
                                });
                            }
                        }
                    });
                });
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .id_salt("proc_bottom_scroll")
                    .max_height(155.0)
                    .show(ui, |ui| match self.bottom_tab {
                        BottomSubTab::BgApps => {
                            if self.bg_apps.is_empty() {
                                ui.label(
                                    egui::RichText::new(
                                        "Pulsa 'Buscar apps 2o plano' para detectar programas sin ventana consumiendo RAM/CPU.",
                                    )
                                    .color(pal.text_muted),
                                );
                                return;
                            }
                            for app in &self.bg_apps {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new("Cerrar")
                                                .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
                                        )
                                        .clicked()
                                    {
                                        self.confirm_modal = Some(ConfirmCloseTarget::BgApp(app.clone()));
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} ({} proc | {:.0} MB | {:.1}% CPU) - {}",
                                            app.display,
                                            app.pids.len(),
                                            app.ram_mb,
                                            app.cpu_pct,
                                            app.caution
                                        ))
                                        .font(FontId::monospace(10.5)),
                                    );
                                });
                            }
                        }
                        BottomSubTab::Zombies => {
                            if self.zombies.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin workers Node/Python/uv huerfanos detectados.")
                                        .color(pal.text_muted),
                                );
                                return;
                            }
                            for z in &self.zombies {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new("Finalizar")
                                                .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
                                        )
                                        .clicked()
                                    {
                                        self.confirm_modal = Some(ConfirmCloseTarget::Zombie(z.clone()));
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "PID {} (PPID {} muerto) | {} | {:.1} MB | {}",
                                            z.pid, z.ppid, z.name, z.ram_mb, z.cmdline
                                        ))
                                        .font(FontId::monospace(10.5)),
                                    );
                                });
                            }
                        }
                    });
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
                            egui::Button::new("Confirmar cierre")
                                .fill(pal.tag_risk_bg)
                                .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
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
                    if ui.button("Cancelar").clicked() {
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
