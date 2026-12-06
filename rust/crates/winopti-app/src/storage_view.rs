//! Vista integral de Almacenamiento M2 homologada con DataTables, iconos SVG y boveda Cuarentena.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use egui::{Align, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_core::safety_guard::{PreOpBackupManager, QuarantineRecord, QuarantineVault};
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_core::task_control::{TaskControl, TaskProgress};
use winopti_storage::duplicate_finder::{
    deduplicate_group_via_hardlink, find_duplicates, quarantine_duplicates_plan,
    select_duplicates_by_rule, AutoCleanRule, DuplicateGroup, DuplicateResults, HashCache,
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
use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId, IconTint};
use crate::preview::FilePreviewState;
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::task_queue::{Progress, TaskMessage, ViewTasks};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::{format_bytes, TreemapState};
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, icon_button, trodai_button, ActionRole,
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

/// Todo lo que escribe en la Boveda (mover, restaurar, borrar) va en esta fila, uno a la vez.
const VAULT_LANE: Option<&str> = Some("boveda");
/// Dias que un lote `Basura:*` pasa en la Boveda antes de la purga automatica (igual que v0.6.10).
pub const VAULT_RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone)]
enum ConfirmAction {
    /// Borrado definitivo de elementos elegidos de la Boveda.
    DeleteQuarantineItems {
        ids: Vec<String>,
        first_name: String,
        total_bytes: u64,
    },
    EmptyQuarantineVault {
        count: usize,
        total_bytes: u64,
    },
    /// Resumen previo a Autolimpiar duplicados (regla del incidente del 17/11).
    AutoCleanDuplicates {
        plan: Vec<(usize, PathBuf, Vec<PathBuf>)>,
        copies: usize,
        bytes: u64,
        folders: usize,
        protected: usize,
    },
}

impl TaskMessage for StorageBgMsg {
    fn progress(&self) -> Option<Progress> {
        match self {
            StorageBgMsg::Progress(_, p) => Some(Progress {
                pct: Some(p.percent),
                detail: p.message.clone(),
            }),
            _ => None,
        }
    }
}

enum StorageBgMsg {
    /// Avance de la tarea `key`.
    Progress(String, TaskProgress),
    JunkScanned(Vec<JunkTarget>),
    JunkCleaned {
        updated: Vec<JunkTarget>,
        msg: String,
        moved_ids: Vec<String>,
    },
    DupsScanned(DuplicateResults),
    DupsActionDone {
        msg: String,
        moved_ids: Vec<String>,
        /// Copias que ya no estan en su lugar: se quitan de los grupos.
        moved_paths: Vec<PathBuf>,
        /// Grupos resueltos por completo (hardlink sin omitidos).
        resolved_digests: Vec<String>,
    },
    TreeAnalyzed(StorageHierarchyReport),
    OrphansScanned(Vec<OrphanCandidate>),
    OrphansQuarantined {
        msg: String,
        moved_ids: Vec<String>,
        moved_paths: Vec<PathBuf>,
    },
    OneDriveScanned {
        roots: Vec<OneDriveRoot>,
        items: Vec<OneDriveCandidate>,
    },
    OneDriveDehydrated {
        msg: String,
        remaining: Vec<OneDriveCandidate>,
    },
    /// Cuarentena instantanea (caneca, Supr o menu) desde el Mapa de Disco.
    QuickMoved {
        label: String,
        msg: String,
        moved_ids: Vec<String>,
        moved_paths: Vec<PathBuf>,
    },
    /// Restaurar, borrar, vaciar o purgar la Boveda.
    VaultChanged {
        msg: String,
    },
}

const JUNK_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("CATEGORÍA", 145.0, CellAlign::Left).min_width(92.0),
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
    TableColumn::new("EXTENSIÓN", 96.0, CellAlign::Left).min_width(68.0),
    TableColumn::new("CATEGORÍA", 120.0, CellAlign::Left).min_width(82.0),
    TableColumn::new("ARCHIVOS", 82.0, CellAlign::Right).min_width(60.0),
    TableColumn::new("PESO TOTAL", 105.0, CellAlign::Right).min_width(74.0),
];

const TOP100_COLUMNS: &[TableColumn] = &[
    TableColumn::new("TAMAÑO", 98.0, CellAlign::Right).min_width(72.0),
    TableColumn::new("ARCHIVO", 180.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("RUTA COMPLETA", 310.0, CellAlign::Left).min_width(140.0),
];

const ORPHAN_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("TIPO", 112.0, CellAlign::Left).min_width(78.0),
    TableColumn::new("ESTADO", 94.0, CellAlign::Center).min_width(70.0),
    TableColumn::new("TAMAÑO", 92.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("RUTA DETECTADA", 260.0, CellAlign::Left).min_width(130.0),
];

const ONEDRIVE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEL", 46.0, CellAlign::Center)
        .min_width(42.0)
        .unsortable(),
    TableColumn::new("ARCHIVO", 210.0, CellAlign::Left).min_width(110.0),
    TableColumn::new("MOTIVO", 180.0, CellAlign::Left).min_width(100.0),
    TableColumn::new("TAMAÑO", 98.0, CellAlign::Right).min_width(70.0),
    TableColumn::new("UBICACIÓN EN ONEDRIVE", 360.0, CellAlign::Left).min_width(150.0),
];

const QUARANTINE_COLUMNS: &[TableColumn] = &[
    TableColumn::new("FECHA", 136.0, CellAlign::Left).min_width(96.0),
    TableColumn::new("CATEGORÍA", 132.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("TAMAÑO", 92.0, CellAlign::Right).min_width(68.0),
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
    tasks: ViewTasks<StorageBgMsg>,
    /// Ultimo avance de cada tarea en marcha (por clave).
    progress: HashMap<String, TaskProgress>,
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
    map_panel: crate::folder_panel::FolderPanelState,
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

/// Rutas que ya no estan en su lugar (se movieron): se quitan de los listados sin reescanear.
fn moved_away<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| !p.exists()).cloned().collect()
}

/// Clave para comparar rutas: sin `\\?\`, con barras de Windows y sin mayusculas.
fn path_key(p: &Path) -> String {
    let raw = p.to_string_lossy();
    raw.strip_prefix(r"\\?\")
        .unwrap_or(&raw)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Etiqueta corta y estable para la clave de una tarea (evita repetir la misma peticion).
fn short_tag<T: Hash>(items: &[T]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    items.hash(&mut h);
    format!("{}-{:x}", items.len(), h.finish())
}

fn paths_tag<'a>(paths: impl IntoIterator<Item = &'a Path>) -> String {
    let keys: Vec<String> = paths.into_iter().map(path_key).collect();
    short_tag(&keys)
}

/// Envia el avance de la tarea `key` a la vista.
fn progress_cb<'a>(tx: &'a mpsc::Sender<StorageBgMsg>, key: &'a str) -> impl Fn(u8, &str) + 'a {
    move |pct: u8, msg: &str| {
        let _ = tx.send(StorageBgMsg::Progress(
            key.to_string(),
            TaskProgress::new(pct, msg),
        ));
    }
}

/// Avance de un lote (hecho, total) entre 5 % y 98 %.
fn batch_pct(done: usize, total: usize) -> u8 {
    (5 + (done * 93) / total.max(1)).min(98) as u8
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
            tasks: ViewTasks::new("Almacenamiento"),
            progress: HashMap::new(),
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
            map_panel: Default::default(),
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
    pub fn take_pending_toast(&mut self) -> Option<(String, Vec<String>)> {
        self.pending_toast.take()
    }

    /// "Deshacer" del aviso: restaura en segundo plano lo que se acaba de mover.
    pub fn undo_quarantine(&mut self, ids: Vec<String>) {
        self.spawn_vault_restore(ids);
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
        let mut fx: Vec<(String, Vec<String>)> = Vec::new();
        for msg in self.tasks.drain() {
            match msg {
                StorageBgMsg::Progress(key, p) => {
                    self.progress.insert(key, p);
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
                    self.junk_table.clear_selection();
                }
                StorageBgMsg::JunkCleaned {
                    updated,
                    msg,
                    moved_ids,
                } => {
                    self.junk_targets = updated;
                    self.junk_selected = vec![false; self.junk_targets.len()];
                    self.junk_table.clear_selection();
                    self.status_banner = msg;
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
                    if !moved_ids.is_empty() {
                        fx.push((
                            format!("{} lote(s) de temporales en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                }
                StorageBgMsg::DupsScanned(res) => {
                    let g_cnt = res.groups.len();
                    let prot_c = res.protected_dirs;
                    self.status_banner = format!(
                        "Duplicados listos: {g_cnt} grupos detectados ({prot_c} carpetas de programas protegidas)."
                    );
                    self.dup_results = res;
                    self.reset_dup_selection();
                }
                StorageBgMsg::DupsActionDone {
                    msg,
                    moved_ids,
                    moved_paths,
                    resolved_digests,
                } => {
                    self.status_banner = msg;
                    self.drop_resolved_dup_groups(&resolved_digests);
                    self.remove_moved_from_lists(&moved_paths);
                    self.audit_dirty = true;
                    if !moved_ids.is_empty() {
                        self.quarantine_loaded = false;
                        fx.push((
                            format!("{} copia(s) duplicada(s) en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                }
                StorageBgMsg::TreeAnalyzed(rep) => {
                    self.status_banner = format!(
                        "Mapa completo: {} en {} archivos.",
                        format_bytes(rep.root_node.size_bytes),
                        rep.root_node.file_count
                    );
                    self.tree_report = Some(rep);
                    self.treemap_state.reset();
                    self.map_panel.reset();
                    self.tree_selected_format = None;
                    self.format_table.clear_selection();
                    self.top100_table.clear_selection();
                }
                StorageBgMsg::OrphansScanned(items) => {
                    self.orphan_selected = items.iter().map(|c| c.confidence == "SEGURO").collect();
                    self.status_banner =
                        format!("Residuos detectados: {} candidatos.", items.len());
                    self.orphans = items;
                    self.orphan_table.clear_selection();
                }
                StorageBgMsg::OrphansQuarantined {
                    msg,
                    moved_ids,
                    moved_paths,
                } => {
                    self.status_banner = msg;
                    self.remove_moved_from_lists(&moved_paths);
                    if !moved_ids.is_empty() {
                        self.quarantine_loaded = false;
                        self.audit_dirty = true;
                        fx.push((
                            format!("{} residuo(s) en Cuarentena", moved_ids.len()),
                            moved_ids,
                        ));
                    }
                }
                StorageBgMsg::OneDriveScanned { roots, items } => {
                    self.onedrive_roots = roots;
                    self.onedrive_selected = vec![true; items.len()];
                    let total: u64 = items.iter().map(|i| i.size_bytes).sum();
                    self.status_banner = format!(
                        "OneDrive Local: {} raíz(ces), {} archivos hidratados ({}).",
                        self.onedrive_roots.len(),
                        items.len(),
                        format_bytes(total)
                    );
                    self.onedrive_items = items;
                    self.onedrive_table.clear_selection();
                }
                StorageBgMsg::OneDriveDehydrated { msg, remaining } => {
                    self.status_banner = msg;
                    self.onedrive_items = remaining;
                    self.onedrive_selected = vec![false; self.onedrive_items.len()];
                    self.onedrive_table.clear_selection();
                    self.audit_dirty = true;
                }
                StorageBgMsg::QuickMoved {
                    label,
                    msg,
                    moved_ids,
                    moved_paths,
                } => {
                    self.status_banner = msg;
                    self.remove_moved_from_lists(&moved_paths);
                    if !moved_ids.is_empty() {
                        self.quarantine_loaded = false;
                        self.audit_dirty = true;
                        fx.push((label, moved_ids));
                    }
                }
                StorageBgMsg::VaultChanged { msg } => {
                    self.status_banner = msg;
                    self.audit_dirty = true;
                    self.invalidate_quarantine_cache();
                }
            }
        }
        // El avance de una tarea que ya termino (o fallo) no se sigue mostrando.
        self.progress.retain(|key, _| self.tasks.has(key));
        let merged = match fx.len() {
            0 => None,
            1 => fx.pop(),
            _ => {
                let ids: Vec<String> = fx.into_iter().flat_map(|(_, ids)| ids).collect();
                Some((format!("{} elemento(s) en Cuarentena", ids.len()), ids))
            }
        };
        if let Some((label, ids)) = merged {
            self.record_quarantine_fx(label, ids);
        }
    }

    /// Quita de los listados lo que ya se movio (sin volver a escanear, como desde v0.5.9).
    fn remove_moved_from_lists(&mut self, moved: &[PathBuf]) {
        if moved.is_empty() {
            return;
        }
        let keys: HashSet<String> = moved.iter().map(|p| path_key(p)).collect();
        self.map_panel.forget_moved(moved);
        if let Some(rep) = self.tree_report.as_mut() {
            let before = rep.heaviest_files.len();
            subtract_moved_from_tree(rep, moved);
            if rep.heaviest_files.len() != before {
                self.top100_table.clear_selection();
            }
        }
        // Residuos, con sus casillas en paralelo.
        if self
            .orphans
            .iter()
            .any(|o| keys.contains(&path_key(&o.path)))
        {
            let old = std::mem::take(&mut self.orphans);
            let old_sel = std::mem::take(&mut self.orphan_selected);
            for (i, o) in old.into_iter().enumerate() {
                if !keys.contains(&path_key(&o.path)) {
                    self.orphan_selected
                        .push(old_sel.get(i).copied().unwrap_or(false));
                    self.orphans.push(o);
                }
            }
            self.orphan_table.clear_selection();
        }
        // Duplicados: un grupo con menos de dos copias ya no es duplicado.
        let mut groups_changed = false;
        for g in &mut self.dup_results.groups {
            let n = g.paths.len();
            g.paths.retain(|p| !keys.contains(&path_key(p)));
            if g.paths.len() != n {
                groups_changed = true;
                g.wasted_bytes = g
                    .size_bytes
                    .saturating_mul(g.paths.len().saturating_sub(1) as u64);
            }
        }
        if groups_changed {
            self.dup_results.groups.retain(|g| g.paths.len() >= 2);
            self.reset_dup_selection();
        }
    }

    fn drop_resolved_dup_groups(&mut self, digests: &[String]) {
        if digests.is_empty() {
            return;
        }
        let before = self.dup_results.groups.len();
        self.dup_results
            .groups
            .retain(|g| !digests.contains(&g.digest));
        if self.dup_results.groups.len() != before {
            self.reset_dup_selection();
        }
    }

    /// Tras cambiar la lista de grupos: primer grupo elegido y su primera copia como "Conservar".
    fn reset_dup_selection(&mut self) {
        self.dup_selected_group = if self.dup_results.groups.is_empty() {
            None
        } else {
            Some(0)
        };
        self.dup_table.select_only(self.dup_selected_group);
        self.dup_keep_path = self
            .dup_results
            .groups
            .first()
            .and_then(|g| g.paths.first().cloned());
    }

    fn dup_actions_pending(&self) -> bool {
        self.tasks.has_prefix("dup-auto")
            || self.tasks.has_prefix("dup-grupo")
            || self.tasks.has_prefix("dup-hardlink")
    }

    fn reload_quarantine_ro(&mut self) {
        let vault = QuarantineVault::open_readonly(None);
        self.quarantine_items = vault.list_items();
        self.quarantine_loaded = true;
        self.quarantine_table.clear_selection();
    }

    /// Encola una tarea de esta vista (hasta 3 a la vez en toda la app). `false` si ya estaba.
    fn start_task<F>(
        &mut self,
        key: &str,
        title: &str,
        lane: Option<&'static str>,
        disk_heavy: bool,
        f: F,
    ) -> bool
    where
        F: FnOnce(TaskControl, mpsc::Sender<StorageBgMsg>) + Send + 'static,
    {
        self.tasks
            .spawn_ctrl(key, title, lane, disk_heavy, TaskControl::new(), f)
    }

    /// Plan de Autolimpiar (solo grupos sin proteccion), sobre todos o solo los elegidos.
    fn autoclean_plan(&self, scope: &[usize]) -> Vec<(usize, PathBuf, Vec<PathBuf>)> {
        let mut plan = select_duplicates_by_rule(&self.dup_results.groups, self.dup_rule);
        if !scope.is_empty() {
            plan.retain(|(g, _, _)| scope.contains(g));
        }
        plan
    }

    /// Resumen y confirmacion antes de mover nada (regla del incidente del 17/11).
    fn request_autoclean(&mut self, scope: &[usize]) {
        let plan = self.autoclean_plan(scope);
        if plan.is_empty() {
            self.status_banner =
                "No hay copias que se puedan mover sin riesgo en esa selección.".to_string();
            return;
        }
        let groups = &self.dup_results.groups;
        let copies: usize = plan.iter().map(|(_, _, r)| r.len()).sum();
        let bytes: u64 = plan
            .iter()
            .map(|(g, _, r)| {
                groups
                    .get(*g)
                    .map(|x| x.size_bytes)
                    .unwrap_or(0)
                    .saturating_mul(r.len() as u64)
            })
            .sum();
        let folders: HashSet<String> = plan
            .iter()
            .flat_map(|(_, _, r)| r.iter())
            .filter_map(|p| p.parent())
            .map(path_key)
            .collect();
        let protected = groups
            .iter()
            .enumerate()
            .filter(|(i, g)| {
                (scope.is_empty() || scope.contains(i)) && !g.protected_reason.is_empty()
            })
            .count();
        self.confirm_modal = Some(ConfirmAction::AutoCleanDuplicates {
            plan,
            copies,
            bytes,
            folders: folders.len(),
            protected,
        });
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
        animate: bool,
    ) {
        let (primary_lbl, primary_ico) = match self.sub_tab {
            StorageSubTab::Temporales => ("Analizar Temporales", IconId::Storage),
            StorageSubTab::Duplicados => ("Buscar Duplicados", IconId::Storage),
            StorageSubTab::MapaArbol => ("Analizar Espacio", IconId::Storage),
            StorageSubTab::Residuos => ("Detectar Residuos", IconId::Storage),
            StorageSubTab::OneDrive => ("Escanear OneDrive", IconId::Storage),
            StorageSubTab::Cuarentena => ("Actualizar Bóveda", IconId::Quarantine),
        };
        // Cada herramienta espera a que termine su propio analisis o su propia limpieza.
        let primary_free = match self.sub_tab {
            StorageSubTab::Temporales => {
                !self.tasks.has("temp-escaneo") && !self.tasks.has("temp-limpiar")
            }
            StorageSubTab::Duplicados => {
                !self.tasks.has("dup-escaneo") && !self.dup_actions_pending()
            }
            StorageSubTab::MapaArbol => !self.tasks.has("mapa-escaneo"),
            StorageSubTab::Residuos => {
                !self.tasks.has("res-escaneo") && !self.tasks.has_prefix("res-mover")
            }
            StorageSubTab::OneDrive => {
                !self.tasks.has("od-escaneo") && !self.tasks.has("od-liberar")
            }
            StorageSubTab::Cuarentena => true,
        };

        let mut trigger_primary = false;
        draw_view_header(
            ui,
            pal,
            "Limpieza y Almacenamiento Inteligente",
            "Temporales por lotes NTFS, duplicados BLAKE3, Treemap jerárquico, residuos, OneDrive y Cuarentena 30d.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    primary_lbl,
                    Some(primary_ico),
                    ActionRole::Primary,
                    primary_free,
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
            "Qué mejora esta vista (Almacenamiento y Cuarentena)",
            &[
                "Toda limpieza mueve primero a Cuarentena reversible (expira en 30 días) con hashes SHA-256 verificados.",
                "Duplicados BLAKE3 protege carpetas de programas/entornos y permite crear hardlinks NTFS en un clic.",
                "OneDrive Local convierte archivos antiguos en 'Solo en línea' (+U -P) sin borrarlos de la nube.",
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

        draw_summary_bar(
            ui,
            pal,
            TagTone::Neutral,
            &self.status_banner,
            None,
            "Almacenamiento",
        );
        self.ui_task_list(ui, icons, pal);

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
        // Visor de PDF / imagen en grande que se abre desde el panel de vista previa.
        self.preview.window_ui(ctx, pal);
    }

    /// Tareas de esta vista: avance de las que corren y puesto de las que esperan en la cola.
    fn ui_task_list(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let entries = self.tasks.entries();
        if entries.is_empty() {
            return;
        }
        let mut cancel_key: Option<String> = None;
        egui::Frame::none()
            .fill(pal.bg_glass_elevated)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .rounding(Rounding::ZERO)
            .show(ui, |ui| {
                for (i, t) in entries.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(4.0);
                    }
                    let p = self.progress.get(&t.key);
                    ui.horizontal(|ui| {
                        let text = if t.running {
                            ui.spinner();
                            match p {
                                Some(p) => format!("{} % | {}", p.percent, p.message),
                                None => t.label.clone(),
                            }
                        } else {
                            format!("En cola ({}): {}", t.queue_pos.unwrap_or(1), t.label)
                        };
                        ui.label(
                            egui::RichText::new(text)
                                .font(FontId::monospace(11.0))
                                .color(if t.running {
                                    pal.text_primary
                                } else {
                                    pal.text_secondary
                                }),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (lbl, role) = if t.running {
                                ("Cancelar tarea", ActionRole::Risk)
                            } else {
                                ("Quitar de la cola", ActionRole::Ghost)
                            };
                            if trodai_button(ui, icons, pal, lbl, Some(IconId::Close), role, true)
                                .clicked()
                            {
                                cancel_key = Some(t.key.clone());
                            }
                        });
                    });
                    if t.running {
                        // Porcentaje real del motor o, si aun no informa, un tramo que se mueve.
                        // Si la cifra no cambia en una etapa larga, un tramo tenue recorre lo que
                        // falta.
                        crate::widgets::task_progress_bar(ui, pal, p.map(|p| p.percent), t.stalled);
                    }
                }
            });
        ui.add_space(6.0);
        if let Some(key) = cancel_key {
            let running = entries.iter().any(|t| t.key == key && t.running);
            if self.tasks.cancel(&key) {
                self.status_banner = if running {
                    "Cancelando operación de forma segura...".to_string()
                } else {
                    "Tarea quitada de la cola.".to_string()
                };
            }
        }
    }

    fn spawn_scan_junk(&mut self) {
        self.start_task(
            "temp-escaneo",
            "Analizando temporales...",
            None,
            true,
            |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "temp-escaneo");
                let targets = scan_junk_targets(None, Some(&flag), Some(&cb));
                let _ = tx.send(StorageBgMsg::JunkScanned(targets));
            },
        );
    }

    fn spawn_scan_dups(&mut self) {
        let root = self.dup_root.clone();
        let min_bytes = self.dup_min_kb.saturating_mul(1024);
        let prot = self.dup_protect_programs;
        self.start_task(
            "dup-escaneo",
            "Buscando duplicados BLAKE3...",
            None,
            true,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "dup-escaneo");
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
            },
        );
    }

    fn spawn_scan_tree(&mut self) {
        let root = self.tree_root.clone();
        self.start_task(
            "mapa-escaneo",
            "Construyendo mapa jerárquico...",
            None,
            true,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "mapa-escaneo");
                let rep = analyze_storage_hierarchy(&root, 4, 80, 60, Some(&flag), Some(&cb));
                let _ = tx.send(StorageBgMsg::TreeAnalyzed(rep));
            },
        );
    }

    fn spawn_scan_orphans(&mut self) {
        let custom = self.orphan_custom_root.clone().map(|p| vec![p]);
        let days = self.orphan_stale_days;
        self.start_task(
            "res-escaneo",
            "Buscando residuos y entornos inactivos...",
            None,
            true,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "res-escaneo");
                let items = scan_orphan_artifacts(custom.as_deref(), days, Some(&flag), Some(&cb));
                let _ = tx.send(StorageBgMsg::OrphansScanned(items));
            },
        );
    }

    fn spawn_scan_onedrive(&mut self) {
        let min_mb = self.onedrive_min_mb;
        let days = self.onedrive_days;
        let prot_git = self.onedrive_protect_git;
        self.start_task(
            "od-escaneo",
            "Escaneando OneDrive local...",
            None,
            true,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "od-escaneo");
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
            },
        );
    }

    fn spawn_clean_junk(&mut self) {
        let mut targets = self.junk_targets.clone();
        let selected = self.junk_selected.clone();
        let use_q = self.junk_use_quarantine;
        self.start_task(
            "temp-limpiar",
            "Limpiando temporales...",
            VAULT_LANE,
            true,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "temp-limpiar");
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
                        let rep =
                            clean_junk_targets(&mut chosen, &vault, use_q, Some(&flag), Some(&cb));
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
                        format!("No se pudo abrir la bóveda de Cuarentena: {e}"),
                        Vec::new(),
                    ),
                };
                let _ = tx.send(StorageBgMsg::JunkCleaned {
                    updated: targets,
                    msg,
                    moved_ids,
                });
            },
        );
    }

    fn spawn_autoclean(&mut self, plan: Vec<(usize, PathBuf, Vec<PathBuf>)>) {
        if plan.is_empty() {
            return;
        }
        let key = format!(
            "dup-auto:{}",
            paths_tag(
                plan.iter()
                    .flat_map(|(_, _, r)| r.iter().map(|p| p.as_path()))
            )
        );
        let key_t = key.clone();
        self.start_task(
            &key,
            "Moviendo duplicados seguros a Cuarentena...",
            VAULT_LANE,
            false,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let (msg, moved_ids) = match QuarantineVault::new(None) {
                    Ok(vault) => {
                        let before_ids = snapshot_quarantine_ids(&vault);
                        let cb = |done: usize, tot: usize| {
                            let _ = tx.send(StorageBgMsg::Progress(
                                key_t.clone(),
                                TaskProgress::new(
                                    batch_pct(done, tot),
                                    format!("Asegurando duplicados ({done}/{tot})..."),
                                ),
                            ));
                        };
                        let res =
                            quarantine_duplicates_plan(&plan, &vault, Some(&flag), Some(&cb));
                        let moved_ids = collect_new_quarantine_ids(&vault, &before_ids);
                        log_audit_action(
                            "Depuración",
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
                                res.skipped + res.permission_denied
                            ),
                            moved_ids,
                        )
                    }
                    Err(e) => (format!("Error abriendo Cuarentena: {e}"), Vec::new()),
                };
                let moved_paths = moved_away(plan.iter().flat_map(|(_, _, r)| r.iter()));
                let _ = tx.send(StorageBgMsg::DupsActionDone {
                    msg,
                    moved_ids,
                    moved_paths,
                    resolved_digests: Vec::new(),
                });
            },
        );
    }

    fn spawn_hardlink(&mut self, grp: DuplicateGroup, keep: PathBuf) {
        let key = format!("dup-hardlink:{}", grp.digest);
        self.start_task(
            &key,
            "Creando hardlinks NTFS...",
            VAULT_LANE,
            false,
            move |_ctrl, tx| {
                let r = deduplicate_group_via_hardlink(&grp, &keep);
                // Resuelto solo si se enlazaron todas las copias; si no, el grupo sigue visible.
                let resolved = if r.linked > 0 && r.skipped == 0 {
                    vec![grp.digest.clone()]
                } else {
                    Vec::new()
                };
                let _ = tx.send(StorageBgMsg::DupsActionDone {
                    msg: format!(
                        "Hardlinks NTFS: {} enlazados ({} liberados), {} omitidos.",
                        r.linked,
                        format_bytes(r.freed_bytes),
                        r.skipped
                    ),
                    moved_ids: Vec::new(),
                    moved_paths: Vec::new(),
                    resolved_digests: resolved,
                });
            },
        );
    }

    fn spawn_group_quarantine(&mut self, g_idx: usize, grp: DuplicateGroup, keep: PathBuf) {
        let rem: Vec<PathBuf> = grp.paths.iter().filter(|p| **p != keep).cloned().collect();
        if rem.is_empty() {
            return;
        }
        let plan_one = vec![(g_idx, keep, rem)];
        let key = format!("dup-grupo:{}", grp.digest);
        self.start_task(
            &key,
            "Moviendo grupo a Cuarentena...",
            VAULT_LANE,
            false,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let (msg, moved_ids) = match QuarantineVault::new(None) {
                    Ok(vault) => {
                        let before_ids = snapshot_quarantine_ids(&vault);
                        let r = quarantine_duplicates_plan(&plan_one, &vault, Some(&flag), None);
                        let moved_ids = collect_new_quarantine_ids(&vault, &before_ids);
                        log_audit_action(
                            "Depuración",
                            "quarantine_duplicates",
                            &format!(
                                "{} copias a Cuarentena ({})",
                                r.moved,
                                format_bytes(r.freed_bytes)
                            ),
                            r.freed_bytes,
                        );
                        (
                            format!(
                                "Grupo asegurado en Cuarentena: {} copias ({}).",
                                r.moved,
                                format_bytes(r.freed_bytes)
                            ),
                            moved_ids,
                        )
                    }
                    Err(e) => (format!("Error en Cuarentena: {e}"), Vec::new()),
                };
                let moved_paths = moved_away(plan_one.iter().flat_map(|(_, _, r)| r.iter()));
                let _ = tx.send(StorageBgMsg::DupsActionDone {
                    msg,
                    moved_ids,
                    moved_paths,
                    resolved_digests: Vec::new(),
                });
            },
        );
    }

    /// Cuarentena instantanea (caneca, Supr o menu) en segundo plano, en la fila de la Boveda.
    fn spawn_quick_quarantine(&mut self, mut items: Vec<(PathBuf, String)>) {
        let mut seen = HashSet::new();
        items.retain(|(p, _)| seen.insert(path_key(p)));
        if items.is_empty() {
            return;
        }
        let n = items.len();
        let key = format!(
            "mover:{}",
            paths_tag(items.iter().map(|(p, _)| p.as_path()))
        );
        let label = match items.first() {
            Some((p, _)) if n == 1 => format!(
                "Moviendo {} a Cuarentena...",
                p.file_name().and_then(|s| s.to_str()).unwrap_or("archivo")
            ),
            _ => format!("Moviendo {n} elementos a Cuarentena..."),
        };
        let toast = if n == 1 {
            "Archivo movido a Cuarentena".to_string()
        } else {
            format!("{n} archivo(s) en Cuarentena")
        };
        self.start_task(&key, &label, VAULT_LANE, false, move |ctrl, tx| {
            let flag = ctrl.clone_flag();
            let (msg, moved_ids, freed) = match QuarantineVault::new(None) {
                // Uno solo: el mensaje de la Boveda explica por que no se pudo (p. ej. en uso).
                Ok(vault) if n == 1 => {
                    let (p, cat) = &items[0];
                    let (_, msg, rec) = vault.quarantine_path(p, cat, false, false);
                    let freed = rec.as_ref().map(|r| r.size_bytes).unwrap_or(0);
                    (msg, rec.map(|r| vec![r.item_id]).unwrap_or_default(), freed)
                }
                Ok(vault) => {
                    let before = snapshot_quarantine_ids(&vault);
                    let res = vault.quarantine_many(&items, false, Some(&flag), None);
                    let ids = collect_new_quarantine_ids(&vault, &before);
                    let mut msg = format!(
                        "Cuarentena: {} movido(s) ({}), {} omitido(s).",
                        res.moved,
                        format_bytes(res.freed_bytes),
                        res.skipped + res.permission_denied
                    );
                    if res.interrupted {
                        msg.push_str(" Se detuvo antes de terminar.");
                    }
                    (msg, ids, res.freed_bytes)
                }
                Err(e) => (
                    format!("No se pudo abrir la Bóveda de Cuarentena: {e}"),
                    Vec::new(),
                    0,
                ),
            };
            if !moved_ids.is_empty() {
                log_audit_action(
                    "Depuración",
                    "quarantine_instant",
                    &format!(
                        "{} elemento(s) a Cuarentena ({})",
                        moved_ids.len(),
                        format_bytes(freed)
                    ),
                    freed,
                );
            }
            let moved_paths = moved_away(items.iter().map(|(p, _)| p));
            let _ = tx.send(StorageBgMsg::QuickMoved {
                label: toast,
                msg,
                moved_ids,
                moved_paths,
            });
        });
    }

    fn spawn_orphan_quarantine(&mut self, chosen: Vec<OrphanCandidate>) {
        let chosen: Vec<OrphanCandidate> = chosen
            .into_iter()
            .filter(|c| c.confidence != "EN_USO")
            .collect();
        if chosen.is_empty() {
            return;
        }
        let n = chosen.len();
        let key = format!(
            "res-mover:{}",
            paths_tag(chosen.iter().map(|c| c.path.as_path()))
        );
        let key_t = key.clone();
        self.start_task(
            &key,
            &format!("Moviendo {n} residuo(s) a Cuarentena..."),
            VAULT_LANE,
            false,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let (msg, moved_ids) = match QuarantineVault::new(None) {
                    Ok(vault) => {
                        let before_ids = snapshot_quarantine_ids(&vault);
                        let cb = |done: usize, tot: usize| {
                            let _ = tx.send(StorageBgMsg::Progress(
                                key_t.clone(),
                                TaskProgress::new(
                                    batch_pct(done, tot),
                                    format!("Asegurando residuos ({done}/{tot})..."),
                                ),
                            ));
                        };
                        let res = quarantine_orphans(&chosen, &vault, Some(&flag), Some(&cb));
                        let moved_ids = collect_new_quarantine_ids(&vault, &before_ids);
                        log_audit_action(
                            "Depuración",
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
                                res.skipped + res.permission_denied
                            ),
                            moved_ids,
                        )
                    }
                    Err(e) => (format!("Error en Cuarentena: {e}"), Vec::new()),
                };
                let moved_paths = moved_away(chosen.iter().map(|c| &c.path));
                let _ = tx.send(StorageBgMsg::OrphansQuarantined {
                    msg,
                    moved_ids,
                    moved_paths,
                });
            },
        );
    }

    fn spawn_dehydrate(&mut self) {
        let mut chosen = Vec::new();
        let mut kept = Vec::new();
        for (idx, item) in self.onedrive_items.iter().enumerate() {
            if self.onedrive_selected.get(idx).copied().unwrap_or(false) {
                chosen.push(item.clone());
            } else {
                kept.push(item.clone());
            }
        }
        if chosen.is_empty() {
            return;
        }
        self.start_task(
            "od-liberar",
            "Deshidratando archivos OneDrive (+U -P)...",
            Some("onedrive"),
            false,
            move |ctrl, tx| {
                let flag = ctrl.clone_flag();
                let cb = progress_cb(&tx, "od-liberar");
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
                        "OneDrive Files On-Demand: {} convertidos a 'Solo en línea' ({}), {} omitidos.",
                        rep.dehydrated,
                        format_bytes(rep.freed_bytes),
                        rep.skipped
                    ),
                    remaining: kept,
                });
            },
        );
    }

    fn spawn_vault_restore(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let key = format!("boveda-restaurar:{}", short_tag(&ids));
        self.start_task(
            &key,
            &format!("Restaurando {n} elemento(s) de Cuarentena..."),
            VAULT_LANE,
            false,
            move |ctrl, tx| {
                let msg = match QuarantineVault::new(None) {
                    Ok(vault) if n == 1 => vault.restore_item(&ids[0]).1,
                    Ok(vault) => {
                        let (mut ok, mut failed, mut last_err) = (0usize, 0usize, String::new());
                        for id in &ids {
                            if ctrl.is_canceled() {
                                break;
                            }
                            let (good, m) = vault.restore_item(id);
                            if good {
                                ok += 1;
                            } else {
                                failed += 1;
                                last_err = m;
                            }
                        }
                        let mut msg = format!("Restaurados {ok} de {n} elemento(s).");
                        if failed > 0 {
                            msg.push_str(&format!(
                                " {failed} no se pudieron restaurar: {last_err}"
                            ));
                        }
                        msg
                    }
                    Err(e) => format!("No se pudo abrir la Bóveda de Cuarentena: {e}"),
                };
                let _ = tx.send(StorageBgMsg::VaultChanged { msg });
            },
        );
    }

    fn spawn_vault_delete(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let key = format!("boveda-eliminar:{}", short_tag(&ids));
        self.start_task(
            &key,
            &format!("Eliminando {n} elemento(s) de Cuarentena..."),
            VAULT_LANE,
            false,
            move |ctrl, tx| {
                let msg = match QuarantineVault::new(None) {
                    Ok(vault) if n == 1 => vault.delete_item(&ids[0]).1,
                    Ok(vault) => {
                        let (mut ok, mut failed, mut last_err) = (0usize, 0usize, String::new());
                        for id in &ids {
                            if ctrl.is_canceled() {
                                break;
                            }
                            let (good, m) = vault.delete_item(id);
                            if good {
                                ok += 1;
                            } else {
                                failed += 1;
                                last_err = m;
                            }
                        }
                        let mut msg =
                            format!("Eliminados definitivamente {ok} de {n} elemento(s).");
                        if failed > 0 {
                            msg.push_str(&format!(" {failed} no se pudieron eliminar: {last_err}"));
                        }
                        msg
                    }
                    Err(e) => format!("No se pudo abrir la Bóveda de Cuarentena: {e}"),
                };
                let _ = tx.send(StorageBgMsg::VaultChanged { msg });
            },
        );
    }

    fn spawn_vault_empty(&mut self) {
        self.start_task(
            "boveda-vaciar",
            "Vaciando la Bóveda de Cuarentena...",
            VAULT_LANE,
            false,
            |_ctrl, tx| {
                let msg = match QuarantineVault::new(None) {
                    Ok(vault) => {
                        let (cnt, freed) = vault.empty_vault();
                        format!(
                            "Bóveda vaciada: {cnt} elementos eliminados ({}).",
                            format_bytes(freed)
                        )
                    }
                    Err(e) => format!("No se pudo abrir la Bóveda de Cuarentena: {e}"),
                };
                let _ = tx.send(StorageBgMsg::VaultChanged { msg });
            },
        );
    }

    /// Retencion automatica al abrir (como la v0.6.10): borra solo los lotes `Basura:*` con mas
    /// de 30 dias en la Boveda. Sin ruido: si no hay nada que purgar no avisa; si purga, lo anota
    /// en el historial y lo dice en la barra de estado de Almacenamiento.
    pub fn spawn_vault_retention(&mut self) {
        self.start_task(
            "boveda-retencion",
            "Retención de la Bóveda (Basura de más de 30 días)",
            VAULT_LANE,
            false,
            |_ctrl, tx| {
                let Ok(vault) = QuarantineVault::new(None) else {
                    return;
                };
                let (purged, freed) = vault.purge_expired_items(VAULT_RETENTION_DAYS, true);
                if purged == 0 {
                    return;
                }
                log_audit_action(
                    "sre_auto",
                    "Auto-expiración Cuarentena (30d)",
                    &format!("Purgados {purged} lotes de Basura con más de 30 días"),
                    freed,
                );
                let msg = format!(
                    "Limpieza automática de la Bóveda: {purged} lotes de Basura con más de 30 días eliminados ({}).",
                    format_bytes(freed)
                );
                let _ = tx.send(StorageBgMsg::VaultChanged { msg });
            },
        );
    }

    fn spawn_vault_purge(&mut self) {
        self.start_task(
            "boveda-purgar",
            "Purgando lotes de Basura con más de 30 días...",
            VAULT_LANE,
            false,
            |_ctrl, tx| {
                let msg = match QuarantineVault::new(None) {
                    Ok(vault) => {
                        let (purged, freed) = vault.purge_expired_items(VAULT_RETENTION_DAYS, true);
                        format!(
                            "Purga >30d: {purged} lotes antiguos eliminados ({}).",
                            format_bytes(freed)
                        )
                    }
                    Err(e) => format!("No se pudo abrir la Bóveda de Cuarentena: {e}"),
                };
                let _ = tx.send(StorageBgMsg::VaultChanged { msg });
            },
        );
    }

    fn ui_junk(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let junk_busy = self.tasks.has("temp-escaneo") || self.tasks.has("temp-limpiar");
        let any_sel = self.junk_selected.iter().any(|&v| v);
        let sel_target = self
            .junk_table
            .selected_row
            .and_then(|id| self.junk_targets.get(id).cloned());
        let mut start_clean = false;

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Limpiar Seleccionados",
                Some(IconId::Quarantine),
                ActionRole::Move,
                !junk_busy && any_sel,
            )
            .clicked()
            {
                start_clean = true;
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Sel. Seguros",
                None,
                ActionRole::Ghost,
                !junk_busy && !self.junk_targets.is_empty(),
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
                !junk_busy && !self.junk_targets.is_empty(),
            )
            .clicked()
            {
                self.junk_selected.fill(false);
            }
            if icon_button(
                ui,
                icons,
                pal,
                IconId::Folder,
                "Ver en Explorador",
                ActionRole::Open,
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
            )
            .help("Respaldar en Cuarentena (30d)");
        });
        if start_clean {
            self.spawn_clean_junk();
        }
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
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    let unmarked = sel
                        .iter()
                        .filter(|id| !self.junk_selected.get(**id).copied().unwrap_or(true))
                        .count();
                    let marked = sel.len() - unmarked;
                    if unmarked > 0
                        && crate::widgets::button(menu_ui, format!("Marcar ({unmarked})")).clicked()
                    {
                        for id in sel {
                            if let Some(slot) = self.junk_selected.get_mut(*id) {
                                *slot = true;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if marked > 0
                        && crate::widgets::button(menu_ui, format!("Desmarcar ({marked})"))
                            .clicked()
                    {
                        for id in sel {
                            if let Some(slot) = self.junk_selected.get_mut(*id) {
                                *slot = false;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, format!("Copiar rutas ({})", sel.len()))
                        .clicked()
                    {
                        let txt: Vec<String> = sel
                            .iter()
                            .filter_map(|id| self.junk_targets.get(*id))
                            .map(|t| t.path.display().to_string())
                            .collect();
                        menu_ui.ctx().copy_text(txt.join("\n"));
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(t) = self.junk_targets.get(row_id) {
                    if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
                        let _ = reveal_in_explorer(&t.path);
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, "Copiar ruta").clicked() {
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
        let dup_scan = self.tasks.has("dup-escaneo");
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if trodai_button(ui, icons, pal, lbl, None, ActionRole::Ghost, !dup_scan).clicked()
                {
                    self.dup_root = default_user_folder(sub);
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Elegir Carpeta...",
                Some(IconId::Folder),
                ActionRole::Open,
                !dup_scan,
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

        // Con varias filas elegidas, Autolimpiar se limita a esos grupos.
        let scope: Vec<usize> = if self.dup_table.selection_len() > 1 {
            self.dup_table.selected_ids()
        } else {
            Vec::new()
        };
        let plan_len = self.autoclean_plan(&scope).len();
        let mut autoclean_scope: Option<Vec<usize>> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Min KB:");
            ui.add(egui::DragValue::new(&mut self.dup_min_kb).range(1..=1_000_000))
                .help("Tamaño mínimo KB");
            ui.checkbox(
                &mut self.dup_protect_programs,
                "Proteger programas y carpetas copiadas",
            )
            .help("Proteger programas y carpetas copiadas");

            egui::ComboBox::from_id_salt("dup_rule_combo")
                .selected_text(self.dup_rule.label())
                .show_ui(ui, |ui| {
                    for r in [
                        AutoCleanRule::KeepOutsideDownloads,
                        AutoCleanRule::KeepOldest,
                        AutoCleanRule::KeepNewest,
                        AutoCleanRule::KeepShortestPath,
                    ] {
                        ui.selectable_value(&mut self.dup_rule, r, r.label())
                            .help(r.label());
                    }
                })
                .response
                .help("Regla de Autolimpiar");
            let lbl = if scope.is_empty() {
                format!("Autolimpiar ({plan_len} grupos)")
            } else {
                format!("Autolimpiar seleccionados ({plan_len} grupos)")
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &lbl,
                Some(IconId::Quarantine),
                ActionRole::Move,
                !dup_scan && plan_len > 0,
            )
            .on_hover_text("Muestra un resumen y pide confirmación antes de mover nada.")
            .clicked()
            {
                autoclean_scope = Some(scope.clone());
            }
        });
        if let Some(sc) = autoclean_scope {
            self.request_autoclean(&sc);
        }
        ui.add_space(6.0);

        let mut hardlink_req: Option<(DuplicateGroup, PathBuf)> = None;
        let mut group_q_req: Option<(usize, DuplicateGroup, PathBuf)> = None;
        let mut menu_scope: Option<Vec<usize>> = None;
        crate::widgets::resizable_columns(ui, pal, "storage.duplicados", |cols| {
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
                            TableCell::mono(format_bytes(g.wasted_bytes)).with_color(pal.tag_warn),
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
                "Pulsa 'Buscar Duplicados' para escanear copias idénticas con BLAKE3.",
                |menu_ui, row_id, sel: &[usize]| {
                    if sel.len() > 1 {
                        if crate::widgets::button(
                            menu_ui,
                            format!("Autolimpiar seleccionados ({})", sel.len()),
                        )
                        .clicked()
                        {
                            menu_scope = Some(sel.to_vec());
                            menu_ui.close_menu();
                        }
                        return;
                    }
                    if let Some(g) = self.dup_results.groups.get(row_id) {
                        if let Some(first) = g.paths.first() {
                            if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
                                let _ = reveal_in_explorer(first);
                                menu_ui.close_menu();
                            }
                        }
                        if crate::widgets::button(menu_ui, "Copiar rutas").clicked() {
                            let txt: Vec<String> =
                                g.paths.iter().map(|p| p.display().to_string()).collect();
                            menu_ui.ctx().copy_text(txt.join("\n"));
                            menu_ui.close_menu();
                        }
                    }
                },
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
            let hardlink_pending = self.tasks.has(&format!("dup-hardlink:{}", group.digest));
            let group_pending = self.tasks.has(&format!("dup-grupo:{}", group.digest));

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
                                if ui
                                    .radio(is_keep, "Conservar")
                                    .help("Conservar esta copia")
                                    .clicked()
                                {
                                    self.dup_keep_path = Some(p.clone());
                                    self.preview.set_path(ctx, Some(p.clone()));
                                }
                                if ui
                                    .selectable_label(false, p.display().to_string())
                                    .help("Vista previa")
                                    .clicked()
                                {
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
                                    !dup_scan && !prot && !hardlink_pending,
                                )
                                .clicked()
                                {
                                    hardlink_req = Some((group.clone(), keep_p.clone()));
                                }
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Cuarentena Copias",
                                    Some(IconId::Quarantine),
                                    ActionRole::Move,
                                    !dup_scan && !prot && !group_pending,
                                )
                                .clicked()
                                {
                                    group_q_req = Some((g_idx, group.clone(), keep_p));
                                }
                            }
                        });
                    });
                ui.add_space(6.0);
                self.preview.ui(ui, pal);
            });
        });
        if let Some(sc) = menu_scope {
            self.request_autoclean(&sc);
        }
        if let Some((grp, keep)) = hardlink_req {
            self.spawn_hardlink(grp, keep);
        }
        if let Some((g_idx, grp, keep)) = group_q_req {
            self.spawn_group_quarantine(g_idx, grp, keep);
        }
    }

    fn ui_tree(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let tree_scan = self.tasks.has("mapa-escaneo");
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if trodai_button(ui, icons, pal, lbl, None, ActionRole::Ghost, !tree_scan).clicked()
                {
                    self.tree_root = default_user_folder(sub);
                }
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Elegir Carpeta...",
                Some(IconId::Folder),
                ActionRole::Open,
                !tree_scan,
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

        let Some(rep) = self.tree_report.take() else {
            ui.label(
                egui::RichText::new("Pulsa 'Analizar Espacio' para inspeccionar carpetas, formatos y los 100 archivos más pesados.")
                    .color(pal.text_muted),
            );
            return;
        };

        // Cuarentena instantanea: se mueve en segundo plano y luego se quita de las listas.
        let mut quick: Vec<(PathBuf, String)> = Vec::new();
        let mut panel_req: Option<crate::folder_panel::PanelRequest> = None;
        match self.tree_sub_view {
            TreeSubView::Treemap => {
                // Panel lateral (1.0.1): contenido de la carpeta elegida, archivo por archivo.
                crate::widgets::resizable_columns(ui, pal, "storage.mapa", |cols| {
                    let map_req = self.treemap_state.draw(&mut cols[0], &rep.root_node, pal);
                    let target = self.treemap_state.selected.clone().unwrap_or_else(|| {
                        self.treemap_state.current_node(&rep.root_node).path.clone()
                    });
                    panel_req = self
                        .map_panel
                        .ui(
                            &mut cols[1],
                            icons,
                            pal,
                            &rep.root_node,
                            &target,
                            &mut self.preview,
                        )
                        .or(map_req);
                });
            }
            TreeSubView::Formatos => {
                crate::widgets::resizable_columns(ui, pal, "storage.formatos", |cols| {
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
                        |_, _, _sel: &[usize]| {},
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
                                                if icon_button(
                                                    ui,
                                                    icons,
                                                    pal,
                                                    IconId::Eye,
                                                    "Vista previa",
                                                    ActionRole::Open,
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    self.preview.set_path(ctx, Some(p.clone()));
                                                }
                                                if icon_button(
                                                    ui,
                                                    icons,
                                                    pal,
                                                    IconId::Quarantine,
                                                    "Mover a Cuarentena",
                                                    ActionRole::Move,
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    quick.push((
                                                        p.clone(),
                                                        "Mapa:Formato".to_string(),
                                                    ));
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
                let heavy = |id: &usize| {
                    rep.heaviest_files
                        .get(*id)
                        .map(|it| (it.path.clone(), "Mapa:Pesado".to_string()))
                };
                crate::widgets::resizable_columns(ui, pal, "storage.pesados", |cols| {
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
                            TableRow {
                                id: idx,
                                cells: vec![
                                    TableCell::mono(format_bytes(item.size_bytes))
                                        .with_color(pal.tag_warn),
                                    TableCell::text(name).with_tooltip(full.clone()),
                                    TableCell::mono(full.clone())
                                        .with_color(pal.text_secondary)
                                        .with_tooltip(full)
                                        .with_trash_icon(trash_tid),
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
                        |menu_ui, row_id, sel: &[usize]| {
                            if sel.len() > 1 {
                                if crate::widgets::button(
                                    menu_ui,
                                    format!("Enviar a Cuarentena ({})", sel.len()),
                                )
                                .clicked()
                                {
                                    quick.extend(sel.iter().filter_map(heavy));
                                    menu_ui.close_menu();
                                }
                                if crate::widgets::button(
                                    menu_ui,
                                    format!("Copiar rutas ({})", sel.len()),
                                )
                                .clicked()
                                {
                                    let txt: Vec<String> = sel
                                        .iter()
                                        .filter_map(|id| rep.heaviest_files.get(*id))
                                        .map(|it| it.path.display().to_string())
                                        .collect();
                                    menu_ui.ctx().copy_text(txt.join("\n"));
                                    menu_ui.close_menu();
                                }
                                return;
                            }
                            if let Some(item) = rep.heaviest_files.get(row_id) {
                                if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
                                    let _ = reveal_in_explorer(&item.path);
                                    menu_ui.close_menu();
                                }
                                if crate::widgets::button(menu_ui, "Enviar a Cuarentena").clicked()
                                {
                                    quick.extend(heavy(&row_id));
                                    menu_ui.close_menu();
                                }
                            }
                        },
                    );
                    if let Some(row_id) = out.trash_clicked_row {
                        quick.extend(heavy(&row_id));
                    } else if out.delete_pressed {
                        quick.extend(self.top100_table.selected_ids().iter().filter_map(heavy));
                    } else if let Some(row_id) = out.clicked_row {
                        if let Some(item) = rep.heaviest_files.get(row_id) {
                            self.preview.set_path(ctx, Some(item.path.clone()));
                        }
                    }

                    cols[1].vertical(|ui| {
                        let sel_ids = self.top100_table.selected_ids();
                        let sel_item = self
                            .top100_table
                            .selected_row
                            .and_then(|id| rep.heaviest_files.get(id).cloned());
                        if let Some(ref item) = sel_item {
                            ui.horizontal_wrapped(|ui| {
                                if icon_button(
                                    ui,
                                    icons,
                                    pal,
                                    IconId::Folder,
                                    "Ver en Explorador",
                                    ActionRole::Open,
                                    true,
                                )
                                .clicked()
                                {
                                    let _ = reveal_in_explorer(&item.path);
                                }
                                let move_lbl = if sel_ids.len() > 1 {
                                    format!("Mover seleccionados a Cuarentena ({})", sel_ids.len())
                                } else {
                                    "Mover a Cuarentena".to_string()
                                };
                                if trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    &move_lbl,
                                    Some(IconId::Quarantine),
                                    ActionRole::Move,
                                    true,
                                )
                                .on_hover_text("También con la tecla Supr.")
                                .clicked()
                                {
                                    quick.extend(sel_ids.iter().filter_map(heavy));
                                }
                            });
                            ui.add_space(6.0);
                        }
                        self.preview.ui(ui, pal);
                    });
                });
            }
        }
        self.tree_report = Some(rep);
        // Clic derecho del panel lateral del mapa: lo mismo que hacen las otras pestanas.
        use crate::folder_panel::PanelRequest;
        match panel_req {
            Some(PanelRequest::Quarantine(p)) => quick.push((p, "Mapa:Panel".to_string())),
            Some(PanelRequest::FindDuplicates(p)) => {
                self.dup_root = p;
                self.sub_tab = StorageSubTab::Duplicados;
                if !self.tasks.has("dup-escaneo") && !self.dup_actions_pending() {
                    self.spawn_scan_dups();
                }
            }
            Some(PanelRequest::MapFolder(p)) => {
                self.tree_root = p;
                if !self.tasks.has("mapa-escaneo") {
                    self.spawn_scan_tree();
                }
            }
            Some(PanelRequest::FindResidues(p)) => {
                self.orphan_custom_root = Some(p);
                self.sub_tab = StorageSubTab::Residuos;
                if !self.tasks.has("res-escaneo") && !self.tasks.has_prefix("res-mover") {
                    self.spawn_scan_orphans();
                }
            }
            None => {}
        }
        if !quick.is_empty() {
            self.spawn_quick_quarantine(quick);
        }
    }

    fn ui_orphans(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        let res_scan = self.tasks.has("res-escaneo");
        let any_sel = self.orphan_selected.iter().any(|&v| v);
        let mut to_quarantine: Vec<OrphanCandidate> = Vec::new();
        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Enviar a Cuarentena",
                Some(IconId::Quarantine),
                ActionRole::Move,
                !res_scan && any_sel,
            )
            .clicked()
            {
                to_quarantine = self
                    .orphans
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.orphan_selected.get(*i).copied().unwrap_or(false))
                    .map(|(_, c)| c.clone())
                    .collect();
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Perfil + AppData",
                None,
                ActionRole::Ghost,
                !res_scan,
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
                ActionRole::Open,
                !res_scan,
            )
            .clicked()
            {
                if let Some(p) = pick_folder_dialog("Seleccionar carpeta para Residuos", None) {
                    self.orphan_custom_root = Some(p);
                }
            }
            ui.label("Inactivos días:");
            ui.add(egui::DragValue::new(&mut self.orphan_stale_days).range(7..=365))
                .help("Inactivos días");
        });
        ui.add_space(6.0);

        let trash_tid = icons.get(ctx, IconId::Quarantine, IconTint::Muted, pal);
        crate::widgets::resizable_columns(ui, pal, "storage.residuos", |cols| {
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
                "Sin residuos detectados todavía.",
                |menu_ui, row_id, sel: &[usize]| {
                    if sel.len() > 1 {
                        // Lo que esta en uso nunca se marca ni se mueve.
                        let movable: Vec<usize> = sel
                            .iter()
                            .copied()
                            .filter(|id| {
                                self.orphans
                                    .get(*id)
                                    .is_some_and(|o| o.confidence != "EN_USO")
                            })
                            .collect();
                        let unmarked = movable
                            .iter()
                            .filter(|id| !self.orphan_selected.get(**id).copied().unwrap_or(true))
                            .count();
                        let marked = movable.len() - unmarked;
                        if unmarked > 0
                            && crate::widgets::button(menu_ui, format!("Marcar ({unmarked})"))
                                .clicked()
                        {
                            for id in &movable {
                                if let Some(slot) = self.orphan_selected.get_mut(*id) {
                                    *slot = true;
                                }
                            }
                            menu_ui.close_menu();
                        }
                        if marked > 0
                            && crate::widgets::button(menu_ui, format!("Desmarcar ({marked})"))
                                .clicked()
                        {
                            for id in &movable {
                                if let Some(slot) = self.orphan_selected.get_mut(*id) {
                                    *slot = false;
                                }
                            }
                            menu_ui.close_menu();
                        }
                        if !movable.is_empty()
                            && crate::widgets::button(
                                menu_ui,
                                format!("Enviar a Cuarentena ({})", movable.len()),
                            )
                            .clicked()
                        {
                            to_quarantine = movable
                                .iter()
                                .filter_map(|id| self.orphans.get(*id).cloned())
                                .collect();
                            menu_ui.close_menu();
                        }
                        return;
                    }
                    if let Some(it) = self.orphans.get(row_id) {
                        if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
                            let _ = reveal_in_explorer(&it.path);
                            menu_ui.close_menu();
                        }
                        if it.confidence != "EN_USO"
                            && crate::widgets::button(menu_ui, "Enviar a Cuarentena").clicked()
                        {
                            to_quarantine = vec![it.clone()];
                            menu_ui.close_menu();
                        }
                    }
                },
            );
            if let Some(row_id) = out.trash_clicked_row {
                if let Some(it) = self.orphans.get(row_id) {
                    to_quarantine = vec![it.clone()];
                }
            } else if out.delete_pressed {
                to_quarantine = self
                    .orphan_table
                    .selected_ids()
                    .into_iter()
                    .filter_map(|id| self.orphans.get(id).cloned())
                    .collect();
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

        if !to_quarantine.is_empty() {
            self.spawn_orphan_quarantine(to_quarantine);
        }
    }

    fn ui_onedrive(&mut self, ui: &mut egui::Ui, icons: &mut IconAtlas, pal: &TrodaiPalette) {
        let od_busy = self.tasks.has("od-escaneo") || self.tasks.has("od-liberar");
        let any_sel = self.onedrive_selected.iter().any(|&v| v);
        let mut start_dehydrate = false;

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Liberar Espacio Local (+U -P)",
                Some(IconId::Storage),
                ActionRole::Move,
                !od_busy && any_sel,
            )
            .clicked()
            {
                start_dehydrate = true;
            }
            ui.label("Min MB:");
            ui.add(egui::DragValue::new(&mut self.onedrive_min_mb).range(1.0..=50_000.0))
                .help("Tamaño mínimo MB");
            ui.label("Días sin uso:");
            ui.add(egui::DragValue::new(&mut self.onedrive_days).range(1..=365))
                .help("Días sin uso");
            ui.checkbox(&mut self.onedrive_protect_git, "Proteger .git / .venv")
                .help("Proteger .git / .venv");
        });
        if start_dehydrate {
            self.spawn_dehydrate();
        }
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
            |menu_ui, row_id, sel: &[usize]| {
                if sel.len() > 1 {
                    let unmarked = sel
                        .iter()
                        .filter(|id| !self.onedrive_selected.get(**id).copied().unwrap_or(true))
                        .count();
                    let marked = sel.len() - unmarked;
                    if unmarked > 0
                        && crate::widgets::button(menu_ui, format!("Marcar ({unmarked})")).clicked()
                    {
                        for id in sel {
                            if let Some(slot) = self.onedrive_selected.get_mut(*id) {
                                *slot = true;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if marked > 0
                        && crate::widgets::button(menu_ui, format!("Desmarcar ({marked})"))
                            .clicked()
                    {
                        for id in sel {
                            if let Some(slot) = self.onedrive_selected.get_mut(*id) {
                                *slot = false;
                            }
                        }
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, format!("Copiar rutas ({})", sel.len()))
                        .clicked()
                    {
                        let txt: Vec<String> = sel
                            .iter()
                            .filter_map(|id| self.onedrive_items.get(*id))
                            .map(|it| it.local_path.display().to_string())
                            .collect();
                        menu_ui.ctx().copy_text(txt.join("\n"));
                        menu_ui.close_menu();
                    }
                    return;
                }
                if let Some(it) = self.onedrive_items.get(row_id) {
                    if crate::widgets::button(menu_ui, "Ver en Explorador").clicked() {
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

        let vault_busy = self.tasks.has("boveda-vaciar") || self.tasks.has("boveda-purgar");
        let sel_recs: Vec<QuarantineRecord> = self
            .quarantine_table
            .selected_ids()
            .into_iter()
            .filter_map(|id| self.quarantine_items.get(id).cloned())
            .collect();
        let mut restore_ids: Vec<String> = Vec::new();
        let mut delete_recs: Vec<QuarantineRecord> = Vec::new();
        let mut purge = false;

        ui.horizontal_wrapped(|ui| {
            let restore_lbl = if sel_recs.len() > 1 {
                format!("Restaurar seleccionados ({})", sel_recs.len())
            } else {
                "Restaurar Seleccionado".to_string()
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &restore_lbl,
                Some(IconId::Check),
                ActionRole::Restore,
                !sel_recs.is_empty() && !vault_busy,
            )
            .clicked()
            {
                restore_ids = sel_recs.iter().map(|r| r.item_id.clone()).collect();
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Purgar Basura >30d",
                None,
                ActionRole::Risk,
                !vault_busy && !self.quarantine_items.is_empty(),
            )
            .clicked()
            {
                purge = true;
            }
            if trodai_button(
                ui,
                icons,
                pal,
                "Vaciar Bóveda",
                Some(IconId::Close),
                ActionRole::Risk,
                !vault_busy && !self.quarantine_items.is_empty(),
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
                    "{} elementos | {} en bóveda",
                    self.quarantine_items.len(),
                    format_bytes(total_bytes)
                ))
                .font(FontId::monospace(11.0))
                .color(pal.text_secondary),
            );
        });
        ui.add_space(6.0);

        crate::widgets::resizable_columns(ui, pal, "storage.boveda", |cols| {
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

            let out = draw_data_table(
                &mut cols[0],
                "storage_quarantine_table",
                pal,
                QUARANTINE_COLUMNS,
                &rows,
                &mut self.quarantine_table,
                240.0,
                None,
                "Bóveda de Cuarentena vacía.",
                |menu_ui, row_id, sel: &[usize]| {
                    if sel.len() > 1 {
                        if crate::widgets::button(
                            menu_ui,
                            format!("Restaurar seleccionados ({})", sel.len()),
                        )
                        .clicked()
                        {
                            restore_ids = sel
                                .iter()
                                .filter_map(|id| self.quarantine_items.get(*id))
                                .map(|r| r.item_id.clone())
                                .collect();
                            menu_ui.close_menu();
                        }
                        if crate::widgets::button(
                            menu_ui,
                            format!("Eliminar definitivamente ({})...", sel.len()),
                        )
                        .clicked()
                        {
                            delete_recs = sel
                                .iter()
                                .filter_map(|id| self.quarantine_items.get(*id).cloned())
                                .collect();
                            menu_ui.close_menu();
                        }
                        return;
                    }
                    if let Some(rec) = self.quarantine_items.get(row_id).cloned() {
                        if crate::widgets::button(menu_ui, "Restaurar al origen").clicked() {
                            restore_ids = vec![rec.item_id.clone()];
                            menu_ui.close_menu();
                        }
                        if crate::widgets::button(menu_ui, "Eliminar definitivamente...").clicked()
                        {
                            delete_recs = vec![rec];
                            menu_ui.close_menu();
                        }
                    }
                },
            );
            if out.delete_pressed {
                // Supr en la Boveda nunca borra directo: abre la confirmacion.
                delete_recs = self
                    .quarantine_table
                    .selected_ids()
                    .into_iter()
                    .filter_map(|id| self.quarantine_items.get(id).cloned())
                    .collect();
            } else if let Some(row_id) = out.clicked_row {
                if let Some(rec) = self.quarantine_items.get(row_id) {
                    self.preview
                        .set_path(ctx, Some(PathBuf::from(&rec.vault_path)));
                }
            }

            self.preview.ui(&mut cols[1], pal);
        });

        if !restore_ids.is_empty() {
            self.spawn_vault_restore(restore_ids);
        }
        if let Some(first) = delete_recs.first() {
            self.confirm_modal = Some(ConfirmAction::DeleteQuarantineItems {
                ids: delete_recs.iter().map(|r| r.item_id.clone()).collect(),
                first_name: first.original_path.clone(),
                total_bytes: delete_recs.iter().map(|r| r.size_bytes).sum(),
            });
        }
        if purge {
            self.spawn_vault_purge();
        }
    }

    fn draw_confirm_modal(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let Some(action) = self.confirm_modal.clone() else {
            return;
        };
        let (title, desc, confirm_lbl, risky) = match &action {
            ConfirmAction::DeleteQuarantineItems {
                ids,
                first_name,
                total_bytes,
            } => (
                "Confirmar eliminación definitiva",
                if ids.len() == 1 {
                    format!(
                        "Se eliminará de forma permanente el respaldo en Cuarentena:\n{first_name}\nEsta acción no se puede deshacer."
                    )
                } else {
                    format!(
                        "Se eliminarán de forma permanente {} respaldos de Cuarentena ({}), entre ellos:\n{first_name}\nEsta acción no se puede deshacer.",
                        ids.len(),
                        format_bytes(*total_bytes)
                    )
                },
                "Eliminar definitivamente",
                true,
            ),
            ConfirmAction::EmptyQuarantineVault { count, total_bytes } => (
                "Confirmar eliminación definitiva",
                format!(
                    "Se eliminarán definitivamente los {count} elementos de Cuarentena ({}). Esta acción no se puede deshacer.",
                    format_bytes(*total_bytes)
                ),
                "Eliminar definitivamente",
                true,
            ),
            ConfirmAction::AutoCleanDuplicates {
                copies,
                bytes,
                folders,
                protected,
                ..
            } => (
                "Confirmar Autolimpiar duplicados",
                format!(
                    "Se moverán a Cuarentena {copies} copia(s) ({}) de {folders} carpeta(s). De cada archivo se conserva siempre al menos una copia, y todo se puede restaurar durante 30 días.\nGrupos protegidos que no se tocan: {protected}.",
                    format_bytes(*bytes)
                ),
                "Mover a Cuarentena",
                false,
            ),
        };
        let mut close = false;
        let mut confirmed = false;
        egui::Window::new(title)
            .id(egui::Id::new("storage_confirm_modal"))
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
                ui.label(egui::RichText::new(desc).color(pal.text_primary));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let (fg, bg) = if risky {
                        (pal.tag_risk, pal.tag_risk_bg)
                    } else {
                        (pal.tag_warn, pal.tag_warn_bg)
                    };
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(confirm_lbl).color(fg))
                                .fill(bg)
                                .rounding(Rounding::ZERO),
                        )
                        .help(if risky {
                            "Confirmar borrado"
                        } else {
                            "Mover a Cuarentena"
                        })
                        .clicked()
                    {
                        confirmed = true;
                        close = true;
                    }
                    if ui
                        .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                        .help("Cancelar")
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        if confirmed {
            match action {
                ConfirmAction::DeleteQuarantineItems { ids, .. } => self.spawn_vault_delete(ids),
                ConfirmAction::EmptyQuarantineVault { .. } => self.spawn_vault_empty(),
                ConfirmAction::AutoCleanDuplicates { plan, .. } => self.spawn_autoclean(plan),
            }
        }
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
