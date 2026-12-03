//! Vista nativa M4 homologada: Mantenimiento (Registro roto, Unidades/TRIM, Espacio Windows y Respaldos .reg) con DataTables.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Rounding, Stroke, Vec2};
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

use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{TagTone, TrodaiPalette};
use crate::treemap::format_bytes;
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaintSubTab {
    RegistroRoto,
    UnidadesDiscos,
    EspacioWindows,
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

const REG_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("HIVE", 68.0, CellAlign::Center).min_width(54.0),
    TableColumn::new("CATEGORIA", 145.0, CellAlign::Left).min_width(92.0),
    TableColumn::new("APUNTA A / MOTIVO", 310.0, CellAlign::Left).min_width(140.0),
    TableColumn::new("CLAVE DE REGISTRO", 380.0, CellAlign::Left).min_width(150.0),
];

const VOL_COLUMNS: &[TableColumn] = &[
    TableColumn::new("UNIDAD", 160.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("TIPO", 110.0, CellAlign::Center).min_width(78.0),
    TableColumn::new("ESTADO", 104.0, CellAlign::Center).min_width(78.0),
    TableColumn::new("LIBRE", 100.0, CellAlign::Right).min_width(74.0),
    TableColumn::new("TAMANO", 100.0, CellAlign::Right).min_width(74.0),
    TableColumn::new("TEMP / DESGASTE", 132.0, CellAlign::Center).min_width(90.0),
    TableColumn::new("OPTIMIZACION", 210.0, CellAlign::Left).min_width(110.0),
];

const SPACE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("ELEMENTO", 230.0, CellAlign::Left).min_width(130.0),
    TableColumn::new("OCUPA", 96.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("QUE HACE", 440.0, CellAlign::Left).min_width(180.0),
    TableColumn::new("ACCION", 190.0, CellAlign::Center).min_width(110.0),
];

const BACKUP_COLUMNS: &[TableColumn] = &[
    TableColumn::new("RESPALDO", 240.0, CellAlign::Left).min_width(130.0),
    TableColumn::new("ENTRADAS", 90.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("FECHA", 160.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("ARCHIVOS .REG", 390.0, CellAlign::Left).min_width(150.0),
];

pub struct MaintenanceViewState {
    sub_tab: MaintSubTab,
    loaded_once: bool,
    guide_expanded: bool,
    volumes: Vec<VolumeInfo>,
    space_items: Vec<SpaceItem>,
    reg_entries: Vec<BrokenEntry>,
    reg_checked: Vec<bool>,
    pending_hklm: Vec<BrokenEntry>,
    backups: Vec<BackupMeta>,
    reg_table: DataTableState,
    vol_table: DataTableState,
    space_table: DataTableState,
    backup_table: DataTableState,
    status_banner: String,
    bg_rx: Option<(String, Receiver<MaintBgMsg>)>,
    confirm_clean_modal: bool,
    pub audit_dirty: bool,
}

impl Default for MaintenanceViewState {
    fn default() -> Self {
        Self {
            sub_tab: MaintSubTab::RegistroRoto,
            loaded_once: false,
            guide_expanded: false,
            volumes: Vec::new(),
            space_items: Vec::new(),
            reg_entries: Vec::new(),
            reg_checked: Vec::new(),
            pending_hklm: Vec::new(),
            backups: Vec::new(),
            reg_table: DataTableState::default(),
            vol_table: DataTableState::default(),
            space_table: DataTableState::default(),
            backup_table: DataTableState::default(),
            status_banner:
                "Mantenimiento seguro: Registro con respaldo .reg obligatorio, TRIM/HDD y espacio Windows."
                    .to_string(),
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

    pub fn busy_label(&self) -> Option<&str> {
        self.bg_rx.as_ref().map(|(lbl, _)| lbl.as_str())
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
                    self.reg_checked = items.iter().map(|e| !e.is_hklm).collect();
                    self.reg_entries = items;
                    self.pending_hklm.clear();
                    self.status_banner = format!(
                        "Auditoria de Registro lista: {count} entrada(s) apuntando a rutas inexistentes."
                    );
                }
                MaintBgMsg::RegistryCleaned {
                    deleted,
                    failed,
                    pending_hklm,
                    summary,
                } => {
                    let _ = (deleted, failed);
                    self.pending_hklm = pending_hklm;
                    self.backups = list_backups();
                    self.status_banner = summary;
                    self.reg_entries.clear();
                    self.reg_checked.clear();
                    self.audit_dirty = true;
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

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.backups = list_backups();
            self.spawn_load_drives();
        }
        let busy = self.is_busy();

        draw_view_header(
            ui,
            pal,
            "Mantenimiento y Salud del Sistema",
            "Limpieza segura de Registro (.reg previo), optimizacion TRIM/HDD y espacio reservado de Windows.",
            |ui| {
                let (lbl, icon) = match self.sub_tab {
                    MaintSubTab::RegistroRoto => ("Escanear Registro", IconId::Maintenance),
                    MaintSubTab::UnidadesDiscos | MaintSubTab::EspacioWindows => {
                        ("Revisar Unidades", IconId::Storage)
                    }
                    MaintSubTab::RespaldosReg => ("Refrescar Respaldos", IconId::Refresh),
                };
                if trodai_button(ui, icons, pal, lbl, Some(icon), ActionRole::Primary, !busy)
                    .clicked()
                {
                    match self.sub_tab {
                        MaintSubTab::RegistroRoto => self.spawn_scan_registry(),
                        MaintSubTab::UnidadesDiscos | MaintSubTab::EspacioWindows => {
                            self.spawn_load_drives()
                        }
                        MaintSubTab::RespaldosReg => self.backups = list_backups(),
                    }
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Que mejora esta vista (Mantenimiento del Sistema)",
            &[
                "Solo marca entradas del Registro cuyo ejecutable o ruta local dejo de existir, y exporta respaldo .reg antes de borrar.",
                "Muestra estado S.M.A.R.T., desgaste SSD, temperatura y lanza TRIM/Defrag con UAC.",
                "Cada ajuste de espacio de Windows (WinSxS, Hibernacion, Papelera, CompactOS) explica su efecto antes de ejecutar.",
            ],
            &mut self.guide_expanded,
        );

        ui.horizontal(|ui| {
            for (tab, label) in [
                (MaintSubTab::RegistroRoto, "Registro Roto"),
                (MaintSubTab::UnidadesDiscos, "Unidades y Discos"),
                (MaintSubTab::EspacioWindows, "Espacio de Windows"),
                (MaintSubTab::RespaldosReg, "Respaldos .reg"),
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
                    if tab == MaintSubTab::RespaldosReg {
                        self.backups = list_backups();
                    }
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
            MaintSubTab::RegistroRoto => self.ui_registry_cleaner(ui, icons, pal),
            MaintSubTab::UnidadesDiscos => self.ui_drives(ui, icons, pal),
            MaintSubTab::EspacioWindows => self.ui_space(ui, icons, pal),
            MaintSubTab::RespaldosReg => self.ui_backups(ui, icons, pal),
        }

        if self.confirm_clean_modal {
            self.draw_clean_modal(ctx, pal);
        }
    }

    fn ui_registry_cleaner(
        &mut self,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let busy = self.is_busy();
        let selected_count = self.reg_checked.iter().filter(|&&b| b).count();

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                &format!("Respaldar .reg y Limpiar ({selected_count})"),
                Some(IconId::Quarantine),
                ActionRole::Move,
                !busy && selected_count > 0,
            )
            .clicked()
            {
                self.confirm_clean_modal = true;
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Seleccionar HKCU",
                None,
                ActionRole::Ghost,
                !busy && !self.reg_entries.is_empty(),
            )
            .clicked()
            {
                for (idx, entry) in self.reg_entries.iter().enumerate() {
                    self.reg_checked[idx] = !entry.is_hklm;
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Seleccionar Todo",
                None,
                ActionRole::Ghost,
                !busy && !self.reg_entries.is_empty(),
            )
            .clicked()
            {
                self.reg_checked.fill(true);
            }
            if !self.pending_hklm.is_empty()
                && trodai_button(
                    ui,
                    icons,
                    pal,
                    &format!("Limpiar {} HKLM (UAC)", self.pending_hklm.len()),
                    Some(IconId::Shield),
                    ActionRole::Risk,
                    !busy,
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
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .reg_entries
            .iter()
            .enumerate()
            .map(|(idx, entry)| {
                let checked = self.reg_checked.get(idx).copied().unwrap_or(false);
                let hive_col = if entry.is_hklm {
                    pal.tag_warn
                } else {
                    pal.text_secondary
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::checkbox(checked, ""),
                        TableCell::mono(&entry.hive)
                            .with_color(hive_col)
                            .with_bold(),
                        TableCell::text(&entry.category).with_color(pal.text_secondary),
                        TableCell::text(&entry.reason).with_tooltip(&entry.value_data),
                        TableCell::mono(entry.full_key())
                            .with_color(pal.text_muted)
                            .with_tooltip(entry.full_key()),
                    ],
                }
            })
            .collect();

        let out = draw_data_table(
            ui,
            "maint_reg_table",
            pal,
            REG_COLUMNS,
            &rows,
            &mut self.reg_table,
            240.0,
            None,
            "Pulsa 'Escanear Registro' para auditar Uninstall, App Paths, Run y OpenWith apuntando a rutas locales inexistentes.",
            |menu_ui, row_id| {
                if let Some(entry) = self.reg_entries.get(row_id) {
                    if menu_ui.button("Alternar seleccion").clicked() {
                        if let Some(slot) = self.reg_checked.get_mut(row_id) {
                            *slot = !*slot;
                        }
                        menu_ui.close_menu();
                    }
                    if menu_ui.button("Copiar clave").clicked() {
                        menu_ui.ctx().copy_text(entry.full_key());
                        menu_ui.close_menu();
                    }
                }
            },
        );
        if let Some(row_id) = out.toggled_checkbox_row {
            if let Some(slot) = self.reg_checked.get_mut(row_id) {
                *slot = !*slot;
            }
        }
    }

    fn ui_drives(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        let selected_vol = self
            .vol_table
            .selected_row
            .and_then(|id| self.volumes.get(id).cloned());
        let mut optimize_target: Option<VolumeInfo> = None;

        ui.horizontal_wrapped(|ui| {
            let opt_lbl = selected_vol
                .as_ref()
                .map(|v| format!("{}: ({})", v.letter, v.optimization_label()))
                .unwrap_or_else(|| "Optimizar Unidad (UAC)".to_string());
            if trodai_button(
                ui,
                icons,
                pal,
                &opt_lbl,
                Some(IconId::Storage),
                ActionRole::Move,
                !busy && selected_vol.is_some(),
            )
            .clicked()
            {
                optimize_target = selected_vol.clone();
            }
            let hint = admin_hint();
            if !hint.is_empty() {
                ui.label(egui::RichText::new(hint).size(11.0).color(pal.text_muted));
            }
        });
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .volumes
            .iter()
            .enumerate()
            .map(|(idx, v)| {
                let (h_col, h_lbl) = match v.health.to_ascii_lowercase().as_str() {
                    "healthy" | "ok" | "saludable" => (pal.tag_ok, "SALUDABLE"),
                    _ => (pal.tag_warn, v.health.as_str()),
                };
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
                let unit_name = if v.label.is_empty() {
                    format!("{}: ({})", v.letter, v.fs)
                } else {
                    format!("{}: {} ({})", v.letter, v.label, v.fs)
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::text(unit_name).with_tooltip(&v.model),
                        TableCell::mono(&v.media).with_color(pal.text_secondary),
                        TableCell::mono(h_lbl).with_color(h_col).with_bold(),
                        TableCell::mono(format_bytes(v.free)),
                        TableCell::mono(format_bytes(v.size)),
                        TableCell::mono(format!("{temp} / {wear}")).with_color(pal.text_secondary),
                        TableCell::text(v.optimization_label()).with_color(pal.tag_ok),
                    ],
                }
            })
            .collect();

        draw_data_table(
            ui,
            "maint_vol_table",
            pal,
            VOL_COLUMNS,
            &rows,
            &mut self.vol_table,
            240.0,
            None,
            "Pulsa 'Revisar Unidades' para consultar volumenes fijos y S.M.A.R.T.",
            |menu_ui, row_id| {
                if let Some(v) = self.volumes.get(row_id).cloned() {
                    if menu_ui
                        .add_enabled(!busy, egui::Button::new("Optimizar (UAC)"))
                        .clicked()
                    {
                        optimize_target = Some(v);
                        menu_ui.close_menu();
                    }
                }
            },
        );

        if let Some(v) = optimize_target {
            let (_, msg) = optimize_volume_elevated(&v.letter, &v.media);
            self.status_banner = msg;
        }
    }

    fn ui_space(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        let selected_item = self
            .space_table
            .selected_row
            .and_then(|id| self.space_items.get(id).cloned());
        let mut run_id: Option<String> = None;

        ui.horizontal_wrapped(|ui| {
            let can_run = selected_item
                .as_ref()
                .map(|s| s.action_supported)
                .unwrap_or(false);
            let lbl = selected_item
                .as_ref()
                .map(|s| s.action_label.as_str())
                .unwrap_or("Ejecutar Accion Seleccionada");
            if trodai_button(
                ui,
                icons,
                pal,
                lbl,
                Some(IconId::Maintenance),
                ActionRole::Move,
                !busy && can_run,
            )
            .clicked()
            {
                if let Some(it) = selected_item {
                    run_id = Some(it.id);
                }
            }
        });
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .space_items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let sz = if item.size_bytes > 0 {
                    format_bytes(item.size_bytes)
                } else {
                    "--".to_string()
                };
                let act_lbl = if item.action_supported {
                    item.action_label.as_str()
                } else {
                    "Solo lectura"
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::text(&item.title),
                        TableCell::mono(sz).with_color(pal.text_secondary),
                        TableCell::text(&item.detail)
                            .with_color(pal.text_secondary)
                            .with_tooltip(&item.detail),
                        TableCell::text(act_lbl).with_color(if item.action_supported {
                            pal.tag_warn
                        } else {
                            pal.text_muted
                        }),
                    ],
                }
            })
            .collect();

        draw_data_table(
            ui,
            "maint_space_table",
            pal,
            SPACE_COLUMNS,
            &rows,
            &mut self.space_table,
            240.0,
            None,
            "Pulsa 'Revisar Unidades' para analizar el espacio reservado por Windows.",
            |menu_ui, row_id| {
                if let Some(it) = self.space_items.get(row_id) {
                    if it.action_supported
                        && menu_ui
                            .add_enabled(!busy, egui::Button::new(&it.action_label))
                            .clicked()
                    {
                        run_id = Some(it.id.clone());
                        menu_ui.close_menu();
                    }
                }
            },
        );

        if let Some(id) = run_id {
            let (_, msg) = run_space_action(&id);
            self.status_banner = msg;
        }
    }

    fn ui_backups(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let selected_b = self
            .backup_table
            .selected_row
            .and_then(|id| self.backups.get(id).cloned());
        ui.horizontal(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Restaurar Respaldo .reg (UAC)",
                Some(IconId::Check),
                ActionRole::Restore,
                selected_b.is_some(),
            )
            .clicked()
            {
                if let Some(ref b) = selected_b {
                    let (_, msg) = restore_backup(&PathBuf::from(&b.path));
                    self.status_banner = msg;
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Abrir Carpeta",
                Some(IconId::Folder),
                ActionRole::Ghost,
                selected_b.is_some(),
            )
            .clicked()
            {
                if let Some(ref b) = selected_b {
                    let _ = reveal_in_explorer(&PathBuf::from(&b.path));
                }
            }
        });
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .backups
            .iter()
            .enumerate()
            .map(|(idx, b)| TableRow {
                id: idx,
                cells: vec![
                    TableCell::mono(&b.name),
                    TableCell::mono(b.entry_count.to_string()).with_color(pal.tag_ok),
                    TableCell::mono(&b.created_at).with_color(pal.text_secondary),
                    TableCell::text(b.reg_files.join(", "))
                        .with_color(pal.text_muted)
                        .with_tooltip(&b.path),
                ],
            })
            .collect();

        let mut restore_path: Option<PathBuf> = None;
        draw_data_table(
            ui,
            "maint_backups_table",
            pal,
            BACKUP_COLUMNS,
            &rows,
            &mut self.backup_table,
            240.0,
            None,
            "Aun no hay respaldos .reg en %LOCALAPPDATA%\\WinOptiAI\\registry_backups.",
            |menu_ui, row_id| {
                if let Some(b) = self.backups.get(row_id) {
                    if menu_ui.button("Restaurar .reg (UAC)").clicked() {
                        restore_path = Some(PathBuf::from(&b.path));
                        menu_ui.close_menu();
                    }
                    if menu_ui.button("Ver en Explorador").clicked() {
                        let _ = reveal_in_explorer(&PathBuf::from(&b.path));
                        menu_ui.close_menu();
                    }
                }
            },
        );
        if let Some(p) = restore_path {
            let (_, msg) = restore_backup(&p);
            self.status_banner = msg;
        }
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
                                    .color(pal.primary_fg),
                            )
                            .fill(pal.primary_bg)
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
