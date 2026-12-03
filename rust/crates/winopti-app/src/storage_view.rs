//! Vista integral de Almacenamiento M2 homologada con DataTables, iconos SVG y boveda Cuarentena.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_core::safety_guard::{PreOpBackupManager, QuarantineRecord, QuarantineVault};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_core::task_control::{TaskControl, TaskProgress};
use winopti_storage::duplicate_finder::{
    deduplicate_group_via_hardlink, find_duplicates, quarantine_duplicates_plan,
    select_duplicates_by_rule, AutoCleanRule, DuplicateResults, HashCache,
};
use winopti_storage::junk_scanner::{clean_junk_targets, scan_junk_targets, JunkTarget};
use winopti_storage::onedrive_optimizer::{
    dehydrate_local_onedrive_files, discover_onedrive_roots, scan_local_onedrive_candidates,
    OneDriveCandidate, OneDriveRoot,
};
use winopti_storage::orphan_hunter::{quarantine_orphans, scan_orphan_artifacts, OrphanCandidate};
use winopti_storage::tree_analyzer::{
    analyze_storage_hierarchy, subtract_moved_from_tree, StorageHierarchyReport,
};
use winopti_win32::{pick_folder_dialog, play_recycle_sound, reveal_in_explorer};

use crate::fx::TabPulseState;
use crate::icons::{IconAtlas, IconId, IconTint};
use crate::preview::FilePreviewState;
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::{format_bytes, TreemapState};
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageSubTab {
    Temporales,
    Duplicados,
    MapaArbol,
    Residuos,
    OneDrive,
    Cuarentena,
}

impl StorageSubTab {
    const ALL: [StorageSubTab; 6] = [
        StorageSubTab::Temporales,
        StorageSubTab::Duplicados,
        StorageSubTab::MapaArbol,
        StorageSubTab::Residuos,
        StorageSubTab::OneDrive,
        StorageSubTab::Cuarentena,
    ];

    fn title(self) -> &'static str {
        match self {
            StorageSubTab::Temporales => "Temporales",
            StorageSubTab::Duplicados => "Duplicados (BLAKE3)",
            StorageSubTab::MapaArbol => "Mapa de Disco",
            StorageSubTab::Residuos => "Residuos",
            StorageSubTab::OneDrive => "OneDrive Local",
            StorageSubTab::Cuarentena => "Cuarentena",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeSubView {
    Treemap,
    Formatos,
    TopPesados,
}

#[derive(Debug, Clone)]
enum ConfirmAction {
    DeleteQuarantineItem { item_id: String, name: String },
    EmptyQuarantineVault { count: usize, total_bytes: u64 },
}

enum StorageBgMsg {
    Progress(TaskProgress),
    JunkScanned(Vec<JunkTarget>),
    JunkCleaned {
        updated: Vec<JunkTarget>,
        msg: String,
        moved_ids: Vec<String>,
    },
    DupsScanned(DuplicateResults),
    DupsActionDone {
        msg: String,
        rescan_hint: bool,
        moved_ids: Vec<String>,
    },
    TreeAnalyzed(StorageHierarchyReport),
    OrphansScanned(Vec<OrphanCandidate>),
    OrphansQuarantined {
        msg: String,
        moved_ids: Vec<String>,
    },
    OneDriveScanned {
        roots: Vec<OneDriveRoot>,
        items: Vec<OneDriveCandidate>,
    },
    OneDriveDehydrated {
        msg: String,
        remaining: Vec<OneDriveCandidate>,
    },
}

const JUNK_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("CATEGORIA", 145.0, CellAlign::Left).min_width(92.0),
    TableColumn::new("ARCHIVOS", 86.0, CellAlign::Right).min_width(64.0),
    TableColumn::new("RECUPERABLE", 108.0, CellAlign::Right).min_width(76.0),
    TableColumn::new("EDAD MIN.", 86.0, CellAlign::Center).min_width(64.0),
    TableColumn::new("OBJETIVO Y RUTA", 440.0, CellAlign::Left).min_width(170.0),
];

const DUP_COLUMNS: &[TableColumn] = &[
    TableColumn::new("COPIAS", 66.0, CellAlign::Right).min_width(52.0),
    TableColumn::new("UNITARIO", 90.0, CellAlign::Right).min_width(66.0),
    TableColumn::new("DESPERDICIO", 96.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("ARCHIVO PRINCIPAL", 220.0, CellAlign::Left).min_width(110.0),
    TableColumn::new("ESTADO", 105.0, CellAlign::Center).min_width(78.0),
];

const FORMAT_COLUMNS: &[TableColumn] = &[
    TableColumn::new("EXTENSION", 96.0, CellAlign::Left).min_width(68.0),
    TableColumn::new("CATEGORIA", 120.0, CellAlign::Left).min_width(82.0),
    TableColumn::new("ARCHIVOS", 82.0, CellAlign::Right).min_width(60.0),
    TableColumn::new("PESO TOTAL", 105.0, CellAlign::Right).min_width(74.0),
];

const TOP100_COLUMNS: &[TableColumn] = &[
    TableColumn::new("TAMANO", 98.0, CellAlign::Right).min_width(72.0),
    TableColumn::new("ARCHIVO", 180.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("RUTA COMPLETA", 310.0, CellAlign::Left).min_width(140.0),
];

const ORPHAN_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("TIPO", 112.0, CellAlign::Left).min_width(78.0),
    TableColumn::new("ESTADO", 94.0, CellAlign::Center).min_width(70.0),
    TableColumn::new("TAMANO", 92.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("RUTA DETECTADA", 260.0, CellAlign::Left).min_width(130.0),
];

const ONEDRIVE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("ARCHIVO", 210.0, CellAlign::Left).min_width(110.0),
    TableColumn::new("MOTIVO", 180.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("TAMANO", 98.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("UBICACION EN ONEDRIVE", 360.0, CellAlign::Left).min_width(150.0),
];

const QUARANTINE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("FECHA", 136.0, CellAlign::Left).min_width(96.0),
    TableColumn::new("CATEGORIA", 132.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("TAMANO", 92.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("RUTA ORIGINAL", 260.0, CellAlign::Left).min_width(130.0),
];

fn default_user_folder(sub: Option<&str>) -> PathBuf {
    let base = std::env::var("USERPROFILE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Default"));
    match sub {
        Some(s) => base.join(s),
        None => base,
    }
}

pub struct StorageViewState {
    sub_tab: StorageSubTab,
    guide_expanded: bool,
    status_banner: String,
    active_task: Option<(String, TaskControl, Receiver<StorageBgMsg>)>,
    progress: Option<TaskProgress>,
    confirm_modal: Option<ConfirmAction>,
    pub audit_dirty: bool,

    // Temporales
    junk_targets: Vec<JunkTarget>,
    junk_selected: Vec<bool>,
    junk_use_quarantine: bool,
    junk_table: DataTableState,

    // Duplicados
    dup_root: PathBuf,
    dup_min_kb: u64,
    dup_protect_programs: bool,
    dup_rule: AutoCleanRule,
    dup_results: DuplicateResults,
    dup_selected_group: Option<usize>,
    dup_keep_path: Option<PathBuf>,
    dup_table: DataTableState,

    // Mapa y Arbol
    tree_root: PathBuf,
    tree_sub_view: TreeSubView,
    tree_report: Option<StorageHierarchyReport>,
    treemap_state: TreemapState,
    tree_selected_format: Option<usize>,
    format_table: DataTableState,
    top100_table: DataTableState,

    // Residuos
    orphan_custom_root: Option<PathBuf>,
    orphan_stale_days: u64,
    orphans: Vec<OrphanCandidate>,
    orphan_selected: Vec<bool>,
    orphan_table: DataTableState,

    // OneDrive Local
    onedrive_roots: Vec<OneDriveRoot>,
    onedrive_min_mb: f64,
    onedrive_days: u64,
    onedrive_protect_git: bool,
    onedrive_items: Vec<OneDriveCandidate>,
    onedrive_selected: Vec<bool>,
    onedrive_table: DataTableState,

    // Cuarentena
    quarantine_loaded: bool,
    quarantine_items: Vec<QuarantineRecord>,
    quarantine_filter: String,
    quarantine_table: DataTableState,
    quarantine_pulse: TabPulseState,
    pending_toast: Option<(String, Vec<String>)>,

    preview: FilePreviewState,
}

fn snapshot_quarantine_ids(vault: &QuarantineVault) -> HashSet<String> {
    vault.list_items().into_iter().map(|r| r.item_id).collect()
}

fn collect_new_quarantine_ids(vault: &QuarantineVault, before: &HashSet<String>) -> Vec<String> {
    vault
        .list_items()
        .into_iter()
        .map(|r| r.item_id)
        .filter(|id| !before.contains(id))
        .collect()
}

impl Default for StorageViewState {
    fn default() -> Self {
        let dl = default_user_folder(Some("Downloads"));
        Self {
            sub_tab: StorageSubTab::Temporales,
            guide_expanded: false,
            status_banner:
                "Selecciona una herramienta de almacenamiento para analizar en segundo plano."
                    .to_string(),
            active_task: None,
            progress: None,
            confirm_modal: None,
            audit_dirty: false,
            junk_targets: Vec::new(),
            junk_selected: Vec::new(),
            junk_use_quarantine: true,
            junk_table: DataTableState::default(),
            dup_root: dl.clone(),
            dup_min_kb: 100,
            dup_protect_programs: true,
            dup_rule: AutoCleanRule::KeepOutsideDownloads,
            dup_results: DuplicateResults::default(),
            dup_selected_group: None,
            dup_keep_path: None,
            dup_table: DataTableState::default(),
            tree_root: dl,
            tree_sub_view: TreeSubView::Treemap,
            tree_report: None,
            treemap_state: TreemapState::default(),
            tree_selected_format: None,
            format_table: DataTableState::default(),
            top100_table: DataTableState::default(),
            orphan_custom_root: None,
            orphan_stale_days: 45,
            orphans: Vec::new(),
            orphan_selected: Vec::new(),
            orphan_table: DataTableState::default(),
            onedrive_roots: Vec::new(),
            onedrive_min_mb: 25.0,
            onedrive_days: 30,
            onedrive_protect_git: true,
            onedrive_items: Vec::new(),
            onedrive_selected: Vec::new(),
            onedrive_table: DataTableState::default(),
            quarantine_loaded: false,
            quarantine_items: Vec::new(),
            quarantine_filter: String::new(),
            quarantine_table: DataTableState::default(),
            quarantine_pulse: TabPulseState::default(),
            pending_toast: None,
            preview: FilePreviewState::default(),
        }
    }
}

impl StorageViewState {
    pub fn is_busy(&self) -> bool {
        self.active_task.is_some()
    }

    pub fn busy_label(&self) -> Option<&str> {
        self.active_task.as_ref().map(|(lbl, _, _)| lbl.as_str())
    }

    pub fn take_pending_toast(&mut self) -> Option<(String, Vec<String>)> {
        self.pending_toast.take()
    }

    pub fn invalidate_quarantine_cache(&mut self) {
        self.quarantine_loaded = false;
        if self.sub_tab == StorageSubTab::Cuarentena {
            self.reload_quarantine_ro();
        }
    }

    fn record_quarantine_fx(&mut self, label: String, moved_ids: Vec<String>) {
        if !moved_ids.is_empty() {
            self.quarantine_pulse.trigger();
            play_recycle_sound();
            self.pending_toast = Some((label, moved_ids));
        }
    }

    pub fn poll_bg(&mut self) {
        let Some((_, _, rx)) = self.active_task.as_ref() else {
            return;
        };
        let mut finished = false;
        let mut pending_fx: Option<(String, Vec<String>)> = None;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                StorageBgMsg::Progress(p) => {
                    self.progress = Some(p);
                }
                StorageBgMsg::JunkScanned(targets) => {
                    self.junk_selected = targets
                        .iter()
                        .map(|t| !t.requires_admin && t.file_count > 0)
                        .collect();
                    let total_b: u64 = targets.iter().map(|t| t.reclaimable_bytes).sum();
                    self.status_banner = format!(
                        "Escaneo de temporales listo: {} ubicaciones, {} recuperables.",
                        targets.len(),
                        format_bytes(total_b)
                    );
                    self.junk_targets = targets;
                    finished = true;
                }
                StorageBgMsg::JunkCleaned {
                    updated,
                    msg,
                    moved_ids,
                } => {
                    self.junk_targets = updated;
                    self.junk_selected = vec![false; self.junk_targets.len()];
                    self.status_banner = msg;
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
                    if !moved_ids.is_empty() {
                        pending_fx = Some((
                            format!("{} lote(s) de temporales en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                    finished = true;
                }
                StorageBgMsg::DupsScanned(res) => {
                    let g_cnt = res.groups.len();
                    let prot_c = res.protected_dirs;
                    self.status_banner = format!(
                        "Duplicados listos: {g_cnt} grupos detectados ({prot_c} carpetas de programas protegidas)."
                    );
                    self.dup_results = res;
                    self.dup_selected_group = if g_cnt > 0 { Some(0) } else { None };
                    self.dup_table.selected_row = self.dup_selected_group;
                    self.dup_keep_path = self
                        .dup_results
                        .groups
                        .first()
                        .and_then(|g| g.paths.first().cloned());
                    finished = true;
                }
                StorageBgMsg::DupsActionDone {
                    msg,
                    rescan_hint,
                    moved_ids,
                } => {
                    self.status_banner = msg;
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
                    if rescan_hint {
                        self.dup_results.groups.clear();
                        self.dup_selected_group = None;
                    }
                    if !moved_ids.is_empty() {
                        pending_fx = Some((
                            format!("{} copia(s) duplicada(s) en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                    finished = true;
                }
                StorageBgMsg::TreeAnalyzed(rep) => {
                    self.status_banner = format!(
                        "Mapa completo: {} en {} archivos.",
                        format_bytes(rep.root_node.size_bytes),
                        rep.root_node.file_count
                    );
                    self.tree_report = Some(rep);
                    self.treemap_state.reset();
                    self.tree_selected_format = None;
                    finished = true;
                }
                StorageBgMsg::OrphansScanned(items) => {
                    self.orphan_selected = items.iter().map(|c| c.confidence == "SEGURO").collect();
                    self.status_banner =
                        format!("Residuos detectados: {} candidatos.", items.len());
                    self.orphans = items;
                    finished = true;
                }
                StorageBgMsg::OrphansQuarantined { msg, moved_ids } => {
                    self.status_banner = msg;
                    self.orphans.clear();
                    self.orphan_selected.clear();
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
                    if !moved_ids.is_empty() {
                        pending_fx = Some((
                            format!("{} residuo(s) en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                    finished = true;
                }
                StorageBgMsg::OneDriveScanned { roots, items } => {
                    self.onedrive_roots = roots;
                    self.onedrive_selected = vec![true; items.len()];
                    let total: u64 = items.iter().map(|i| i.size_bytes).sum();
                    self.status_banner = format!(
                        "OneDrive Local: {} raiz(ces), {} archivos hidratados ({}).",
                        self.onedrive_roots.len(),
                        items.len(),
                        format_bytes(total)
                    );
                    self.onedrive_items = items;
                    finished = true;
                }
                StorageBgMsg::OneDriveDehydrated { msg, remaining } => {
                    self.status_banner = msg;
                    self.onedrive_items = remaining;
                    self.onedrive_selected = vec![false; self.onedrive_items.len()];
                    self.audit_dirty = true;
                    finished = true;
                }
            }
        }
        if finished {
            self.active_task = None;
            self.progress = None;
        }
        if let Some((lbl, ids)) = pending_fx {
            self.record_quarantine_fx(lbl, ids);
        }
    }

    fn reload_quarantine_ro(&mut self) {
        let vault = QuarantineVault::open_readonly(None);
        self.quarantine_items = vault.list_items();
        self.quarantine_loaded = true;
    }

    fn start_task<F>(&mut self, title: &str, f: F)
    where
        F: FnOnce(TaskControl, mpsc::Sender<StorageBgMsg>) + Send + 'static,
    {
        if self.active_task.is_some() {
            return;
        }
        let ctrl = TaskControl::new();
        let ctrl_bg = ctrl.clone();
        let (tx, rx) = mpsc::channel();
        self.progress = Some(TaskProgress::new(5, title));
        self.active_task = Some((title.to_string(), ctrl, rx));
        thread::spawn(move || f(ctrl_bg, tx));
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
        animate: bool,
    ) {
        let busy = self.is_busy();
        let (primary_lbl, primary_ico) = match self.sub_tab {
            StorageSubTab::Temporales => ("Analizar Temporales", IconId::Storage),
            StorageSubTab::Duplicados => ("Buscar Duplicados", IconId::Storage),
            StorageSubTab::MapaArbol => ("Analizar Espacio", IconId::Storage),
            StorageSubTab::Residuos => ("Detectar Residuos", IconId::Storage),
            StorageSubTab::OneDrive => ("Escanear OneDrive", IconId::Storage),
            StorageSubTab::Cuarentena => ("Actualizar Boveda", IconId::Quarantine),
        };

        let mut trigger_primary = false;
        draw_view_header(
            ui,
            pal,
            "Limpieza y Almacenamiento Inteligente",
            "Temporales por lotes NTFS, duplicados BLAKE3, Treemap jerarquico, residuos, OneDrive y Cuarentena 30d.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    primary_lbl,
                    Some(primary_ico),
                    ActionRole::Primary,
                    !busy,
                )
                .clicked()
                {
                    trigger_primary = true;
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Que mejora esta vista (Almacenamiento y Cuarentena)",
            &[
                "Toda limpieza mueve primero a Cuarentena reversible (expira en 30 dias) con hashes SHA-256 verificados.",
                "Duplicados BLAKE3 protege carpetas de programas/entornos y permite crear hardlinks NTFS en un clic.",
                "OneDrive Local convierte archivos antiguos en 'Solo en linea' (+U -P) sin borrarlos de la nube.",
            ],
            &mut self.guide_expanded,
        );

        let q_pulse = self.quarantine_pulse.strength(ctx, animate);
        ui.horizontal_wrapped(|ui| {
            for tab in StorageSubTab::ALL {
                let ico = if tab == StorageSubTab::Cuarentena {
                    Some(IconId::Quarantine)
                } else {
                    None
                };
                let resp = trodai_button(
                    ui,
                    icons,
                    pal,
                    tab.title(),
                    ico,
                    ActionRole::ModeTab {
                        selected: self.sub_tab == tab,
                    },
                    true,
                );
                if tab == StorageSubTab::Cuarentena && q_pulse > 0.01 {
                    let fill_a = (q_pulse * 56.0).round().clamp(0.0, 255.0) as u8;
                    let stroke_a = (q_pulse * 220.0).round().clamp(0.0, 255.0) as u8;
                    let c_fill = egui::Color32::from_rgba_unmultiplied(
                        pal.accent.r(),
                        pal.accent.g(),
                        pal.accent.b(),
                        fill_a,
                    );
                    let c_stroke = egui::Color32::from_rgba_unmultiplied(
                        pal.accent.r(),
                        pal.accent.g(),
                        pal.accent.b(),
                        stroke_a,
                    );
                    ui.painter().rect_filled(resp.rect, Rounding::ZERO, c_fill);
                    ui.painter().rect_stroke(
                        resp.rect,
                        Rounding::ZERO,
                        Stroke::new(1.0_f32 + q_pulse, c_stroke),
                    );
                }
                if resp.clicked() {
                    self.sub_tab = tab;
                    if tab == StorageSubTab::Cuarentena && !self.quarantine_loaded {
                        self.reload_quarantine_ro();
                    }
                }
            }
        });
        ui.add_space(6.0);

        // Barra de resumen + progreso cooperativo
        if let Some(p) = self.progress.clone() {
            egui::Frame::none()
                .fill(pal.bg_glass_elevated)
                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                .rounding(Rounding::ZERO)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!("[{}%] {}", p.percent, p.message))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if trodai_button(
                                ui,
                                icons,
                                pal,
                                "Cancelar",
                                Some(IconId::Close),
                                ActionRole::Risk,
                                true,
                            )
                            .clicked()
                            {
                                if let Some((_, ctrl, _)) = &self.active_task {
                                    ctrl.cancel();
                                    self.status_banner =
                                        "Cancelando operacion de forma segura...".to_string();
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let frac = (p.percent as f32 / 100.0).clamp(0.0, 1.0);
                    let (bar_r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 4.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(bar_r, 0.0, pal.bg_track);
                    let fill_r = egui::Rect::from_min_size(
                        bar_r.min,
                        Vec2::new(bar_r.width() * frac, bar_r.height()),
                    );
                    ui.painter().rect_filled(fill_r, 0.0, pal.accent);
                });
            ui.add_space(6.0);
        } else {
            draw_summary_bar(ui, pal, TagTone::Neutral, &self.status_banner, None);
        }

        if trigger_primary {
            match self.sub_tab {
                StorageSubTab::Temporales => self.spawn_scan_junk(),
                StorageSubTab::Duplicados => self.spawn_scan_dups(),
                StorageSubTab::MapaArbol => self.spawn_scan_tree(),
                StorageSubTab::Residuos => self.spawn_scan_orphans(),
                StorageSubTab::OneDrive => self.spawn_scan_onedrive(),
                StorageSubTab::Cuarentena => self.reload_quarantine_ro(),
            }
        }

        match self.sub_tab {
            StorageSubTab::Temporales => self.ui_junk(ui, icons, pal),
            StorageSubTab::Duplicados => self.ui_duplicates(ctx, ui, icons, pal),
            StorageSubTab::MapaArbol => self.ui_tree(ctx, ui, icons, pal),
            StorageSubTab::Residuos => self.ui_orphans(ctx, ui, icons, pal),
            StorageSubTab::OneDrive => self.ui_onedrive(ui, icons, pal),
            StorageSubTab::Cuarentena => self.ui_quarantine(ctx, ui, icons, pal),
        }

        self.draw_confirm_modal(ctx, pal);
    }

    fn spawn_scan_junk(&mut self) {
        self.start_task("Analizando temporales...", |ctrl, tx| {
            let flag = ctrl.clone_flag();
            let cb = |pct: u8, msg: &str| {
                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
            };
            let targets = scan_junk_targets(None, Some(&flag), Some(&cb));
            let _ = tx.send(StorageBgMsg::JunkScanned(targets));
        });
    }

    fn spawn_scan_dups(&mut self) {
        let root = self.dup_root.clone();
        let min_bytes = self.dup_min_kb.saturating_mul(1024);
        let prot = self.dup_protect_programs;
        self.start_task("Buscando duplicados BLAKE3...", move |ctrl, tx| {
            let flag = ctrl.clone_flag();
            let cb = |pct: u8, msg: &str| {
                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
            };
            let mut cache = HashCache::open(None, 200).ok();
            let res = find_duplicates(
                &[root],
                min_bytes,
                prot,
                cache.as_mut(),
                Some(&flag),
                Some(&cb),
            );
            let _ = tx.send(StorageBgMsg::DupsScanned(res));
        });
    }

    fn spawn_scan_tree(&mut self) {
        let root = self.tree_root.clone();
        self.start_task("Construyendo mapa jerarquico...", move |ctrl, tx| {
            let flag = ctrl.clone_flag();
            let cb = |pct: u8, msg: &str| {
                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
            };
            let rep = analyze_storage_hierarchy(&root, 4, 80, 60, Some(&flag), Some(&cb));
            let _ = tx.send(StorageBgMsg::TreeAnalyzed(rep));
        });
    }

    fn spawn_scan_orphans(&mut self) {
        let custom = self.orphan_custom_root.clone().map(|p| vec![p]);
        let days = self.orphan_stale_days;
        self.start_task(
            "Buscando residuos y entornos inactivos...",
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = |pct: u8, msg: &str| {
                    let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                };
                let items = scan_orphan_artifacts(custom.as_deref(), days, Some(&flag), Some(&cb));
                let _ = tx.send(StorageBgMsg::OrphansScanned(items));
            },
        );
    }

    fn spawn_scan_onedrive(&mut self) {
        let min_mb = self.onedrive_min_mb;
        let days = self.onedrive_days;
        let prot_git = self.onedrive_protect_git;
        self.start_task("Escaneando OneDrive local...", move |ctrl, tx| {
            let flag = ctrl.clone_flag();
            let cb = |pct: u8, msg: &str| {
                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
            };
            let roots = discover_onedrive_roots();
            let items = scan_local_onedrive_candidates(
                Some(&roots),
                min_mb,
                days,
                prot_git,
                Some(&flag),
                Some(&cb),
            );
            let _ = tx.send(StorageBgMsg::OneDriveScanned { roots, items });
        });
    }

    fn ui_junk(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        let any_sel = self.junk_selected.iter().any(|&v| v);
        let sel_target = self
            .junk_table
            .selected_row
            .and_then(|id| self.junk_targets.get(id).cloned());

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Limpiar Seleccionados",
                Some(IconId::Quarantine),
                ActionRole::Move,
                !busy && any_sel,
            )
            .clicked()
            {
                let mut targets = self.junk_targets.clone();
                let selected = self.junk_selected.clone();
                let use_q = self.junk_use_quarantine;
                self.start_task("Limpiando temporales...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let cb = |pct: u8, msg: &str| {
                        let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                    };
                    let mut chosen: Vec<JunkTarget> = targets
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| selected.get(*i).copied().unwrap_or(false))
                        .map(|(_, t)| t.clone())
                        .collect();
                    let (msg, moved_ids) = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let before_ids = if use_q {
                                snapshot_quarantine_ids(&vault)
                            } else {
                                HashSet::new()
                            };
                            let rep = clean_junk_targets(
                                &mut chosen,
                                &vault,
                                use_q,
                                Some(&flag),
                                Some(&cb),
                            );
                            let moved_ids = if use_q {
                                collect_new_quarantine_ids(&vault, &before_ids)
                            } else {
                                Vec::new()
                            };
                            if let Ok(bm) = PreOpBackupManager::new(None) {
                                let snap: Vec<serde_json::Value> = chosen
                                    .iter()
                                    .map(|c| serde_json::json!({"id": c.target_id, "path": c.path}))
                                    .collect();
                                let _ = bm.create_operation_snapshot("clean_junk", &snap);
                                let _ = bm.prune_operation_snapshots("clean_junk", 20);
                            }
                            log_audit_action(
                                "Limpieza",
                                "clean_junk",
                                &format!(
                                    "{} archivos limpiados ({})",
                                    rep.removed,
                                    format_bytes(rep.freed_bytes)
                                ),
                                rep.freed_bytes,
                            );
                            for c in chosen {
                                if let Some(slot) =
                                    targets.iter_mut().find(|t| t.target_id == c.target_id)
                                {
                                    *slot = c;
                                }
                            }
                            (
                                format!(
                                    "Limpieza terminada: {} archivos, {} liberados, {} omitidos.",
                                    rep.removed,
                                    format_bytes(rep.freed_bytes),
                                    rep.skipped_locked
                                ),
                                moved_ids,
                            )
                        }
                        Err(e) => (
                            format!("No se pudo abrir la boveda de Cuarentena: {e}"),
                            Vec::new(),
                        ),
                    };
                    let _ = tx.send(StorageBgMsg::JunkCleaned {
                        updated: targets,
                        msg,
                        moved_ids,
                    });
                });
            }

            if trodai_button(
                ui,
                icons,
                pal,
                "Sel. Seguros",
                None,
                ActionRole::Ghost,
                !busy && !self.junk_targets.is_empty(),
            )
            .clicked()
            {
                for (i, t) in self.junk_targets.iter().enumerate() {
                    if let Some(s) = self.junk_selected.get_mut(i) {
                        *s = !t.requires_admin && t.file_count > 0;
                    }
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Deseleccionar",
                None,
                ActionRole::Ghost,
                !busy && !self.junk_targets.is_empty(),
            )
            .clicked()
            {
                self.junk_selected.fill(false);
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Ver en Explorador",
                Some(IconId::Folder),
                ActionRole::Ghost,
                sel_target.is_some(),
            )
            .clicked()
            {
                if let Some(ref t) = sel_target {
                    let _ = reveal_in_explorer(&t.path);
                }
            }
            ui.checkbox(
                &mut self.junk_use_quarantine,
                "Respaldar en Cuarentena (30d)",
            );
        });
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .junk_targets
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let checked = self.junk_selected.get(idx).copied().unwrap_or(false);
                let cat_col = if t.requires_admin {
                    pal.tag_warn
                } else {
                    pal.text_secondary
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::checkbox(checked, ""),
                        TableCell::mono(&t.category).with_color(cat_col),
                        TableCell::mono(t.file_count.to_string()),
                        TableCell::mono(format_bytes(t.reclaimable_bytes)).with_color(
                            if t.reclaimable_bytes > 0 {
                                pal.tag_warn
                            } else {
                                pal.text_muted
                            },
                        ),
                        TableCell::mono(format!("{} d", t.min_age_days)).with_color(pal.text_muted),
                        TableCell::text(format!("{} — {}", t.label, t.path.display()))
                            .with_tooltip(t.path.display().to_string()),
                    ],
                }
            })
            .collect();

        let out = draw_data_table(
            ui,
            "storage_junk_table",
            pal,
            JUNK_COLUMNS,
            &rows,
            &mut self.junk_table,
            240.0,
            None,
            "Pulsa 'Analizar Temporales' para listar caches seguros y archivos residuales.",
            |menu_ui, row_id| {
                if let Some(t) = self.junk_targets.get(row_id) {
                    if menu_ui.button("Ver en Explorador").clicked() {
                        let _ = reveal_in_explorer(&t.path);
                        menu_ui.close_menu();
                    }
                    if menu_ui.button("Copiar ruta").clicked() {
                        menu_ui.ctx().copy_text(t.path.display().to_string());
                        menu_ui.close_menu();
                    }
                }
            },
        );
        if let Some(row_id) = out.toggled_checkbox_row {
            if let Some(slot) = self.junk_selected.get_mut(row_id) {
                *slot = !*slot;
            }
        }
    }

    fn ui_duplicates(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if trodai_button(ui, icons, pal, lbl, None, ActionRole::Ghost, !busy).clicked() {
                    self.dup_root = default_user_folder(sub);
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Elegir Carpeta...",
                Some(IconId::Folder),
                ActionRole::Ghost,
                !busy,
            )
            .clicked()
            {
                if let Some(chosen) =
                    pick_folder_dialog("Seleccionar carpeta para Duplicados", Some(&self.dup_root))
                {
                    self.dup_root = chosen;
                }
            }
            ui.label(
                egui::RichText::new(self.dup_root.display().to_string())
                    .font(FontId::monospace(10.5))
                    .color(pal.text_secondary),
            );
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Min KB:");
            ui.add(egui::DragValue::new(&mut self.dup_min_kb).range(1..=1_000_000));
            ui.checkbox(
                &mut self.dup_protect_programs,
                "Proteger programas y carpetas copiadas",
            );

            egui::ComboBox::from_id_salt("dup_rule_combo")
                .selected_text(self.dup_rule.label())
                .show_ui(ui, |ui| {
                    for r in [
                        AutoCleanRule::KeepOutsideDownloads,
                        AutoCleanRule::KeepOldest,
                        AutoCleanRule::KeepNewest,
                        AutoCleanRule::KeepShortestPath,
                    ] {
                        ui.selectable_value(&mut self.dup_rule, r, r.label());
                    }
                });
            let safe_plan = select_duplicates_by_rule(&self.dup_results.groups, self.dup_rule);
            if trodai_button(
                ui,
                icons,
                pal,
                &format!("Autolimpiar ({} grupos)", safe_plan.len()),
                Some(IconId::Quarantine),
                ActionRole::Move,
                !busy && !safe_plan.is_empty(),
            )
            .clicked()
            {
                let plan_own = safe_plan;
                self.start_task("Moviendo duplicados seguros a Cuarentena...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let (msg, moved_ids) = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let before_ids = snapshot_quarantine_ids(&vault);
                            let cb = |done: usize, tot: usize| {
                                let pct = (10 + (done * 88) / tot.max(1)).min(98) as u8;
                                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(
                                    pct,
                                    format!("Asegurando duplicados ({done}/{tot})..."),
                                )));
                            };
                            let res = quarantine_duplicates_plan(
                                &plan_own,
                                &vault,
                                Some(&flag),
                                Some(&cb),
                            );
                            let moved_ids = collect_new_quarantine_ids(&vault, &before_ids);
                            log_audit_action(
                                "Depuracion",
                                "quarantine_duplicates",
                                &format!(
                                    "{} copias a Cuarentena ({})",
                                    res.moved,
                                    format_bytes(res.freed_bytes)
                                ),
                                res.freed_bytes,
                            );
                            (
                                format!(
                                    "Autolimpieza completada: {} movidos a Cuarentena ({}), {} omitidos.",
                                    res.moved,
                                    format_bytes(res.freed_bytes),
                                    res.skipped
                                ),
                                moved_ids,
                            )
                        }
                        Err(e) => (format!("Error abriendo Cuarentena: {e}"), Vec::new()),
                    };
                    let _ = tx.send(StorageBgMsg::DupsActionDone {
                        msg,
                        rescan_hint: true,
                        moved_ids,
                    });
                });
            }
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            let dup_rows: Vec<TableRow> = self
                .dup_results
                .groups
                .iter()
                .enumerate()
                .map(|(idx, g)| {
                    let fname = g
                        .paths
                        .first()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("archivo");
                    let (st_lbl, st_col) = if g.protected_reason.is_empty() {
                        ("SEGURO", pal.tag_ok)
                    } else {
                        ("PROTEGIDO", pal.tag_warn)
                    };
                    TableRow {
                        id: idx,
                        cells: vec![
                            TableCell::mono(g.paths.len().to_string()),
                            TableCell::mono(format_bytes(g.size_bytes))
                                .with_color(pal.text_secondary),
                            TableCell::mono(format_bytes(g.wasted_bytes))
                                .with_color(pal.tag_warn),
                            TableCell::text(fname).with_tooltip(
                                g.paths
                                    .iter()
                                    .map(|p| p.display().to_string())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            ),
                            TableCell::mono(st_lbl).with_color(st_col),
                        ],
                    }
                })
                .collect();

            let out = draw_data_table(
                &mut cols[0],
                "storage_dup_groups_table",
                pal,
                DUP_COLUMNS,
                &dup_rows,
                &mut self.dup_table,
                240.0,
                None,
                "Pulsa 'Buscar Duplicados' para escanear copias identicas con BLAKE3.",
                |_, _| {},
            );
            if let Some(row_id) = out.clicked_row {
                if let Some(g) = self.dup_results.groups.get(row_id) {
                    self.dup_selected_group = Some(row_id);
                    self.dup_keep_path = g.paths.first().cloned();
                    self.preview.set_path(ctx, g.paths.first().cloned());
                }
            }

            let Some(g_idx) = self.dup_selected_group else {
                cols[1].label(
                    egui::RichText::new("Selecciona un grupo para ver sus copias.")
                        .color(pal.text_muted),
                );
                return;
            };
            let Some(group) = self.dup_results.groups.get(g_idx).cloned() else {
                return;
            };
            let keep = self
                .dup_keep_path
                .clone()
                .filter(|kp| group.paths.contains(kp))
                .or_else(|| group.paths.first().cloned());

            cols[1].vertical(|ui| {
                egui::Frame::none()
                    .fill(pal.bg_glass)
                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                    .inner_margin(egui::Margin::same(8.0))
                    .rounding(Rounding::ZERO)
                    .show(ui, |ui| {
                        if !group.protected_reason.is_empty() {
                            draw_status_tag(ui, &group.protected_reason, TagTone::Warn, pal);
                            ui.add_space(4.0);
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "COPIAS ({} c/u | hash {}...)",
                                format_bytes(group.size_bytes),
                                &group.digest[..group.digest.len().min(12)]
                            ))
                            .font(FontId::monospace(10.5))
                            .color(pal.text_secondary),
                        );
                        ui.add_space(4.0);
                        for p in &group.paths {
                            let is_keep = keep.as_ref() == Some(p);
                            ui.horizontal(|ui| {
                                if ui.radio(is_keep, "Conservar").clicked() {
                                    self.dup_keep_path = Some(p.clone());
                                    self.preview.set_path(ctx, Some(p.clone()));
                                }
                                if ui.selectable_label(false, p.display().to_string()).clicked() {
                                    self.preview.set_path(ctx, Some(p.clone()));
                                }
                            });
                        }
                        ui.add_space(6.0);
                        let prot = !group.protected_reason.is_empty();
                        ui.horizontal(|ui| {
                            if let Some(keep_p) = keep.clone() {
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Hardlink NTFS",
                                    None,
                                    ActionRole::Move,
                                    !busy && !prot,
                                )
                                .clicked()
                                {
                                    let grp = group.clone();
                                    let keep_hl = keep_p.clone();
                                    self.start_task("Creando hardlinks NTFS...", move |_ctrl, tx| {
                                        let r = deduplicate_group_via_hardlink(&grp, &keep_hl);
                                        let _ = tx.send(StorageBgMsg::DupsActionDone {
                                            msg: format!(
                                                "Hardlinks NTFS: {} enlazados ({} liberados), {} omitidos.",
                                                r.linked,
                                                format_bytes(r.freed_bytes),
                                                r.skipped
                                            ),
                                            rescan_hint: r.linked > 0,
                                            moved_ids: Vec::new(),
                                        });
                                    });
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Cuarentena Copias",
                                    Some(IconId::Quarantine),
                                    ActionRole::Move,
                                    !busy && !prot,
                                )
                                .clicked()
                                {
                                    let rem: Vec<PathBuf> = group
                                        .paths
                                        .iter()
                                        .filter(|p| *p != &keep_p)
                                        .cloned()
                                        .collect();
                                    let plan_one = vec![(g_idx, keep_p, rem)];
                                    self.start_task("Moviendo grupo a Cuarentena...", move |ctrl, tx| {
                                        let flag = ctrl.clone_flag();
                                        let (msg, moved_ids) = match QuarantineVault::new(None) {
                                            Ok(vault) => {
                                                let before_ids = snapshot_quarantine_ids(&vault);
                                                let r = quarantine_duplicates_plan(
                                                    &plan_one,
                                                    &vault,
                                                    Some(&flag),
                                                    None,
                                                );
                                                let moved_ids =
                                                    collect_new_quarantine_ids(&vault, &before_ids);
                                                (
                                                    format!(
                                                        "Grupo asegurado en Cuarentena: {} copias ({}).",
                                                        r.moved,
                                                        format_bytes(r.freed_bytes)
                                                    ),
                                                    moved_ids,
                                                )
                                            }
                                            Err(e) => (
                                                format!("Error en Cuarentena: {e}"),
                                                Vec::new(),
                                            ),
                                        };
                                        let _ = tx.send(StorageBgMsg::DupsActionDone {
                                            msg,
                                            rescan_hint: true,
                                            moved_ids,
                                        });
                                    });
                                }
                            }
                        });
                    });
                ui.add_space(6.0);
                self.preview.ui(ui, pal);
            });
        });
    }

    fn ui_tree(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if trodai_button(ui, icons, pal, lbl, None, ActionRole::Ghost, !busy).clicked() {
                    self.tree_root = default_user_folder(sub);
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Elegir Carpeta...",
                Some(IconId::Folder),
                ActionRole::Ghost,
                !busy,
            )
            .clicked()
            {
                if let Some(chosen) = pick_folder_dialog(
                    "Seleccionar carpeta para Mapa de Espacio",
                    Some(&self.tree_root),
                ) {
                    self.tree_root = chosen;
                }
            }
            ui.separator();
            for (sv, lbl) in [
                (TreeSubView::Treemap, "Treemap"),
                (TreeSubView::Formatos, "Formatos"),
                (TreeSubView::TopPesados, "Top 100 Pesados"),
            ] {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    lbl,
                    None,
                    ActionRole::ModeTab {
                        selected: self.tree_sub_view == sv,
                    },
                    true,
                )
                .clicked()
                {
                    self.tree_sub_view = sv;
                }
            }
        });
        ui.add_space(6.0);

        let Some(mut rep) = self.tree_report.take() else {
            ui.label(
                egui::RichText::new("Pulsa 'Analizar Espacio' para inspeccionar carpetas, formatos y los 100 archivos mas pesados.")
                    .color(pal.text_muted),
            );
            return;
        };

        let mut moved_to_subtract: Vec<PathBuf> = Vec::new();
        match self.tree_sub_view {
            TreeSubView::Treemap => {
                self.treemap_state.draw(ui, &rep.root_node, pal);
            }
            TreeSubView::Formatos => {
                ui.columns(2, |cols| {
                    let fmt_rows: Vec<TableRow> = rep
                        .formats
                        .iter()
                        .enumerate()
                        .map(|(idx, fg)| TableRow {
                            id: idx,
                            cells: vec![
                                TableCell::mono(&fg.extension),
                                TableCell::text(&fg.category).with_color(pal.text_secondary),
                                TableCell::mono(fg.file_count.to_string()),
                                TableCell::mono(format_bytes(fg.total_bytes)),
                            ],
                        })
                        .collect();
                    let out = draw_data_table(
                        &mut cols[0],
                        "storage_formats_table",
                        pal,
                        FORMAT_COLUMNS,
                        &fmt_rows,
                        &mut self.format_table,
                        240.0,
                        None,
                        "Sin formatos analizados.",
                        |_, _| {},
                    );
                    if let Some(row_id) = out.clicked_row {
                        self.tree_selected_format = Some(row_id);
                    }

                    if let Some(fi) = self.tree_selected_format {
                        if let Some(fg) = rep.formats.get(fi) {
                            cols[1].vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Top {} ({})",
                                        fg.extension, fg.category
                                    ))
                                    .strong(),
                                );
                                egui::ScrollArea::vertical()
                                    .max_height(210.0)
                                    .id_salt("format_top_files")
                                    .show(ui, |ui| {
                                        for (p, sz) in &fg.top_files {
                                            ui.horizontal(|ui| {
                                                if ui.button("Ver").clicked() {
                                                    self.preview.set_path(ctx, Some(p.clone()));
                                                }
                                                if ui.button("Cuarentena").clicked() {
                                                    if let Ok(vault) = QuarantineVault::new(None) {
                                                        let (ok, msg, rec_opt) = vault
                                                            .quarantine_path(
                                                                p,
                                                                "Mapa:Formato",
                                                                false,
                                                                false,
                                                            );
                                                        self.status_banner = msg;
                                                        if ok {
                                                            moved_to_subtract.push(p.clone());
                                                            self.quarantine_loaded = false;
                                                            if let Some(rec) = rec_opt {
                                                                self.record_quarantine_fx(
                                                                    "Archivo movido a Cuarentena"
                                                                        .to_string(),
                                                                    vec![rec.item_id],
                                                                );
                                                                self.audit_dirty = true;
                                                            }
                                                        }
                                                    }
                                                }
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} | {}",
                                                        format_bytes(*sz),
                                                        p.display()
                                                    ))
                                                    .font(FontId::monospace(10.0)),
                                                );
                                            });
                                        }
                                    });
                                ui.add_space(6.0);
                                self.preview.ui(ui, pal);
                            });
                        }
                    }
                });
            }
            TreeSubView::TopPesados => {
                let trash_tid = icons.get(ctx, IconId::Quarantine, IconTint::Muted, pal);
                let mut fx_ids: Vec<String> = Vec::new();
                ui.columns(2, |cols| {
                    let top_rows: Vec<TableRow> = rep
                        .heaviest_files
                        .iter()
                        .enumerate()
                        .map(|(idx, item)| {
                            let name = item
                                .path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("archivo");
                            let full = item.path.display().to_string();
                            let mut path_cell = TableCell::mono(full.clone())
                                .with_color(pal.text_secondary)
                                .with_tooltip(full)
                                .with_trash_icon(trash_tid);
                            let _ = &mut path_cell;
                            TableRow {
                                id: idx,
                                cells: vec![
                                    TableCell::mono(format_bytes(item.size_bytes))
                                        .with_color(pal.tag_warn),
                                    TableCell::text(name)
                                        .with_tooltip(item.path.display().to_string()),
                                    path_cell,
                                ],
                            }
                        })
                        .collect();

                    let out = draw_data_table(
                        &mut cols[0],
                        "storage_top100_table",
                        pal,
                        TOP100_COLUMNS,
                        &top_rows,
                        &mut self.top100_table,
                        240.0,
                        None,
                        "Sin archivos pesados registrados.",
                        |menu_ui, row_id| {
                            if let Some(item) = rep.heaviest_files.get(row_id) {
                                if menu_ui.button("Ver en Explorador").clicked() {
                                    let _ = reveal_in_explorer(&item.path);
                                    menu_ui.close_menu();
                                }
                                if menu_ui.button("Enviar a Cuarentena").clicked() {
                                    if let Ok(vault) = QuarantineVault::new(None) {
                                        let (ok, msg, rec_opt) = vault.quarantine_path(
                                            &item.path,
                                            "Mapa:Pesado",
                                            false,
                                            false,
                                        );
                                        self.status_banner = msg;
                                        if ok {
                                            moved_to_subtract.push(item.path.clone());
                                            self.quarantine_loaded = false;
                                            if let Some(rec) = rec_opt {
                                                fx_ids.push(rec.item_id);
                                            }
                                        }
                                    }
                                    menu_ui.close_menu();
                                }
                            }
                        },
                    );
                    if let Some(row_id) = out.trash_clicked_row {
                        if let Some(item) = rep.heaviest_files.get(row_id) {
                            if let Ok(vault) = QuarantineVault::new(None) {
                                let (ok, msg, rec_opt) =
                                    vault.quarantine_path(&item.path, "Mapa:Pesado", false, false);
                                self.status_banner = msg;
                                if ok {
                                    moved_to_subtract.push(item.path.clone());
                                    self.quarantine_loaded = false;
                                    if let Some(rec) = rec_opt {
                                        fx_ids.push(rec.item_id);
                                    }
                                }
                            }
                        }
                    } else if let Some(row_id) = out.clicked_row {
                        if let Some(item) = rep.heaviest_files.get(row_id) {
                            self.preview.set_path(ctx, Some(item.path.clone()));
                        }
                    }

                    cols[1].vertical(|ui| {
                        let sel_item = self
                            .top100_table
                            .selected_row
                            .and_then(|id| rep.heaviest_files.get(id).cloned());
                        if let Some(ref item) = sel_item {
                            ui.horizontal(|ui| {
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Ver en Explorador",
                                    Some(IconId::Folder),
                                    ActionRole::Ghost,
                                    true,
                                )
                                .clicked()
                                {
                                    let _ = reveal_in_explorer(&item.path);
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Mover a Cuarentena",
                                    Some(IconId::Quarantine),
                                    ActionRole::Move,
                                    true,
                                )
                                .clicked()
                                {
                                    if let Ok(vault) = QuarantineVault::new(None) {
                                        let (ok, msg, rec_opt) = vault.quarantine_path(
                                            &item.path,
                                            "Mapa:Pesado",
                                            false,
                                            false,
                                        );
                                        self.status_banner = msg;
                                        if ok {
                                            moved_to_subtract.push(item.path.clone());
                                            self.quarantine_loaded = false;
                                            if let Some(rec) = rec_opt {
                                                fx_ids.push(rec.item_id);
                                            }
                                        }
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                        self.preview.ui(ui, pal);
                    });
                });
                if !fx_ids.is_empty() {
                    let count = fx_ids.len();
                    self.record_quarantine_fx(
                        format!("{count} archivo(s) pesado(s) en Cuarentena"),
                        fx_ids,
                    );
                    self.audit_dirty = true;
                }
            }
        }

        if !moved_to_subtract.is_empty() {
            subtract_moved_from_tree(&mut rep, &moved_to_subtract);
        }
        self.tree_report = Some(rep);
    }

    fn ui_orphans(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let busy = self.is_busy();
        let any_sel = self.orphan_selected.iter().any(|&v| v);
        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Enviar a Cuarentena",
                Some(IconId::Quarantine),
                ActionRole::Move,
                !busy && any_sel,
            )
            .clicked()
            {
                let chosen: Vec<OrphanCandidate> = self
                    .orphans
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.orphan_selected.get(*i).copied().unwrap_or(false))
                    .map(|(_, c)| c.clone())
                    .collect();
                self.start_task("Moviendo residuos a Cuarentena...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let (msg, moved_ids) = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let before_ids = snapshot_quarantine_ids(&vault);
                            let res = quarantine_orphans(&chosen, &vault, Some(&flag), None);
                            let moved_ids = collect_new_quarantine_ids(&vault, &before_ids);
                            log_audit_action(
                                "Depuracion",
                                "quarantine_orphans",
                                &format!(
                                    "{} residuos asegurados ({})",
                                    res.moved,
                                    format_bytes(res.freed_bytes)
                                ),
                                res.freed_bytes,
                            );
                            (
                                format!(
                                    "Residuos asegurados en Cuarentena: {} ({}), {} omitidos.",
                                    res.moved,
                                    format_bytes(res.freed_bytes),
                                    res.skipped
                                ),
                                moved_ids,
                            )
                        }
                        Err(e) => (format!("Error en Cuarentena: {e}"), Vec::new()),
                    };
                    let _ = tx.send(StorageBgMsg::OrphansQuarantined { msg, moved_ids });
                });
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Perfil + AppData",
                None,
                ActionRole::Ghost,
                !busy,
            )
            .clicked()
            {
                self.orphan_custom_root = None;
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Elegir Carpeta...",
                Some(IconId::Folder),
                ActionRole::Ghost,
                !busy,
            )
            .clicked()
            {
                if let Some(p) = pick_folder_dialog("Seleccionar carpeta para Residuos", None) {
                    self.orphan_custom_root = Some(p);
                }
            }
            ui.label("Inactivos dias:");
            ui.add(egui::DragValue::new(&mut self.orphan_stale_days).range(7..=365));
        });
        ui.add_space(6.0);

        let trash_tid = icons.get(ctx, IconId::Quarantine, IconTint::Muted, pal);
        let mut quick_quarantine_idx: Option<usize> = None;
        ui.columns(2, |cols| {
            let rows: Vec<TableRow> = self
                .orphans
                .iter()
                .enumerate()
                .map(|(idx, item)| {
                    let checked = self.orphan_selected.get(idx).copied().unwrap_or(false);
                    let col = match item.confidence.as_str() {
                        "SEGURO" => pal.tag_ok,
                        "EN_USO" => pal.tag_risk,
                        _ => pal.tag_warn,
                    };
                    let mut path_cell = TableCell::mono(item.path.display().to_string())
                        .with_tooltip(item.path.display().to_string());
                    if item.confidence != "EN_USO" {
                        path_cell = path_cell.with_trash_icon(trash_tid);
                    }
                    TableRow {
                        id: idx,
                        cells: vec![
                            TableCell::checkbox(checked, ""),
                            TableCell::text(&item.kind).with_color(pal.text_secondary),
                            TableCell::mono(&item.confidence)
                                .with_color(col)
                                .with_bold(),
                            TableCell::mono(format_bytes(item.size_bytes)),
                            path_cell,
                        ],
                    }
                })
                .collect();

            let out = draw_data_table(
                &mut cols[0],
                "storage_orphans_table",
                pal,
                ORPHAN_COLUMNS,
                &rows,
                &mut self.orphan_table,
                240.0,
                None,
                "Sin residuos detectados todavia.",
                |menu_ui, row_id| {
                    if let Some(it) = self.orphans.get(row_id) {
                        if menu_ui.button("Ver en Explorador").clicked() {
                            let _ = reveal_in_explorer(&it.path);
                            menu_ui.close_menu();
                        }
                        if it.confidence != "EN_USO"
                            && menu_ui.button("Enviar a Cuarentena").clicked()
                        {
                            quick_quarantine_idx = Some(row_id);
                            menu_ui.close_menu();
                        }
                    }
                },
            );
            if let Some(row_id) = out.trash_clicked_row {
                quick_quarantine_idx = Some(row_id);
            } else if let Some(row_id) = out.toggled_checkbox_row {
                if let Some(it) = self.orphans.get(row_id) {
                    if it.confidence != "EN_USO" {
                        if let Some(slot) = self.orphan_selected.get_mut(row_id) {
                            *slot = !*slot;
                        }
                    }
                }
            } else if let Some(row_id) = out.clicked_row {
                if let Some(it) = self.orphans.get(row_id) {
                    self.preview.set_path(ctx, Some(it.path.clone()));
                }
            }

            self.preview.ui(&mut cols[1], pal);
        });

        if let Some(idx) = quick_quarantine_idx {
            if let Some(it) = self.orphans.get(idx).cloned() {
                if it.confidence != "EN_USO" {
                    if let Ok(vault) = QuarantineVault::new(None) {
                        let (ok, msg, rec_opt) = vault.quarantine_path(
                            &it.path,
                            &format!("Huerfano:{}", it.kind),
                            false,
                            false,
                        );
                        self.status_banner = msg;
                        if ok {
                            self.orphans.remove(idx);
                            if idx < self.orphan_selected.len() {
                                self.orphan_selected.remove(idx);
                            }
                            self.quarantine_loaded = false;
                            self.audit_dirty = true;
                            if let Some(rec) = rec_opt {
                                self.record_quarantine_fx(
                                    "Residuo movido a Cuarentena".to_string(),
                                    vec![rec.item_id],
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn ui_onedrive(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        let any_sel = self.onedrive_selected.iter().any(|&v| v);

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Liberar Espacio Local (+U -P)",
                Some(IconId::Storage),
                ActionRole::Move,
                !busy && any_sel,
            )
            .clicked()
            {
                let mut chosen = Vec::new();
                let mut kept = Vec::new();
                for (idx, item) in self.onedrive_items.iter().enumerate() {
                    if self.onedrive_selected.get(idx).copied().unwrap_or(false) {
                        chosen.push(item.clone());
                    } else {
                        kept.push(item.clone());
                    }
                }
                self.start_task("Deshidratando archivos OneDrive (+U -P)...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let cb = |pct: u8, msg: &str| {
                        let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                    };
                    let rep = dehydrate_local_onedrive_files(&chosen, Some(&flag), Some(&cb));
                    log_audit_action(
                        "OneDrive",
                        "dehydrate_onedrive",
                        &format!(
                            "{} archivos solo en nube ({})",
                            rep.dehydrated,
                            format_bytes(rep.freed_bytes)
                        ),
                        rep.freed_bytes,
                    );
                    let _ = tx.send(StorageBgMsg::OneDriveDehydrated {
                        msg: format!(
                            "OneDrive Files On-Demand: {} convertidos a 'Solo en linea' ({}), {} omitidos.",
                            rep.dehydrated,
                            format_bytes(rep.freed_bytes),
                            rep.skipped
                        ),
                        remaining: kept,
                    });
                });
            }
            ui.label("Min MB:");
            ui.add(egui::DragValue::new(&mut self.onedrive_min_mb).range(1.0..=50_000.0));
            ui.label("Dias sin uso:");
            ui.add(egui::DragValue::new(&mut self.onedrive_days).range(1..=365));
            ui.checkbox(&mut self.onedrive_protect_git, "Proteger .git / .venv");
        });
        ui.add_space(6.0);

        let rows: Vec<TableRow> = self
            .onedrive_items
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let checked = self.onedrive_selected.get(idx).copied().unwrap_or(false);
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::checkbox(checked, ""),
                        TableCell::text(&item.name).with_tooltip(&item.location),
                        TableCell::text(&item.reason).with_color(pal.text_secondary),
                        TableCell::mono(format_bytes(item.size_bytes)),
                        TableCell::mono(&item.location)
                            .with_color(pal.text_muted)
                            .with_tooltip(&item.location),
                    ],
                }
            })
            .collect();

        let out = draw_data_table(
            ui,
            "storage_onedrive_table",
            pal,
            ONEDRIVE_COLUMNS,
            &rows,
            &mut self.onedrive_table,
            240.0,
            None,
            "Pulsa 'Escanear OneDrive' para listar archivos pesados hidratados.",
            |menu_ui, row_id| {
                if let Some(it) = self.onedrive_items.get(row_id) {
                    if menu_ui.button("Ver en Explorador").clicked() {
                        let _ = reveal_in_explorer(&it.local_path);
                        menu_ui.close_menu();
                    }
                }
            },
        );
        if let Some(row_id) = out.toggled_checkbox_row {
            if let Some(slot) = self.onedrive_selected.get_mut(row_id) {
                *slot = !*slot;
            }
        }
    }

    fn ui_quarantine(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        if !self.quarantine_loaded {
            self.reload_quarantine_ro();
        }
        let total_bytes: u64 = self.quarantine_items.iter().map(|r| r.size_bytes).sum();
        let needle = self.quarantine_filter.trim().to_ascii_lowercase();
        let filtered_indices: Vec<usize> = self
            .quarantine_items
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                needle.is_empty()
                    || r.original_path.to_ascii_lowercase().contains(&needle)
                    || r.category.to_ascii_lowercase().contains(&needle)
            })
            .map(|(i, _)| i)
            .collect();

        let selected_rec = self
            .quarantine_table
            .selected_row
            .and_then(|id| self.quarantine_items.get(id).cloned());

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Restaurar Seleccionado",
                Some(IconId::Check),
                ActionRole::Restore,
                selected_rec.is_some(),
            )
            .clicked()
            {
                if let Some(ref rec) = selected_rec {
                    if let Ok(vault) = QuarantineVault::new(None) {
                        let (_, msg) = vault.restore_item(&rec.item_id);
                        self.status_banner = msg;
                        self.reload_quarantine_ro();
                    }
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Purgar Basura >30d",
                None,
                ActionRole::Ghost,
                !self.quarantine_items.is_empty(),
            )
            .clicked()
            {
                if let Ok(vault) = QuarantineVault::new(None) {
                    let (purged, freed) = vault.purge_expired_items(30, true);
                    self.status_banner = format!(
                        "Purga >30d: {purged} lotes antiguos eliminados ({}).",
                        format_bytes(freed)
                    );
                    self.reload_quarantine_ro();
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Vaciar Boveda",
                Some(IconId::Close),
                ActionRole::Risk,
                !self.quarantine_items.is_empty(),
            )
            .clicked()
            {
                self.confirm_modal = Some(ConfirmAction::EmptyQuarantineVault {
                    count: self.quarantine_items.len(),
                    total_bytes,
                });
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.quarantine_filter)
                    .desired_width(200.0)
                    .hint_text("Buscar en Cuarentena..."),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} elementos | {} en boveda",
                    self.quarantine_items.len(),
                    format_bytes(total_bytes)
                ))
                .font(FontId::monospace(11.0))
                .color(pal.text_secondary),
            );
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            let rows: Vec<TableRow> = filtered_indices
                .iter()
                .map(|&idx| {
                    let rec = &self.quarantine_items[idx];
                    TableRow {
                        id: idx,
                        cells: vec![
                            TableCell::mono(&rec.quarantined_at).with_color(pal.text_muted),
                            TableCell::text(&rec.category).with_color(pal.text_secondary),
                            TableCell::mono(format_bytes(rec.size_bytes)),
                            TableCell::mono(&rec.original_path).with_tooltip(&rec.original_path),
                        ],
                    }
                })
                .collect();

            let mut restore_id: Option<String> = None;
            let mut delete_rec: Option<QuarantineRecord> = None;
            let out = draw_data_table(
                &mut cols[0],
                "storage_quarantine_table",
                pal,
                QUARANTINE_COLUMNS,
                &rows,
                &mut self.quarantine_table,
                240.0,
                None,
                "Boveda de Cuarentena vacia.",
                |menu_ui, row_id| {
                    if let Some(rec) = self.quarantine_items.get(row_id).cloned() {
                        if menu_ui.button("Restaurar al origen").clicked() {
                            restore_id = Some(rec.item_id.clone());
                            menu_ui.close_menu();
                        }
                        if menu_ui.button("Eliminar definitivamente...").clicked() {
                            delete_rec = Some(rec);
                            menu_ui.close_menu();
                        }
                    }
                },
            );
            if let Some(row_id) = out.clicked_row {
                if let Some(rec) = self.quarantine_items.get(row_id) {
                    self.preview
                        .set_path(ctx, Some(PathBuf::from(&rec.vault_path)));
                }
            }
            if let Some(id) = restore_id {
                if let Ok(vault) = QuarantineVault::new(None) {
                    let (_, msg) = vault.restore_item(&id);
                    self.status_banner = msg;
                    self.reload_quarantine_ro();
                }
            }
            if let Some(rec) = delete_rec {
                self.confirm_modal = Some(ConfirmAction::DeleteQuarantineItem {
                    item_id: rec.item_id,
                    name: rec.original_path,
                });
            }

            self.preview.ui(&mut cols[1], pal);
        });
    }

    fn draw_confirm_modal(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let Some(action) = self.confirm_modal.clone() else {
            return;
        };
        let mut close = false;
        egui::Window::new("Confirmar eliminacion definitiva")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let desc = match &action {
                    ConfirmAction::DeleteQuarantineItem { name, .. } => {
                        format!("Se eliminara de forma permanente el respaldo en Cuarentena:\n{name}")
                    }
                    ConfirmAction::EmptyQuarantineVault { count, total_bytes } => {
                        format!(
                            "Se eliminaran definitivamente los {count} elementos de Cuarentena ({}). Esta accion no se puede deshacer.",
                            format_bytes(*total_bytes)
                        )
                    }
                };
                ui.label(egui::RichText::new(desc).color(pal.text_primary));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Eliminar definitivamente")
                                    .color(pal.tag_risk),
                            )
                            .fill(pal.tag_risk_bg)
                            .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                            .rounding(Rounding::ZERO),
                        )
                        .clicked()
                    {
                        if let Ok(vault) = QuarantineVault::new(None) {
                            match &action {
                                ConfirmAction::DeleteQuarantineItem { item_id, .. } => {
                                    let (_, msg) = vault.delete_item(item_id);
                                    self.status_banner = msg;
                                }
                                ConfirmAction::EmptyQuarantineVault { .. } => {
                                    let (cnt, freed) = vault.empty_vault();
                                    self.status_banner = format!(
                                        "Boveda vaciada: {cnt} elementos eliminados ({}).",
                                        format_bytes(freed)
                                    );
                                }
                            }
                            self.reload_quarantine_ro();
                        }
                        close = true;
                    }
                    if ui.button("Cancelar").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.confirm_modal = None;
        }
    }
}

fn log_audit_action(actor: &str, action: &str, detail: &str, freed_bytes: u64) {
    if let Ok(policy) = SREPolicyEngine::new(None) {
        let freed_mb = freed_bytes as f64 / (1024.0 * 1024.0);
        let _ = policy.record_audit_event(actor, action, detail, freed_mb);
    }
}
