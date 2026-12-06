//! Vista nativa M4 homologada: Perfiles Termicos (powercfg), Auditoria Hardware/BIOS y Drivers WUA con DataTables.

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

use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::task_queue::{TaskMessage, ViewTasks};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::format_bytes;
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, icon_button, trodai_button, ActionRole,
};

/// Estado del TPM sin falsos "NO": sin administrador Windows no deja leerlo.
fn tpm_label(rep: &HardwareAuditReport) -> &'static str {
    if !rep.tpm_checked {
        "Requiere admin"
    } else if rep.tpm_ready {
        "OK"
    } else if rep.tpm_present {
        "Presente, no listo"
    } else {
        "NO"
    }
}

/// Cambios del plan de energia: uno a la vez y en el orden pedido.
const POWER_LANE: Option<&str> = Some("energia");

/// Auditoria de hardware (PowerShell/CIM): la de esta vista y la de la Prueba rapida del Tour
/// nunca corren a la vez.
pub(crate) const HARDWARE_AUDIT_LANE: Option<&str> = Some("auditoria-hardware");

/// Carril de cada accion de la auditoria: las de energia van en fila con los perfiles, las de
/// disco y servicio de Windows con las mismas acciones de Mantenimiento.
fn action_lane(action_id: &str) -> Option<&'static str> {
    match action_id {
        "apply_cool_profile" | "apply_balanced_profile" | "disable_fast_startup" => POWER_LANE,
        "optimize_trim" | "optimize_defrag" => Some("disco"),
        "run_chkdsk_scan" | "run_sfc_dism" | "run_winsxs_cleanup" => Some("servicio-windows"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThermalSubTab {
    PerfilesAuditoria,
    DriversOpcionales,
}

/// Sus tareas no informan porcentaje: se ven con barra animada y tiempo transcurrido.
impl TaskMessage for ThermalBgMsg {}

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
    TableColumn::new("RECOMENDACIÓN", 240.0, CellAlign::Left).min_width(120.0),
    TableColumn::new("DIAGNÓSTICO", 340.0, CellAlign::Left).min_width(150.0),
    TableColumn::new("ACCIÓN", 175.0, CellAlign::Center).min_width(100.0),
];

const DRIVER_COLUMNS: &[TableColumn] = &[
    TableColumn::new("TIPO", 130.0, CellAlign::Center).min_width(90.0),
    TableColumn::new("CONTROLADOR / FIRMWARE", 340.0, CellAlign::Left).min_width(150.0),
    TableColumn::new("FABRICANTE", 170.0, CellAlign::Left).min_width(95.0),
    TableColumn::new("CLASE", 130.0, CellAlign::Left).min_width(82.0),
    TableColumn::new("FECHA", 96.0, CellAlign::Center).min_width(72.0),
    TableColumn::new("TAMAÑO", 92.0, CellAlign::Right).min_width(68.0),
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
    tasks: ViewTasks<ThermalBgMsg>,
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
                "Perfiles térmicos powercfg.exe, auditoría WMI/BIOS y controladores WUA listos."
                    .to_string(),
            tasks: ViewTasks::new("Térmica y BIOS"),
            confirm_uefi_modal: false,
            audit_dirty: false,
        }
    }
}

impl ThermalBiosViewState {
    pub fn busy_label(&self) -> Option<String> {
        self.tasks.busy_label()
    }

    /// Hay un cambio de perfil (o una restauracion) en marcha o en cola.
    pub fn profile_pending(&self) -> bool {
        self.tasks.has_prefix("perfil:") || self.tasks.has("restaurar")
    }

    fn saved_profile_key() -> String {
        let key = SREPolicyEngine::open_readonly(None)
            .config
            .active_thermal_profile;
        if key.is_empty() {
            "balanced".to_string()
        } else {
            key
        }
    }

    pub fn active_profile_key(&self) -> &str {
        &self.active_profile_key
    }

    pub fn apply_profile(&mut self, profile_key: &str) {
        self.spawn_apply_profile(profile_key.to_string());
    }

    pub fn poll_bg(&mut self) {
        for msg in self.tasks.drain() {
            match msg {
                ThermalBgMsg::PowerStatus(st) => {
                    self.power_status = st;
                }
                ThermalBgMsg::ProfileApplied { ok, msg, status } => {
                    self.power_status = status;
                    self.status_banner = msg;
                    // Siempre lo que quedo guardado: si el cambio fallo, vuelve el anterior.
                    self.active_profile_key = Self::saved_profile_key();
                    if ok {
                        self.audit_dirty = true;
                    }
                }
                ThermalBgMsg::AuditDone(rep) => {
                    self.status_banner = if rep.raw_error.is_empty() {
                        format!(
                            "Auditoría completada: {} recomendaciones generadas.",
                            rep.recommendations.len()
                        )
                    } else {
                        format!("Auditoría con advertencia: {}", rep.raw_error)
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
                    self.driver_table.clear_selection();
                }
            }
        }
    }

    fn spawn_power_refresh(&mut self) {
        // En el carril de energia: nunca muestra un estado anterior a un cambio ya pedido.
        self.tasks.spawn(
            "estado",
            "Consultando esquema activo powercfg...",
            POWER_LANE,
            false,
            |tx| {
                let st = get_active_power_status();
                let _ = tx.send(ThermalBgMsg::PowerStatus(st));
            },
        );
    }

    fn spawn_apply_profile(&mut self, profile_key: String) {
        let key = format!("perfil:{profile_key}");
        let label = format!("Aplicando perfil '{profile_key}'...");
        let pk = profile_key.clone();
        let queued = self.tasks.spawn(key, label, POWER_LANE, false, move |tx| {
            let profile_key = pk;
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
        if queued {
            // Se marca de inmediato; al terminar se relee lo guardado (si falla, vuelve).
            self.active_profile_key = profile_key;
        }
    }

    fn spawn_restore_defaults(&mut self) {
        self.tasks.spawn(
            "restaurar",
            "Restaurando planes de energía de Windows...",
            POWER_LANE,
            false,
            |tx| {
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
            },
        );
    }

    fn spawn_hardware_audit(&mut self) {
        self.tasks.spawn(
            "auditoria",
            "Auditando SMBIOS/BIOS, S.M.A.R.T., TPM/HVCI y eventos 14d...",
            HARDWARE_AUDIT_LANE,
            false,
            |tx| {
                let rep = audit_hardware_and_bios();
                let _ = tx.send(ThermalBgMsg::AuditDone(Box::new(rep)));
            },
        );
    }

    fn spawn_audit_action(&mut self, action_id: String) {
        let key = format!("accion:{action_id}");
        let label = format!("Ejecutando acción {action_id}...");
        let lane = action_lane(&action_id);
        self.tasks.spawn(key, label, lane, false, move |tx| {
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
        self.tasks.spawn(
            "drivers",
            "Consultando Windows Update Agent (Drivers y Firmware)...",
            None,
            false,
            |tx| {
                let res = check_pending_driver_updates();
                let _ = tx.send(ThermalBgMsg::DriversChecked(res));
            },
        );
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
        let audit_pending = self.tasks.has("auditoria");
        let drivers_pending = self.tasks.has("drivers");

        draw_view_header(
            ui,
            pal,
            "Control Térmico, BIOS y Hardware",
            "Perfiles powercfg reversibles, auditoría SMBIOS/TPM/S.M.A.R.T. y drivers oficiales WUA.",
            |ui| {
                let (primary_lbl, primary_free) = match self.sub_tab {
                    ThermalSubTab::PerfilesAuditoria => {
                        ("Auditar Hardware y BIOS", !audit_pending)
                    }
                    ThermalSubTab::DriversOpcionales => {
                        ("Buscar Drivers / Firmware", !drivers_pending)
                    }
                };
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    primary_lbl,
                    Some(IconId::Thermal),
                    ActionRole::Primary,
                    primary_free,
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
            "Qué mejora esta vista (Control Térmico y BIOS)",
            &[
                "Cambia perfiles EPP/Boost/Frecuencia máxima con respaldo previo y botón Restaurar fábrica.",
                "Audita antiguedad de BIOS, TPM 2.0, BitLocker, HVCI, discos S.M.A.R.T. y errores WHEA/BSOD 14d.",
                "Consulta drivers y firmware pendientes directo en Windows Update Agent sin instaladores de terceros.",
            ],
            &mut self.guide_expanded,
        );

        ui.horizontal(|ui| {
            for (tab, label) in [
                (
                    ThermalSubTab::PerfilesAuditoria,
                    "Perfiles Térmicos y Auditoría BIOS",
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
            self.busy_label().as_deref(),
            "Térmica / BIOS",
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
        let restore_pending = self.tasks.has("restaurar");
        let refresh_pending = self.tasks.has("estado");
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(10.0)
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("PERFILES DE ENERGÍA Y TEMPERATURA (POWERCFG)")
                            .font(FontId::monospace(10.5))
                            .strong()
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if trodai_button(
                            ui,
                            icons,
                            pal,
                            "Restaurar Fábrica",
                            Some(IconId::Refresh),
                            ActionRole::Restore,
                            !restore_pending,
                        )
                        .clicked()
                        {
                            self.spawn_restore_defaults();
                        }
                        if icon_button(
                            ui,
                            icons,
                            pal,
                            IconId::Refresh,
                            "Refrescar powercfg",
                            ActionRole::Analyze,
                            !refresh_pending,
                        )
                        .clicked()
                        {
                            self.spawn_power_refresh();
                        }
                    });
                });
                let scheme_txt = if self.power_status.active_scheme_name.is_empty() {
                    "Leyendo plan de energía...".to_string()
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
                                let pending = self.tasks.has(&format!("perfil:{}", prof.key));
                                let btn_lbl = if pending { "Aplicando..." } else { btn_lbl };
                                if trodai_button(ui, icons, pal, btn_lbl, None, btn_role, !pending)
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
        let mut actions_to_run: Vec<String> = Vec::new();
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
                    "Seguridad y Telemetría 14d",
                    &format!(
                        "TPM: {} | BitLocker: {} | HVCI: {} | Disco: {}\nWHEA 14d: {} | DiskErr 14d: {} | BSOD 14d: {}",
                        tpm_label(&rep),
                        if !rep.bitlocker_checked {
                            "N/D"
                        } else if rep.bitlocker_active {
                            "Activo"
                        } else {
                            "Off"
                        },
                        rep.hvci_enabled.map(|b| if b { "ON" } else { "Off" }).unwrap_or("N/D"),
                        rep.boot_drive_type,
                        rep.whea_hardware_errors_14d,
                        rep.disk_errors_14d,
                        rep.bugcheck_count_14d
                    ),
                );
            });
            ui.add_space(6.0);

            let sel_ids = self.rec_table.selected_ids();
            // Acciones de las filas elegidas (sin repetir); el reinicio a UEFI va aparte.
            let runnable_for = |ids: &[usize]| -> Vec<String> {
                let mut out: Vec<String> = Vec::new();
                for rec in ids.iter().filter_map(|id| rep.recommendations.get(*id)) {
                    if !rec.action_id.is_empty()
                        && rec.action_id != "open_uefi_bios"
                        && !out.contains(&rec.action_id)
                    {
                        out.push(rec.action_id.clone());
                    }
                }
                out
            };
            let sel_runnable = runnable_for(&sel_ids);
            let sel_rec = if sel_ids.len() == 1 {
                rep.recommendations.get(sel_ids[0]).cloned()
            } else {
                None
            };
            let uefi_pending = self.tasks.has("accion:open_uefi_bios");
            ui.horizontal(|ui| {
                if sel_ids.len() > 1 {
                    let n = sel_runnable.len();
                    if trodai_button(
                        ui,
                        icons,
                        pal,
                        &format!("Ejecutar acciones seleccionadas ({n})"),
                        Some(IconId::Check),
                        ActionRole::Move,
                        n > 0,
                    )
                    .on_hover_text("Cada acción entra en la cola de tareas (hasta 3 a la vez).")
                    .clicked()
                    {
                        actions_to_run = sel_runnable.clone();
                    }
                } else if let Some(ref rec) = sel_rec {
                    if !rec.action_id.is_empty() {
                        let pending = self.tasks.has(&format!("accion:{}", rec.action_id));
                        if trodai_button(
                            ui,
                            icons,
                            pal,
                            &rec.action_label,
                            Some(IconId::Check),
                            ActionRole::Move,
                            !pending,
                        )
                        .clicked()
                        {
                            actions_to_run = vec![rec.action_id.clone()];
                        }
                    }
                }
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Reiniciar a UEFI/BIOS...",
                    Some(IconId::Power),
                    ActionRole::Risk,
                    !uefi_pending,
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
                        "critical" => ("CRÍTICO", pal.tag_risk),
                        "warning" => ("REVISIÓN", pal.tag_warn),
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
                "Sin hallazgos en esta auditoría.",
                |menu_ui, row_id, sel: &[usize]| {
                    if sel.len() > 1 {
                        let runnable = runnable_for(sel);
                        if !runnable.is_empty()
                            && crate::widgets::button(
                                menu_ui,
                                format!("Ejecutar acciones ({})", runnable.len()),
                            )
                            .clicked()
                        {
                            actions_to_run = runnable;
                            menu_ui.close_menu();
                        }
                        if crate::widgets::button(
                            menu_ui,
                            format!("Copiar diagnósticos ({})", sel.len()),
                        )
                        .clicked()
                        {
                            let txt: Vec<String> = sel
                                .iter()
                                .filter_map(|id| rep.recommendations.get(*id))
                                .map(|r| format!("[{}] {}: {}", r.category, r.title, r.detail))
                                .collect();
                            menu_ui.ctx().copy_text(txt.join("\n"));
                            menu_ui.close_menu();
                        }
                        return;
                    }
                    if let Some(rec) = rep.recommendations.get(row_id) {
                        if !rec.action_id.is_empty()
                            && crate::widgets::button(menu_ui, &rec.action_label).clicked()
                        {
                            actions_to_run = vec![rec.action_id.clone()];
                            menu_ui.close_menu();
                        }
                        if crate::widgets::button(menu_ui, "Copiar diagnóstico").clicked() {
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
                    ActionRole::Risk,
                    !self.tasks.has("accion:open_uefi_bios"),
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
                |_, _, _sel: &[usize]| {},
            );
        }

        for act in actions_to_run {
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
                ActionRole::Open,
                true,
            )
            .clicked()
            {
                let ok = open_optional_updates_settings();
                self.status_banner = if ok {
                    "Abriendo Windows Update, en Actualizaciones opcionales.".to_string()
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
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    if crate::widgets::button(menu_ui, format!("Copiar nombres ({})", sel.len()))
                        .clicked()
                    {
                        let names: Vec<&str> = sel
                            .iter()
                            .filter_map(|id| items.get(*id))
                            .map(|it| it.title.as_str())
                            .collect();
                        menu_ui.ctx().copy_text(names.join("\n"));
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(it) = items.get(row_id) {
                    if crate::widgets::button(menu_ui, "Copiar nombre del driver").clicked() {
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
                        "Esto programará un reinicio de Windows directo al firmware UEFI/BIOS en 5 segundos (requiere UAC). Guarda tu trabajo antes de continuar.",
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
                            .rounding(Rounding::ZERO),
                        )
                        .help("Confirmar reinicio UEFI")
                        .clicked()
                    {
                        self.confirm_uefi_modal = false;
                        self.spawn_audit_action("open_uefi_bios".to_string());
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .help("Cancelar")
                        .clicked()
                    {
                        self.confirm_uefi_modal = false;
                    }
                });
            });
    }
}
