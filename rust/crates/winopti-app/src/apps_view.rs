//! Vista nativa M5: Inventario de aplicaciones, actualizaciones winget, Info de paquete y desinstalacion segura.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_apps::app_manager::{
    bulk_upgrade_skip_reason, can_upgrade, check_app_updates_winget, find_app_leftovers,
    list_installed_apps, retired_reason, running_app_processes, uninstall_installed_app,
    upgrade_app_winget, upgrade_app_winget_elevated, upgrade_app_winget_interactive,
    upgrade_apps_winget, upgrade_block_reason, winget_package_info, InstalledApp,
    WingetPackageInfo,
};
use winopti_apps::usage_telemetry::format_app_last_used;
use winopti_core::safety_guard::QuarantineVault;
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_core::task_control::TaskControl;
use winopti_win32::{open_uri_or_tool, reveal_in_explorer};

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::format_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppsFilter {
    All,
    WithUpdates,
    UnusedRecent,
    Protected,
}

enum AppsBgMsg {
    Progress(String),
    InventoryLoaded(Vec<InstalledApp>),
    UpdatesChecked {
        apps: Vec<InstalledApp>,
        msg: String,
    },
    SingleUpgraded {
        app: Box<InstalledApp>,
        ok: bool,
        msg: String,
    },
    BatchUpgraded {
        apps: Vec<InstalledApp>,
        summary: String,
    },
    PackageInfoLoaded {
        app_name: String,
        info: Box<WingetPackageInfo>,
    },
    Uninstalled {
        app_id: String,
        app: Box<InstalledApp>,
        ok: bool,
        msg: String,
        leftovers: Vec<PathBuf>,
    },
}

enum AppsModal {
    PackageInfo {
        app_name: String,
        winget_id: String,
        loading: bool,
        info: Option<WingetPackageInfo>,
    },
    ConfirmRunningProcs {
        app: Box<InstalledApp>,
        procs: Vec<String>,
    },
    ConfirmUninstall {
        app: Box<InstalledApp>,
    },
    ConfirmLeftovers {
        app_name: String,
        paths: Vec<PathBuf>,
    },
}

pub struct AppsViewState {
    loaded_once: bool,
    filter: AppsFilter,
    search: String,
    apps: Vec<InstalledApp>,
    status_banner: String,
    bg_rx: Option<(String, Receiver<AppsBgMsg>)>,
    batch_cancel: Option<TaskControl>,
    modal: Option<AppsModal>,
    pub audit_dirty: bool,
}

impl Default for AppsViewState {
    fn default() -> Self {
        Self {
            loaded_once: false,
            filter: AppsFilter::All,
            search: String::new(),
            apps: Vec::new(),
            status_banner:
                "Inventario local de aplicaciones y actualizaciones via winget (descarga WinINet)."
                    .to_string(),
            bg_rx: None,
            batch_cancel: None,
            modal: None,
            audit_dirty: false,
        }
    }
}

impl AppsViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn poll_bg(&mut self) {
        let mut done = false;
        if let Some((_, ref rx)) = self.bg_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    AppsBgMsg::Progress(txt) => {
                        self.status_banner = txt;
                    }
                    AppsBgMsg::InventoryLoaded(list) => {
                        self.status_banner = format!("{} aplicaciones inventariadas.", list.len());
                        self.apps = list;
                        done = true;
                    }
                    AppsBgMsg::UpdatesChecked { apps, msg } => {
                        self.apps = apps;
                        self.status_banner = msg;
                        done = true;
                    }
                    AppsBgMsg::SingleUpgraded { app, ok, msg } => {
                        if let Some(slot) = self.apps.iter_mut().find(|a| a.app_id == app.app_id) {
                            *slot = *app;
                            if ok && !slot.available_version.is_empty() {
                                slot.version = slot.available_version.clone();
                                slot.available_version.clear();
                            }
                        }
                        self.status_banner = msg;
                        if ok {
                            self.audit_dirty = true;
                        }
                        done = true;
                    }
                    AppsBgMsg::BatchUpgraded { apps, summary } => {
                        for updated in apps {
                            if let Some(slot) =
                                self.apps.iter_mut().find(|a| a.app_id == updated.app_id)
                            {
                                *slot = updated;
                            }
                        }
                        self.status_banner = summary;
                        self.batch_cancel = None;
                        self.audit_dirty = true;
                        done = true;
                    }
                    AppsBgMsg::PackageInfoLoaded { app_name, info } => {
                        if let Some(AppsModal::PackageInfo {
                            app_name: ref cur_name,
                            ref mut loading,
                            info: ref mut slot,
                            ..
                        }) = self.modal
                        {
                            if *cur_name == app_name {
                                *loading = false;
                                *slot = Some(*info);
                            }
                        }
                        done = true;
                    }
                    AppsBgMsg::Uninstalled {
                        app_id,
                        app,
                        ok,
                        msg,
                        leftovers,
                    } => {
                        if ok {
                            self.apps.retain(|a| a.app_id != app_id);
                            self.audit_dirty = true;
                            if !leftovers.is_empty() {
                                self.modal = Some(AppsModal::ConfirmLeftovers {
                                    app_name: app.name.clone(),
                                    paths: leftovers,
                                });
                            }
                        }
                        self.status_banner = msg;
                        done = true;
                    }
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
    }

    fn spawn_inventory(&mut self, check_updates: bool) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let title = if check_updates {
            "Leyendo inventario y consultando winget upgrade...".to_string()
        } else {
            "Escaneando registro de aplicaciones instaladas...".to_string()
        };
        self.bg_rx = Some((title, rx));
        thread::spawn(move || {
            let mut apps = list_installed_apps(|_, msg| {
                let _ = tx.send(AppsBgMsg::Progress(msg.to_string()));
            });
            if check_updates {
                let _ = tx.send(AppsBgMsg::Progress(
                    "Consultando catalogo winget upgrade...".to_string(),
                ));
                let (_, msg) = check_app_updates_winget(&mut apps);
                let _ = tx.send(AppsBgMsg::UpdatesChecked { apps, msg });
            } else {
                let _ = tx.send(AppsBgMsg::InventoryLoaded(apps));
            }
        });
    }

    fn spawn_check_updates(&mut self) {
        if self.is_busy() {
            return;
        }
        if self.apps.is_empty() {
            self.spawn_inventory(true);
            return;
        }
        let mut apps = self.apps.clone();
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(("Consultando actualizaciones en winget...".to_string(), rx));
        thread::spawn(move || {
            let (_, msg) = check_app_updates_winget(&mut apps);
            let _ = tx.send(AppsBgMsg::UpdatesChecked { apps, msg });
        });
    }

    fn spawn_upgrade_single(&mut self, mut app: InstalledApp) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Actualizando {}...", app.name), rx));
        thread::spawn(move || {
            let (ok, msg) = upgrade_app_winget(&mut app, None, |_, line| {
                let _ = tx.send(AppsBgMsg::Progress(line.to_string()));
            });
            if ok {
                if let Ok(eng) = SREPolicyEngine::new(None) {
                    let _ = eng.record_audit_event("USER", "APP_UPGRADE", &msg, 0.0);
                }
            }
            let _ = tx.send(AppsBgMsg::SingleUpgraded {
                app: Box::new(app),
                ok,
                msg,
            });
        });
    }

    fn spawn_batch_upgrade(&mut self) {
        if self.is_busy() {
            return;
        }
        let mut candidates: Vec<InstalledApp> = self
            .apps
            .iter()
            .filter(|a| can_upgrade(a) && bulk_upgrade_skip_reason(a).is_empty())
            .cloned()
            .collect();
        if candidates.is_empty() {
            self.status_banner =
                "No hay actualizaciones seguras elegibles para lote (entornos dev/saltos mayores se actualizan manualmente)."
                    .to_string();
            return;
        }
        let ctrl = TaskControl::new();
        self.batch_cancel = Some(ctrl.clone());
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!(
                "Actualizando {} app(s) seguras en lote...",
                candidates.len()
            ),
            rx,
        ));
        thread::spawn(move || {
            let results = upgrade_apps_winget(&mut candidates, Some(&ctrl), |_, msg| {
                let _ = tx.send(AppsBgMsg::Progress(msg.to_string()));
            });
            let ok_n = results.iter().filter(|r| r.1).count();
            let summary = format!(
                "Lote finalizado: {ok_n}/{} aplicaciones actualizadas.",
                candidates.len()
            );
            if let Ok(eng) = SREPolicyEngine::new(None) {
                let _ = eng.record_audit_event("USER", "APP_UPGRADE_BATCH", &summary, 0.0);
            }
            let _ = tx.send(AppsBgMsg::BatchUpgraded {
                apps: candidates,
                summary,
            });
        });
    }

    fn spawn_package_info(&mut self, app: InstalledApp) {
        self.modal = Some(AppsModal::PackageInfo {
            app_name: app.name.clone(),
            winget_id: app.winget_id.clone(),
            loading: true,
            info: None,
        });
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Consultando winget show {}...", app.name), rx));
        thread::spawn(move || {
            let info = winget_package_info(&app);
            let _ = tx.send(AppsBgMsg::PackageInfoLoaded {
                app_name: app.name,
                info: Box::new(info),
            });
        });
    }

    fn spawn_uninstall(&mut self, app: InstalledApp) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Desinstalando {}...", app.name), rx));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => uninstall_installed_app(&app, &mut eng),
                Err(e) => (false, format!("Error SREPolicyEngine: {e}")),
            };
            let leftovers = if ok {
                find_app_leftovers(&app, None)
            } else {
                Vec::new()
            };
            let _ = tx.send(AppsBgMsg::Uninstalled {
                app_id: app.app_id.clone(),
                app: Box::new(app),
                ok,
                msg,
                leftovers,
            });
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_inventory(false);
        }

        // Cabecera y acciones principales
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Aplicaciones y Actualizaciones")
                        .size(19.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    egui::RichText::new(
                        "Inventario del Registro, telemetria real de uso, winget WinINet y desinstalacion con limpieza",
                    )
                    .size(11.5)
                    .color(pal.text_secondary),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(ref ctrl) = self.batch_cancel {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Cancelar lote").color(pal.tag_risk),
                            )
                            .fill(pal.tag_risk_bg)
                            .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        ctrl.cancel();
                    }
                }
                let busy = self.is_busy();
                let batch_eligible = self
                    .apps
                    .iter()
                    .filter(|a| can_upgrade(a) && bulk_upgrade_skip_reason(a).is_empty())
                    .count();
                if ui
                    .add_enabled(
                        !busy && batch_eligible > 0,
                        egui::Button::new(
                            egui::RichText::new(format!("Actualizar seguras ({batch_eligible})"))
                                .color(pal.text_primary),
                        )
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected))
                        .rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.spawn_batch_upgrade();
                }
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new("Buscar actualizaciones (winget)").rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.spawn_check_updates();
                }
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new("Refrescar inventario").rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.spawn_inventory(false);
                }
            });
        });
        ui.add_space(6.0);

        // Barra de filtros y busqueda
        ui.horizontal_wrapped(|ui| {
            for (flt, label) in [
                (AppsFilter::All, "Todas"),
                (AppsFilter::WithUpdates, "Con actualizacion"),
                (AppsFilter::UnusedRecent, "Sin uso reciente"),
                (AppsFilter::Protected, "Protegidas"),
            ] {
                let active = self.filter == flt;
                let btn =
                    egui::Button::new(egui::RichText::new(label).size(11.5).color(if active {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    }))
                    .fill(if active { pal.bg_active } else { pal.bg_glass })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active {
                            pal.border_selected
                        } else {
                            pal.border_hairline
                        },
                    ))
                    .rounding(Rounding::ZERO);
                if ui.add(btn).clicked() {
                    self.filter = flt;
                }
            }
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Buscar:")
                    .size(11.5)
                    .color(pal.text_muted),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(220.0)
                    .hint_text("Nombre, editor o ID winget..."),
            );
        });
        ui.add_space(6.0);

        // Banner de estado
        egui::Frame::none()
            .fill(pal.bg_glass_elevated)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some((ref label, _)) = self.bg_rx {
                        ui.spinner();
                        ui.label(egui::RichText::new(label).size(12.0).color(pal.motion_cyan));
                    } else {
                        ui.label(
                            egui::RichText::new(&self.status_banner)
                                .size(12.0)
                                .color(pal.text_secondary),
                        );
                    }
                });
            });
        ui.add_space(8.0);

        // Listado filtrado
        let q = self.search.trim().to_ascii_lowercase();
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let filtered_indices: Vec<usize> = self
            .apps
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                let match_filter = match self.filter {
                    AppsFilter::All => true,
                    AppsFilter::WithUpdates => !a.available_version.is_empty(),
                    AppsFilter::UnusedRecent => {
                        a.last_used_ts <= 0.0 || (now_s - a.last_used_ts) > 30.0 * 86_400.0
                    }
                    AppsFilter::Protected => !a.protected_reason.is_empty(),
                };
                if !match_filter {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                a.name.to_ascii_lowercase().contains(&q)
                    || a.publisher.to_ascii_lowercase().contains(&q)
                    || a.winget_id.to_ascii_lowercase().contains(&q)
            })
            .map(|(idx, _)| idx)
            .collect();

        let busy = self.is_busy();
        let mut pending_upgrade: Option<InstalledApp> = None;
        let mut pending_elevated: Option<usize> = None;
        let mut pending_interactive: Option<usize> = None;
        let mut pending_info: Option<InstalledApp> = None;
        let mut pending_uninstall: Option<InstalledApp> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if filtered_indices.is_empty() {
                    ui.label(
                        egui::RichText::new("No hay aplicaciones que coincidan con el filtro.")
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                    return;
                }
                for idx in filtered_indices {
                    let app = &self.apps[idx];
                    let retired = retired_reason(app);
                    let block = upgrade_block_reason(app);
                    let last_use =
                        format_app_last_used(app.last_used_ts, app.install_date_ts, None);
                    let size_lbl = if app.size_bytes > 0 {
                        format_bytes(app.size_bytes)
                    } else {
                        "--".to_string()
                    };

                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(10.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&app.name)
                                        .size(13.0)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                                if !retired.is_empty() {
                                    draw_status_tag(ui, "RETIRADA", TagTone::Risk, pal);
                                } else if !app.protected_reason.is_empty()
                                    && block == app.protected_reason
                                {
                                    draw_status_tag(ui, "PROTEGIDA", TagTone::Neutral, pal);
                                } else if app.upgrade_status == "editor_only" {
                                    draw_status_tag(ui, "SOLO EDITOR", TagTone::Warn, pal);
                                } else if app.upgrade_status == "needs_admin" {
                                    draw_status_tag(ui, "REQUIERE UAC", TagTone::Warn, pal);
                                } else if matches!(
                                    app.upgrade_status.as_str(),
                                    "needs_interactive" | "uninstall_failed"
                                ) {
                                    draw_status_tag(ui, "INTERACTIVO", TagTone::Warn, pal);
                                } else if can_upgrade(app) {
                                    draw_status_tag(
                                        ui,
                                        &format!("-> {}", app.available_version),
                                        TagTone::Ok,
                                        pal,
                                    );
                                } else {
                                    draw_status_tag(ui, &app.scope, TagTone::Neutral, pal);
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if app.protected_reason.is_empty()
                                        && ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new("Desinstalar")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        pending_uninstall = Some(app.clone());
                                    }
                                    if !app.winget_id.is_empty()
                                        && ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new("Info").rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        pending_info = Some(app.clone());
                                    }
                                    if !app.upgrade_url.is_empty()
                                        && ui
                                            .add(
                                                egui::Button::new("Sitio HTTPS")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        let _ = open_uri_or_tool(&app.upgrade_url);
                                    }
                                    if app.upgrade_status == "needs_admin"
                                        && ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new("Actualizar (UAC)")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        pending_elevated = Some(idx);
                                    }
                                    if matches!(
                                        app.upgrade_status.as_str(),
                                        "needs_interactive" | "uninstall_failed"
                                    ) && ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new("Modo interactivo")
                                                .rounding(Rounding::ZERO),
                                        )
                                        .clicked()
                                    {
                                        pending_interactive = Some(idx);
                                    }
                                    if can_upgrade(app)
                                        && ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(
                                                    egui::RichText::new("Actualizar")
                                                        .color(pal.text_primary),
                                                )
                                                .fill(pal.bg_active)
                                                .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                                .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        pending_upgrade = Some(app.clone());
                                    }
                                });
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "Version: {} | Editor: {} | Ultimo uso: {} | Tamano: {}{}",
                                    app.version,
                                    if app.publisher.is_empty() {
                                        "--"
                                    } else {
                                        &app.publisher
                                    },
                                    last_use,
                                    size_lbl,
                                    if app.winget_id.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" | {}", app.winget_id)
                                    }
                                ))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_secondary),
                            );
                            if !app.upgrade_note.is_empty() {
                                ui.label(
                                    egui::RichText::new(&app.upgrade_note)
                                        .size(11.0)
                                        .color(pal.tag_warn),
                                );
                            } else if !retired.is_empty() {
                                ui.label(
                                    egui::RichText::new(&retired).size(11.0).color(pal.tag_risk),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }
            });

        if let Some(app) = pending_upgrade {
            let procs = running_app_processes(&app);
            if procs.is_empty() {
                self.spawn_upgrade_single(app);
            } else {
                self.modal = Some(AppsModal::ConfirmRunningProcs {
                    app: Box::new(app),
                    procs,
                });
            }
        }
        if let Some(idx) = pending_elevated {
            let (_, msg) = upgrade_app_winget_elevated(&mut self.apps[idx]);
            self.status_banner = msg;
        }
        if let Some(idx) = pending_interactive {
            let (_, msg) = upgrade_app_winget_interactive(&mut self.apps[idx]);
            self.status_banner = msg;
        }
        if let Some(app) = pending_info {
            self.spawn_package_info(app);
        }
        if let Some(app) = pending_uninstall {
            self.modal = Some(AppsModal::ConfirmUninstall { app: Box::new(app) });
        }

        self.draw_modals(ctx, pal);
    }

    fn draw_modals(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        let mut keep_modal = Some(modal);
        match keep_modal {
            Some(AppsModal::PackageInfo {
                ref app_name,
                ref winget_id,
                loading,
                ref info,
            }) => {
                let mut close = false;
                egui::Window::new(format!("Info: {app_name}"))
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .frame(
                        egui::Frame::window(&ctx.style())
                            .fill(pal.bg_glass_elevated)
                            .stroke(Stroke::new(1.0_f32, pal.border_strong))
                            .rounding(Rounding::ZERO),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!("ID winget: {winget_id}"))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_muted),
                        );
                        ui.add_space(6.0);
                        if loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Consultando metadatos de winget show...");
                            });
                        } else if let Some(inf) = info {
                            if !inf.short_description.is_empty() {
                                ui.label(
                                    egui::RichText::new(&inf.short_description)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                            }
                            if !inf.description.is_empty() {
                                ui.label(
                                    egui::RichText::new(&inf.description)
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                );
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "Editor: {} | Licencia: {} | Autor: {}",
                                    inf.publisher, inf.license, inf.author
                                ))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_muted),
                            );
                            if !inf.homepage.is_empty()
                                && ui
                                    .add(
                                        egui::Button::new("Abrir sitio oficial")
                                            .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                            {
                                let _ = open_uri_or_tool(&inf.homepage);
                            }
                        } else {
                            ui.label("Sin metadatos adicionales en el catalogo winget.");
                        }
                        ui.add_space(8.0);
                        if ui
                            .add(egui::Button::new("Cerrar").rounding(Rounding::ZERO))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                if close {
                    keep_modal = None;
                }
            }
            Some(AppsModal::ConfirmRunningProcs { ref app, ref procs }) => {
                let mut action: Option<bool> = None;
                let app_clone = (**app).clone();
                egui::Window::new("Procesos abiertos detectados")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .frame(
                        egui::Frame::window(&ctx.style())
                            .fill(pal.bg_glass_elevated)
                            .stroke(Stroke::new(1.0_f32, pal.border_strong))
                            .rounding(Rounding::ZERO),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} tiene procesos en ejecucion ({}). Conviene cerrarlos antes de actualizar.",
                                app_clone.name,
                                procs.join(", ")
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Continuar igual")
                                            .color(pal.text_primary),
                                    )
                                    .fill(pal.bg_active)
                                    .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        self.spawn_upgrade_single(app_clone);
                    }
                }
            }
            Some(AppsModal::ConfirmUninstall { ref app }) => {
                let mut action: Option<bool> = None;
                let app_clone = (**app).clone();
                egui::Window::new("Confirmar desinstalacion")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .frame(
                        egui::Frame::window(&ctx.style())
                            .fill(pal.bg_glass_elevated)
                            .stroke(Stroke::new(1.0_f32, pal.border_strong))
                            .rounding(Rounding::ZERO),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Desinstalar '{}' ({})? Luego de desinstalar se buscaran restos seguros en AppData.",
                                app_clone.name, app_clone.version
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Desinstalar").color(pal.tag_risk),
                                    )
                                    .fill(pal.tag_risk_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        self.spawn_uninstall(app_clone);
                    }
                }
            }
            Some(AppsModal::ConfirmLeftovers {
                ref app_name,
                ref paths,
            }) => {
                let mut action: Option<bool> = None;
                let paths_clone = paths.clone();
                let name_clone = app_name.clone();
                egui::Window::new("Restos detectados en AppData")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                    .frame(
                        egui::Frame::window(&ctx.style())
                            .fill(pal.bg_glass_elevated)
                            .stroke(Stroke::new(1.0_f32, pal.border_strong))
                            .rounding(Rounding::ZERO),
                    )
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Carpetas residuales asociadas a '{name_clone}' (se moveran a Cuarentena reversible):"
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        for p in &paths_clone {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(p.to_string_lossy().as_ref())
                                        .font(FontId::monospace(10.5))
                                        .color(pal.text_secondary),
                                );
                                if ui
                                    .add(egui::Button::new("Ver").rounding(Rounding::ZERO))
                                    .clicked()
                                {
                                    let _ = reveal_in_explorer(p);
                                }
                            });
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Mover a Cuarentena")
                                            .color(pal.text_primary),
                                    )
                                    .fill(pal.bg_active)
                                    .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Conservar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        if let Ok(vault) = QuarantineVault::new(None) {
                            let mut moved = 0usize;
                            for p in &paths_clone {
                                let (ok, _, _) =
                                    vault.quarantine_path(p, "Restos:Apps", false, true);
                                if ok {
                                    moved += 1;
                                }
                            }
                            self.status_banner =
                                format!("Movidos {moved} resto(s) de '{name_clone}' a Cuarentena.");
                            if moved > 0 {
                                self.audit_dirty = true;
                            }
                        }
                    }
                }
            }
            None => {}
        }
        self.modal = keep_modal;
    }
}
