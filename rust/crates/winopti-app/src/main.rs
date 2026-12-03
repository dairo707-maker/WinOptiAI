//! WinOptiAI 1.0.0-alpha.1 (100 % Rust + egui) — Shell arquitectonico TRODAI y vista Resumen en vivo.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about_updater_dialog;
mod apps_view;
mod charts;
mod maintenance_view;
mod motion;
mod notifications_drawer;
mod preview;
mod processes_view;
mod startup_view;
mod storage_view;
mod theme;
mod thermal_bios_view;
mod tour_dialog;
mod treemap;

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, Rounding, Sense, Stroke, TextureHandle,
    Vec2,
};

use winopti_core::i18n::{detect_default_language, tr, Lang};
use winopti_core::metrics_history::{
    epoch_now, load_audit_events, AuditEvent, MetricSample, MetricsStore, RANGE_24H, RANGE_7D,
};
use winopti_core::safety_guard::default_app_data_dir;
use winopti_core::sre_policy::{AuditRecord, SREPolicyConfig, SREPolicyEngine};
use winopti_core::updater::APP_VERSION;
use winopti_process::telemetry::{
    diagnose_bottleneck, BottleneckDiagnosis, BottleneckTone, LiveSystemTelemetry,
    SustainedBottleneckMonitor, TelemetrySampler,
};
use winopti_win32::{
    apply_window_theme_for_current_thread, disk_usage_gb, get_memory_snapshot, is_user_admin,
    set_app_user_model_id, MemorySnapshot, SingleInstanceGuard, SystemTrayHandle, TrayCommand,
};

use crate::about_updater_dialog::AboutUpdaterDialogState;
use crate::apps_view::AppsViewState;
use crate::charts::{draw_system_gauges, draw_time_series_chart, GaugeItem, TimeSeriesChartArgs};
use crate::maintenance_view::MaintenanceViewState;
use crate::motion::{draw_polygonal_mesh, MotionPerformanceGuard};
use crate::notifications_drawer::NotificationsDrawerState;
use crate::processes_view::ProcessesViewState;
use crate::startup_view::StartupViewState;
use crate::storage_view::StorageViewState;
use crate::theme::{
    apply_trodai_style, draw_status_tag, get_palette, install_embedded_fonts, rasterize_svg,
    TagTone, TrodaiPalette, BRAND_SVG, LOGO_SVG,
};
use crate::thermal_bios_view::ThermalBiosViewState;
use crate::tour_dialog::TourDialogState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Resumen,
    Almacenamiento,
    Procesos,
    TermicaBios,
    Aplicaciones,
    Inicio,
    Mantenimiento,
}

impl NavTab {
    const ALL: [NavTab; 7] = [
        NavTab::Resumen,
        NavTab::Almacenamiento,
        NavTab::Procesos,
        NavTab::TermicaBios,
        NavTab::Aplicaciones,
        NavTab::Inicio,
        NavTab::Mantenimiento,
    ];

    fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(NavTab::Resumen)
    }

    fn title_i18n(self, lang: Lang) -> &'static str {
        let key = match self {
            NavTab::Resumen => "nav_overview",
            NavTab::Almacenamiento => "nav_storage",
            NavTab::Procesos => "nav_processes",
            NavTab::TermicaBios => "nav_thermal",
            NavTab::Aplicaciones => "nav_apps",
            NavTab::Inicio => "nav_startup",
            NavTab::Mantenimiento => "nav_maintenance",
        };
        tr(lang, key)
    }

    fn milestone(self) -> &'static str {
        match self {
            NavTab::Resumen => "M3 (En vivo - solo lectura)",
            NavTab::Almacenamiento => "M2: Limpieza, BLAKE3, Treemap y Cuarentena",
            NavTab::Procesos => "M3: Telemetria PDH, AI Boost y Modo Enfoque",
            NavTab::TermicaBios => "M4: Perfiles powercfg, S.M.A.R.T. y BIOS",
            NavTab::Aplicaciones => "M5: Inventario Registro + winget y ULTIMO USO",
            NavTab::Inicio => "M5: Semaforo de arranque y Uptime",
            NavTab::Mantenimiento => "M4: Registro roto, TRIM/Defrag y espacio Windows",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorSubTab {
    Historial,
    Registro,
}

struct WinOptiRustApp {
    policy_ro: SREPolicyEngine,
    config: SREPolicyConfig,
    dark_mode: bool,
    is_admin: bool,
    active_tab: NavTab,
    monitor_tab: MonitorSubTab,
    chart_range: i64,
    secondary_io: bool,

    telemetry: TelemetrySampler,
    live: LiveSystemTelemetry,
    bottleneck_monitor: SustainedBottleneckMonitor,
    sustained_alert: Option<BottleneckDiagnosis>,
    mem: MemorySnapshot,
    disk_free_gb: f64,
    disk_total_gb: f64,
    samples: Vec<MetricSample>,
    events: Vec<AuditEvent>,
    audit_rows: Vec<AuditRecord>,
    metrics_status: String,

    last_sample: Instant,
    last_db_reload: Instant,
    motion_guard: MotionPerformanceGuard,
    anim_start: Instant,
    nav_pill_y: f32,
    range_pill_x: f32,
    dwm_theme_applied: Option<bool>,

    logo_tex: Option<TextureHandle>,
    brand_tex_dark: Option<TextureHandle>,
    brand_tex_light: Option<TextureHandle>,
    textures_loaded: bool,
    storage: StorageViewState,
    processes: ProcessesViewState,
    thermal_bios: ThermalBiosViewState,
    apps: AppsViewState,
    startup: StartupViewState,
    maintenance: MaintenanceViewState,
    lang: Lang,
    tour: TourDialogState,
    about_updater: AboutUpdaterDialogState,
    notifications: NotificationsDrawerState,
    _tray: Option<SystemTrayHandle>,
    tray_rx: Option<Receiver<TrayCommand>>,
}

impl WinOptiRustApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_embedded_fonts(&cc.egui_ctx);
        let policy_ro = SREPolicyEngine::open_readonly(None);
        let config = policy_ro.config.clone();
        let dark_mode = config.theme_mode != "light";
        let lang = if config.language.trim().is_empty() {
            detect_default_language()
        } else {
            Lang::from_code(&config.language)
        };
        let (tray_handle, tray_rx) = match SystemTrayHandle::start("WinOptiAI v1.0.0 — TRODAI") {
            Some((h, r)) => (Some(h), Some(r)),
            None => (None, None),
        };
        let pal = get_palette(dark_mode);
        apply_trodai_style(&cc.egui_ctx, &pal);

        let mut telemetry = TelemetrySampler::new();
        let live = telemetry.sample();
        let mem = get_memory_snapshot();
        let (disk_free_gb, disk_total_gb) = disk_usage_gb("C:\\").unwrap_or((0.0, 0.0));

        let mut app = Self {
            policy_ro,
            config,
            dark_mode,
            is_admin: is_user_admin(),
            active_tab: NavTab::Resumen,
            monitor_tab: MonitorSubTab::Historial,
            chart_range: RANGE_24H,
            secondary_io: false,
            telemetry,
            live,
            bottleneck_monitor: SustainedBottleneckMonitor::new(30.0, 600.0),
            sustained_alert: None,
            mem,
            disk_free_gb,
            disk_total_gb,
            samples: Vec::new(),
            events: Vec::new(),
            audit_rows: Vec::new(),
            metrics_status: String::new(),
            last_sample: Instant::now() - Duration::from_secs(5),
            last_db_reload: Instant::now() - Duration::from_secs(60),
            motion_guard: MotionPerformanceGuard::default(),
            anim_start: Instant::now(),
            nav_pill_y: 0.0,
            range_pill_x: 0.0,
            dwm_theme_applied: None,
            logo_tex: None,
            brand_tex_dark: None,
            brand_tex_light: None,
            textures_loaded: false,
            storage: StorageViewState::default(),
            processes: ProcessesViewState::default(),
            thermal_bios: ThermalBiosViewState::default(),
            apps: AppsViewState::default(),
            startup: StartupViewState::default(),
            maintenance: MaintenanceViewState::default(),
            lang,
            tour: TourDialogState::default(),
            about_updater: AboutUpdaterDialogState::default(),
            notifications: NotificationsDrawerState::default(),
            _tray: tray_handle,
            tray_rx,
        };
        app.notifications.ensure_loaded_ro();
        app.reload_history_ro();
        app
    }

    fn ensure_textures(&mut self, ctx: &egui::Context) {
        if self.textures_loaded {
            return;
        }
        self.textures_loaded = true;
        if let Some(img) = rasterize_svg(LOGO_SVG, 64, None) {
            self.logo_tex =
                Some(ctx.load_texture("winoptiai_logo", img, egui::TextureOptions::LINEAR));
        }
        if let Some(img) = rasterize_svg(BRAND_SVG, 32, Some("#94A3B8")) {
            self.brand_tex_dark =
                Some(ctx.load_texture("trodai_brand_dark", img, egui::TextureOptions::LINEAR));
        }
        if let Some(img) = rasterize_svg(BRAND_SVG, 32, Some("#4A5568")) {
            self.brand_tex_light =
                Some(ctx.load_texture("trodai_brand_light", img, egui::TextureOptions::LINEAR));
        }
    }

    fn refresh_live_telemetry(&mut self) {
        self.mem = get_memory_snapshot();
        if let Some((f, t)) = disk_usage_gb("C:\\") {
            self.disk_free_gb = f;
            self.disk_total_gb = t;
        }
        self.live = self.telemetry.sample();
        let diag = diagnose_bottleneck(
            &self.live,
            self.mem.used_pct,
            self.mem.free_gb,
            self.config.ram_threshold_gb,
        );
        if let Some(alert) = self
            .bottleneck_monitor
            .feed(&diag, self.anim_start.elapsed().as_secs_f64())
        {
            self.sustained_alert = Some(alert);
        } else if diag.tone != BottleneckTone::Risk {
            self.sustained_alert = None;
        }
        if self.active_tab == NavTab::Procesos {
            self.processes.refresh_processes();
        }
        self.last_sample = Instant::now();
    }

    fn reload_history_ro(&mut self) {
        let app_dir = default_app_data_dir();
        let db_path = app_dir.join("metrics.sqlite");
        if db_path.exists() {
            match MetricsStore::open_readonly(db_path) {
                Ok(store) => {
                    let now = epoch_now();
                    match store.query(self.chart_range, Some(now), 720) {
                        Ok(rows) => {
                            let total = store.count().unwrap_or(rows.len());
                            self.samples = rows;
                            self.metrics_status = format!(
                                "metrics.sqlite: {} muestras totales (solo lectura)",
                                total
                            );
                        }
                        Err(e) => {
                            self.samples.clear();
                            self.metrics_status = format!("Error leyendo muestras: {e}");
                        }
                    }
                }
                Err(e) => {
                    self.metrics_status = format!("No se pudo abrir metrics.sqlite: {e}");
                }
            }
        } else {
            self.metrics_status =
                "metrics.sqlite no encontrado todavia en %LOCALAPPDATA%\\WinOptiAI".to_string();
        }
        let all_events = load_audit_events(&self.policy_ro.audit_path, 0.0);
        let cutoff = (epoch_now() - self.chart_range) as f64;
        self.events = all_events.into_iter().filter(|e| e.ts >= cutoff).collect();
        self.audit_rows = self.policy_ro.read_recent_audit(40);
        self.last_db_reload = Instant::now();
    }
}

impl eframe::App for WinOptiRustApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ensure_textures(ctx);
        self.storage.poll_bg();
        self.processes.poll_bg();
        self.thermal_bios.poll_bg();
        self.apps.poll_bg();
        self.startup.poll_bg();
        self.maintenance.poll_bg();
        if self.about_updater.poll_bg() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let mut tray_cmds = Vec::new();
        if let Some(ref rx) = self.tray_rx {
            while let Ok(c) = rx.try_recv() {
                tray_cmds.push(c);
            }
        }
        for cmd in tray_cmds {
            match cmd {
                TrayCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayCommand::ToggleFocus => {
                    self.active_tab = NavTab::Procesos;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayCommand::CheckUpdates => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.about_updater.open = true;
                    self.about_updater.spawn_check();
                }
                TrayCommand::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if self.storage.audit_dirty
            || self.processes.audit_dirty
            || self.thermal_bios.audit_dirty
            || self.apps.audit_dirty
            || self.startup.audit_dirty
            || self.maintenance.audit_dirty
        {
            self.storage.audit_dirty = false;
            self.processes.audit_dirty = false;
            self.thermal_bios.audit_dirty = false;
            self.apps.audit_dirty = false;
            self.startup.audit_dirty = false;
            self.maintenance.audit_dirty = false;
            self.reload_history_ro();
        }
        if self.dwm_theme_applied != Some(self.dark_mode) {
            apply_window_theme_for_current_thread(self.dark_mode);
            self.dwm_theme_applied = Some(self.dark_mode);
        }
        if self.last_sample.elapsed() >= Duration::from_secs(2) {
            self.refresh_live_telemetry();
        }
        if self.last_db_reload.elapsed() >= Duration::from_secs(30) {
            self.reload_history_ro();
        }

        let animate = self.motion_guard.should_animate(false);
        let phase = if animate {
            self.anim_start.elapsed().as_secs_f32() * 0.75
        } else {
            0.0
        };
        if animate {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if self.storage.is_busy()
            || self.processes.is_busy()
            || self.thermal_bios.is_busy()
            || self.apps.is_busy()
            || self.startup.is_busy()
            || self.maintenance.is_busy()
            || self.about_updater.is_busy()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            ctx.request_repaint_after(Duration::from_secs(2));
        }

        let pal = get_palette(self.dark_mode);
        apply_trodai_style(ctx, &pal);
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos());

        // Barra lateral fija 240px con minianimacion y pildora deslizante
        egui::SidePanel::left("sidebar")
            .exact_width(240.0)
            .frame(
                egui::Frame::none()
                    .fill(pal.bg_sidebar)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let sb_rect = ui.max_rect();
                if animate {
                    draw_polygonal_mesh(ui.painter(), sb_rect, phase, pointer_pos, &pal, 0.28);
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(sb_rect.right() - 0.5, sb_rect.top()),
                        Pos2::new(sb_rect.right() - 0.5, sb_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, pal.border_hairline),
                );

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if let Some(tex) = &self.logo_tex {
                        ui.image((tex.id(), Vec2::splat(28.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("WinOptiAI")
                                .size(15.0)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.label(
                            egui::RichText::new("v1.0.0 (Rust)")
                                .font(FontId::monospace(10.0))
                                .color(pal.text_muted),
                        );
                    });
                });
                ui.add_space(12.0);

                // Navegacion lateral con pildora deslizante neutra
                let row_h = 36.0;
                let row_gap = 4.0;
                let nav_top = ui.cursor().top();
                let target_idx = NavTab::ALL
                    .iter()
                    .position(|&t| t == self.active_tab)
                    .unwrap_or(0) as f32;
                let target_y = nav_top + target_idx * (row_h + row_gap);
                if (self.nav_pill_y - target_y).abs() < 0.5 || self.nav_pill_y <= 0.0 || !animate {
                    self.nav_pill_y = target_y;
                } else {
                    self.nav_pill_y += (target_y - self.nav_pill_y) * 0.28;
                    ctx.request_repaint();
                }

                let pill_rect = Rect::from_min_size(
                    Pos2::new(sb_rect.left(), self.nav_pill_y),
                    Vec2::new(sb_rect.width(), row_h),
                );
                ui.painter().rect_filled(pill_rect, 0.0, pal.bg_active);
                ui.painter()
                    .rect_stroke(pill_rect, 0.0, Stroke::new(1.0_f32, pal.border_strong));

                for &tab in &NavTab::ALL {
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(sb_rect.width(), row_h), Sense::click());
                    let is_sel = self.active_tab == tab;
                    if resp.hovered() && !is_sel {
                        ui.painter().rect_filled(rect, 0.0, pal.bg_hover);
                    }
                    let txt_col = if is_sel {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    };
                    ui.painter().text(
                        Pos2::new(rect.left() + 18.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        tab.title_i18n(self.lang),
                        FontId::proportional(13.0),
                        txt_col,
                    );
                    if resp.clicked() {
                        self.active_tab = tab;
                    }
                    ui.add_space(row_gap);
                }

                // Pie de la barra lateral: estado Admin, solo lectura y sello by TRODAI
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        let brand_opt = if self.dark_mode {
                            &self.brand_tex_dark
                        } else {
                            &self.brand_tex_light
                        };
                        if let Some(tex) = brand_opt {
                            ui.image((tex.id(), Vec2::splat(14.0)));
                        }
                        ui.label(
                            egui::RichText::new("by TRODAI")
                                .size(11.0)
                                .color(pal.text_muted),
                        );
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        if self.is_admin {
                            draw_status_tag(ui, "ADMIN UAC", TagTone::Ok, &pal);
                        } else {
                            draw_status_tag(ui, "MODO ESTANDAR", TagTone::Neutral, &pal);
                        }
                        draw_status_tag(ui, "v1.0.0 RUST", TagTone::Ok, &pal);
                    });
                });
            });

        // Barra superior 42px
        egui::TopBottomPanel::top("topbar")
            .exact_height(42.0)
            .frame(
                egui::Frame::none()
                    .fill(pal.bg_sidebar)
                    .inner_margin(egui::Margin::symmetric(18.0, 6.0)),
            )
            .show(ctx, |ui| {
                let tb_rect = ui.max_rect();
                if animate {
                    draw_polygonal_mesh(
                        ui.painter(),
                        tb_rect,
                        phase * 0.9,
                        pointer_pos,
                        &pal,
                        0.24,
                    );
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(tb_rect.left(), tb_rect.bottom() - 0.5),
                        Pos2::new(tb_rect.right(), tb_rect.bottom() - 0.5),
                    ],
                    Stroke::new(1.0_f32, pal.border_hairline),
                );
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(self.active_tab.milestone())
                            .font(FontId::monospace(11.0))
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let theme_lbl = tr(
                            self.lang,
                            if self.dark_mode {
                                "btn_theme_light"
                            } else {
                                "btn_theme_dark"
                            },
                        );
                        let btn = egui::Button::new(
                            egui::RichText::new(theme_lbl)
                                .size(11.5)
                                .color(pal.text_primary),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .rounding(Rounding::same(6.0));
                        if ui.add(btn).clicked() {
                            self.dark_mode = !self.dark_mode;
                            if let Ok(mut eng) = SREPolicyEngine::new(None) {
                                eng.config.theme_mode = if self.dark_mode {
                                    "dark".to_string()
                                } else {
                                    "light".to_string()
                                };
                                let _ = eng.save_config();
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(self.lang.label())
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            self.lang = self.lang.next();
                            if let Ok(mut eng) = SREPolicyEngine::new(None) {
                                eng.config.language = self.lang.code().to_string();
                                let _ = eng.save_config();
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(self.lang, "btn_about"))
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            self.about_updater.open = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(self.lang, "btn_tour"))
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            self.tour.show_from_start();
                        }
                        let unread = self.notifications.unread_count();
                        let notif_lbl = if unread > 0 {
                            format!("{} ({unread})", tr(self.lang, "btn_notifications"))
                        } else {
                            tr(self.lang, "btn_notifications").to_string()
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(notif_lbl)
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            self.notifications.open = !self.notifications.open;
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(tr(self.lang, "btn_reload"))
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .rounding(Rounding::same(6.0)),
                            )
                            .clicked()
                        {
                            self.reload_history_ro();
                            self.notifications.reload_ro();
                        }
                    });
                });
            });

        // Area principal
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(pal.bg_window)
                    .inner_margin(egui::Margin::symmetric(20.0, 14.0)),
            )
            .show(ctx, |ui| match self.active_tab {
                NavTab::Resumen => self.ui_overview(ui, &pal),
                NavTab::Almacenamiento => self.storage.ui(ctx, ui, &pal),
                NavTab::Procesos => self.processes.ui(ctx, ui, &pal),
                NavTab::TermicaBios => self.thermal_bios.ui(ctx, ui, &pal),
                NavTab::Aplicaciones => self.apps.ui(ctx, ui, &pal),
                NavTab::Inicio => self.startup.ui(ctx, ui, &pal),
                NavTab::Mantenimiento => self.maintenance.ui(ctx, ui, &pal),
            });

        let (tour_tab, tour_done) = self.tour.ui(ctx, &pal, self.lang);
        if let Some(t_idx) = tour_tab {
            self.active_tab = NavTab::from_index(t_idx);
        }
        if tour_done {
            if let Ok(mut eng) = SREPolicyEngine::new(None) {
                eng.config.onboarding_completed = true;
                let _ = eng.save_config();
            }
        }
        self.about_updater.ui(ctx, &pal, self.lang);
        if let Some(n_tab) = self.notifications.ui(ctx, &pal, self.lang) {
            self.active_tab = NavTab::from_index(n_tab);
        }
    }
}

impl Drop for WinOptiRustApp {
    fn drop(&mut self) {
        self.processes.cleanup_on_exit();
    }
}

impl WinOptiRustApp {
    fn ui_overview(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let diag = diagnose_bottleneck(
            &self.live,
            self.mem.used_pct,
            self.mem.free_gb,
            self.config.ram_threshold_gb,
        );
        let diag_tone = match diag.tone {
            BottleneckTone::Ok => TagTone::Ok,
            BottleneckTone::Warn => TagTone::Warn,
            BottleneckTone::Risk => TagTone::Risk,
        };

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Resumen del Sistema (Rust + PDH)").size(19.0).strong().color(pal.text_primary));
                ui.label(
                    egui::RichText::new("Telemetria PDH en vivo e historial real desde %LOCALAPPDATA%\\WinOptiAI (sin modificar archivos)")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.processes.is_busy(),
                        egui::Button::new("AI Boost")
                            .fill(pal.bg_active)
                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                            .rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.processes.trigger_ai_boost();
                }
                let focus_lbl = if self.processes.focus_active() {
                    "Salir Modo Enfoque"
                } else {
                    "Modo Enfoque"
                };
                if ui
                    .add(
                        egui::Button::new(focus_lbl)
                            .fill(if self.processes.focus_active() {
                                pal.tag_ok_bg
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                            .rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.processes.toggle_focus_mode();
                }
            });
        });
        ui.add_space(6.0);

        // Franja de diagnostico automatico de cuellos de botella
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(10.0, 5.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    draw_status_tag(ui, diag.label, diag_tone, pal);
                    ui.label(
                        egui::RichText::new(&diag.detail)
                            .size(11.5)
                            .color(pal.text_primary),
                    );
                    if let Some(alert) = &self.sustained_alert {
                        draw_status_tag(
                            ui,
                            &format!("SOSTENIDO >30s: {}", alert.label),
                            TagTone::Risk,
                            pal,
                        );
                    }
                    if diag.action_tab == 2 || diag.action_tab == 3 {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let target_tab = if diag.action_tab == 3 {
                                NavTab::TermicaBios
                            } else {
                                NavTab::Procesos
                            };
                            if ui
                                .add(
                                    egui::Button::new(format!(
                                        "Abrir {}",
                                        target_tab.title_i18n(self.lang)
                                    ))
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                                )
                                .clicked()
                            {
                                self.active_tab = target_tab;
                            }
                        });
                    }
                });
            });
        ui.add_space(8.0);

        // Fila unica de 4 KPIs con telemetria PDH
        let free_gb = self.mem.free_gb;
        let thr_gb = self.config.ram_threshold_gb;
        let ram_tone = if free_gb < thr_gb {
            TagTone::Risk
        } else if free_gb < thr_gb + 1.0 {
            TagTone::Warn
        } else {
            TagTone::Ok
        };
        let ram_tag = match ram_tone {
            TagTone::Risk => "CRITICO",
            TagTone::Warn => "AJUSTADA",
            _ => "OK",
        };
        let used_disk = (self.disk_total_gb - self.disk_free_gb).max(0.0);
        let disk_pct = if self.disk_total_gb > 0.0 {
            (used_disk / self.disk_total_gb) * 100.0
        } else {
            0.0
        };
        let disk_tone = if disk_pct >= 92.0 || self.live.disk_active_pct >= 90.0 {
            TagTone::Risk
        } else if disk_pct >= 82.0 || self.live.disk_active_pct >= 65.0 {
            TagTone::Warn
        } else {
            TagTone::Ok
        };
        let cpu_pct = self.live.cpu_utility_pct as f32;
        let cpu_tone = if cpu_pct >= 90.0 {
            TagTone::Risk
        } else if cpu_pct >= 70.0 {
            TagTone::Warn
        } else {
            TagTone::Ok
        };

        ui.columns(4, |cols| {
            draw_kpi_card(
                &mut cols[0],
                "MEMORIA RAM",
                &format!("{:.2} GB libres", self.mem.free_gb),
                &format!(
                    "de {:.0} GB | Commit {:.0}% ({:.1} GB)",
                    self.mem.total_gb, self.live.commit_pct, self.live.commit_used_gb
                ),
                self.mem.used_pct as f32 / 100.0,
                ram_tag,
                ram_tone,
                pal,
            );
            draw_kpi_card(
                &mut cols[1],
                "DISCO C: / E/S",
                &format!("{:.1} GB libres", self.disk_free_gb),
                &format!(
                    "Activo {:.0}% · L {:.1} / E {:.1} MB/s",
                    self.live.disk_active_pct, self.live.disk_read_mb_s, self.live.disk_write_mb_s
                ),
                disk_pct as f32 / 100.0,
                if self.live.disk_active_pct >= 90.0 {
                    "E/S ALTA"
                } else if disk_pct >= 92.0 {
                    "LLENO"
                } else {
                    "OK"
                },
                disk_tone,
                pal,
            );
            draw_kpi_card(
                &mut cols[2],
                "CPU / GPU (PDH)",
                &format!("{cpu_pct:.0}%"),
                &format!(
                    "{:.0} MHz · GPU {:.0}% ({:.0} MB)",
                    self.live.cpu_freq_mhz, self.live.gpu_util_pct, self.live.gpu_vram_shared_mb
                ),
                cpu_pct / 100.0,
                if cpu_pct >= 70.0 { "ALTA" } else { "OK" },
                cpu_tone,
                pal,
            );
            let sre_on = self.config.auto_ram_relief_enabled;
            draw_kpi_card(
                &mut cols[3],
                "RED Y GUARDIA SRE",
                &format!(
                    "RX {:.2} / TX {:.2} MB/s",
                    self.live.net_rx_mb_s, self.live.net_tx_mb_s
                ),
                &format!(
                    "Umbral < {:.1} GB · {} h · {}",
                    self.config.ram_threshold_gb,
                    self.config.hysteresis_seconds / 60,
                    if self.processes.focus_active() {
                        "Enfoque ON"
                    } else if sre_on {
                        "SRE Activo"
                    } else {
                        "Manual"
                    }
                ),
                if sre_on { 1.0 } else { 0.0 },
                if self.processes.focus_active() {
                    "ENFOQUE"
                } else if sre_on {
                    "ON"
                } else {
                    "PAUSA"
                },
                if sre_on || self.processes.focus_active() {
                    TagTone::Ok
                } else {
                    TagTone::Warn
                },
                pal,
            );
        });

        ui.add_space(10.0);

        // Panel inferior: pestanas Historial / Registro + Medidores 2x2
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (sub, lbl) in [
                        (MonitorSubTab::Historial, "Historial y Graficas"),
                        (MonitorSubTab::Registro, "Registro (audit.jsonl)"),
                    ] {
                        let sel = self.monitor_tab == sub;
                        let b = egui::Button::new(
                            egui::RichText::new(lbl).size(12.0).color(pal.text_primary),
                        )
                        .fill(if sel {
                            pal.bg_active
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if sel {
                                pal.border_selected
                            } else {
                                pal.border_hairline
                            },
                        ))
                        .rounding(Rounding::ZERO);
                        if ui.add(b).clicked() {
                            self.monitor_tab = sub;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(&self.metrics_status)
                                .font(FontId::monospace(10.0))
                                .color(pal.text_muted),
                        );
                    });
                });
                ui.add_space(8.0);

                match self.monitor_tab {
                    MonitorSubTab::Historial => {
                        ui.horizontal(|ui| {
                            // Selector deslizante 24 h / 7 d
                            let opts = [(RANGE_24H, "24 h"), (RANGE_7D, "7 d")];
                            let seg_w = 112.0;
                            let seg_h = 28.0;
                            let (seg_rect, _) =
                                ui.allocate_exact_size(Vec2::new(seg_w, seg_h), Sense::hover());
                            ui.painter().rect_filled(seg_rect, 0.0, pal.bg_track);
                            ui.painter().rect_stroke(
                                seg_rect,
                                0.0,
                                Stroke::new(1.0_f32, pal.border_hairline),
                            );
                            let each_w = (seg_w - 4.0) / 2.0;
                            let target_x = if self.chart_range == RANGE_24H {
                                seg_rect.left() + 2.0
                            } else {
                                seg_rect.left() + 2.0 + each_w
                            };
                            if self.range_pill_x <= 0.0
                                || (self.range_pill_x - target_x).abs() < 0.5
                            {
                                self.range_pill_x = target_x;
                            } else {
                                self.range_pill_x += (target_x - self.range_pill_x) * 0.30;
                                ui.ctx().request_repaint();
                            }
                            let pill = Rect::from_min_size(
                                Pos2::new(self.range_pill_x, seg_rect.top() + 2.0),
                                Vec2::new(each_w, seg_h - 4.0),
                            );
                            ui.painter().rect_filled(pill, 0.0, pal.bg_active);
                            ui.painter().rect_stroke(
                                pill,
                                0.0,
                                Stroke::new(1.0_f32, pal.border_selected),
                            );

                            for (idx, (val, lbl)) in opts.iter().enumerate() {
                                let r = Rect::from_min_size(
                                    Pos2::new(
                                        seg_rect.left() + 2.0 + idx as f32 * each_w,
                                        seg_rect.top() + 2.0,
                                    ),
                                    Vec2::new(each_w, seg_h - 4.0),
                                );
                                let resp = ui.interact(r, ui.id().with(idx), Sense::click());
                                let is_sel = self.chart_range == *val;
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    *lbl,
                                    FontId::proportional(11.5),
                                    if is_sel {
                                        pal.text_primary
                                    } else {
                                        pal.text_secondary
                                    },
                                );
                                if resp.clicked() && self.chart_range != *val {
                                    self.chart_range = *val;
                                    self.reload_history_ro();
                                }
                            }

                            let mode_lbl = if self.secondary_io {
                                "Disco/Commit"
                            } else {
                                "CPU"
                            };
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new(mode_lbl).size(11.5))
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                                )
                                .clicked()
                            {
                                self.secondary_io = !self.secondary_io;
                            }

                            let summary = if self.samples.is_empty() {
                                "Sin muestras en este rango".to_string()
                            } else {
                                let min_ram = self
                                    .samples
                                    .iter()
                                    .map(|s| s.ram_free_gb)
                                    .fold(f64::INFINITY, f64::min);
                                let avg_cpu = self.samples.iter().map(|s| s.cpu_pct).sum::<f64>()
                                    / self.samples.len() as f64;
                                format!(
                                    "RAM libre min {:.2} GB | CPU prom {:.0}% | {} puntos",
                                    min_ram,
                                    avg_cpu,
                                    self.samples.len()
                                )
                            };
                            ui.label(
                                egui::RichText::new(summary)
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.add_space(6.0);

                        let avail = ui.available_size();
                        let chart_h = avail.y.max(210.0);
                        let gauges_w = 230.0_f32.min(avail.x * 0.28);
                        let chart_w = (avail.x - gauges_w - 10.0).max(260.0);
                        ui.horizontal(|ui| {
                            let (chart_rect, _) =
                                ui.allocate_exact_size(Vec2::new(chart_w, chart_h), Sense::hover());
                            draw_time_series_chart(
                                ui,
                                chart_rect,
                                TimeSeriesChartArgs {
                                    samples: &self.samples,
                                    events: &self.events,
                                    now_ts: epoch_now(),
                                    range_s: self.chart_range,
                                    threshold_gb: self.config.ram_threshold_gb,
                                    secondary_io: self.secondary_io,
                                    pal,
                                },
                            );
                            ui.add_space(10.0);
                            let (g_rect, _) = ui
                                .allocate_exact_size(Vec2::new(gauges_w, chart_h), Sense::hover());
                            let worst_col = if matches!(ram_tone, TagTone::Risk)
                                || matches!(disk_tone, TagTone::Risk)
                            {
                                pal.tag_risk
                            } else if matches!(ram_tone, TagTone::Warn)
                                || matches!(disk_tone, TagTone::Warn)
                            {
                                pal.tag_warn
                            } else {
                                pal.tag_ok
                            };
                            let health_lbl = if worst_col == pal.tag_risk {
                                "CRITICO"
                            } else if worst_col == pal.tag_warn {
                                "ATENCION"
                            } else {
                                "OPTIMO"
                            };
                            let gauges = [
                                GaugeItem {
                                    label: "RAM",
                                    pct: self.mem.used_pct as f32,
                                    value_text: format!("{:.0}%", self.mem.used_pct),
                                    detail: format!("{:.1} GB lib.", self.mem.free_gb),
                                    color: ram_tone.colors(pal).2,
                                },
                                GaugeItem {
                                    label: "DISCO E/S",
                                    pct: self.live.disk_active_pct as f32,
                                    value_text: format!("{:.0}%", self.live.disk_active_pct),
                                    detail: format!("{:.0} GB lib.", self.disk_free_gb),
                                    color: disk_tone.colors(pal).2,
                                },
                                GaugeItem {
                                    label: "CPU",
                                    pct: cpu_pct,
                                    value_text: format!("{cpu_pct:.0}%"),
                                    detail: format!("{:.0} MHz", self.live.cpu_freq_mhz),
                                    color: cpu_tone.colors(pal).2,
                                },
                                GaugeItem {
                                    label: "COMMIT",
                                    pct: self.live.commit_pct as f32,
                                    value_text: format!("{:.0}%", self.live.commit_pct),
                                    detail: format!("{} hnd", self.live.handles_count),
                                    color: if self.live.commit_pct >= 88.0 {
                                        pal.tag_risk
                                    } else if self.live.commit_pct >= 75.0 {
                                        pal.tag_warn
                                    } else {
                                        pal.tag_ok
                                    },
                                },
                            ];
                            draw_system_gauges(ui, g_rect, health_lbl, worst_col, &gauges, pal);
                        });
                    }
                    MonitorSubTab::Registro => {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for rec in &self.audit_rows {
                                let ts_short = DateTime::parse_from_rfc3339(&rec.timestamp)
                                    .map(|dt| {
                                        dt.with_timezone(&Local)
                                            .format("%d/%m %H:%M:%S")
                                            .to_string()
                                    })
                                    .unwrap_or_else(|_| rec.timestamp.chars().take(19).collect());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(ts_short)
                                            .font(FontId::monospace(10.5))
                                            .color(pal.text_muted),
                                    );
                                    ui.label(
                                        egui::RichText::new(rec.actor.to_uppercase())
                                            .font(FontId::monospace(10.5))
                                            .color(pal.text_secondary),
                                    );
                                    ui.label(
                                        egui::RichText::new(&rec.action)
                                            .size(11.5)
                                            .strong()
                                            .color(pal.text_primary),
                                    );
                                    ui.label(
                                        egui::RichText::new(&rec.detail)
                                            .size(11.5)
                                            .color(pal.text_secondary),
                                    );
                                });
                                ui.separator();
                            }
                            if self.audit_rows.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin registros recientes en audit.jsonl")
                                        .color(pal.text_muted),
                                );
                            }
                        });
                    }
                }
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_kpi_card(
    ui: &mut egui::Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    frac: f32,
    tag_text: &str,
    tone: TagTone,
    pal: &TrodaiPalette,
) {
    egui::Frame::none()
        .fill(pal.bg_glass)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(10.5)
                        .strong()
                        .color(pal.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    draw_status_tag(ui, tag_text, tone, pal);
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(value)
                    .font(FontId::monospace(15.0))
                    .color(pal.text_primary),
            );
            ui.label(
                egui::RichText::new(subtitle)
                    .size(11.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(4.0);
            let (bar_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
            ui.painter().rect_filled(bar_rect, 0.0, pal.border_hairline);
            let fill_w = bar_rect.width() * frac.clamp(0.0, 1.0);
            let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
            ui.painter().rect_filled(fill_rect, 0.0, tone.colors(pal).2);
        });
}

fn run_self_check() -> i32 {
    let app_dir = default_app_data_dir();
    let policy = SREPolicyEngine::open_readonly(None);
    let mem = get_memory_snapshot();
    let disk = disk_usage_gb("C:\\").unwrap_or((0.0, 0.0));
    let mut sampler = TelemetrySampler::new();
    let live = sampler.sample();
    let db_path = app_dir.join("metrics.sqlite");
    let db_count = if db_path.exists() {
        MetricsStore::open_readonly(db_path)
            .and_then(|s| s.count())
            .map(|c| c as i64)
            .unwrap_or(-1)
    } else {
        0
    };
    let audit_count = load_audit_events(&policy.audit_path, 0.0).len();
    let report = serde_json::json!({
        "status": "ok",
        "version": APP_VERSION,
        "runtime": "winoptiai-rust-v1.0.0",
        "app_dir": app_dir.display().to_string(),
        "theme_mode": policy.config.theme_mode,
        "language": policy.config.language,
        "ram_threshold_gb": policy.config.ram_threshold_gb,
        "ram_free_gb": mem.free_gb,
        "ram_total_gb": mem.total_gb,
        "commit_pct": live.commit_pct,
        "pdh_ok": live.pdh_ok,
        "disk_c_free_gb": disk.0,
        "disk_c_total_gb": disk.1,
        "metrics_sqlite_rows": db_count,
        "audit_jsonl_events": audit_count,
        "is_admin": is_user_admin(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    0
}

fn load_viewport_icon() -> Option<egui::IconData> {
    let img = rasterize_svg(LOGO_SVG, 64, None)?;
    let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    Some(egui::IconData {
        rgba,
        width: img.size[0] as u32,
        height: img.size[1] as u32,
    })
}

fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--self-check") {
        let code = run_self_check();
        std::process::exit(code);
    }

    let _ = set_app_user_model_id("TRODAI.WinOptiAI");
    let _single_guard = SingleInstanceGuard::try_acquire("Local\\TRODAI_WinOptiAI_Rust_Instance");
    if !_single_guard.acquired {
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 760.0])
        .with_min_inner_size([980.0, 650.0])
        .with_title("WinOptiAI 1.0.0 (Rust)");
    if std::env::args().any(|a| a == "--minimized") {
        viewport = viewport.with_visible(false);
    }
    if let Some(icon) = load_viewport_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "WinOptiAI",
        options,
        Box::new(|cc| Ok(Box::new(WinOptiRustApp::new(cc)))),
    )
}
