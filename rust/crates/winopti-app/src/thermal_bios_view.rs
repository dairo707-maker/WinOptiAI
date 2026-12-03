//! Vista nativa M4: Perfiles termicos (`powercfg`), Auditoria Hardware/BIOS y Drivers WUA.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_system::bios_auditor::{
    audit_hardware_and_bios, execute_audit_action, HardwareAuditReport,
};
use winopti_system::driver_updates::{
    check_pending_driver_updates, open_optional_updates_settings, DriverCheckResult,
};
use winopti_system::thermal_controller::{
    all_profiles, apply_thermal_profile, get_active_power_status, restore_windows_power_defaults,
    ActivePowerStatus,
};

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThermalSubTab {
    PerfilesAuditoria,
    DriversOpcionales,
}

enum ThermalBgMsg {
    PowerStatus(ActivePowerStatus),
    ProfileApplied {
        ok: bool,
        msg: String,
        status: ActivePowerStatus,
    },
    AuditDone(Box<HardwareAuditReport>),
    AuditActionDone {
        ok: bool,
        msg: String,
        status: ActivePowerStatus,
    },
    DriversChecked(DriverCheckResult),
}

pub struct ThermalBiosViewState {
    sub_tab: ThermalSubTab,
    loaded_once: bool,
    power_status: ActivePowerStatus,
    audit_report: Option<HardwareAuditReport>,
    drivers: Option<DriverCheckResult>,
    status_banner: String,
    bg_rx: Option<(String, Receiver<ThermalBgMsg>)>,
    confirm_uefi_modal: bool,
    pub audit_dirty: bool,
}

impl Default for ThermalBiosViewState {
    fn default() -> Self {
        Self {
            sub_tab: ThermalSubTab::PerfilesAuditoria,
            loaded_once: false,
            power_status: ActivePowerStatus::default(),
            audit_report: None,
            drivers: None,
            status_banner:
                "Perfiles termicos powercfg.exe, auditoria WMI/BIOS y controladores WUA listos."
                    .to_string(),
            bg_rx: None,
            confirm_uefi_modal: false,
            audit_dirty: false,
        }
    }
}

impl ThermalBiosViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn poll_bg(&mut self) {
        let Some((_, ref rx)) = self.bg_rx else {
            return;
        };
        if let Ok(msg) = rx.try_recv() {
            match msg {
                ThermalBgMsg::PowerStatus(st) => {
                    self.power_status = st;
                }
                ThermalBgMsg::ProfileApplied { ok, msg, status } => {
                    self.power_status = status;
                    self.status_banner = msg;
                    if ok {
                        self.audit_dirty = true;
                    }
                }
                ThermalBgMsg::AuditDone(rep) => {
                    self.status_banner = if rep.raw_error.is_empty() {
                        format!(
                            "Auditoria completada: {} recomendaciones generadas.",
                            rep.recommendations.len()
                        )
                    } else {
                        format!("Auditoria con advertencia: {}", rep.raw_error)
                    };
                    self.audit_report = Some(*rep);
                }
                ThermalBgMsg::AuditActionDone { ok, msg, status } => {
                    self.power_status = status;
                    self.status_banner = msg;
                    if ok {
                        self.audit_dirty = true;
                    }
                }
                ThermalBgMsg::DriversChecked(res) => {
                    self.status_banner = res.status_text.clone();
                    self.drivers = Some(res);
                }
            }
            self.bg_rx = None;
        }
    }

    fn spawn_power_refresh(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(("Consultando esquema activo powercfg...".to_string(), rx));
        thread::spawn(move || {
            let st = get_active_power_status();
            let _ = tx.send(ThermalBgMsg::PowerStatus(st));
        });
    }

    fn spawn_apply_profile(&mut self, profile_key: String) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Aplicando perfil '{profile_key}'..."), rx));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => apply_thermal_profile(&profile_key, &mut eng),
                Err(e) => (false, format!("Error abriendo SREPolicyEngine: {e}")),
            };
            let st = get_active_power_status();
            let _ = tx.send(ThermalBgMsg::ProfileApplied {
                ok,
                msg,
                status: st,
            });
        });
    }

    fn spawn_restore_defaults(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Restaurando planes de energia de Windows...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => restore_windows_power_defaults(&mut eng),
                Err(e) => (false, format!("Error abriendo SREPolicyEngine: {e}")),
            };
            let st = get_active_power_status();
            let _ = tx.send(ThermalBgMsg::ProfileApplied {
                ok,
                msg,
                status: st,
            });
        });
    }

    fn spawn_hardware_audit(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Auditando SMBIOS/BIOS, S.M.A.R.T., TPM/HVCI y eventos 14d...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let rep = audit_hardware_and_bios();
            let _ = tx.send(ThermalBgMsg::AuditDone(Box::new(rep)));
        });
    }

    fn spawn_audit_action(&mut self, action_id: String) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Ejecutando accion {action_id}..."), rx));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => execute_audit_action(&action_id, &mut eng),
                Err(e) => (false, format!("Error abriendo SREPolicyEngine: {e}")),
            };
            let st = get_active_power_status();
            let _ = tx.send(ThermalBgMsg::AuditActionDone {
                ok,
                msg,
                status: st,
            });
        });
    }

    fn spawn_driver_check(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Consultando Windows Update Agent (Drivers y Firmware)...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let res = check_pending_driver_updates();
            let _ = tx.send(ThermalBgMsg::DriversChecked(res));
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_power_refresh();
        }

        // Sub-navegacion superior
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for tab in [
                ThermalSubTab::PerfilesAuditoria,
                ThermalSubTab::DriversOpcionales,
            ] {
                let title = match tab {
                    ThermalSubTab::PerfilesAuditoria => "Perfiles Termicos y Auditoria BIOS",
                    ThermalSubTab::DriversOpcionales => "Drivers y Firmware (Windows Update)",
                };
                let active = self.sub_tab == tab;
                let btn =
                    egui::Button::new(egui::RichText::new(title).size(12.0).color(if active {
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
                }
            }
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

        match self.sub_tab {
            ThermalSubTab::PerfilesAuditoria => self.ui_profiles_and_audit(ui, pal),
            ThermalSubTab::DriversOpcionales => self.ui_drivers(ui, pal),
        }

        if self.confirm_uefi_modal {
            self.draw_uefi_modal(ctx, pal);
        }
    }

    fn ui_profiles_and_audit(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Esquema activo
                egui::Frame::none()
                    .fill(pal.bg_glass)
                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                    .inner_margin(12.0)
                    .rounding(Rounding::ZERO)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("PERFILES DE ENERGIA Y TEMPERATURA (POWERCFG)")
                                    .size(11.0)
                                    .strong()
                                    .color(pal.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        egui::Button::new("Restaurar fabrica")
                                            .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                                {
                                    self.spawn_restore_defaults();
                                }
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        egui::Button::new("Refrescar powercfg")
                                            .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                                {
                                    self.spawn_power_refresh();
                                }
                            });
                        });
                        ui.add_space(4.0);
                        let scheme_txt = if self.power_status.active_scheme_name.is_empty() {
                            "Leyendo plan de energia...".to_string()
                        } else {
                            format!(
                                "Plan activo: {} ({}) | EPP CA: {}% | Boost CA: {} | Max CPU CA: {}%",
                                self.power_status.active_scheme_name,
                                self.power_status.active_scheme_guid,
                                self.power_status
                                    .epp_ac
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "-".into()),
                                self.power_status
                                    .boost_ac
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "-".into()),
                                self.power_status
                                    .max_ac
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "-".into()),
                            )
                        };
                        ui.label(
                            egui::RichText::new(scheme_txt)
                                .font(FontId::monospace(11.5))
                                .color(pal.text_secondary),
                        );
                        ui.add_space(8.0);

                        let busy = self.is_busy();
                        ui.columns(3, |cols| {
                            for (idx, prof) in all_profiles().iter().enumerate() {
                                let col = &mut cols[idx];
                                egui::Frame::none()
                                    .fill(pal.bg_glass_elevated)
                                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                                    .inner_margin(10.0)
                                    .rounding(Rounding::ZERO)
                                    .show(col, |ui| {
                                        ui.label(
                                            egui::RichText::new(prof.label)
                                                .size(13.5)
                                                .strong()
                                                .color(pal.text_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "EPP {}% / Boost {} / Max {}%",
                                                prof.epp_ac, prof.boost_ac, prof.max_freq_pct_ac
                                            ))
                                            .font(FontId::monospace(11.0))
                                            .color(pal.motion_cyan),
                                        );
                                        ui.add_space(4.0);
                                        ui.label(
                                            egui::RichText::new(prof.description)
                                                .size(11.5)
                                                .color(pal.text_muted),
                                        );
                                        ui.add_space(6.0);
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new("Aplicar perfil")
                                                    .rounding(Rounding::ZERO),
                                            )
                                            .clicked()
                                        {
                                            self.spawn_apply_profile(prof.key.to_string());
                                        }
                                    });
                            }
                        });
                    });

                ui.add_space(10.0);

                // Auditoria Hardware y BIOS
                egui::Frame::none()
                    .fill(pal.bg_glass)
                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                    .inner_margin(12.0)
                    .rounding(Rounding::ZERO)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("AUDITORIA HARDWARE, BIOS/UEFI Y SEGURIDAD")
                                    .size(11.0)
                                    .strong()
                                    .color(pal.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        egui::Button::new("Reiniciar a UEFI/BIOS...")
                                            .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                                {
                                    self.confirm_uefi_modal = true;
                                }
                                if ui
                                    .add_enabled(
                                        !self.is_busy(),
                                        egui::Button::new(
                                            egui::RichText::new("Auditar hardware y BIOS")
                                                .color(pal.text_primary),
                                        )
                                        .fill(pal.bg_active)
                                        .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                        .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                                {
                                    self.spawn_hardware_audit();
                                }
                            });
                        });
                        ui.add_space(8.0);

                        if let Some(rep) = self.audit_report.clone() {
                            ui.columns(2, |cols| {
                                self.draw_kv_box(
                                    &mut cols[0],
                                    pal,
                                    "Equipo / Firmware",
                                    &format!(
                                        "{} {}\nBIOS: {} ({})\nFecha: {} | CPU: {} ({}c/{}h)",
                                        rep.machine_manufacturer,
                                        rep.machine_model,
                                        rep.bios_version,
                                        rep.bios_vendor,
                                        rep.bios_release_date,
                                        rep.cpu_name,
                                        rep.cpu_cores,
                                        rep.cpu_logical
                                    ),
                                );
                                self.draw_kv_box(
                                    &mut cols[1],
                                    pal,
                                    "Seguridad y Telemetria 14d",
                                    &format!(
                                        "TPM listo: {} | BitLocker: {} | HVCI: {}\nDisco arranque: {} | Slots RAM: {}/{}\nWHEA 14d: {} | DiskErr 14d: {} | BSOD 14d: {}",
                                        rep.tpm_ready,
                                        rep.bitlocker_active,
                                        rep.hvci_enabled.map(|b| if b { "Activo" } else { "Apagado" }).unwrap_or("N/D"),
                                        rep.boot_drive_type,
                                        rep.ram_slots_used,
                                        rep.ram_slots_total,
                                        rep.whea_hardware_errors_14d,
                                        rep.disk_errors_14d,
                                        rep.bugcheck_count_14d
                                    ),
                                );
                            });

                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new("RECOMENDACIONES ACCIONABLES")
                                    .size(11.0)
                                    .strong()
                                    .color(pal.text_muted),
                            );
                            ui.add_space(4.0);

                            for rec in &rep.recommendations {
                                let tone = match rec.severity.as_str() {
                                    "critical" => TagTone::Risk,
                                    "warning" => TagTone::Warn,
                                    "ok" => TagTone::Ok,
                                    _ => TagTone::Neutral,
                                };
                                egui::Frame::none()
                                    .fill(pal.bg_glass_elevated)
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                    .inner_margin(10.0)
                                    .rounding(Rounding::ZERO)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            draw_status_tag(ui, &rec.category, tone, pal);
                                            ui.label(
                                                egui::RichText::new(&rec.title)
                                                    .size(13.0)
                                                    .strong()
                                                    .color(pal.text_primary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if !rec.action_id.is_empty()
                                                        && ui
                                                            .add_enabled(
                                                                !self.is_busy(),
                                                                egui::Button::new(&rec.action_label)
                                                                    .rounding(Rounding::ZERO),
                                                            )
                                                            .clicked()
                                                    {
                                                        self.spawn_audit_action(
                                                            rec.action_id.clone(),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                        ui.label(
                                            egui::RichText::new(&rec.detail)
                                                .size(11.5)
                                                .color(pal.text_secondary),
                                        );
                                        if !rec.impact.is_empty() {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "Impacto: {}",
                                                    rec.impact
                                                ))
                                                .size(11.0)
                                                .color(pal.text_muted),
                                            );
                                        }
                                    });
                                ui.add_space(4.0);
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Pulsa 'Auditar hardware y BIOS' para inspeccionar SMBIOS, S.M.A.R.T., TPM, BitLocker, HVCI y eventos del sistema de los ultimos 14 dias.",
                                )
                                .size(12.0)
                                .color(pal.text_muted),
                            );
                        }
                    });
            });
    }

    fn ui_drivers(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.is_busy(),
                    egui::Button::new(
                        egui::RichText::new("Buscar drivers / firmware WUA")
                            .color(pal.text_primary),
                    )
                    .fill(pal.bg_active)
                    .stroke(Stroke::new(1.0_f32, pal.border_selected))
                    .rounding(Rounding::ZERO),
                )
                .clicked()
            {
                self.spawn_driver_check();
            }
            if ui
                .add(egui::Button::new("Abrir Actualizaciones opcionales").rounding(Rounding::ZERO))
                .clicked()
            {
                let ok = open_optional_updates_settings();
                self.status_banner = if ok {
                    "Abriendo Windows Update -> Actualizaciones opcionales.".to_string()
                } else {
                    "No se pudo abrir ms-settings:windowsupdate-optionalupdates.".to_string()
                };
            }
        });
        ui.add_space(8.0);

        if let Some(ref res) = self.drivers {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if res.items.is_empty() {
                        ui.label(
                            egui::RichText::new(&res.status_text)
                                .size(12.5)
                                .color(pal.text_secondary),
                        );
                    } else {
                        for item in &res.items {
                            egui::Frame::none()
                                .fill(pal.bg_glass)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .inner_margin(10.0)
                                .rounding(Rounding::ZERO)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let tone = if item.is_firmware() {
                                            TagTone::Warn
                                        } else {
                                            TagTone::Neutral
                                        };
                                        draw_status_tag(ui, item.kind(), tone, pal);
                                        ui.label(
                                            egui::RichText::new(&item.title)
                                                .size(12.5)
                                                .strong()
                                                .color(pal.text_primary),
                                        );
                                    });
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Fabricante: {} | Clase: {} | Fecha: {}",
                                            item.maker, item.driver_class, item.date
                                        ))
                                        .font(FontId::monospace(11.0))
                                        .color(pal.text_muted),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                    }
                });
        } else {
            ui.label(
                egui::RichText::new(
                    "Consulta sin cambios automaticos el catalogo de Windows Update Agent para ver drivers o actualizaciones UEFI/BIOS disponibles.",
                )
                .size(12.0)
                .color(pal.text_muted),
            );
        }
    }

    fn draw_kv_box(&self, ui: &mut egui::Ui, pal: &TrodaiPalette, title: &str, body: &str) {
        egui::Frame::none()
            .fill(pal.bg_glass_elevated)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(10.0)
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(11.5)
                        .strong()
                        .color(pal.motion_cyan),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(body)
                        .font(FontId::monospace(11.0))
                        .color(pal.text_secondary),
                );
            });
    }

    fn draw_uefi_modal(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        egui::Window::new("Confirmar reinicio a UEFI/BIOS")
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
                    egui::RichText::new(
                        "Esto programara un reinicio de Windows directo al firmware UEFI/BIOS en 5 segundos (requiere UAC). Guarda tu trabajo antes de continuar.",
                    )
                    .size(12.0)
                    .color(pal.text_primary),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Confirmar reinicio UEFI")
                                    .color(pal.tag_risk),
                            )
                            .fill(pal.tag_risk_bg)
                            .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        self.confirm_uefi_modal = false;
                        self.spawn_audit_action("open_uefi_bios".to_string());
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .clicked()
                    {
                        self.confirm_uefi_modal = false;
                    }
                });
            });
    }
}
