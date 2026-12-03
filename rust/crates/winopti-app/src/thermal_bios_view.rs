//! Vista nativa M4 homologada: Perfiles Termicos (powercfg), Auditoria Hardware/BIOS y Drivers WUA con DataTables.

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

use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::format_bytes;
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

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

const REC_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SUBSISTEMA", 125.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("ESTADO", 104.0, CellAlign::Center).min_width(78.0),
    TableColumn::new("RECOMENDACION", 240.0, CellAlign::Left).min_width(120.0),
    TableColumn::new("DIAGNOSTICO", 340.0, CellAlign::Left).min_width(150.0),
    TableColumn::new("ACCION", 175.0, CellAlign::Center).min_width(100.0),
];

const DRIVER_COLUMNS: &[TableColumn] = &[
    TableColumn::new("TIPO", 130.0, CellAlign::Center).min_width(90.0),
    TableColumn::new("CONTROLADOR / FIRMWARE", 340.0, CellAlign::Left).min_width(150.0),
    TableColumn::new("FABRICANTE", 170.0, CellAlign::Left).min_width(95.0),
    TableColumn::new("CLASE", 130.0, CellAlign::Left).min_width(82.0),
    TableColumn::new("FECHA", 96.0, CellAlign::Center).min_width(72.0),
    TableColumn::new("TAMANO", 92.0, CellAlign::Right).min_width(68.0),
];

pub struct ThermalBiosViewState {
    sub_tab: ThermalSubTab,
    loaded_once: bool,
    guide_expanded: bool,
    active_profile_key: String,
    power_status: ActivePowerStatus,
    audit_report: Option<HardwareAuditReport>,
    drivers: Option<DriverCheckResult>,
    rec_table: DataTableState,
    driver_table: DataTableState,
    status_banner: String,
    bg_rx: Option<(String, Receiver<ThermalBgMsg>)>,
    confirm_uefi_modal: bool,
    pub audit_dirty: bool,
}

impl Default for ThermalBiosViewState {
    fn default() -> Self {
        let cfg_profile = SREPolicyEngine::open_readonly(None)
            .config
            .active_thermal_profile;
        Self {
            sub_tab: ThermalSubTab::PerfilesAuditoria,
            loaded_once: false,
            guide_expanded: false,
            active_profile_key: if cfg_profile.is_empty() {
                "balanced".to_string()
            } else {
                cfg_profile
            },
            power_status: ActivePowerStatus::default(),
            audit_report: None,
            drivers: None,
            rec_table: DataTableState::default(),
            driver_table: DataTableState::default(),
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

    pub fn busy_label(&self) -> Option<&str> {
        self.bg_rx.as_ref().map(|(lbl, _)| lbl.as_str())
    }

    pub fn active_profile_key(&self) -> &str {
        &self.active_profile_key
    }

    pub fn apply_profile(&mut self, profile_key: &str) {
        self.spawn_apply_profile(profile_key.to_string());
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
                        self.active_profile_key = SREPolicyEngine::open_readonly(None)
                            .config
                            .active_thermal_profile;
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
        self.active_profile_key = profile_key.clone();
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

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_power_refresh();
        }
        let busy = self.is_busy();

        draw_view_header(
            ui,
            pal,
            "Control Termico, BIOS y Hardware",
            "Perfiles powercfg reversibles, auditoria SMBIOS/TPM/S.M.A.R.T. y drivers oficiales WUA.",
            |ui| {
                let primary_lbl = match self.sub_tab {
                    ThermalSubTab::PerfilesAuditoria => "Auditar Hardware y BIOS",
                    ThermalSubTab::DriversOpcionales => "Buscar Drivers / Firmware",
                };
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    primary_lbl,
                    Some(IconId::Thermal),
                    ActionRole::Primary,
                    !busy,
                )
                .clicked()
                {
                    match self.sub_tab {
                        ThermalSubTab::PerfilesAuditoria => self.spawn_hardware_audit(),
                        ThermalSubTab::DriversOpcionales => self.spawn_driver_check(),
                    }
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Que mejora esta vista (Control Termico y BIOS)",
            &[
                "Cambia perfiles EPP/Boost/Frecuencia maxima con respaldo previo y boton Restaurar fabrica.",
                "Audita antiguedad de BIOS, TPM 2.0, BitLocker, HVCI, discos S.M.A.R.T. y errores WHEA/BSOD 14d.",
                "Consulta drivers y firmware pendientes directo en Windows Update Agent sin instaladores de terceros.",
            ],
            &mut self.guide_expanded,
        );

        ui.horizontal(|ui| {
            for (tab, label) in [
                (
                    ThermalSubTab::PerfilesAuditoria,
                    "Perfiles Termicos y Auditoria BIOS",
                ),
                (
                    ThermalSubTab::DriversOpcionales,
                    "Drivers y Firmware (Windows Update)",
                ),
            ] {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    label,
                    None,
                    ActionRole::ModeTab {
                        selected: self.sub_tab == tab,
                    },
                    true,
                )
                .clicked()
                {
                    self.sub_tab = tab;
                }
            }
        });
        ui.add_space(6.0);

        draw_summary_bar(
            ui,
            pal,
            TagTone::Neutral,
            &self.status_banner,
            self.busy_label(),
        );

        match self.sub_tab {
            ThermalSubTab::PerfilesAuditoria => self.ui_profiles_and_audit(ui, icons, pal),
            ThermalSubTab::DriversOpcionales => self.ui_drivers(ui, icons, pal),
        }

        if self.confirm_uefi_modal {
            self.draw_uefi_modal(ctx, pal);
        }
    }

    fn ui_profiles_and_audit(
        &mut self,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let busy = self.is_busy();
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(10.0)
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("PERFILES DE ENERGIA Y TEMPERATURA (POWERCFG)")
                            .font(FontId::monospace(10.5))
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if trodai_button(
                            ui,
                            icons,
                            pal,
                            "Restaurar Fabrica",
                            Some(IconId::Refresh),
                            ActionRole::Restore,
                            !busy,
                        )
                        .clicked()
                        {
                            self.spawn_restore_defaults();
                        }
                        if trodai_button(
                            ui,
                            icons,
                            pal,
                            "Refrescar powercfg",
                            None,
                            ActionRole::Ghost,
                            !busy,
                        )
                        .clicked()
                        {
                            self.spawn_power_refresh();
                        }
                    });
                });
                let scheme_txt = if self.power_status.active_scheme_name.is_empty() {
                    "Leyendo plan de energia...".to_string()
                } else {
                    format!(
                        "Plan activo: {} | EPP CA: {}% | Boost CA: {} | Max CPU CA: {}%",
                        self.power_status.active_scheme_name,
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
                        .font(FontId::monospace(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);

                ui.columns(3, |cols| {
                    for (idx, prof) in all_profiles().iter().enumerate() {
                        let is_active = self.active_profile_key == prof.key;
                        egui::Frame::none()
                            .fill(if is_active {
                                pal.bg_active
                            } else {
                                pal.bg_glass_elevated
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_active {
                                    pal.border_selected
                                } else {
                                    pal.border_hairline
                                },
                            ))
                            .inner_margin(10.0)
                            .rounding(Rounding::ZERO)
                            .show(&mut cols[idx], |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(prof.label)
                                            .size(13.0)
                                            .strong()
                                            .color(pal.text_primary),
                                    );
                                    if is_active {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                draw_status_tag(ui, "ACTIVO", TagTone::Ok, pal);
                                            },
                                        );
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "EPP {}% | Boost {} | Max {}%",
                                        prof.epp_ac, prof.boost_ac, prof.max_freq_pct_ac
                                    ))
                                    .font(FontId::monospace(10.5))
                                    .color(pal.accent),
                                );
                                ui.label(
                                    egui::RichText::new(prof.description)
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                );
                                ui.add_space(6.0);
                                let btn_role = if is_active {
                                    ActionRole::GhostSelected
                                } else {
                                    ActionRole::Ghost
                                };
                                let btn_lbl = if is_active {
                                    "Perfil Activo"
                                } else {
                                    "Aplicar Perfil"
                                };
                                if trodai_button(ui, icons, pal, btn_lbl, None, btn_role, !busy)
                                    .clicked()
                                {
                                    self.spawn_apply_profile(prof.key.to_string());
                                }
                            });
                    }
                });
            });

        ui.add_space(8.0);

        // Tabla de recomendaciones de auditoria BIOS / Hardware
        let mut action_to_run: Option<String> = None;
        if let Some(rep) = self.audit_report.clone() {
            ui.columns(2, |cols| {
                self.draw_kv_box(
                    &mut cols[0],
                    pal,
                    "Equipo y Firmware BIOS/UEFI",
                    &format!(
                        "{} {} | BIOS {} ({} · {})\nCPU: {} ({}c/{}h)",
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
                        "TPM: {} | BitLocker: {} | HVCI: {} | Disco: {}\nWHEA 14d: {} | DiskErr 14d: {} | BSOD 14d: {}",
                        if rep.tpm_ready { "OK" } else { "NO" },
                        if rep.bitlocker_active { "Activo" } else { "Off" },
                        rep.hvci_enabled.map(|b| if b { "ON" } else { "Off" }).unwrap_or("N/D"),
                        rep.boot_drive_type,
                        rep.whea_hardware_errors_14d,
                        rep.disk_errors_14d,
                        rep.bugcheck_count_14d
                    ),
                );
            });
            ui.add_space(6.0);

            let sel_rec = self
                .rec_table
                .selected_row
                .and_then(|id| rep.recommendations.get(id).cloned());
            ui.horizontal(|ui| {
                if let Some(ref rec) = sel_rec {
                    if !rec.action_id.is_empty()
                        && trodai_button(
                            ui,
                            icons,
                            pal,
                            &rec.action_label,
                            Some(IconId::Check),
                            ActionRole::Move,
                            !busy,
                        )
                        .clicked()
                    {
                        action_to_run = Some(rec.action_id.clone());
                    }
                }
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Reiniciar a UEFI/BIOS...",
                    Some(IconId::Power),
                    ActionRole::Risk,
                    !busy,
                )
                .clicked()
                {
                    self.confirm_uefi_modal = true;
                }
            });
            ui.add_space(4.0);

            let rows: Vec<TableRow> = rep
                .recommendations
                .iter()
                .enumerate()
                .map(|(idx, rec)| {
                    let (sev_lbl, sev_col) = match rec.severity.as_str() {
                        "critical" => ("CRITICO", pal.tag_risk),
                        "warning" => ("REVISION", pal.tag_warn),
                        "ok" => ("OK", pal.tag_ok),
                        _ => ("INFO", pal.text_secondary),
                    };
                    let act_lbl = if rec.action_label.is_empty() {
                        "Manual / Informativo".to_string()
                    } else {
                        rec.action_label.clone()
                    };
                    TableRow {
                        id: idx,
                        cells: vec![
                            TableCell::mono(&rec.category).with_color(pal.text_secondary),
                            TableCell::mono(sev_lbl).with_color(sev_col).with_bold(),
                            TableCell::text(&rec.title).with_tooltip(&rec.impact),
                            TableCell::text(&rec.detail)
                                .with_color(pal.text_secondary)
                                .with_tooltip(&rec.detail),
                            TableCell::text(act_lbl).with_color(if rec.action_id.is_empty() {
                                pal.text_muted
                            } else {
                                pal.tag_ok
                            }),
                        ],
                    }
                })
                .collect();

            draw_data_table(
                ui,
                "thermal_rec_table",
                pal,
                REC_COLUMNS,
                &rows,
                &mut self.rec_table,
                190.0,
                None,
                "Sin hallazgos en esta auditoria.",
                |menu_ui, row_id| {
                    if let Some(rec) = rep.recommendations.get(row_id) {
                        if !rec.action_id.is_empty()
                            && menu_ui
                                .add_enabled(!busy, egui::Button::new(&rec.action_label))
                                .clicked()
                        {
                            action_to_run = Some(rec.action_id.clone());
                            menu_ui.close_menu();
                        }
                        if menu_ui.button("Copiar diagnostico").clicked() {
                            menu_ui.ctx().copy_text(format!(
                                "[{}] {}: {}",
                                rec.category, rec.title, rec.detail
                            ));
                            menu_ui.close_menu();
                        }
                    }
                },
            );
        } else {
            ui.horizontal(|ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Reiniciar a UEFI/BIOS...",
                    Some(IconId::Power),
                    ActionRole::Ghost,
                    !busy,
                )
                .clicked()
                {
                    self.confirm_uefi_modal = true;
                }
            });
            ui.add_space(6.0);
            draw_data_table(
                ui,
                "thermal_rec_empty",
                pal,
                REC_COLUMNS,
                &[],
                &mut self.rec_table,
                200.0,
                None,
                "Pulsa 'Auditar Hardware y BIOS' para inspeccionar SMBIOS, S.M.A.R.T., TPM, BitLocker, HVCI y eventos 14d.",
                |_, _| {},
            );
        }

        if let Some(act) = action_to_run {
            self.spawn_audit_action(act);
        }
    }

    fn ui_drivers(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        ui.horizontal(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Abrir Actualizaciones Opcionales de Windows",
                Some(IconId::Refresh),
                ActionRole::Ghost,
                true,
            )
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
        ui.add_space(6.0);

        let items = self
            .drivers
            .as_ref()
            .map(|r| r.items.as_slice())
            .unwrap_or(&[]);
        let rows: Vec<TableRow> = items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let kind_col = if item.is_firmware() {
                    pal.tag_warn
                } else {
                    pal.text_secondary
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::mono(item.kind())
                            .with_color(kind_col)
                            .with_bold(),
                        TableCell::text(&item.title).with_tooltip(&item.title),
                        TableCell::text(&item.maker).with_color(pal.text_secondary),
                        TableCell::text(&item.driver_class).with_color(pal.text_secondary),
                        TableCell::mono(&item.date).with_color(pal.text_muted),
                        TableCell::mono(format_bytes(item.size_bytes)),
                    ],
                }
            })
            .collect();

        let empty = self
            .drivers
            .as_ref()
            .map(|r| r.status_text.as_str())
            .unwrap_or(
                "Pulsa 'Buscar Drivers / Firmware' para consultar Windows Update Agent (WUA).",
            );

        draw_data_table(
            ui,
            "thermal_drivers_table",
            pal,
            DRIVER_COLUMNS,
            &rows,
            &mut self.driver_table,
            240.0,
            None,
            empty,
            |menu_ui, row_id| {
                if let Some(it) = items.get(row_id) {
                    if menu_ui.button("Copiar nombre del driver").clicked() {
                        menu_ui.ctx().copy_text(it.title.clone());
                        menu_ui.close_menu();
                    }
                }
            },
        );
    }

    fn draw_kv_box(&self, ui: &mut egui::Ui, pal: &TrodaiPalette, title: &str, body: &str) {
        egui::Frame::none()
            .fill(pal.bg_glass_elevated)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(8.0)
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(11.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.label(
                    egui::RichText::new(body)
                        .font(FontId::monospace(10.5))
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
