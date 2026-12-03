//! Vista nativa M5: Gestor inteligente de Inicio (Run/Carpetas/Tareas/Servicios) y Resumen de Arranque.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, FontId, Layout, Rounding, Stroke};
use winopti_apps::startup_manager::{
    read_last_boot_summary, scan_startup_items, set_startup_item_enabled, BootSummary, StartupItem,
};
use winopti_apps::usage_telemetry::format_last_used;
use winopti_core::safety_guard::PreOpBackupManager;
use winopti_core::sre_policy::SREPolicyEngine;

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupFilter {
    All,
    RunFolders,
    Tasks,
    Services,
    OnlyEnabled,
}

enum StartupBgMsg {
    Progress(String),
    Scanned {
        items: Vec<StartupItem>,
        boot: BootSummary,
    },
    Toggled {
        item: Box<StartupItem>,
        ok: bool,
        msg: String,
    },
}

pub struct StartupViewState {
    loaded_once: bool,
    filter: StartupFilter,
    search: String,
    items: Vec<StartupItem>,
    boot: BootSummary,
    status_banner: String,
    bg_rx: Option<(String, Receiver<StartupBgMsg>)>,
    pub audit_dirty: bool,
}

impl Default for StartupViewState {
    fn default() -> Self {
        Self {
            loaded_once: false,
            filter: StartupFilter::All,
            search: String::new(),
            items: Vec::new(),
            boot: BootSummary::default(),
            status_banner:
                "Semaforo inteligente de Inicio (StartupApproved reversible, tareas programadas y servicios 3ros)."
                    .to_string(),
            bg_rx: None,
            audit_dirty: false,
        }
    }
}

impl StartupViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn poll_bg(&mut self) {
        let mut done = false;
        if let Some((_, ref rx)) = self.bg_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    StartupBgMsg::Progress(txt) => {
                        self.status_banner = txt;
                    }
                    StartupBgMsg::Scanned { items, boot } => {
                        self.status_banner = format!(
                            "{} entradas de inicio analizadas (Uptime: {}).",
                            items.len(),
                            boot.uptime_label
                        );
                        self.items = items;
                        self.boot = boot;
                        done = true;
                    }
                    StartupBgMsg::Toggled { item, ok, msg } => {
                        if let Some(slot) =
                            self.items.iter_mut().find(|x| x.item_id == item.item_id)
                        {
                            *slot = *item;
                        }
                        self.status_banner = msg;
                        if ok {
                            self.audit_dirty = true;
                        }
                        done = true;
                    }
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
    }

    fn spawn_scan(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Analizando Run, carpetas Startup, tareas programadas y servicios...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let boot = read_last_boot_summary();
            let items = scan_startup_items(|_, msg| {
                let _ = tx.send(StartupBgMsg::Progress(msg.to_string()));
            });
            let _ = tx.send(StartupBgMsg::Scanned { items, boot });
        });
    }

    fn spawn_toggle(&mut self, mut item: StartupItem, enable: bool) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!(
                "{} {}...",
                if enable {
                    "Reactivando"
                } else {
                    "Desactivando"
                },
                item.name
            ),
            rx,
        ));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(eng) => {
                    let bmgr = PreOpBackupManager::new(None).ok();
                    set_startup_item_enabled(&mut item, enable, &eng, bmgr.as_ref())
                }
                Err(e) => (false, format!("Error SREPolicyEngine: {e}")),
            };
            let _ = tx.send(StartupBgMsg::Toggled {
                item: Box::new(item),
                ok,
                msg,
            });
        });
    }

    pub fn ui(&mut self, _ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_scan();
        }

        let enabled_cnt = self.items.iter().filter(|i| i.enabled).count();
        let dis_rec = self
            .items
            .iter()
            .filter(|i| i.enabled && i.recommendation == "DESACTIVAR")
            .count();
        let pause_rec = self
            .items
            .iter()
            .filter(|i| i.enabled && i.recommendation == "PAUSAR")
            .count();
        let keep_rec = self
            .items
            .iter()
            .filter(|i| i.recommendation == "MANTENER")
            .count();

        // Cabecera
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Inicio y Arranque de Windows")
                        .size(19.0)
                        .strong()
                        .color(pal.text_primary),
                );
                let boot_extra = if !self.boot.boot_label.is_empty() {
                    format!("Ultimo arranque: {} | ", self.boot.boot_label)
                } else if self.boot.requires_admin {
                    "Tiempo EventID 100 requiere Admin | ".to_string()
                } else {
                    String::new()
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{boot_extra}Uptime: {} | Activas: {} | Desactivar: {} | Pausar: {} | Mantener: {}",
                        if self.boot.uptime_label.is_empty() { "--" } else { &self.boot.uptime_label },
                        enabled_cnt,
                        dis_rec,
                        pause_rec,
                        keep_rec
                    ))
                    .font(FontId::monospace(11.5))
                    .color(pal.text_secondary),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.is_busy(),
                        egui::Button::new(
                            egui::RichText::new("Escanear inicio").color(pal.text_primary),
                        )
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected))
                        .rounding(Rounding::ZERO),
                    )
                    .clicked()
                {
                    self.spawn_scan();
                }
            });
        });
        ui.add_space(6.0);

        // Filtros y busqueda
        ui.horizontal_wrapped(|ui| {
            for (flt, label) in [
                (StartupFilter::All, "Todas"),
                (StartupFilter::RunFolders, "Run / Carpetas"),
                (StartupFilter::Tasks, "Tareas"),
                (StartupFilter::Services, "Servicios"),
                (StartupFilter::OnlyEnabled, "Solo activas"),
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
                    .hint_text("Nombre o comando..."),
            );
        });
        ui.add_space(6.0);

        // Banner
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

        let q = self.search.trim().to_ascii_lowercase();
        let filtered: Vec<StartupItem> = self
            .items
            .iter()
            .filter(|it| {
                let flt_ok = match self.filter {
                    StartupFilter::All => true,
                    StartupFilter::RunFolders => {
                        it.location_kind != "SCHTASK" && it.location_kind != "SERVICE"
                    }
                    StartupFilter::Tasks => it.location_kind == "SCHTASK",
                    StartupFilter::Services => it.location_kind == "SERVICE",
                    StartupFilter::OnlyEnabled => it.enabled,
                };
                if !flt_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                it.name.to_ascii_lowercase().contains(&q)
                    || it.command.to_ascii_lowercase().contains(&q)
                    || it.reason.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        let busy = self.is_busy();
        let mut toggle_req: Option<(StartupItem, bool)> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if filtered.is_empty() {
                    ui.label(
                        egui::RichText::new("No hay entradas de inicio con el filtro actual.")
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                    return;
                }
                for it in &filtered {
                    let tone = match it.rec_tone.as_str() {
                        "risk" => TagTone::Risk,
                        "warn" => TagTone::Warn,
                        _ => TagTone::Ok,
                    };
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(10.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                draw_status_tag(ui, &it.recommendation, tone, pal);
                                draw_status_tag(ui, &it.scope, TagTone::Neutral, pal);
                                if !it.enabled {
                                    draw_status_tag(ui, "DESACTIVADA", TagTone::Neutral, pal);
                                }
                                ui.label(
                                    egui::RichText::new(&it.name)
                                        .size(13.0)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let btn_lbl = if it.enabled {
                                        "Desactivar"
                                    } else {
                                        "Reactivar"
                                    };
                                    let allowed = !busy && !(it.enabled && it.protected);
                                    if ui
                                        .add_enabled(
                                            allowed,
                                            egui::Button::new(btn_lbl).rounding(Rounding::ZERO),
                                        )
                                        .clicked()
                                    {
                                        toggle_req = Some((it.clone(), !it.enabled));
                                    }
                                });
                            });
                            let ram_lbl = if it.ram_mb > 0.0 {
                                format!("{:.0} MB", it.ram_mb)
                            } else {
                                "0 MB".to_string()
                            };
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} | Ultimo uso: {} | RAM viva: {}",
                                    it.reason,
                                    format_last_used(it.last_used_ts, None),
                                    ram_lbl
                                ))
                                .size(11.5)
                                .color(pal.text_secondary),
                            );
                            ui.label(
                                egui::RichText::new(&it.command)
                                    .font(FontId::monospace(10.5))
                                    .color(pal.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                }
            });

        if let Some((item, enable)) = toggle_req {
            self.spawn_toggle(item, enable);
        }
    }
}
