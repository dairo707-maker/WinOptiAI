//! WinOptiAI 1.0.0 (100 % Rust + egui) — Shell arquitectonico TRODAI homologado y vista Resumen en vivo.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about_updater_dialog;
mod apps_view;
mod charts;
mod crash_report_dialog;
mod error_report;
mod floating_hud;
mod folder_panel;
mod fx;
mod help;
mod icons;
mod maintenance_view;
mod markdown_view;
mod motion;
mod notifications_drawer;
mod preview;
mod processes_view;
mod quick_check;
mod settings_dialog;
mod startup_view;
mod storage_view;
mod table;
mod task_queue;
mod theme;
mod thermal_bios_view;
mod tour_dialog;
mod treemap;
mod whats_new_dialog;
mod widgets;

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, Rounding, Sense, Shape, Stroke, UiBuilder,
    Vec2, ViewportId,
};

use winopti_apps::app_manager::{
    bulk_upgrade_skip_reason, can_upgrade, check_app_updates_winget, list_installed_apps,
};
use winopti_apps::own_autostart::set_own_autostart;
use winopti_core::crash_guard;
use winopti_core::daily_watch::{
    build_digest, digest_signature, due_slot, should_send, WatchFindings, JUNK_MIN_BYTES,
};
use winopti_core::i18n::{detect_default_language, tr, Lang};
use winopti_core::markdown::should_show_whats_new;
use winopti_core::metrics_history::{
    epoch_now, load_audit_events, AuditEvent, MetricSample, MetricsStore, MinuteAggregator,
    RANGE_24H, RANGE_7D,
};
use winopti_core::notifications::NotificationCenter;
use winopti_core::safety_guard::default_app_data_dir;
use winopti_core::sre_policy::{disk_alert_due, AuditRecord, SREPolicyConfig, SREPolicyEngine};
use winopti_core::updater::{
    auto_check_wait_secs, check_for_updates, should_notify_update, ReleaseInfo, APP_VERSION,
    AUTO_CHECK_EVERY_SECS, AUTO_CHECK_RETRY_SECS,
};
use winopti_process::process_manager::detect_stale_processes;
use winopti_process::telemetry::{
    diagnose_bottleneck, BottleneckDiagnosis, BottleneckTone, LiveSystemTelemetry,
    SustainedBottleneckMonitor, TelemetrySampler,
};
use winopti_storage::junk_scanner::scan_junk_targets;
use winopti_win32::{
    apply_window_theme_for_current_thread, center_window_in_primary_work_area, disk_usage_gb,
    get_memory_snapshot, is_user_admin, legacy_python_mutex_name, named_mutex_exists,
    notify_existing_instance, park_window, primary_work_area, run_elevated_command,
    set_app_user_model_id, show_info_message, MemorySnapshot, SingleInstanceGuard,
    SystemTrayHandle, TrayCommand, TrayMenuState,
};

use crate::about_updater_dialog::AboutUpdaterDialogState;
use crate::apps_view::AppsViewState;
use crate::charts::{
    draw_freed_space_chart, draw_system_gauges, draw_time_series_chart, sample_ram_used_pct,
    GaugeItem, TimeSeriesChartArgs,
};
use crate::crash_report_dialog::CrashReportState;
use crate::floating_hud::{draw_floating_hud, HudAction, HudRingHistory, HudSnapshot};
use crate::fx::{SidebarPillState, UndoToastState, ViewTransitionState};
use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId, IconTint};
use crate::maintenance_view::MaintenanceViewState;
use crate::motion::{draw_polygonal_mesh, MotionPerformanceGuard};
use crate::notifications_drawer::NotificationsDrawerState;
use crate::processes_view::ProcessesViewState;
use crate::quick_check::QuickCheckReport;
use crate::settings_dialog::{gb_text, SettingChange, SettingsContext, SettingsState};
use crate::startup_view::StartupViewState;
use crate::storage_view::StorageViewState;
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{
    apply_trodai_style, draw_status_tag, get_palette, install_embedded_fonts, rasterize_svg,
    status_tag_width, TagTone, TrodaiPalette, LOGO_SVG,
};
use crate::thermal_bios_view::ThermalBiosViewState;
use crate::tour_dialog::TourDialogState;
use crate::whats_new_dialog::WhatsNewState;
use crate::widgets::{
    draw_acrylic_notebook_backdrop, draw_guide_strip, draw_kpi_card_v2, draw_semaphore_dot,
    draw_view_header, trodai_button, ActionRole,
};

const AUDIT_COLUMNS: &[TableColumn] = &[
    TableColumn::new("HORA", 118.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("ORIGEN", 112.0, CellAlign::Left).min_width(78.0),
    TableColumn::new("ACCIÓN", 180.0, CellAlign::Left).min_width(110.0),
    TableColumn::new("RESULTADO", 470.0, CellAlign::Left).min_width(180.0),
];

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

    fn icon(self) -> IconId {
        match self {
            NavTab::Resumen => IconId::Overview,
            NavTab::Almacenamiento => IconId::Storage,
            NavTab::Procesos => IconId::Process,
            NavTab::TermicaBios => IconId::Thermal,
            NavTab::Aplicaciones => IconId::Apps,
            NavTab::Inicio => IconId::Startup,
            NavTab::Mantenimiento => IconId::Maintenance,
        }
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorSubTab {
    Historial,
    EspacioLiberado,
    Registro,
}

type WatchResult = (SREPolicyConfig, Option<(String, String)>);

/// Minimo entre avisos del alivio automatico de RAM (la accion se registra igual en auditoria).
const RELIEF_NOTICE_EVERY_SECS: u64 = 3600;
/// Sin teclado ni puntero durante este tiempo, las animaciones se pausan y el repintado baja.
const IDLE_ANIMATION_PAUSE_SECS: u64 = 5;
/// Intervalo de repintado visible cuando no hay animaciones activas (~4 cuadros por segundo).
const IDLE_REPAINT_MILLIS: u64 = 250;
/// Muestreo de telemetria y repintado en la bandeja: 5 s con el widget y 2 s sin el.
const TRAY_HUD_SAMPLE_SECS: u64 = 5;
const TRAY_SAMPLE_SECS: u64 = 2;
/// Segundos tras abrir antes de la retencion automatica de la Boveda (Basura de mas de 30 dias).
const VAULT_RETENTION_DELAY_SECS: u64 = 10;
/// Nombre del mutex de instancia unica (debe coincidir con `AppMutexName` del [Code] de
/// installer_rust.iss: el instalador espera a que la app lo suelte antes de copiar archivos).
const SINGLE_INSTANCE_MUTEX: &str = "Local\\TRODAI_WinOptiAI_Rust_Instance";
/// Argumento con el que "Elevar" relanza la app como administradora.
const ELEVATED_RELAUNCH_ARG: &str = "--elevated-relaunch";

struct WinOptiRustApp {
    policy_ro: SREPolicyEngine,
    sre_guard: SREPolicyEngine,
    config: SREPolicyConfig,
    dark_mode: bool,
    is_admin: bool,
    active_tab: NavTab,
    monitor_tab: MonitorSubTab,
    overview_guide_expanded: bool,
    chart_range: i64,
    secondary_io: bool,

    cool_active: bool,
    profile_before_cool: String,
    profile_before_focus: String,
    force_quit: bool,
    exit_after_elevation: bool,
    tray_hint_shown: bool,
    main_window_hidden: bool,
    hud_visible: bool,
    hud_applied_pos: bool,
    hud_last_pos: Option<[f32; 2]>,
    hud_history: HudRingHistory,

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
    audit_table: DataTableState,
    metrics_status: String,

    metrics_agg: MinuteAggregator,
    metrics_tx: Sender<MetricSample>,
    last_relief_notice: Option<Instant>,
    last_watch_check: Instant,
    watch_rx: Option<Receiver<WatchResult>>,
    /// Busqueda automatica de versiones nuevas de WinOptiAI (al abrir y cada 12 h).
    update_rx: Option<Receiver<Option<ReleaseInfo>>>,
    next_update_check: Instant,
    /// Version nueva encontrada (para el menu de la bandeja); vacia si no hay.
    available_update: String,

    last_sample: Instant,
    last_db_reload: Instant,
    /// Ultima entrada real de teclado o puntero; tras unos segundos sin usarla se pausa el adorno.
    last_interaction: Instant,
    motion_guard: MotionPerformanceGuard,
    anim_start: Instant,
    /// Retencion de la Boveda (Basura de mas de 30 dias) aun por lanzar en esta sesion.
    vault_retention_pending: bool,
    nav_pill: SidebarPillState,
    view_transition: ViewTransitionState,
    undo_toast: UndoToastState,
    range_pill_x: f32,
    dwm_theme_applied: Option<bool>,

    icons: IconAtlas,
    storage: StorageViewState,
    processes: ProcessesViewState,
    thermal_bios: ThermalBiosViewState,
    apps: AppsViewState,
    startup: StartupViewState,
    maintenance: MaintenanceViewState,
    lang: Lang,
    tour: TourDialogState,
    about_updater: AboutUpdaterDialogState,
    whats_new: WhatsNewState,
    crash_report: CrashReportState,
    settings: SettingsState,
    notifications: NotificationsDrawerState,
    tray: Option<SystemTrayHandle>,
    tray_rx: Option<Receiver<TrayCommand>>,
    /// HWND de la ventana principal (para estacionarla en la bandeja, ver `park_window`).
    root_hwnd: isize,
}

impl WinOptiRustApp {
    /// `pending_crash`: informe del cierre inesperado de la sesion anterior, si lo hubo.
    fn new(cc: &eframe::CreationContext<'_>, pending_crash: Option<String>) -> Self {
        let root_hwnd = center_root_window(cc);
        install_embedded_fonts(&cc.egui_ctx);
        let policy_ro = SREPolicyEngine::open_readonly(None);
        let sre_guard =
            SREPolicyEngine::new(None).unwrap_or_else(|_| SREPolicyEngine::open_readonly(None));
        let config = policy_ro.config.clone();
        table::load_saved_column_widths(&config.table_column_widths);
        let dark_mode = config.theme_mode != "light";
        let lang = if config.language.trim().is_empty() {
            detect_default_language()
        } else {
            Lang::from_code(&config.language)
        };
        let start_minimized = std::env::args().any(|a| a == "--minimized");
        if start_minimized {
            // Estacionada desde el inicio: invisible, sin boton en la barra, pero viva para que
            // el widget flotante y la vigilancia funcionen (una ventana oculta no se redibuja).
            let _ = park_window(root_hwnd, true);
        }

        // Hilo FIFO dedicado para escribir muestras en metrics.sqlite sin bloquear la UI.
        let (metrics_tx, metrics_rx) = mpsc::channel::<MetricSample>();
        thread::spawn(move || {
            let db_path = default_app_data_dir().join("metrics.sqlite");
            let Ok(store) = MetricsStore::open(db_path) else {
                return;
            };
            while let Ok(sample) = metrics_rx.recv() {
                let _ = store.add(&sample, None);
            }
        });

        let tray_img = rasterize_svg(LOGO_SVG, 32, None);
        let (tray_handle, tray_rx) = if let Some(ref img) = tray_img {
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            match SystemTrayHandle::start(
                "WinOptiAI",
                Some((&rgba, img.size[0] as u32, img.size[1] as u32)),
            ) {
                Some((h, r)) => (Some(h), Some(r)),
                None => (None, None),
            }
        } else {
            match SystemTrayHandle::start("WinOptiAI", None) {
                Some((h, r)) => (Some(h), Some(r)),
                None => (None, None),
            }
        };

        if let Some(ref tray) = tray_handle {
            let wctx = cc.egui_ctx.clone();
            tray.set_wake_callback(move |cmd| match cmd {
                TrayCommand::Show | TrayCommand::CheckUpdates => {
                    wctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    wctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    wctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    wctx.request_repaint();
                }
                TrayCommand::Quit => {
                    wctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    wctx.request_repaint();
                    thread::spawn(|| {
                        thread::sleep(Duration::from_millis(450));
                        // Cada tarea se detiene en su punto seguro antes de salir.
                        let _ = task_queue::shutdown(Duration::from_secs(5));
                        // Si la ventana estaba oculta, update() puede no correr: devolver a la
                        // normalidad lo que Modo Enfoque puso en EcoQoS antes de salir.
                        let _ = winopti_process::process_manager::emergency_restore_focus();
                        // Cierre normal: la proxima apertura no muestra el aviso de fallo.
                        crash_guard::end_session(&default_app_data_dir());
                        std::process::exit(0);
                    });
                }
                _ => {
                    wctx.request_repaint();
                }
            });
        }

        let pal = get_palette(dark_mode);
        apply_trodai_style(&cc.egui_ctx, &pal);

        let mut telemetry = TelemetrySampler::new();
        let live = telemetry.sample();
        let mem = get_memory_snapshot();
        let (disk_free_gb, disk_total_gb) = disk_usage_gb("C:\\").unwrap_or((0.0, 0.0));
        let prev_prof = if config.active_thermal_profile.is_empty() {
            "balanced".to_string()
        } else {
            config.active_thermal_profile.clone()
        };
        let init_disk_pct = if disk_total_gb > 0.0 {
            (((disk_total_gb - disk_free_gb) / disk_total_gb) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        let mut hud_history = HudRingHistory::default();
        hud_history.push_sample(
            mem.used_pct as f32,
            live.cpu_utility_pct as f32,
            init_disk_pct,
            (live.net_rx_mb_s + live.net_tx_mb_s) as f32,
        );

        // Instalacion nueva: el Tour presenta la app. Tras una actualizacion: Novedades, una vez.
        let mut tour = TourDialogState::default();
        if !config.onboarding_completed && !start_minimized {
            tour.show_from_start();
        }
        let mut whats_new = WhatsNewState::default();
        let whats_new_pending = should_show_whats_new(
            config.onboarding_completed,
            &config.last_seen_version,
            APP_VERSION,
        ) && whats_new.open_since(&config.last_seen_version);

        let mut app = Self {
            policy_ro,
            sre_guard,
            config: config.clone(),
            dark_mode,
            is_admin: is_user_admin(),
            active_tab: NavTab::Resumen,
            monitor_tab: MonitorSubTab::Historial,
            overview_guide_expanded: false,
            chart_range: RANGE_24H,
            secondary_io: false,
            cool_active: prev_prof == "cool",
            profile_before_cool: "balanced".to_string(),
            profile_before_focus: prev_prof,
            force_quit: false,
            exit_after_elevation: false,
            tray_hint_shown: false,
            main_window_hidden: start_minimized,
            root_hwnd,
            hud_visible: start_minimized && config.floating_hud_enabled,
            hud_applied_pos: false,
            hud_last_pos: None,
            hud_history,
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
            audit_table: DataTableState::default(),
            metrics_status: String::new(),
            metrics_agg: MinuteAggregator::new(60.0, Some(10.0)),
            metrics_tx,
            last_relief_notice: None,
            // Primera comprobacion del Vigia Diario ~45 s tras el arranque (cadencia 300 s)
            last_watch_check: Instant::now() - Duration::from_secs(255),
            watch_rx: None,
            // Primera busqueda ~1 min tras abrir: no compite con los escaneos del arranque.
            update_rx: None,
            next_update_check: Instant::now() + Duration::from_secs(60),
            available_update: String::new(),
            last_sample: Instant::now() - Duration::from_secs(5),
            last_db_reload: Instant::now() - Duration::from_secs(60),
            last_interaction: Instant::now(),
            motion_guard: MotionPerformanceGuard::default(),
            anim_start: Instant::now(),
            vault_retention_pending: true,
            nav_pill: SidebarPillState::default(),
            view_transition: ViewTransitionState::default(),
            undo_toast: UndoToastState::default(),
            range_pill_x: 0.0,
            dwm_theme_applied: None,
            icons: IconAtlas::default(),
            storage: StorageViewState::default(),
            processes: ProcessesViewState::default(),
            thermal_bios: ThermalBiosViewState::default(),
            apps: AppsViewState::default(),
            startup: StartupViewState::default(),
            maintenance: MaintenanceViewState::default(),
            lang,
            tour,
            about_updater: AboutUpdaterDialogState::default(),
            whats_new,
            crash_report: CrashReportState::default(),
            settings: SettingsState::default(),
            notifications: NotificationsDrawerState::default(),
            tray: tray_handle,
            tray_rx,
        };
        if !whats_new_pending {
            // Nada que mostrar (instalacion nueva o version ya vista): queda registrada igual.
            app.mark_whats_new_seen();
        }
        if let Some(report) = pending_crash {
            app.crash_report.show_after_crash(report);
        }
        // Opciones de Configuracion que viven fuera de config.json mientras la app corre.
        widgets::set_app_animations(app.config.animations_enabled);
        app.processes.ecoqos_background = app.config.auto_ecoqos_background_browsers;
        app.notifications.ensure_loaded_ro();
        app.reload_history_ro();
        app.sync_tray_state();
        app
    }

    /// Resumen de la cola global: la primera tarea en marcha y cuantas mas hay.
    fn current_task_summary(&self) -> Option<String> {
        task_queue::summary_label(&task_queue::hub().snapshot())
    }

    fn sync_tray_state(&self) {
        if let Some(ref tray) = self.tray {
            tray.sync_state(TrayMenuState {
                status_text: self.current_task_summary().unwrap_or_default(),
                focus_active: self.processes.focus_active(),
                cool_active: self.cool_active,
                thermal_profile: self.thermal_bios.active_profile_key().to_string(),
                hud_visible: self.hud_visible,
                sre_enabled: self.config.auto_ram_relief_enabled,
                is_light_theme: !self.dark_mode,
                available_update: self.available_update.clone(),
            });
        }
    }

    fn toggle_focus_mode_unified(&mut self) {
        if !self.processes.focus_active() {
            self.profile_before_focus = self.thermal_bios.active_profile_key().to_string();
            let active = self.processes.toggle_focus_mode();
            if active && self.thermal_bios.active_profile_key() != "ai_local" {
                self.thermal_bios.apply_profile("ai_local");
                self.cool_active = false;
            }
        } else {
            let _ = self.processes.toggle_focus_mode();
            if !self.profile_before_focus.is_empty()
                && self.thermal_bios.active_profile_key() != self.profile_before_focus
            {
                let prev = self.profile_before_focus.clone();
                self.thermal_bios.apply_profile(&prev);
            }
        }
        self.sync_tray_state();
    }

    fn toggle_cool_mode(&mut self) {
        if !self.cool_active {
            let cur = self.thermal_bios.active_profile_key().to_string();
            self.profile_before_cool = if cur == "cool" {
                "balanced".to_string()
            } else {
                cur
            };
            self.thermal_bios.apply_profile("cool");
            // Enfriar no compacta memoria de otros programas (solo EcoQoS), como en Python.
            self.processes.trigger_cool_boost();
            self.cool_active = true;
        } else {
            let restore = if self.profile_before_cool.is_empty() {
                "balanced".to_string()
            } else {
                self.profile_before_cool.clone()
            };
            self.thermal_bios.apply_profile(&restore);
            self.cool_active = false;
        }
        self.sync_tray_state();
    }

    /// Guarda un cambio en config.json y lo deja vigente en la app (como los demas interruptores).
    fn save_config_with(&mut self, change: impl FnOnce(&mut SREPolicyConfig)) {
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            change(&mut eng.config);
            let _ = eng.save_config();
            self.config = eng.config.clone();
            self.sre_guard.config = eng.config;
        }
    }

    /// Aplica y guarda un cambio de la ventana Configuracion.
    fn apply_setting(&mut self, change: SettingChange) {
        match change {
            SettingChange::AutoCheckUpdates(on) => {
                self.save_config_with(|c| c.auto_check_updates = on);
                // Se vuelve a mirar enseguida: encendida, consulta si ya pasaron 12 h.
                self.next_update_check = Instant::now();
            }
            SettingChange::CheckNow => {
                self.about_updater.show();
                self.about_updater.spawn_check();
            }
            SettingChange::StartWithWindows(on) => {
                // El comando que ya existe (el del instalador lleva --minimized, o uno en pausa)
                // manda: se guarda antes de apagar o reanudar, para que apagar y volver a
                // activar no cambie la opcion de abrir en la bandeja.
                if let Some(real) = self.settings.autostart_minimized() {
                    if real != self.config.start_minimized_to_tray {
                        self.save_config_with(|c| c.start_minimized_to_tray = real);
                    }
                }
                let minimized = self.config.start_minimized_to_tray;
                let result = std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| set_own_autostart(on, &exe, minimized));
                self.settings.set_autostart_result(result);
            }
            SettingChange::StartMinimized(on) => {
                self.save_config_with(|c| c.start_minimized_to_tray = on);
                if self.settings.autostart_active() {
                    let result = std::env::current_exe()
                        .map_err(|e| e.to_string())
                        .and_then(|exe| set_own_autostart(true, &exe, on));
                    self.settings.set_autostart_result(result);
                }
            }
            SettingChange::FloatingHud(on) => {
                self.save_config_with(|c| c.floating_hud_enabled = on);
                // Si la ventana ya esta cerrada junto al reloj, el widget aparece o se va ya.
                if self.main_window_hidden {
                    self.hud_visible = on;
                    self.hud_applied_pos = false;
                }
                self.sync_tray_state();
            }
            SettingChange::AutoRelief(on) => {
                self.save_config_with(|c| c.auto_ram_relief_enabled = on);
                self.sync_tray_state();
            }
            SettingChange::RamThreshold(gb) => self.save_config_with(|c| c.ram_threshold_gb = gb),
            SettingChange::EcoQos(on) => {
                self.save_config_with(|c| c.auto_ecoqos_background_browsers = on);
                self.processes.ecoqos_background = on;
            }
            SettingChange::DiskAlertGb(gb) => {
                self.save_config_with(|c| c.storage_alert_threshold_gb = gb)
            }
            SettingChange::DailyWatch(on) => self.save_config_with(|c| c.daily_watch_enabled = on),
            SettingChange::DailyWatchHours(hours) => {
                self.save_config_with(|c| c.daily_watch_hours = hours)
            }
            SettingChange::DarkMode(dark) => {
                if dark != self.dark_mode {
                    self.toggle_theme();
                }
            }
            SettingChange::Language(lang) => {
                self.lang = lang;
                self.save_config_with(|c| c.language = lang.code().to_string());
            }
            SettingChange::Animations(on) => {
                widgets::set_app_animations(on);
                self.save_config_with(|c| c.animations_enabled = on);
            }
        }
    }

    /// Avisa una vez al dia si C: queda con menos espacio libre que la alerta de Configuracion.
    fn check_disk_alert(&mut self) {
        let now_ts = epoch_now() as f64;
        if !disk_alert_due(
            self.config.storage_alert_threshold_gb,
            self.disk_free_gb,
            self.disk_total_gb,
            self.config.last_disk_alert_ts,
            now_ts,
        ) {
            return;
        }
        self.save_config_with(|c| c.last_disk_alert_ts = now_ts);
        let detail = format!(
            "Quedan {} libres en C: y tu alerta está en {}. Libera espacio en Almacenamiento: temporales, copias repetidas y Cuarentena.",
            gb_text(self.disk_free_gb, 1),
            gb_text(self.config.storage_alert_threshold_gb, 0)
        );
        let storage_tab = NavTab::ALL
            .iter()
            .position(|&t| t == NavTab::Almacenamiento);
        if let Ok(mut nc) = NotificationCenter::new(None, 80) {
            let _ = nc.add("AVISO", "Disco C: casi lleno", &detail, storage_tab);
        }
        self.notifications.reload_ro();
        if let Some(ref tray) = self.tray {
            tray.show_balloon("Disco C: casi lleno", &detail);
        }
    }

    fn toggle_theme(&mut self) {
        self.dark_mode = !self.dark_mode;
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.theme_mode = if self.dark_mode {
                "dark".to_string()
            } else {
                "light".to_string()
            };
            let _ = eng.save_config();
            self.config = eng.config.clone();
            self.sre_guard.config = eng.config;
        }
        self.sync_tray_state();
    }

    fn toggle_sre(&mut self) {
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.auto_ram_relief_enabled = !eng.config.auto_ram_relief_enabled;
            let _ = eng.save_config();
            self.config = eng.config.clone();
            self.sre_guard.config = eng.config;
        }
        self.sync_tray_state();
    }

    fn toggle_hud(&mut self) {
        self.hud_visible = !self.hud_visible;
        if self.hud_visible {
            self.hud_applied_pos = false;
        }
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.floating_hud_enabled = self.hud_visible || !self.main_window_hidden;
            let _ = eng.save_config();
            self.config = eng.config.clone();
            self.sre_guard.config = eng.config;
        }
        self.sync_tray_state();
    }

    fn restore_from_tray_or_hud(&mut self, ctx: &egui::Context) {
        if self.main_window_hidden {
            let _ = park_window(self.root_hwnd, false);
        }
        self.main_window_hidden = false;
        self.hud_visible = false;
        self.last_interaction = Instant::now();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.sync_tray_state();
    }

    /// Registra que la persona ya vio las Novedades de la version instalada.
    fn mark_whats_new_seen(&mut self) {
        if self.config.last_seen_version == APP_VERSION {
            return;
        }
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.last_seen_version = APP_VERSION.to_string();
            if eng.save_config().is_ok() {
                self.config = eng.config.clone();
                self.sre_guard.config = eng.config;
            }
        }
    }

    /// Guarda lo que deja la Prueba rapida, como la v0.6.x: el umbral de RAM calibrado para este
    /// equipo y la fecha. La anota en el historial y, si el Tour ya estaba cerrado, avisa en la
    /// campana.
    fn save_quick_check(&mut self, report: &QuickCheckReport, notify: bool) {
        let outcome = report.outcome_line();
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            if report.threshold_gb > 0.0 {
                eng.config.ram_threshold_gb = report.threshold_gb;
            }
            eng.config.last_quick_check_at = report.checked_at.clone();
            if eng.save_config().is_ok() {
                self.config = eng.config.clone();
                self.sre_guard.config = eng.config.clone();
            }
            let _ = eng.record_audit_event(
                "USER",
                "QUICK_CHECK",
                &format!("Prueba rápida del equipo: {outcome}"),
                0.0,
            );
        }
        if notify {
            if let Ok(mut nc) = NotificationCenter::new(None, 80) {
                let kind = if report.warning_count() > 0 {
                    "AVISO"
                } else {
                    "COMPLETADO"
                };
                let _ = nc.add(
                    kind,
                    "Prueba rápida del equipo",
                    &format!("{outcome} Para ver el detalle, abre Tour y pulsa «Prueba rápida»."),
                    None,
                );
            }
            self.notifications.reload_ro();
        }
    }

    /// Guarda en la configuracion los anchos de columna que cambio la persona.
    fn save_column_widths(&mut self, widths: std::collections::HashMap<String, Vec<i32>>) {
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.table_column_widths = widths;
            let _ = eng.save_config();
            self.config = eng.config.clone();
            self.sre_guard.config = eng.config;
        }
    }

    fn perform_clean_exit(&mut self, ctx: &egui::Context) -> ! {
        self.force_quit = true;
        if let Some(widths) = table::take_changed_column_widths() {
            self.save_column_widths(widths);
        }
        // Las tareas se detienen en su punto seguro (la Boveda confirma su registro) antes de
        // salir; nunca se matan winget ni los instaladores, que siguen por su cuenta.
        let _ = task_queue::shutdown(Duration::from_secs(5));
        self.hud_visible = false;
        self.processes.cleanup_on_exit();
        if let Some(tray) = self.tray.take() {
            tray.remove_icon_now();
            drop(tray);
        }
        ctx.send_viewport_cmd_to(
            ViewportId::from_hash_of("winoptiai_floating_hud"),
            egui::ViewportCommand::Close,
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        // Cierre normal: la proxima apertura no muestra el aviso de fallo.
        crash_guard::end_session(&default_app_data_dir());
        std::process::exit(0);
    }

    /// Windows no permite elevar un proceso abierto: se abre una copia como administradora y esta
    /// ventana se cierra en el siguiente cuadro para liberar la instancia unica (la copia espera 30 s).
    fn request_admin_relaunch(&mut self, ctx: &egui::Context) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if run_elevated_command(&exe.to_string_lossy(), ELEVATED_RELAUNCH_ARG) {
            self.exit_after_elevation = true;
            ctx.request_repaint();
        }
    }

    fn refresh_live_telemetry(&mut self) {
        self.mem = get_memory_snapshot();
        if let Some((f, t)) = disk_usage_gb("C:\\") {
            self.disk_free_gb = f;
            self.disk_total_gb = t;
            self.check_disk_alert();
        }
        self.live = self.telemetry.sample();
        let disk_pct = if self.disk_total_gb > 0.0 {
            (((self.disk_total_gb - self.disk_free_gb) / self.disk_total_gb) * 100.0)
                .clamp(0.0, 100.0) as f32
        } else {
            self.live.disk_active_pct as f32
        };
        let net_mbps = (self.live.net_rx_mb_s + self.live.net_tx_mb_s) as f32;
        self.hud_history.push_sample(
            self.mem.used_pct as f32,
            self.live.cpu_utility_pct as f32,
            disk_pct,
            net_mbps,
        );

        let now_secs = self.anim_start.elapsed().as_secs_f64();
        if let Some(sample) = self.metrics_agg.add(
            self.mem.free_gb,
            self.mem.total_gb,
            self.live.cpu_utility_pct,
            self.live.cpu_temp_c,
            Some(self.live.disk_active_pct),
            Some(self.live.commit_pct),
            Some(self.live.gpu_vram_shared_mb),
            Some((self.live.net_rx_mb_s + self.live.net_tx_mb_s) * 1024.0),
            None,
        ) {
            let _ = self.metrics_tx.send(sample);
        }

        if self
            .sre_guard
            .evaluate_ram_pressure(self.mem.free_gb, Some(now_secs))
            && !self.processes.boost_pending()
        {
            // Regla antivirus v0.6.10: el alivio automatico solo aplica EcoQoS (nunca compacta
            // memoria de otros programas ni crea copias). Queda en el registro de auditoria. Con
            // el modo eficiencia apagado en Configuracion, la Guardia solo avisa.
            let eco = self.config.auto_ecoqos_background_browsers;
            if eco {
                self.processes.trigger_auto_relief();
            }
            // Aviso como maximo una vez por hora: antes llenaba el Centro de avisos cada 5 min
            // y desplazaba los avisos utiles del Vigia diario.
            let notice_due = self
                .last_relief_notice
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(RELIEF_NOTICE_EVERY_SECS));
            if notice_due {
                self.last_relief_notice = Some(Instant::now());
                let detail = if eco {
                    format!(
                        "RAM libre bajo el umbral ({:.2} GB de {:.1} GB). Se puso en modo eficiencia (EcoQoS) a las apps de segundo plano.",
                        self.mem.free_gb, self.config.ram_threshold_gb
                    )
                } else {
                    format!(
                        "RAM libre bajo el umbral ({:.2} GB de {:.1} GB). El modo eficiencia está apagado en Configuración: cierra programas que no uses o pulsa AI Boost.",
                        self.mem.free_gb, self.config.ram_threshold_gb
                    )
                };
                let (kind, title) = if eco {
                    ("COMPLETADO", "Guardia SRE: Alivio automático RAM")
                } else {
                    ("AVISO", "Guardia SRE: poca memoria libre")
                };
                if let Ok(mut nc) = NotificationCenter::new(None, 80) {
                    let _ = nc.add(kind, title, &detail, Some(2));
                }
                self.notifications.reload_ro();
                if let Some(ref tray) = self.tray {
                    tray.show_balloon("Guardia SRE activa", &detail);
                }
            }
        }

        let diag = diagnose_bottleneck(
            &self.live,
            self.mem.used_pct,
            self.mem.free_gb,
            self.config.ram_threshold_gb,
        );
        if let Some(alert) = self.bottleneck_monitor.feed(&diag, now_secs) {
            self.sustained_alert = Some(alert);
        } else if diag.tone != BottleneckTone::Risk {
            self.sustained_alert = None;
        }
        if self.active_tab == NavTab::Procesos {
            self.processes.refresh_processes();
        }
        self.last_sample = Instant::now();
    }

    fn poll_daily_watch(&mut self) {
        if let Some(ref rx) = self.watch_rx {
            if let Ok((updated_cfg, balloon)) = rx.try_recv() {
                // Solo los datos del Vigia: el resto pudo cambiar en Configuracion mientras
                // revisaba (y no debe volver al valor de antes).
                for cfg in [&mut self.config, &mut self.sre_guard.config] {
                    cfg.daily_watch_last_slot = updated_cfg.daily_watch_last_slot.clone();
                    cfg.daily_watch_last_signature = updated_cfg.daily_watch_last_signature.clone();
                    cfg.daily_watch_last_sent_ts = updated_cfg.daily_watch_last_sent_ts;
                }
                self.watch_rx = None;
                self.notifications.reload_ro();
                if let Some((title, body)) = balloon {
                    if let Some(ref tray) = self.tray {
                        tray.show_balloon(&title, &body);
                    }
                }
            }
        }

        if self.watch_rx.is_some()
            || !self.config.daily_watch_enabled
            || self.last_watch_check.elapsed() < Duration::from_secs(300)
        {
            return;
        }
        self.last_watch_check = Instant::now();
        let Some(slot) = due_slot(
            Local::now(),
            &self.config.daily_watch_hours,
            &self.config.daily_watch_last_slot,
        ) else {
            return;
        };

        let last_sig = self.config.daily_watch_last_signature.clone();
        let last_sent = self.config.daily_watch_last_sent_ts;
        let (tx, rx) = mpsc::channel();
        self.watch_rx = Some(rx);
        thread::spawn(move || {
            let mut findings = WatchFindings::default();
            let junk = scan_junk_targets(None, None, None);
            for t in junk {
                if !t.requires_admin {
                    findings.junk_bytes += t.reclaimable_bytes;
                    findings.junk_files += t.file_count;
                }
            }
            let mut apps = list_installed_apps(|_, _| {});
            let _ = check_app_updates_winget(&mut apps);
            for app in &apps {
                if can_upgrade(app) {
                    if bulk_upgrade_skip_reason(app).is_empty() {
                        findings.app_updates.push(app.name.clone());
                    } else {
                        findings.manual_updates += 1;
                    }
                }
            }
            for stale in detect_stale_processes() {
                findings
                    .stale_processes
                    .push(format!("{} (PID {})", stale.name, stale.pid));
            }

            let digest = build_digest(&findings, JUNK_MIN_BYTES);
            let sig = digest_signature(&digest);
            let now_ts = epoch_now() as f64;
            let mut balloon: Option<(String, String)> = None;
            let cfg_out = if let Ok(mut eng) = SREPolicyEngine::new(None) {
                eng.config.daily_watch_last_slot = slot;
                if !digest.is_empty() && should_send(&sig, &last_sig, last_sent, now_ts) {
                    eng.config.daily_watch_last_signature = sig;
                    eng.config.daily_watch_last_sent_ts = now_ts;
                    if let Ok(mut nc) = NotificationCenter::new(None, 80) {
                        for it in &digest {
                            let _ =
                                nc.add("SUGERENCIA", &it.title, &it.detail, Some(it.action_tab));
                        }
                    }
                    let summary = digest
                        .iter()
                        .map(|d| d.title.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    balloon = Some(("Vigia Diario WinOptiAI".to_string(), summary));
                }
                let _ = eng.save_config();
                eng.config
            } else {
                SREPolicyConfig::default()
            };
            let _ = tx.send((cfg_out, balloon));
        });
    }

    /// Busca sola una version nueva de WinOptiAI al abrir y cada 12 horas (como la v0.6.x). Si la
    /// hay, avisa una vez por version en la campana y la bandeja; nunca descarga ni instala sola.
    fn poll_auto_update(&mut self) {
        if let Some(ref rx) = self.update_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.update_rx = None;
                    self.apply_update_check(result, true);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    // Sin respuesta (por ejemplo sin Internet): se reintenta en una hora.
                    self.update_rx = None;
                    self.next_update_check =
                        Instant::now() + Duration::from_secs_f64(AUTO_CHECK_RETRY_SECS);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            return;
        }
        if Instant::now() < self.next_update_check || self.about_updater.is_busy() {
            return;
        }
        match auto_check_wait_secs(
            self.config.auto_check_updates,
            self.config.last_update_check_ts,
            epoch_now() as f64,
        ) {
            // Apagada en la configuracion: se vuelve a mirar en una hora por si cambia.
            None => {
                self.next_update_check =
                    Instant::now() + Duration::from_secs_f64(AUTO_CHECK_RETRY_SECS);
            }
            // Ya se consulto hace poco (quiza en otra sesion): espera lo que falta.
            Some(wait) if wait > 0.0 => {
                self.next_update_check = Instant::now() + Duration::from_secs_f64(wait);
            }
            Some(_) => {
                let (tx, rx) = mpsc::channel();
                self.update_rx = Some(rx);
                thread::spawn(move || {
                    let (ok, info, _) = check_for_updates(APP_VERSION);
                    if ok {
                        let _ = tx.send(info);
                    }
                });
            }
        }
    }

    /// Guarda una consulta que salio bien, sola o a mano: «Última consulta» de Configuracion, la
    /// proxima busqueda sola en 12 h y la version nueva para el menu del icono. `announce` avisa
    /// en la campana y con un globo (la busqueda sola; a mano ya se ve en Acerca de). En los dos
    /// casos esa version queda como avisada y no se repite.
    fn apply_update_check(&mut self, info: Option<ReleaseInfo>, announce: bool) {
        self.next_update_check = Instant::now() + Duration::from_secs_f64(AUTO_CHECK_EVERY_SECS);
        let mut notify = false;
        if let Ok(mut eng) = SREPolicyEngine::new(None) {
            eng.config.last_update_check_ts = epoch_now() as f64;
            if let Some(ref rel) = info {
                if should_notify_update(rel, &eng.config.last_notified_version) {
                    eng.config.last_notified_version = rel.version.clone();
                    notify = announce;
                }
            }
            if eng.save_config().is_ok() {
                self.config = eng.config.clone();
                self.sre_guard.config = eng.config;
            }
        }
        self.available_update = info
            .filter(|rel| rel.update_available)
            .map(|rel| rel.tag)
            .unwrap_or_default();
        if notify && !self.available_update.is_empty() {
            let title = format!("WinOptiAI {} disponible", self.available_update);
            if let Ok(mut nc) = NotificationCenter::new(None, 80) {
                let _ = nc.add(
                    "SUGERENCIA",
                    &title,
                    "Hay una versión nueva de WinOptiAI. Ábrela en Acerca de (o en el menú del icono junto al reloj) para ver sus novedades e instalarla; nada se descarga sin tu confirmación.",
                    None,
                );
            }
            self.notifications.reload_ro();
            if let Some(ref tray) = self.tray {
                tray.show_balloon(
                    &title,
                    "Abre Acerca de para ver las novedades e instalarla.",
                );
            }
        }
        self.sync_tray_state();
    }

    /// Avisa en la campana las tareas que se detuvieron por un fallo (quedan en crash.log).
    fn notify_task_failures(&mut self) {
        let failed = task_queue::hub().take_failures();
        if failed.is_empty() {
            return;
        }
        if let Ok(mut nc) = NotificationCenter::new(None, 80) {
            for label in &failed {
                let _ = nc.add(
                    "ERROR",
                    error_report::TASK_FAILED_TITLE,
                    &format!(
                        "«{}» se detuvo por un fallo interno y no terminó. Puedes intentarlo de nuevo; el detalle quedó en Acerca de, «Informe de fallos».",
                        label.trim_end_matches("...").trim_end()
                    ),
                    None,
                );
            }
        }
        self.notifications.reload_ro();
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
                            self.metrics_status = format!("{} muestras locales", total);
                        }
                        Err(e) => {
                            self.samples.clear();
                            self.metrics_status = format!("Error: {e}");
                        }
                    }
                }
                Err(e) => {
                    self.metrics_status = format!("No se pudo abrir metrics.sqlite: {e}");
                }
            }
        } else {
            self.metrics_status = "metrics.sqlite pendiente".to_string();
        }
        let all_events = load_audit_events(&self.policy_ro.audit_path, 0.0);
        let cutoff = (epoch_now() - self.chart_range) as f64;
        self.events = all_events.into_iter().filter(|e| e.ts >= cutoff).collect();
        self.audit_rows = self.policy_ro.read_recent_audit(60);
        self.last_db_reload = Instant::now();
    }
}

impl eframe::App for WinOptiRustApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        get_palette(self.dark_mode)
            .bg_window
            .to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.exit_after_elevation {
            self.perform_clean_exit(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_quit && self.tray.is_some()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // Estacionada (no oculta): asi Windows la sigue redibujando y el widget flotante y la
            // vigilancia en segundo plano siguen vivos. Si no se puede, se oculta como antes.
            if !park_window(self.root_hwnd, true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            self.main_window_hidden = true;
            if self.config.floating_hud_enabled {
                self.hud_visible = true;
                self.hud_applied_pos = false;
            }
            self.sync_tray_state();
            if !self.tray_hint_shown {
                self.tray_hint_shown = true;
                if let Some(ref tray) = self.tray {
                    tray.show_balloon(
                        "WinOptiAI sigue activo",
                        "La app quedó en segundo plano junto al reloj. Widget HUD y menú listos.",
                    );
                }
            }
        }

        // Anchos de columna cambiados (arrastre o doble clic): se guardan en la configuracion.
        if let Some(widths) = table::take_changed_column_widths() {
            self.save_column_widths(widths);
        }
        // Como la v0.6.10: al abrir se purgan solos los lotes de Basura con mas de 30 dias en la
        // Boveda. Unos segundos despues del arranque, para no competir con los primeros escaneos.
        if self.vault_retention_pending
            && self.anim_start.elapsed() >= Duration::from_secs(VAULT_RETENTION_DELAY_SECS)
        {
            self.vault_retention_pending = false;
            self.storage.spawn_vault_retention();
        }
        self.storage.poll_bg();
        if let Some((msg, ids)) = self.storage.take_pending_toast() {
            self.undo_toast.show(msg, ids);
        }
        self.processes.poll_bg();
        if let Some(freed_mb) = self.processes.take_auto_relief_outcome() {
            // Retroalimenta la Guardia SRE: si el alivio no libero memoria util, la pausa crece.
            self.sre_guard.record_auto_relief_outcome(freed_mb);
        }
        self.thermal_bios.poll_bg();
        self.apps.poll_bg();
        self.startup.poll_bg();
        self.maintenance.poll_bg();
        self.poll_daily_watch();
        self.poll_auto_update();
        self.notify_task_failures();
        if self.about_updater.poll_bg() {
            self.perform_clean_exit(ctx);
        }
        // Una busqueda hecha a mano (Acerca de o Configuracion) tambien cuenta como consulta.
        if let Some(info) = self.about_updater.take_checked() {
            self.apply_update_check(info, false);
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
                    self.restore_from_tray_or_hud(ctx);
                }
                TrayCommand::AiBoost => {
                    self.processes.trigger_ai_boost();
                }
                TrayCommand::ToggleFocus => {
                    self.toggle_focus_mode_unified();
                }
                TrayCommand::ToggleCool => {
                    self.toggle_cool_mode();
                }
                TrayCommand::SetThermal(prof) => {
                    self.cool_active = prof == "cool";
                    self.thermal_bios.apply_profile(&prof);
                }
                TrayCommand::ToggleHud => {
                    self.toggle_hud();
                }
                TrayCommand::ToggleSre => {
                    self.toggle_sre();
                }
                TrayCommand::ToggleTheme => {
                    self.toggle_theme();
                }
                TrayCommand::CheckUpdates => {
                    self.restore_from_tray_or_hud(ctx);
                    self.about_updater.show();
                    self.about_updater.spawn_check();
                }
                TrayCommand::Quit => {
                    self.perform_clean_exit(ctx);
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
        let sample_secs = if self.main_window_hidden {
            if self.hud_visible {
                TRAY_HUD_SAMPLE_SECS
            } else {
                TRAY_SAMPLE_SECS
            }
        } else {
            2
        };
        if self.last_sample.elapsed() >= Duration::from_secs(sample_secs) {
            self.refresh_live_telemetry();
            self.sync_tray_state();
        }
        if self.last_db_reload.elapsed() >= Duration::from_secs(30) {
            self.reload_history_ro();
        }

        // Cualquier tecla, clic, rueda o movimiento del puntero reinicia la ventana de animacion.
        if ctx.input(|i| !i.events.is_empty()) {
            self.last_interaction = Instant::now();
        }
        let idle =
            self.last_interaction.elapsed() >= Duration::from_secs(IDLE_ANIMATION_PAUSE_SECS);
        let heavy_task = self.current_task_summary().is_some();
        // Las animaciones siguen con tareas en marcha (antes se apagaban con cualquier tarea,
        // incluida la revision de actualizaciones al abrir); solo bajan a ~15 cuadros/s.
        let animate = !self.main_window_hidden && self.motion_guard.should_animate(false, idle);
        let phase = if animate {
            self.anim_start.elapsed().as_secs_f32() * 0.75
        } else {
            0.0
        };
        if self.main_window_hidden {
            // Estacionada en la bandeja: un cuadro por muestreo (5 s con el widget, 2 s sin el).
            ctx.request_repaint_after(Duration::from_secs(if self.hud_visible {
                TRAY_HUD_SAMPLE_SECS
            } else {
                TRAY_SAMPLE_SECS
            }));
        } else if animate {
            ctx.request_repaint_after(Duration::from_millis(if heavy_task { 66 } else { 33 }));
        } else if heavy_task || self.about_updater.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            // Visible pero quieta o sin animaciones: ~4 cuadros por segundo, suficiente para las
            // cifras y mucho mas liviano que 30.
            ctx.request_repaint_after(Duration::from_millis(IDLE_REPAINT_MILLIS));
        }

        let pal = get_palette(self.dark_mode);
        apply_trodai_style(ctx, &pal);
        let pointer_pos = ctx.input(|i| i.pointer.hover_pos());
        let vp = ctx.screen_rect();
        let sidebar_w = if vp.width() < 1040.0 {
            206.0
        } else if vp.width() < 1260.0 {
            226.0
        } else {
            244.0
        };
        let row_h = if vp.height() < 640.0 {
            31.0
        } else if vp.height() < 720.0 {
            34.0
        } else {
            38.0
        };
        let pad_x = (vp.width() * 0.014).clamp(10.0, 18.0);
        let pad_y = (vp.height() * 0.012).clamp(6.0, 12.0);
        let panel_fill = pal.bg_sidebar;
        let sidebar_mesh_opacity = if self.dark_mode { 0.22 } else { 0.16 };
        let topbar_mesh_opacity = if self.dark_mode { 0.18 } else { 0.13 };

        // Barra lateral responsiva sellada con pildora simetrica y pie anclado top-down siempre visible
        egui::SidePanel::left("sidebar")
            .exact_width(sidebar_w)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(panel_fill)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                ui.set_min_width(sidebar_w);
                ui.set_max_width(sidebar_w);
                let sb_rect = ui.max_rect();
                ui.set_clip_rect(sb_rect);
                if animate {
                    draw_polygonal_mesh(
                        ui.painter(),
                        sb_rect,
                        phase,
                        pointer_pos,
                        &pal,
                        sidebar_mesh_opacity,
                    );
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(sb_rect.right() - 0.5, sb_rect.top()),
                        Pos2::new(sb_rect.right() - 0.5, sb_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, pal.border_hairline),
                );

                ui.add_space(if vp.height() < 640.0 { 10.0 } else { 14.0 });
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if let Some(tid) = self.icons.logo(ctx) {
                        ui.image((tid, Vec2::splat(24.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("WinOptiAI")
                                .size(14.5)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.label(
                            egui::RichText::new(format!("v{APP_VERSION}"))
                                .font(FontId::monospace(10.5))
                                .color(pal.text_muted),
                        );
                    });
                });
                ui.add_space(if vp.height() < 640.0 { 8.0 } else { 12.0 });

                // Navegacion lateral con pildora OutQuint (190 ms) pintada exactamente detras de la fila activa
                let row_gap = 2.0;
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let pill_bg_slot = ui.painter().add(Shape::Noop);
                    let pill_bar_slot = ui.painter().add(Shape::Noop);
                    let mut active_rect = Rect::from_min_size(
                        Pos2::new(sb_rect.left(), ui.cursor().top()),
                        Vec2::new(sb_rect.width(), row_h),
                    );

                    for (idx, &tab) in NavTab::ALL.iter().enumerate() {
                        let (rect, resp) = ui
                            .allocate_exact_size(Vec2::new(sb_rect.width(), row_h), Sense::click());
                        let resp = resp.on_hover_text(help::NAV_HELP[idx]);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let is_sel = self.active_tab == tab;
                        if is_sel {
                            active_rect = rect;
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, Rounding::ZERO, pal.bg_hover);
                        }
                        let tint = if is_sel {
                            IconTint::Primary
                        } else {
                            IconTint::Secondary
                        };
                        if let Some(tid) = self.icons.get(ctx, tab.icon(), tint, &pal) {
                            let ico_rect = Rect::from_center_size(
                                Pos2::new(rect.left() + 22.0, rect.center().y),
                                Vec2::splat(15.5),
                            );
                            ui.painter().image(
                                tid,
                                ico_rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        let txt_col = if is_sel {
                            pal.text_primary
                        } else {
                            pal.text_secondary
                        };
                        ui.painter().text(
                            Pos2::new(rect.left() + 42.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            tab.title_i18n(self.lang),
                            FontId::proportional(13.0),
                            txt_col,
                        );
                        if resp.clicked() {
                            self.active_tab = tab;
                        }
                        if idx + 1 < NavTab::ALL.len() {
                            ui.allocate_space(Vec2::new(0.0, row_gap));
                        }
                    }

                    let pill_y = self.nav_pill.step(ctx, active_rect.top(), animate);
                    let pill_rect = Rect::from_min_size(
                        Pos2::new(sb_rect.left(), pill_y),
                        Vec2::new(sb_rect.width(), row_h),
                    );
                    ui.painter().set(
                        pill_bg_slot,
                        Shape::rect_filled(pill_rect, Rounding::ZERO, pal.bg_active),
                    );
                    ui.painter().set(
                        pill_bar_slot,
                        Shape::rect_filled(
                            Rect::from_min_size(pill_rect.min, Vec2::new(3.0, row_h)),
                            Rounding::ZERO,
                            pal.accent,
                        ),
                    );
                });
                let nav_end_y = ui.cursor().top();

                // Pie anclado top-down al borde inferior del sidebar (siempre visible sin recortes)
                let task_sum = self.current_task_summary();
                let footer_h = 128.0_f32;
                let footer_top = (sb_rect.bottom() - footer_h - 8.0).max(nav_end_y + 6.0);
                let footer_rect = Rect::from_min_max(
                    Pos2::new(sb_rect.left() + 12.0, footer_top),
                    Pos2::new(
                        sb_rect.right() - 12.0,
                        (sb_rect.bottom() - 8.0).max(footer_top + footer_h),
                    ),
                );
                let inner_w = footer_rect.width().max(160.0);
                let btn_w = ((inner_w - 8.0) * 0.5).max(70.0);
                ui.allocate_new_ui(UiBuilder::new().max_rect(footer_rect), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;

                    let (sep_r, _) =
                        ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            Pos2::new(sep_r.left(), sep_r.top()),
                            Pos2::new(sep_r.right(), sep_r.top()),
                        ],
                        Stroke::new(1.0_f32, pal.border_hairline),
                    );

                    // Tarjeta de privilegios adaptativa (MODO ESTANDAR / ADMIN + Elevar)
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 16.0).max(120.0));
                            ui.horizontal(|ui| {
                                if self.is_admin {
                                    draw_status_tag(ui, "ADMIN UAC", TagTone::Ok, &pal);
                                } else {
                                    draw_status_tag(ui, "MODO ESTÁNDAR", TagTone::Neutral, &pal);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let elev_btn = egui::Button::new(
                                            egui::RichText::new("Elevar")
                                                .size(11.0)
                                                .color(pal.text_primary),
                                        )
                                        .min_size(Vec2::new(54.0, 22.0))
                                        .fill(pal.bg_glass_elevated)
                                        .rounding(Rounding::ZERO);
                                        if ui.add(elev_btn).help("Elevar").clicked() {
                                            self.request_admin_relaunch(ctx);
                                        }
                                    });
                                }
                            });
                        });

                    // Fila simetrica de 2 columnas iguales adaptadas al ancho del sidebar
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let tour_tid =
                            self.icons
                                .get(ctx, IconId::Overview, IconTint::Secondary, &pal);
                        let tour_btn = if let Some(tid) = tour_tid {
                            egui::Button::image_and_text(
                                (tid, Vec2::splat(13.0)),
                                egui::RichText::new(tr(self.lang, "btn_tour"))
                                    .size(11.5)
                                    .color(pal.text_primary),
                            )
                        } else {
                            egui::Button::new(tr(self.lang, "btn_tour"))
                        }
                        .min_size(Vec2::new(btn_w, 26.0))
                        .rounding(Rounding::ZERO);
                        if ui.add(tour_btn).help("Tour").clicked() {
                            self.tour.show_from_start();
                        }

                        let about_tid =
                            self.icons
                                .get(ctx, IconId::Shield, IconTint::Secondary, &pal);
                        let about_btn = if let Some(tid) = about_tid {
                            egui::Button::image_and_text(
                                (tid, Vec2::splat(13.0)),
                                egui::RichText::new(tr(self.lang, "btn_about"))
                                    .size(11.5)
                                    .color(pal.text_primary),
                            )
                        } else {
                            egui::Button::new(tr(self.lang, "btn_about"))
                        }
                        .min_size(Vec2::new(btn_w, 26.0))
                        .rounding(Rounding::ZERO);
                        if ui.add(about_btn).help("Acerca de").clicked() {
                            self.about_updater.show();
                        }
                    });

                    // Linea de estado truncada dentro de inner_w
                    let st_line = task_sum
                        .clone()
                        .unwrap_or_else(|| tr(self.lang, "status_ready").to_string());
                    ui.horizontal(|ui| {
                        let dot_tone = if task_sum.is_some() {
                            TagTone::Warn
                        } else {
                            TagTone::Ok
                        };
                        draw_semaphore_dot(ui, dot_tone, &pal);
                        // Texto pegado al punto: add_sized centraba un texto corto («Sistema
                        // listo») en todo el ancho y lo dejaba lejos del punto.
                        ui.allocate_ui_with_layout(
                            Vec2::new((inner_w - 18.0).max(90.0), 16.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(st_line)
                                            .size(11.0)
                                            .color(pal.text_secondary),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    });

                    ui.horizontal(|ui| {
                        if let Some(tid) = self.icons.brand(ctx, self.dark_mode) {
                            ui.image((tid, Vec2::splat(14.0)));
                        }
                        ui.label(
                            egui::RichText::new("by TRODAI")
                                .size(11.0)
                                .color(pal.text_muted),
                        );
                    });
                });
            });

        // Barra superior 42px minimalista
        egui::TopBottomPanel::top("topbar")
            .exact_height(42.0)
            .frame(
                egui::Frame::none()
                    .fill(panel_fill)
                    .inner_margin(egui::Margin::symmetric(pad_x, 6.0)),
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
                        topbar_mesh_opacity,
                    );
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(tb_rect.left(), tb_rect.bottom() - 0.5),
                        Pos2::new(tb_rect.right(), tb_rect.bottom() - 0.5),
                    ],
                    Stroke::new(1.0_f32, pal.border_hairline),
                );
                let active_task = self.current_task_summary();
                // Avance de la primera tarea en marcha: linea fina al pie de la barra superior,
                // llena hasta el porcentaje real o con un tramo que se mueve si no hay dato.
                if let Some(first) = task_queue::hub().snapshot().into_iter().find(|t| t.running) {
                    let full = tb_rect.expand2(Vec2::new(pad_x, 6.0));
                    let line = egui::Rect::from_min_max(
                        Pos2::new(full.left(), full.bottom() - 2.0),
                        full.right_bottom(),
                    );
                    let time = ui.input(|i| i.time);
                    crate::widgets::paint_progress(
                        ui.painter(),
                        line,
                        first.pct,
                        first.stalled,
                        time,
                        None,
                        pal.accent,
                    );
                }
                ui.horizontal_centered(|ui| {
                    let pill_lbl = active_task
                        .as_deref()
                        .unwrap_or("Sin procesos en segundo plano");
                    let pill_btn = egui::Button::new(
                        egui::RichText::new(pill_lbl)
                            .size(11.5)
                            .color(pal.text_primary),
                    )
                    .fill(if active_task.is_some() {
                        pal.bg_active
                    } else {
                        pal.bg_glass
                    })
                    .rounding(Rounding::same(6.0));
                    if ui.add(pill_btn).help("Tareas en segundo plano").clicked() {
                        self.notifications.open = !self.notifications.open;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Campana de notificaciones + contador
                        // Configuracion (engranaje), a la derecha de todo.
                        let gear_tid =
                            self.icons
                                .get(ctx, IconId::Settings, IconTint::Primary, &pal);
                        let gear_btn = if let Some(tid) = gear_tid {
                            egui::Button::image((tid, Vec2::splat(14.0)))
                        } else {
                            egui::Button::new("Configuración")
                        }
                        .min_size(Vec2::new(28.0, 26.0))
                        .rounding(Rounding::same(6.0));
                        if ui.add(gear_btn).help("Configuración").clicked() {
                            if self.settings.open {
                                self.settings.open = false;
                            } else {
                                self.settings.show();
                            }
                        }

                        let unread = self.notifications.unread_count();
                        let bell_tid = self.icons.get(ctx, IconId::Bell, IconTint::Primary, &pal);
                        let bell_btn = if let Some(tid) = bell_tid {
                            egui::Button::image_and_text(
                                (tid, Vec2::splat(13.0)),
                                egui::RichText::new(unread.to_string())
                                    .font(FontId::monospace(11.0))
                                    .color(pal.text_primary),
                            )
                        } else {
                            egui::Button::new(format!("Avisos {unread}"))
                        }
                        .rounding(Rounding::same(6.0));
                        if ui.add(bell_btn).help("Avisos").clicked() {
                            self.notifications.open = !self.notifications.open;
                        }

                        // Selector de idioma compacto ES / EN / PT
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(self.lang.label())
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .min_size(Vec2::new(44.0, 26.0))
                                .rounding(Rounding::same(6.0)),
                            )
                            .help("Idioma")
                            .clicked()
                        {
                            self.lang = self.lang.next();
                            if let Ok(mut eng) = SREPolicyEngine::new(None) {
                                eng.config.language = self.lang.code().to_string();
                                let _ = eng.save_config();
                                self.config = eng.config.clone();
                                self.sre_guard.config = eng.config;
                            }
                        }

                        // Boton tema icono (Sun en dark / Moon en light)
                        let theme_ico = if self.dark_mode {
                            IconId::Sun
                        } else {
                            IconId::Moon
                        };
                        let theme_tid = self.icons.get(ctx, theme_ico, IconTint::Primary, &pal);
                        let t_btn = if let Some(tid) = theme_tid {
                            egui::Button::image((tid, Vec2::splat(14.0)))
                        } else {
                            egui::Button::new("Tema")
                        }
                        .min_size(Vec2::new(28.0, 26.0))
                        .rounding(Rounding::same(6.0));
                        if ui.add(t_btn).help("Tema").clicked() {
                            self.toggle_theme();
                        }
                    });
                });
            });

        // Area principal 100 % opaca borde a borde + margenes responsivos + transicion 145 ms OutCubic
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(pal.bg_window)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                let area_rect = ui.max_rect();
                draw_acrylic_notebook_backdrop(ui.painter(), area_rect, &pal);

                let tab_idx = NavTab::ALL
                    .iter()
                    .position(|&t| t == self.active_tab)
                    .unwrap_or(0);
                self.view_transition.notify_tab(tab_idx, animate);
                let (offset_x, opacity) = self.view_transition.frame_params(ctx, animate);

                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .show(ui, |ui| {
                        let content_rect = ui.available_rect_before_wrap();
                        let shifted = content_rect.translate(Vec2::new(offset_x, 0.0));
                        ui.allocate_new_ui(UiBuilder::new().max_rect(shifted), |ui| {
                            if opacity < 0.999 {
                                ui.set_opacity(opacity);
                            }
                            match self.active_tab {
                                NavTab::Resumen => self.ui_overview(ctx, ui, &pal),
                                NavTab::Almacenamiento => {
                                    self.storage.ui(ctx, ui, &mut self.icons, &pal, animate)
                                }
                                NavTab::Procesos => {
                                    self.processes.ui(ctx, ui, &mut self.icons, &pal)
                                }
                                NavTab::TermicaBios => {
                                    self.thermal_bios.ui(ctx, ui, &mut self.icons, &pal)
                                }
                                NavTab::Aplicaciones => {
                                    self.apps.ui(ctx, ui, &mut self.icons, &pal)
                                }
                                NavTab::Inicio => self.startup.ui(ctx, ui, &mut self.icons, &pal),
                                NavTab::Mantenimiento => {
                                    self.maintenance.ui(ctx, ui, &mut self.icons, &pal)
                                }
                            }
                        });
                    });
            });

        if let Some(undo_ids) = self.undo_toast.ui(ctx, &mut self.icons, &pal, animate) {
            // Se restaura en la fila de la Boveda, sin congelar la ventana.
            self.storage.undo_quarantine(undo_ids);
        }

        if self.hud_visible {
            let initial_pos = if !self.hud_applied_pos {
                self.hud_applied_pos = true;
                self.hud_last_pos.or_else(|| {
                    primary_work_area().map(|(_l, _t, r, b)| {
                        let ppp = ctx.pixels_per_point().max(1.0);
                        [
                            r as f32 / ppp - (floating_hud::HUD_W + 14.0),
                            b as f32 / ppp
                                - (floating_hud::HUD_H + floating_hud::HUD_FOOTER_H + 14.0),
                        ]
                    })
                })
            } else {
                None
            };
            let diag = diagnose_bottleneck(
                &self.live,
                self.mem.used_pct,
                self.mem.free_gb,
                self.config.ram_threshold_gb,
            );
            let disk_pct = if self.disk_total_gb > 0.0 {
                (((self.disk_total_gb - self.disk_free_gb) / self.disk_total_gb) * 100.0)
                    .clamp(0.0, 100.0) as f32
            } else {
                self.live.disk_active_pct as f32
            };
            let snap = HudSnapshot {
                ram_pct: self.mem.used_pct as f32,
                ram_free_gb: self.mem.free_gb,
                ram_threshold_gb: self.config.ram_threshold_gb,
                cpu_pct: self.live.cpu_utility_pct as f32,
                cpu_temp_c: self.live.cpu_temp_c,
                disk_pct,
                disk_free_gb: self.disk_free_gb,
                net_mbps: (self.live.net_rx_mb_s + self.live.net_tx_mb_s) as f32,
                alert_label: self
                    .sustained_alert
                    .as_ref()
                    .map(|a| a.label.to_string())
                    .or_else(|| {
                        if diag.tone != BottleneckTone::Ok {
                            Some(diag.label.to_string())
                        } else {
                            None
                        }
                    }),
                alert_is_risk: self.sustained_alert.is_some() || diag.tone == BottleneckTone::Risk,
                ram_low_alert: self.mem.free_gb < self.config.ram_threshold_gb,
                focus_active: self.processes.focus_active(),
                cool_active: self.cool_active,
            };
            let (hud_act, cur_pos) = draw_floating_hud(
                ctx,
                ViewportId::from_hash_of("winoptiai_floating_hud"),
                &pal,
                &mut self.icons,
                &snap,
                &self.hud_history,
                initial_pos,
            );
            if let Some(p) = cur_pos {
                self.hud_last_pos = Some(p);
            }
            match hud_act {
                HudAction::None => {}
                HudAction::RestoreMain => self.restore_from_tray_or_hud(ctx),
                HudAction::HideHud => {
                    self.hud_visible = false;
                    self.sync_tray_state();
                }
                HudAction::TriggerAiBoost => {
                    if !self.processes.boost_pending() {
                        self.processes.trigger_ai_boost();
                    }
                }
                HudAction::QuitApp => self.perform_clean_exit(ctx),
            }
        }

        let tour = self.tour.ui(ctx, &pal, self.lang);
        if let Some(t_idx) = tour.jump_tab {
            self.active_tab = NavTab::from_index(t_idx);
        }
        if let Some(report) = &tour.quick_check {
            self.save_quick_check(report, tour.finished_while_closed);
        }
        if tour.completed && !self.config.onboarding_completed {
            if let Ok(mut eng) = SREPolicyEngine::new(None) {
                eng.config.onboarding_completed = true;
                if eng.save_config().is_ok() {
                    self.config = eng.config.clone();
                    self.sre_guard.config = eng.config;
                }
            }
        }
        self.about_updater.ui(ctx, &pal, self.lang);
        if std::mem::take(&mut self.about_updater.request_whats_new) {
            self.whats_new.open_version(APP_VERSION);
        }
        if std::mem::take(&mut self.about_updater.request_crash_report) {
            self.crash_report
                .show_latest(crash_guard::latest_report(&default_app_data_dir()));
        }
        // «Reportar» de un error en pantalla (barras de estado, Acerca de, Centro de avisos).
        match error_report::take_request() {
            Some(error_report::ReportRequest::Error { place, message }) => {
                self.crash_report
                    .show_error(crash_guard::error_report(&place, &message));
            }
            Some(error_report::ReportRequest::Latest) => {
                self.crash_report
                    .show_latest(crash_guard::latest_report(&default_app_data_dir()));
            }
            None => {}
        }
        self.crash_report.ui(ctx, &pal);
        let changes = self.settings.ui(
            ctx,
            &pal,
            &mut self.icons,
            &SettingsContext {
                config: &self.config,
                dark_mode: self.dark_mode,
                lang: self.lang,
                available_update: &self.available_update,
                update_busy: self.about_updater.is_busy(),
                disk_free_gb: self.disk_free_gb,
            },
        );
        for change in changes {
            self.apply_setting(change);
        }
        if self.whats_new.ui(ctx, &pal, self.lang) {
            self.mark_whats_new_seen();
        }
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
    fn ui_overview(&mut self, _ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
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

        let mut want_toggle_focus = false;
        let mut want_toggle_cool = false;
        let mut want_boost = false;

        // Cabecera comun: los botones primero y el subtitulo en el ancho que queda.
        draw_view_header(
            ui,
            pal,
            "Resumen del Sistema",
            "Telemetría en vivo · semáforo de salud · guardrails TRODAI SRE.",
            |ui| {
                if trodai_button(
                    ui,
                    &mut self.icons,
                    pal,
                    "AI Boost",
                    Some(IconId::Process),
                    ActionRole::Primary,
                    !self.processes.boost_pending(),
                )
                .clicked()
                {
                    want_boost = true;
                }

                let cool_role = if self.cool_active {
                    ActionRole::Restore
                } else {
                    ActionRole::Ghost
                };
                if trodai_button(
                    ui,
                    &mut self.icons,
                    pal,
                    if self.cool_active {
                        "Enfriar: ON"
                    } else {
                        "Enfriar"
                    },
                    Some(IconId::Thermal),
                    cool_role,
                    !self.thermal_bios.profile_pending(),
                )
                .clicked()
                {
                    want_toggle_cool = true;
                }

                let focus_active = self.processes.focus_active();
                let focus_role = if focus_active {
                    ActionRole::Restore
                } else {
                    ActionRole::Ghost
                };
                if trodai_button(
                    ui,
                    &mut self.icons,
                    pal,
                    if focus_active {
                        "Enfoque: ON"
                    } else {
                        "Modo Enfoque"
                    },
                    Some(IconId::Power),
                    focus_role,
                    true,
                )
                .clicked()
                {
                    want_toggle_focus = true;
                }

                let q_role = if self.overview_guide_expanded {
                    ActionRole::GhostSelected
                } else {
                    ActionRole::Ghost
                };
                if trodai_button(ui, &mut self.icons, pal, "?", None, q_role, true)
                    .help("guia de la vista")
                    .clicked()
                {
                    self.overview_guide_expanded = !self.overview_guide_expanded;
                }
            },
        );

        if want_boost {
            self.processes.trigger_ai_boost();
        }
        if want_toggle_focus {
            self.toggle_focus_mode_unified();
        }
        if want_toggle_cool {
            self.toggle_cool_mode();
        }

        if self.overview_guide_expanded {
            draw_guide_strip(
                ui,
                &mut self.icons,
                pal,
                "Qué mejora esta vista (Resumen del Sistema)",
                &[
                    "AI Boost reduce el footprint de RAM de apps en segundo plano y aplica EcoQoS sin cerrar ventanas abiertas.",
                    "Modo Enfoque prioriza la tarea actual aplicando EcoQoS + KeepAwake + perfil IA Máxima (reversible).",
                    "Enfriar activa el perfil térmico Frío y modo eficiencia para bajar calor y ruido del ventilador en un clic.",
                ],
                &mut self.overview_guide_expanded,
            );
        }

        // 4 KPIs en una sola fila horizontal (0 scroll)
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
            TagTone::Risk => "CRÍTICO",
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
        let sre_on = self.config.auto_ram_relief_enabled;

        ui.columns(4, |cols| {
            draw_kpi_card_v2(
                &mut cols[0],
                &mut self.icons,
                pal,
                IconId::Process,
                "RAM",
                &format!("{:.2} GB libres", self.mem.free_gb),
                &format!(
                    "de {:.0} GB ({:.0}% uso) · Commit {:.0}%",
                    self.mem.total_gb, self.mem.used_pct, self.live.commit_pct
                ),
                self.mem.used_pct as f32 / 100.0,
                ram_tag,
                ram_tone,
            );
            draw_kpi_card_v2(
                &mut cols[1],
                &mut self.icons,
                pal,
                IconId::Storage,
                "DISCO C:",
                &format!("{:.1} GB libres", self.disk_free_gb),
                &format!(
                    "{:.0} / {:.0} GB · E/S {:.0}%",
                    used_disk, self.disk_total_gb, self.live.disk_active_pct
                ),
                disk_pct as f32 / 100.0,
                if disk_pct >= 92.0 { "LLENO" } else { "OK" },
                disk_tone,
            );
            draw_kpi_card_v2(
                &mut cols[2],
                &mut self.icons,
                pal,
                IconId::Thermal,
                "CPU / GPU",
                &format!("{cpu_pct:.0}% · {:.0} MHz", self.live.cpu_freq_mhz),
                &format!(
                    "GPU {:.0}% ({:.0} MB) · Perf {}",
                    self.live.gpu_util_pct,
                    self.live.gpu_vram_shared_mb,
                    self.thermal_bios.active_profile_key()
                ),
                cpu_pct / 100.0,
                if cpu_pct >= 70.0 { "ALTA" } else { "OK" },
                cpu_tone,
            );
            draw_kpi_card_v2(
                &mut cols[3],
                &mut self.icons,
                pal,
                IconId::Shield,
                "SRE AUTO / RED",
                &format!(
                    "RX {:.1} / TX {:.1} MB/s",
                    self.live.net_rx_mb_s, self.live.net_tx_mb_s
                ),
                &format!(
                    "Umbral < {:.1} GB · {}",
                    self.config.ram_threshold_gb,
                    if self.processes.focus_active() {
                        "Enfoque ON"
                    } else if self.cool_active {
                        "Enfriar ON"
                    } else if sre_on {
                        "Activo"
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
            );
        });
        ui.add_space(6.0);

        // Franja SEMAFORO de salud clicable (exacta a v061_dark_1200x760_history.png)
        let therm_lbl = match self.thermal_bios.active_profile_key() {
            "cool" => "Frío",
            "ai_local" => "IA Max",
            _ => "Equil.",
        };
        let apps_pill = if self.apps.has_scanned() {
            let u = self.apps.update_count();
            if u > 0 {
                (format!("Apps: {u} act."), TagTone::Warn)
            } else {
                ("Apps: Al día".to_string(), TagTone::Ok)
            }
        } else {
            ("Apps: --".to_string(), TagTone::Neutral)
        };
        let startup_pill = if self.startup.has_scanned() {
            let s = self.startup.suggested_disable_count();
            if s > 0 {
                (format!("Inicio: {s} sug."), TagTone::Warn)
            } else {
                ("Inicio: OK".to_string(), TagTone::Ok)
            }
        } else {
            ("Inicio: --".to_string(), TagTone::Neutral)
        };

        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(10.0, 5.0))
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new("SEMÁFORO")
                            .font(FontId::monospace(10.0))
                            .strong()
                            .color(pal.text_secondary),
                    );
                    for (pill_lbl, tone, target_tab) in [
                        (format!("RAM: {ram_tag}"), ram_tone, NavTab::Procesos),
                        (
                            format!("Disco: {:.0}% lib.", (100.0 - disk_pct).max(0.0)),
                            disk_tone,
                            NavTab::Almacenamiento,
                        ),
                        (
                            format!("Térmica: {therm_lbl}"),
                            cpu_tone,
                            NavTab::TermicaBios,
                        ),
                        (apps_pill.0, apps_pill.1, NavTab::Aplicaciones),
                        (startup_pill.0, startup_pill.1, NavTab::Inicio),
                    ] {
                        draw_semaphore_dot(ui, tone, pal);
                        if trodai_button(
                            ui,
                            &mut self.icons,
                            pal,
                            &pill_lbl,
                            None,
                            ActionRole::Ghost,
                            true,
                        )
                        .clicked()
                        {
                            self.active_tab = target_tab;
                        }
                    }

                    // Icono y aviso van juntos: si no caben en lo que queda de la fila, pasan
                    // enteros a la siguiente (antes el aviso se aplastaba contra el borde).
                    let alert = if let Some(alert) = &self.sustained_alert {
                        Some((
                            format!("SOSTENIDO >30s: {}", alert.label),
                            TagTone::Risk,
                            IconTint::Risk,
                        ))
                    } else if diag.tone != BottleneckTone::Ok {
                        let tint = if diag.tone == BottleneckTone::Risk {
                            IconTint::Risk
                        } else {
                            IconTint::Warn
                        };
                        Some((diag.label.to_string(), diag_tone, tint))
                    } else {
                        None
                    };
                    if let Some((label, tone, tint)) = alert {
                        let need =
                            13.0 + ui.spacing().item_spacing.x + status_tag_width(ui, &label);
                        if ui.available_size_before_wrap().x < need {
                            ui.end_row();
                        }
                        if let Some(tid) = self.icons.get(ui.ctx(), IconId::Alert, tint, pal) {
                            ui.image((tid, Vec2::splat(13.0)));
                        }
                        draw_status_tag(ui, &label, tone, pal);
                    }

                    if ui.available_size_before_wrap().x < status_tag_width(ui, "TRODAI SRE") + 8.0
                    {
                        ui.end_row();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        draw_status_tag(ui, "TRODAI SRE", TagTone::Neutral, pal);
                    });
                });
            });
        ui.add_space(8.0);

        // Panel inferior: 3 sub-pestanas (Historial y Graficas | Espacio liberado | Registro)
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(10.0))
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (sub, lbl) in [
                        (MonitorSubTab::Historial, "Historial y Gráficas"),
                        (MonitorSubTab::EspacioLiberado, "Espacio liberado"),
                        (MonitorSubTab::Registro, "Registro"),
                    ] {
                        if trodai_button(
                            ui,
                            &mut self.icons,
                            pal,
                            lbl,
                            None,
                            ActionRole::ModeTab {
                                selected: self.monitor_tab == sub,
                            },
                            true,
                        )
                        .clicked()
                        {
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
                            let opts = [(RANGE_24H, "24 h"), (RANGE_7D, "7 d")];
                            let seg_w = 108.0;
                            let seg_h = 26.0;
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
                                    Align2::CENTER_CENTER,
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

                            if trodai_button(
                                ui,
                                &mut self.icons,
                                pal,
                                "CPU",
                                None,
                                ActionRole::ModeTab {
                                    selected: !self.secondary_io,
                                },
                                true,
                            )
                            .clicked()
                            {
                                self.secondary_io = false;
                            }
                            if trodai_button(
                                ui,
                                &mut self.icons,
                                pal,
                                "Disco / Virtual",
                                None,
                                ActionRole::ModeTab {
                                    selected: self.secondary_io,
                                },
                                true,
                            )
                            .clicked()
                            {
                                self.secondary_io = true;
                            }

                            let summary = if self.samples.is_empty() {
                                "Sin muestras en este rango".to_string()
                            } else {
                                let peak_ram_pct = self
                                    .samples
                                    .iter()
                                    .map(|s| sample_ram_used_pct(s, self.mem.total_gb))
                                    .fold(0.0_f64, f64::max);
                                let min_ram = self
                                    .samples
                                    .iter()
                                    .map(|s| s.ram_free_gb)
                                    .fold(f64::INFINITY, f64::min);
                                let avg_cpu = self.samples.iter().map(|s| s.cpu_pct).sum::<f64>()
                                    / self.samples.len() as f64;
                                format!(
                                    "RAM pico {peak_ram_pct:.0}% (mín. {min_ram:.2} GB lib.) · CPU prom. {avg_cpu:.0}% · {} puntos",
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
                        let chart_h = avail.y.max(200.0);
                        let gauges_w = 225.0_f32.min(avail.x * 0.28);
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
                                    total_ram_gb: self.mem.total_gb,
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
                                "CRÍTICO"
                            } else if worst_col == pal.tag_warn {
                                "ATENCIÓN"
                            } else {
                                "ÓPTIMO"
                            };
                            let gauges = [
                                GaugeItem {
                                    label: "RAM",
                                    pct: self.mem.used_pct as f32,
                                    value_text: format!("{:.0}%", self.mem.used_pct),
                                    detail: format!("{:.1} GB lib.", self.mem.free_gb),
                                    color: ram_tone.colors(pal).2,
                                    tooltip: format!(
                                        "Memoria RAM en uso: {:.1} de {:.1} GB ({:.1} GB libres). Si baja de {:.1} GB libres actúa la Guardia SRE.",
                                        self.mem.used_gb,
                                        self.mem.total_gb,
                                        self.mem.free_gb,
                                        self.config.ram_threshold_gb
                                    ),
                                },
                                GaugeItem {
                                    label: "DISCO C:",
                                    pct: disk_pct as f32,
                                    value_text: format!("{disk_pct:.0}%"),
                                    detail: format!("{:.0} GB lib.", self.disk_free_gb),
                                    color: disk_tone.colors(pal).2,
                                    tooltip: format!(
                                        "Ocupación del disco C:: {:.0} GB libres de {:.0} GB totales.",
                                        self.disk_free_gb, self.disk_total_gb
                                    ),
                                },
                                GaugeItem {
                                    label: "CPU",
                                    pct: cpu_pct,
                                    value_text: format!("{cpu_pct:.0}%"),
                                    detail: format!("{:.0} MHz", self.live.cpu_freq_mhz),
                                    color: cpu_tone.colors(pal).2,
                                    tooltip: format!(
                                        "Uso del procesador: {cpu_pct:.0}% a {:.0} MHz.",
                                        self.live.cpu_freq_mhz
                                    ),
                                },
                                GaugeItem {
                                    label: "MEM. VIRTUAL",
                                    pct: self.live.commit_pct as f32,
                                    value_text: format!("{:.0}%", self.live.commit_pct),
                                    detail: format!(
                                        "{:.1}/{:.0} GB",
                                        self.live.commit_used_gb, self.live.commit_limit_gb
                                    ),
                                    color: if self.live.commit_pct >= 88.0 {
                                        pal.tag_risk
                                    } else if self.live.commit_pct >= 75.0 {
                                        pal.tag_warn
                                    } else {
                                        pal.tag_ok
                                    },
                                    tooltip: format!(
                                        "Memoria total comprometida (RAM + archivo de paginación): {:.1} de {:.0} GB ({} identificadores).",
                                        self.live.commit_used_gb,
                                        self.live.commit_limit_gb,
                                        self.live.handles_count
                                    ),
                                },
                            ];
                            draw_system_gauges(ui, g_rect, health_lbl, worst_col, &gauges, pal);
                        });
                    }
                    MonitorSubTab::EspacioLiberado => {
                        let avail = ui.available_size();
                        let h = avail.y.max(210.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(avail.x, h), Sense::hover());
                        draw_freed_space_chart(ui, rect, &self.events, epoch_now(), pal);
                    }
                    MonitorSubTab::Registro => {
                        let rows: Vec<TableRow> = self
                            .audit_rows
                            .iter()
                            .enumerate()
                            .map(|(idx, rec)| {
                                let ts_short = DateTime::parse_from_rfc3339(&rec.timestamp)
                                    .map(|dt| {
                                        dt.with_timezone(&Local)
                                            .format("%d/%m %H:%M:%S")
                                            .to_string()
                                    })
                                    .unwrap_or_else(|_| rec.timestamp.chars().take(19).collect());
                                TableRow {
                                    id: idx,
                                    cells: vec![
                                        TableCell::mono(ts_short).with_color(pal.text_muted),
                                        TableCell::mono(rec.actor.to_uppercase())
                                            .with_color(pal.text_secondary),
                                        TableCell::text(&rec.action).with_bold(),
                                        TableCell::text(&rec.detail)
                                            .with_color(pal.text_secondary)
                                            .with_tooltip(&rec.detail),
                                    ],
                                }
                            })
                            .collect();
                        let audit_copy = self.audit_rows.clone();
                        draw_data_table(
                            ui,
                            "overview_audit_table",
                            pal,
                            AUDIT_COLUMNS,
                            &rows,
                            &mut self.audit_table,
                            200.0,
                            None,
                            "Sin registros recientes en audit.jsonl.",
                            |menu_ui, row_id, _sel: &[usize]| {
                                if let Some(rec) = audit_copy.get(row_id) {
                                    if crate::widgets::button(menu_ui, "Copiar fila").clicked() {
                                        menu_ui.ctx().copy_text(format!(
                                            "{} | {} | {} | {}",
                                            rec.timestamp, rec.actor, rec.action, rec.detail
                                        ));
                                        menu_ui.close_menu();
                                    }
                                }
                            },
                        );
                    }
                }
            });
    }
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
        "runtime": format!("winoptiai-rust-v{APP_VERSION}"),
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

/// Centra la ventana principal en el area de trabajo del monitor principal.
///
/// Windows la colocaba en cascada (y = 78 en una pantalla de 1366x768) y los ultimos 47 px
/// quedaban detras de la barra de tareas. Se hace al crear la app: eframe aun no la muestra
/// (la hace visible tras el primer cuadro), asi que no hay saltos.
/// Devuelve el HWND de la ventana principal (0 si no se pudo obtener).
fn center_root_window(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = cc.window_handle() else {
        return 0;
    };
    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
        let hwnd = win32.hwnd.get();
        let _ = center_window_in_primary_work_area(hwnd);
        return hwnd;
    }
    0
}

/// Idioma de los avisos previos a la ventana (la misma regla que `WinOptiRustApp::new`).
fn startup_language() -> Lang {
    let config = SREPolicyEngine::open_readonly(None).config;
    if config.language.trim().is_empty() {
        detect_default_language()
    } else {
        Lang::from_code(&config.language)
    }
}

fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--self-check") {
        let code = run_self_check();
        std::process::exit(code);
    }

    let _ = set_app_user_model_id("TRODAI.WinOptiAI");
    // "Elevar" abre esta copia como administradora mientras la ventana anterior se cierra:
    // se espera hasta 30 s a que libere la instancia unica (leccion v0.6.2 de la version Python).
    let _single_guard = if std::env::args().any(|a| a == ELEVATED_RELAUNCH_ARG) {
        SingleInstanceGuard::acquire_with_wait(SINGLE_INSTANCE_MUTEX, Duration::from_secs(30))
    } else {
        SingleInstanceGuard::try_acquire(SINGLE_INSTANCE_MUTEX)
    };
    if !_single_guard.acquired {
        let _ = notify_existing_instance();
        return Ok(());
    }
    // La version Python (0.6.x) usa otro mutex. Si sigue abierta (por ejemplo en la bandeja),
    // las dos correrian a la vez y repetirian acciones automaticas, como los AI Boost
    // duplicados del 16/11/2026: se pide cerrarla antes de abrir esta.
    if legacy_python_mutex_name().is_some_and(|name| named_mutex_exists(&name)) {
        show_info_message("WinOptiAI", tr(startup_language(), "legacy_running_body"));
        return Ok(());
    }

    // Desde aqui los fallos quedan anotados en crash.log (despues de la instancia unica: una
    // segunda copia que se cierra enseguida no escribe nada). Si la sesion anterior no se cerro
    // bien y anoto un cierre, la ventana ofrece el informe al abrir.
    let app_dir = default_app_data_dir();
    crash_guard::install(app_dir.clone(), APP_VERSION);
    let pending_crash = crash_guard::begin_session(&app_dir, epoch_now() as f64)
        .and_then(|previous| crash_guard::pending_report(&app_dir, &previous));

    let mut viewport = egui::ViewportBuilder::default()
        // Alto inicial = alto minimo: cabe en pantallas de 1366x768 con la barra de tareas
        // (center_root_window la centra en el area de trabajo al crearla).
        .with_inner_size([1140.0, 650.0])
        // Minimo validado (igual que la version Python): todas las vistas caben sin recortes.
        .with_min_inner_size([980.0, 650.0])
        .with_title(format!("WinOptiAI {APP_VERSION}"));
    if std::env::args().any(|a| a == "--minimized") {
        // Sin activar: al arrancar con Windows queda estacionada (ver `park_window`) y eframe
        // la "muestra" tras el primer cuadro sin quitarle el foco a lo que la persona use.
        viewport = viewport.with_visible(false).with_active(false);
    }
    if let Some(icon) = load_viewport_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let result = eframe::run_native(
        "WinOptiAI",
        options,
        Box::new(move |cc| Ok(Box::new(WinOptiRustApp::new(cc, pending_crash)))),
    );
    crash_guard::end_session(&app_dir);
    result
}
