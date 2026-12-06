//! Vista nativa M4 homologada: Mantenimiento (Registro roto, Unidades/TRIM, Espacio Windows y Respaldos .reg) con DataTables.

use std::path::PathBuf;

use egui::{Rounding, Stroke, Vec2};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_system::drives::{
    admin_hint, list_volumes, optimize_volume_elevated, run_space_action, ssd_health_summary,
    system_space_items, SpaceItem, VolumeInfo,
};
use winopti_system::registry_cleaner::{
    clean_entries, clean_hklm_entries_elevated, list_backups, restore_backup, scan_registry,
    BackupMeta, BrokenEntry,
};
use winopti_win32::reveal_in_explorer;

use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::task_queue::{TaskMessage, ViewTasks};
use crate::theme::{TagTone, TrodaiPalette};
use crate::treemap::format_bytes;
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, icon_button, trodai_button, ActionRole,
};

/// Todo lo que lee o cambia el Registro va en fila: nunca dos a la vez.
const REGISTRY_LANE: Option<&str> = Some("registro");

/// Carril de cada accion de espacio (comparte fila con las mismas acciones de Termica/BIOS).
fn space_lane(item_id: &str) -> Option<&'static str> {
    match item_id {
        "winsxs" => Some("servicio-windows"),
        "hiber_off" | "hiber_on" => Some("energia"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaintSubTab {
    RegistroRoto,
    UnidadesDiscos,
    EspacioWindows,
    RespaldosReg,
}

/// Sus tareas no informan porcentaje: se ven con barra animada y tiempo transcurrido.
impl TaskMessage for MaintBgMsg {}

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
    /// Resultado de la consola UAC de HKLM, ya confirmado clave por clave.
    HklmCleaned {
        remaining: Vec<BrokenEntry>,
        summary: String,
    },
    /// Accion que termina con un mensaje y pide recargar la vista (restaurar, espacio...).
    ActionDone {
        summary: String,
        reload_drives: bool,
    },
}

const REG_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("HIVE", 68.0, CellAlign::Center).min_width(54.0),
    TableColumn::new("CATEGORÍA", 145.0, CellAlign::Left).min_width(92.0),
    TableColumn::new("APUNTA A / MOTIVO", 310.0, CellAlign::Left).min_width(140.0),
    TableColumn::new("CLAVE DE REGISTRO", 380.0, CellAlign::Left).min_width(150.0),
];

const VOL_COLUMNS: &[TableColumn] = &[
    TableColumn::new("UNIDAD", 160.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("TIPO", 110.0, CellAlign::Center).min_width(78.0),
    TableColumn::new("ESTADO", 104.0, CellAlign::Center).min_width(78.0),
    TableColumn::new("LIBRE", 100.0, CellAlign::Right).min_width(74.0),
    TableColumn::new("TAMAÑO", 100.0, CellAlign::Right).min_width(74.0),
    TableColumn::new("TEMP / DESGASTE", 132.0, CellAlign::Center).min_width(90.0),
    TableColumn::new("OPTIMIZACIÓN", 210.0, CellAlign::Left).min_width(110.0),
];

const SPACE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("ELEMENTO", 230.0, CellAlign::Left).min_width(130.0),
    TableColumn::new("OCUPA", 96.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("QUE HACE", 440.0, CellAlign::Left).min_width(180.0),
    TableColumn::new("ACCIÓN", 190.0, CellAlign::Center).min_width(110.0),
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
    tasks: ViewTasks<MaintBgMsg>,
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
            tasks: ViewTasks::new("Mantenimiento"),
            confirm_clean_modal: false,
            audit_dirty: false,
        }
    }
}

impl MaintenanceViewState {
    pub fn busy_label(&self) -> Option<String> {
        self.tasks.busy_label()
    }

    /// Alguna tarea del Registro (escaneo, limpieza, HKLM o restauracion) en marcha o en cola.
    fn registry_busy(&self) -> bool {
        self.tasks.has_prefix("reg-")
    }

    fn reload_backups(&mut self) {
        self.backups = list_backups();
        self.backup_table.clear_selection();
    }

    pub fn poll_bg(&mut self) {
        let mut reload_drives_after = false;
        for msg in self.tasks.drain() {
            match msg {
                MaintBgMsg::DrivesLoaded {
                    volumes,
                    space,
                    err,
                } => {
                    let (_, ssd_msg) = ssd_health_summary(&volumes);
                    self.volumes = volumes;
                    self.space_items = space;
                    self.vol_table.clear_selection();
                    self.space_table.clear_selection();
                    self.status_banner = err.unwrap_or(ssd_msg);
                }
                MaintBgMsg::RegistryScanned(items) => {
                    let count = items.len();
                    self.reg_checked = items.iter().map(|e| !e.is_hklm).collect();
                    self.reg_entries = items;
                    self.reg_table.clear_selection();
                    self.pending_hklm.clear();
                    self.status_banner = format!(
                        "Auditoría de Registro lista: {count} entrada(s) apuntando a rutas inexistentes."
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
                    self.reload_backups();
                    self.status_banner = summary;
                    self.reg_entries.clear();
                    self.reg_checked.clear();
                    self.reg_table.clear_selection();
                    self.audit_dirty = true;
                }
                MaintBgMsg::HklmCleaned { remaining, summary } => {
                    self.pending_hklm = remaining;
                    self.status_banner = summary;
                    self.audit_dirty = true;
                }
                MaintBgMsg::ActionDone {
                    summary,
                    reload_drives,
                } => {
                    self.status_banner = summary;
                    self.reload_backups();
                    reload_drives_after |= reload_drives;
                }
            }
        }
        if reload_drives_after {
            self.spawn_load_drives();
        }
    }

    /// Borra con UAC las entradas HKLM pendientes en segundo plano y confirma cada una.
    fn spawn_clean_hklm(&mut self) {
        if self.pending_hklm.is_empty() {
            return;
        }
        let pending = self.pending_hklm.clone();
        let label = format!(
            "Esperando UAC para limpiar {} entrada(s) HKLM...",
            pending.len()
        );
        self.tasks
            .spawn("reg-hklm", label, REGISTRY_LANE, false, move |tx| {
                let mut eng = SREPolicyEngine::new(None).ok();
                let (_, remaining, summary) = clean_hklm_entries_elevated(&pending, eng.as_mut());
                let _ = tx.send(MaintBgMsg::HklmCleaned { remaining, summary });
            });
    }

    /// Encola una accion que espera a Windows (UAC, powercfg, reg import, defrag).
    fn spawn_action<F>(
        &mut self,
        key: String,
        label: String,
        lane: Option<&'static str>,
        reload_drives: bool,
        job: F,
    ) where
        F: FnOnce() -> String + Send + 'static,
    {
        self.tasks.spawn(key, label, lane, false, move |tx| {
            let summary = job();
            let _ = tx.send(MaintBgMsg::ActionDone {
                summary,
                reload_drives,
            });
        });
    }

    fn spawn_load_drives(&mut self) {
        self.tasks.spawn(
            "unidades",
            "Consultando volúmenes fijos y contadores S.M.A.R.T....",
            None,
            false,
            |tx| {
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
            },
        );
    }

    fn spawn_scan_registry(&mut self) {
        self.tasks.spawn(
            "reg-escaneo",
            "Escaneando claves locales Uninstall/AppPaths/Run/OpenWith...",
            REGISTRY_LANE,
            false,
            |tx| {
                let entries = scan_registry(|_, _| {});
                let _ = tx.send(MaintBgMsg::RegistryScanned(entries));
            },
        );
    }

    /// Optimiza una unidad con UAC (TRIM en SSD, desfragmentar en HDD) fuera de la interfaz.
    fn spawn_optimize(&mut self, v: VolumeInfo) {
        let key = format!("optimizar:{}", v.letter);
        let label = format!("Optimizando {}: (UAC)...", v.letter);
        self.spawn_action(key, label, Some("disco"), false, move || {
            optimize_volume_elevated(&v.letter, &v.media).1
        });
    }

    fn spawn_space_action(&mut self, id: String) {
        // powercfg y DISM esperan al UAC y a Windows: nunca en el hilo de la interfaz.
        let key = format!("espacio:{id}");
        let lane = space_lane(&id);
        self.spawn_action(
            key,
            "Esperando a Windows (UAC)...".to_string(),
            lane,
            true,
            move || run_space_action(&id).1,
        );
    }

    fn spawn_clean_selected(&mut self) {
        if self.registry_busy() {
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
        let label = format!("Respaldando y limpiando {} entrada(s)...", selected.len());
        self.tasks
            .spawn("reg-limpiar", label, REGISTRY_LANE, false, move |tx| {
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
            self.reload_backups();
            self.spawn_load_drives();
        }
        let reg_busy = self.registry_busy();
        let drives_busy = self.tasks.has("unidades");

        draw_view_header(
            ui,
            pal,
            "Mantenimiento y Salud del Sistema",
            "Limpieza segura de Registro (.reg previo), optimización TRIM/HDD y espacio reservado de Windows.",
            |ui| {
                let (lbl, icon) = match self.sub_tab {
                    MaintSubTab::RegistroRoto => ("Escanear Registro", IconId::Maintenance),
                    MaintSubTab::UnidadesDiscos | MaintSubTab::EspacioWindows => {
                        ("Revisar Unidades", IconId::Storage)
                    }
                    MaintSubTab::RespaldosReg => ("Refrescar Respaldos", IconId::Refresh),
                };
                let free = match self.sub_tab {
                    MaintSubTab::RegistroRoto => !reg_busy,
                    MaintSubTab::UnidadesDiscos | MaintSubTab::EspacioWindows => !drives_busy,
                    MaintSubTab::RespaldosReg => true,
                };
                if trodai_button(ui, icons, pal, lbl, Some(icon), ActionRole::Primary, free)
                    .clicked()
                {
                    match self.sub_tab {
                        MaintSubTab::RegistroRoto => self.spawn_scan_registry(),
                        MaintSubTab::UnidadesDiscos | MaintSubTab::EspacioWindows => {
                            self.spawn_load_drives()
                        }
                        MaintSubTab::RespaldosReg => self.reload_backups(),
                    }
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Qué mejora esta vista (Mantenimiento del Sistema)",
            &[
                "Solo marca entradas del Registro cuyo ejecutable o ruta local dejó de existir, y exporta respaldo .reg antes de borrar.",
                "Muestra estado S.M.A.R.T., desgaste SSD, temperatura y lanza TRIM/Defrag con UAC.",
                "Cada ajuste de espacio de Windows (WinSxS, Hibernación, Papelera, CompactOS) explica su efecto antes de ejecutar.",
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
                        self.reload_backups();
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
            self.busy_label().as_deref(),
            "Mantenimiento",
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
        let busy = self.registry_busy();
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
                self.spawn_clean_hklm();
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
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    let unmarked = sel
                        .iter()
                        .filter(|id| !self.reg_checked.get(**id).copied().unwrap_or(true))
                        .count();
                    let marked = sel.len() - unmarked;
                    if unmarked > 0 && crate::widgets::button(menu_ui, format!("Marcar ({unmarked})")).clicked() {
                        for id in sel {
                            if let Some(slot) = self.reg_checked.get_mut(*id) {
                                *slot = true;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if marked > 0 && crate::widgets::button(menu_ui, format!("Desmarcar ({marked})")).clicked() {
                        for id in sel {
                            if let Some(slot) = self.reg_checked.get_mut(*id) {
                                *slot = false;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, format!("Copiar claves ({})", sel.len()))
                        .clicked()
                    {
                        let keys: Vec<String> = sel
                            .iter()
                            .filter_map(|id| self.reg_entries.get(*id))
                            .map(|e| e.full_key())
                            .collect();
                        menu_ui.ctx().copy_text(keys.join("\n"));
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(entry) = self.reg_entries.get(row_id) {
                    let checked = self.reg_checked.get(row_id).copied().unwrap_or(false);
                    let toggle_lbl = if checked { "Desmarcar" } else { "Marcar" };
                    if crate::widgets::button(menu_ui, toggle_lbl).clicked() {
                        if let Some(slot) = self.reg_checked.get_mut(row_id) {
                            *slot = !*slot;
                        }
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, "Copiar clave").clicked() {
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
        let selected_vols: Vec<VolumeInfo> = self
            .vol_table
            .selected_ids()
            .into_iter()
            .filter_map(|id| self.volumes.get(id).cloned())
            .collect();
        let mut optimize_targets: Vec<VolumeInfo> = Vec::new();

        ui.horizontal_wrapped(|ui| {
            let (opt_lbl, pending) = match selected_vols.as_slice() {
                [] => ("Optimizar Unidad (UAC)".to_string(), false),
                [v] => (
                    format!("{}: ({})", v.letter, v.optimization_label()),
                    self.tasks.has(&format!("optimizar:{}", v.letter)),
                ),
                many => (format!("Optimizar seleccionadas ({})", many.len()), false),
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &opt_lbl,
                Some(IconId::Storage),
                ActionRole::Move,
                !selected_vols.is_empty() && !pending,
            )
            .on_hover_text("Cada unidad pide su UAC y se optimiza en fila, una tras otra.")
            .clicked()
            {
                optimize_targets = selected_vols.clone();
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
            "Pulsa 'Revisar Unidades' para consultar volúmenes fijos y S.M.A.R.T.",
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    if crate::widgets::button(
                        menu_ui,
                        format!("Optimizar seleccionadas ({})", sel.len()),
                    )
                    .clicked()
                    {
                        optimize_targets = sel
                            .iter()
                            .filter_map(|id| self.volumes.get(*id).cloned())
                            .collect();
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(v) = self.volumes.get(row_id).cloned() {
                    if crate::widgets::button(menu_ui, "Optimizar (UAC)").clicked() {
                        optimize_targets = vec![v];
                        menu_ui.close_menu();
                    }
                }
            },
        );

        for v in optimize_targets {
            self.spawn_optimize(v);
        }
    }

    fn ui_space(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let selected_items: Vec<SpaceItem> = self
            .space_table
            .selected_ids()
            .into_iter()
            .filter_map(|id| self.space_items.get(id).cloned())
            .collect();
        let runnable: Vec<String> = selected_items
            .iter()
            .filter(|s| s.action_supported)
            .map(|s| s.id.clone())
            .collect();
        let mut run_ids: Vec<String> = Vec::new();

        ui.horizontal_wrapped(|ui| {
            let (lbl, pending) = match selected_items.as_slice() {
                [] => ("Ejecutar Acción Seleccionada".to_string(), false),
                [s] => (
                    s.action_label.clone(),
                    self.tasks.has(&format!("espacio:{}", s.id)),
                ),
                _ => (
                    format!("Ejecutar acciones seleccionadas ({})", runnable.len()),
                    false,
                ),
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &lbl,
                Some(IconId::Maintenance),
                ActionRole::Move,
                !runnable.is_empty() && !pending,
            )
            .clicked()
            {
                run_ids = runnable.clone();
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
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    let ids: Vec<String> = sel
                        .iter()
                        .filter_map(|id| self.space_items.get(*id))
                        .filter(|s| s.action_supported)
                        .map(|s| s.id.clone())
                        .collect();
                    if !ids.is_empty()
                        && crate::widgets::button(
                            menu_ui,
                            format!("Ejecutar acciones ({})", ids.len()),
                        )
                        .clicked()
                    {
                        run_ids = ids;
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(it) = self.space_items.get(row_id) {
                    if it.action_supported
                        && crate::widgets::button(menu_ui, &it.action_label).clicked()
                    {
                        run_ids = vec![it.id.clone()];
                        menu_ui.close_menu();
                    }
                }
            },
        );

        for id in run_ids {
            self.spawn_space_action(id);
        }
    }

    fn ui_backups(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let selected_bs: Vec<BackupMeta> = self
            .backup_table
            .selected_ids()
            .into_iter()
            .filter_map(|id| self.backups.get(id).cloned())
            .collect();
        let selected_b = if selected_bs.len() == 1 {
            selected_bs.first().cloned()
        } else {
            None
        };
        let mut restore_paths: Vec<PathBuf> = Vec::new();
        // Fila de botones que pasa a otra linea si no cabe (como FlowLayout en Python).
        ui.horizontal_wrapped(|ui| {
            let restore_lbl = if selected_bs.len() > 1 {
                format!("Restaurar seleccionados ({}) (UAC)", selected_bs.len())
            } else {
                "Restaurar Respaldo .reg (UAC)".to_string()
            };
            let pending = selected_b
                .as_ref()
                .is_some_and(|b| self.tasks.has(&format!("reg-restaurar:{}", b.path)));
            if trodai_button(
                ui,
                icons,
                pal,
                &restore_lbl,
                Some(IconId::Check),
                ActionRole::Restore,
                !selected_bs.is_empty() && !pending,
            )
            .clicked()
            {
                restore_paths = selected_bs.iter().map(|b| PathBuf::from(&b.path)).collect();
            }
            if icon_button(
                ui,
                icons,
                pal,
                IconId::Folder,
                "Abrir Carpeta",
                ActionRole::Open,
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

        draw_data_table(
            ui,
            "maint_backups_table",
            pal,
            BACKUP_COLUMNS,
            &rows,
            &mut self.backup_table,
            240.0,
            None,
            "Aún no hay respaldos .reg en %LOCALAPPDATA%\\WinOptiAI\\registry_backups.",
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    if crate::widgets::button(
                        menu_ui,
                        format!("Restaurar seleccionados ({}) (UAC)", sel.len()),
                    )
                    .clicked()
                    {
                        restore_paths = sel
                            .iter()
                            .filter_map(|id| self.backups.get(*id))
                            .map(|b| PathBuf::from(&b.path))
                            .collect();
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(b) = self.backups.get(row_id) {
                    if crate::widgets::button(menu_ui, "Restaurar .reg (UAC)").clicked() {
                        restore_paths = vec![PathBuf::from(&b.path)];
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
                        let _ = reveal_in_explorer(&PathBuf::from(&b.path));
                        menu_ui.close_menu();
                    }
                }
            },
        );
        for p in restore_paths {
            self.spawn_restore(p);
        }
    }

    fn spawn_restore(&mut self, path: PathBuf) {
        let key = format!("reg-restaurar:{}", path.display());
        self.spawn_action(
            key,
            "Restaurando respaldo .reg...".to_string(),
            REGISTRY_LANE,
            false,
            move || restore_backup(&path).1,
        );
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
                // Sin limite, el texto largo estira el cuadro casi al ancho de la ventana.
                ui.set_max_width(460.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Se exportará y verificará primero un respaldo .reg de las {count} entrada(s) seleccionadas antes de eliminarlas. Las entradas HKLM quedarán listas para aprobación UAC separada."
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
                        .help("Respaldar y Limpiar")
                        .clicked()
                    {
                        self.confirm_clean_modal = false;
                        self.spawn_clean_selected();
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .help("Cancelar")
                        .clicked()
                    {
                        self.confirm_clean_modal = false;
                    }
                });
            });
    }
}
