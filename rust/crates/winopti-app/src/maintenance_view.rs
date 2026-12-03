//! Vista nativa M4: Mantenimiento (Unidades/TRIM/Espacio Windows, Registro Roto y Respaldos .reg).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_system::drives::{
    admin_hint, list_volumes, optimize_volume_elevated, run_space_action, ssd_health_summary,
    system_space_items, SpaceItem, VolumeInfo,
};
use winopti_system::registry_cleaner::{
    clean_entries, elevated_delete_command, list_backups, restore_backup, scan_registry,
    BackupMeta, BrokenEntry,
};
use winopti_win32::{reveal_in_explorer, run_elevated_command};

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::format_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaintSubTab {
    UnidadesEspacio,
    RegistroRoto,
    RespaldosReg,
}

enum MaintBgMsg {
    DrivesLoaded {
        volumes: Vec<VolumeInfo>,
        space: Vec<SpaceItem>,
        err: Option<String>,
    },
    RegistryScanned(Vec<BrokenEntry>),
    RegistryCleaned {
        deleted: usize,
        failed: usize,
        pending_hklm: Vec<BrokenEntry>,
        summary: String,
    },
}

pub struct MaintenanceViewState {
    sub_tab: MaintSubTab,
    loaded_once: bool,
    volumes: Vec<VolumeInfo>,
    space_items: Vec<SpaceItem>,
    reg_entries: Vec<BrokenEntry>,
    reg_checked: Vec<bool>,
    pending_hklm: Vec<BrokenEntry>,
    backups: Vec<BackupMeta>,
    status_banner: String,
    bg_rx: Option<(String, Receiver<MaintBgMsg>)>,
    confirm_clean_modal: bool,
    pub audit_dirty: bool,
}

impl Default for MaintenanceViewState {
    fn default() -> Self {
        Self {
            sub_tab: MaintSubTab::UnidadesEspacio,
            loaded_once: false,
            volumes: Vec::new(),
            space_items: Vec::new(),
            reg_entries: Vec::new(),
            reg_checked: Vec::new(),
            pending_hklm: Vec::new(),
            backups: Vec::new(),
            status_banner: "Mantenimiento seguro: unidades TRIM/HDD, espacio Windows y Registro con respaldo .reg obligatorio.".to_string(),
            bg_rx: None,
            confirm_clean_modal: false,
            audit_dirty: false,
        }
    }
}

impl MaintenanceViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn poll_bg(&mut self) {
        let Some((_, ref rx)) = self.bg_rx else {
            return;
        };
        if let Ok(msg) = rx.try_recv() {
            match msg {
                MaintBgMsg::DrivesLoaded {
                    volumes,
                    space,
                    err,
                } => {
                    let (_, ssd_msg) = ssd_health_summary(&volumes);
                    self.volumes = volumes;
                    self.space_items = space;
                    self.status_banner = err.unwrap_or(ssd_msg);
                }
                MaintBgMsg::RegistryScanned(items) => {
                    let count = items.len();
                    self.reg_checked = vec![false; count];
                    self.reg_entries = items;
                    self.pending_hklm.clear();
                    self.status_banner = format!(
                        "Escaneo de Registro Win32 completado: {count} entrada(s) huerfana(s) detectadas."
                    );
                }
                MaintBgMsg::RegistryCleaned {
                    deleted,
                    failed,
                    pending_hklm,
                    summary,
                } => {
                    self.pending_hklm = pending_hklm;
                    self.status_banner = summary;
                    self.backups = list_backups();
                    if deleted > 0 || failed > 0 {
                        self.audit_dirty = true;
                    }
                }
            }
            self.bg_rx = None;
        }
    }

    fn spawn_load_drives(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Consultando volumenes fijos y contadores S.M.A.R.T....".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let (volumes, err) = match list_volumes() {
                Ok(v) => (v, None),
                Err(e) => (Vec::new(), Some(e)),
            };
            let space = system_space_items();
            let _ = tx.send(MaintBgMsg::DrivesLoaded {
                volumes,
                space,
                err,
            });
        });
    }

    fn spawn_scan_registry(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Escaneando claves locales Uninstall/AppPaths/Run/OpenWith...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let entries = scan_registry(|_, _| {});
            let _ = tx.send(MaintBgMsg::RegistryScanned(entries));
        });
    }

    fn spawn_clean_selected(&mut self) {
        if self.is_busy() {
            return;
        }
        let selected: Vec<BrokenEntry> = self
            .reg_entries
            .iter()
            .zip(self.reg_checked.iter())
            .filter_map(|(entry, &on)| if on { Some(entry.clone()) } else { None })
            .collect();
        if selected.is_empty() {
            self.status_banner = "Marca al menos una entrada antes de limpiar.".to_string();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!("Respaldando y limpiando {} entrada(s)...", selected.len()),
            rx,
        ));
        thread::spawn(move || {
            let (deleted, failed, pending_hklm, summary) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => clean_entries(&selected, &mut eng),
                Err(e) => (
                    0,
                    selected.len(),
                    Vec::new(),
                    format!("Error SREPolicyEngine: {e}"),
                ),
            };
            let _ = tx.send(MaintBgMsg::RegistryCleaned {
                deleted,
                failed,
                pending_hklm,
                summary,
            });
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.backups = list_backups();
            self.spawn_load_drives();
        }

        // Subtabs
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (tab, label) in [
                (MaintSubTab::UnidadesEspacio, "Unidades y Espacio Windows"),
                (MaintSubTab::RegistroRoto, "Limpiador Seguro de Registro"),
                (MaintSubTab::RespaldosReg, "Respaldos .reg"),
            ] {
                let active = self.sub_tab == tab;
                let btn =
                    egui::Button::new(egui::RichText::new(label).size(12.0).color(if active {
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
                    self.sub_tab = tab;
                    if tab == MaintSubTab::RespaldosReg {
                        self.backups = list_backups();
                    }
                }
            }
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

        match self.sub_tab {
            MaintSubTab::UnidadesEspacio => self.ui_drives_space(ui, pal),
            MaintSubTab::RegistroRoto => self.ui_registry_cleaner(ui, pal),
            MaintSubTab::RespaldosReg => self.ui_backups(ui, pal),
        }

        if self.confirm_clean_modal {
            self.draw_clean_modal(ctx, pal);
        }
    }

    fn ui_drives_space(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.is_busy(),
                    egui::Button::new("Refrescar unidades").rounding(Rounding::ZERO),
                )
                .clicked()
            {
                self.spawn_load_drives();
            }
            let hint = admin_hint();
            if !hint.is_empty() {
                ui.label(egui::RichText::new(hint).size(11.0).color(pal.text_muted));
            }
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("UNIDADES FIJAS (TRIM / DESFRAGMENTACION / S.M.A.R.T.)")
                        .size(11.0)
                        .strong()
                        .color(pal.text_muted),
                );
                ui.add_space(4.0);

                for v in &self.volumes {
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(10.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let tone = match v.health.to_ascii_lowercase().as_str() {
                                    "healthy" | "ok" | "saludable" => TagTone::Ok,
                                    _ => TagTone::Warn,
                                };
                                draw_status_tag(ui, &format!("{}: {}", v.letter, v.media), tone, pal);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} ({})",
                                        if v.label.is_empty() { "Sin etiqueta" } else { &v.label },
                                        v.fs
                                    ))
                                    .size(12.5)
                                    .strong()
                                    .color(pal.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(v.optimization_label())
                                                .rounding(Rounding::ZERO),
                                        )
                                        .clicked()
                                    {
                                        let (_, msg) = optimize_volume_elevated(&v.letter, &v.media);
                                        self.status_banner = msg;
                                    }
                                });
                            });
                            let temp = if v.temp_c >= 0 {
                                format!("{} C", v.temp_c)
                            } else {
                                "N/D".into()
                            };
                            let wear = if v.wear_pct >= 0 {
                                format!("{}%", v.wear_pct)
                            } else {
                                "N/D".into()
                            };
                            ui.label(
                                egui::RichText::new(format!(
                                    "Libre: {} / {} ({:.1}% usado) | Salud: {} | Temp: {} | Desgaste: {} | Modelo: {}",
                                    format_bytes(v.free),
                                    format_bytes(v.size),
                                    v.used_pct(),
                                    v.health,
                                    temp,
                                    wear,
                                    v.model
                                ))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_secondary),
                            );
                        });
                    ui.add_space(4.0);
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("ESPACIO RESERVADO DE WINDOWS")
                        .size(11.0)
                        .strong()
                        .color(pal.text_muted),
                );
                ui.add_space(4.0);

                for item in &self.space_items {
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(10.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&item.title)
                                        .size(12.5)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                                if item.size_bytes > 0 {
                                    draw_status_tag(
                                        ui,
                                        &format_bytes(item.size_bytes),
                                        TagTone::Neutral,
                                        pal,
                                    );
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if item.action_supported
                                        && ui
                                            .add(
                                                egui::Button::new(&item.action_label)
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                    {
                                        let (_, msg) = run_space_action(&item.id);
                                        self.status_banner = msg;
                                    }
                                });
                            });
                            ui.label(
                                egui::RichText::new(&item.detail)
                                    .size(11.5)
                                    .color(pal.text_muted),
                            );
                        });
                    ui.add_space(4.0);
                }
            });
    }

    fn ui_registry_cleaner(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let selected_count = self.reg_checked.iter().filter(|&&b| b).count();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.is_busy(),
                    egui::Button::new(
                        egui::RichText::new("Escanear Registro (Win32)").color(pal.text_primary),
                    )
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.border_selected))
                    .rounding(Rounding::ZERO),
                )
                .clicked()
            {
                self.spawn_scan_registry();
            }
            if ui
                .add_enabled(
                    !self.is_busy() && !self.reg_entries.is_empty(),
                    egui::Button::new("Seleccionar HKCU").rounding(Rounding::ZERO),
                )
                .clicked()
            {
                for (idx, entry) in self.reg_entries.iter().enumerate() {
                    self.reg_checked[idx] = !entry.is_hklm;
                }
            }
            if ui
                .add_enabled(
                    !self.is_busy() && !self.reg_entries.is_empty(),
                    egui::Button::new("Seleccionar todo").rounding(Rounding::ZERO),
                )
                .clicked()
            {
                self.reg_checked.fill(true);
            }
            if ui
                .add_enabled(
                    !self.is_busy() && selected_count > 0,
                    egui::Button::new(format!("Respaldar .reg y limpiar ({selected_count})"))
                        .rounding(Rounding::ZERO),
                )
                .clicked()
            {
                self.confirm_clean_modal = true;
            }
            if !self.pending_hklm.is_empty()
                && ui
                    .add(
                        egui::Button::new(format!(
                            "Limpiar {} HKLM pendientes (UAC)",
                            self.pending_hklm.len()
                        ))
                        .rounding(Rounding::ZERO),
                    )
                    .clicked()
            {
                if let Some((exe, args)) = elevated_delete_command(&self.pending_hklm) {
                    let ok = run_elevated_command(exe, &args);
                    self.status_banner = if ok {
                        self.pending_hklm.clear();
                        "Limpieza HKLM elevada ejecutada.".to_string()
                    } else {
                        "Solicitud UAC cancelada para claves HKLM.".to_string()
                    };
                }
            }
        });
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.reg_entries.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Pulsa 'Escanear Registro (Win32)' para auditar Uninstall, App Paths, Run y OpenWith apuntando a rutas locales inexistentes.",
                        )
                        .size(12.0)
                        .color(pal.text_muted),
                    );
                } else {
                    for idx in 0..self.reg_entries.len() {
                        let entry = &self.reg_entries[idx];
                        egui::Frame::none()
                            .fill(pal.bg_glass)
                            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                            .inner_margin(8.0)
                            .rounding(Rounding::ZERO)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.reg_checked[idx], "");
                                    let tone = if entry.is_hklm {
                                        TagTone::Warn
                                    } else {
                                        TagTone::Neutral
                                    };
                                    draw_status_tag(ui, &entry.hive, tone, pal);
                                    draw_status_tag(ui, &entry.category, TagTone::Neutral, pal);
                                    ui.label(
                                        egui::RichText::new(&entry.reason)
                                            .size(12.0)
                                            .color(pal.text_primary),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(entry.full_key())
                                        .font(FontId::monospace(10.5))
                                        .color(pal.text_muted),
                                );
                            });
                        ui.add_space(3.0);
                    }
                }
            });
    }

    fn ui_backups(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new("Refrescar respaldos").rounding(Rounding::ZERO))
                .clicked()
            {
                self.backups = list_backups();
            }
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.backups.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Aun no hay respaldos .reg en %LOCALAPPDATA%\\WinOptiAI\\registry_backups.",
                        )
                        .size(12.0)
                        .color(pal.text_muted),
                    );
                } else {
                    for b in &self.backups {
                        egui::Frame::none()
                            .fill(pal.bg_glass)
                            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                            .inner_margin(10.0)
                            .rounding(Rounding::ZERO)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&b.name)
                                            .font(FontId::monospace(12.0))
                                            .strong()
                                            .color(pal.text_primary),
                                    );
                                    draw_status_tag(
                                        ui,
                                        &format!("{} entradas", b.entry_count),
                                        TagTone::Ok,
                                        pal,
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new("Restaurar .reg (UAC)")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                        {
                                            let (_, msg) = restore_backup(&PathBuf::from(&b.path));
                                            self.status_banner = msg;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new("Ver carpeta")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                        {
                                            let _ = reveal_in_explorer(&PathBuf::from(&b.path));
                                        }
                                    });
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Fecha: {} | Archivos: {}",
                                        b.created_at,
                                        b.reg_files.join(", ")
                                    ))
                                    .size(11.0)
                                    .color(pal.text_muted),
                                );
                            });
                        ui.add_space(4.0);
                    }
                }
            });
    }

    fn draw_clean_modal(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let count = self.reg_checked.iter().filter(|&&b| b).count();
        egui::Window::new("Confirmar limpieza de Registro")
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
                        "Se exportara y verificara primero un respaldo .reg de las {count} entrada(s) seleccionadas antes de eliminarlas. Las entradas HKLM quedaran listas para aprobacion UAC separada."
                    ))
                    .size(12.0)
                    .color(pal.text_primary),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Respaldar y Limpiar")
                                    .color(pal.text_primary),
                            )
                            .fill(pal.bg_active)
                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        self.confirm_clean_modal = false;
                        self.spawn_clean_selected();
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .clicked()
                    {
                        self.confirm_clean_modal = false;
                    }
                });
            });
    }
}
