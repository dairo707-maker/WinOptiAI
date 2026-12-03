//! Vista integral de Almacenamiento M2 (Temporales, Duplicados BLAKE3, Mapa/Treemap, Residuos, OneDrive Local y Cuarentena).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align, Color32, FontId, Layout, Rounding, Stroke, Vec2};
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
use winopti_win32::{pick_folder_dialog, reveal_in_explorer};

use crate::preview::FilePreviewState;
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::treemap::{format_bytes, TreemapState};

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
            StorageSubTab::MapaArbol => "Mapa y Arbol",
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
    },
    DupsScanned(DuplicateResults),
    DupsActionDone {
        msg: String,
        rescan_hint: bool,
    },
    TreeAnalyzed(StorageHierarchyReport),
    OrphansScanned(Vec<OrphanCandidate>),
    OrphansQuarantined(String),
    OneDriveScanned {
        roots: Vec<OneDriveRoot>,
        items: Vec<OneDriveCandidate>,
    },
    OneDriveDehydrated {
        msg: String,
        remaining: Vec<OneDriveCandidate>,
    },
}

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
    status_banner: String,
    active_task: Option<(String, TaskControl, Receiver<StorageBgMsg>)>,
    progress: Option<TaskProgress>,
    confirm_modal: Option<ConfirmAction>,
    pub audit_dirty: bool,

    // Temporales
    junk_targets: Vec<JunkTarget>,
    junk_selected: Vec<bool>,
    junk_use_quarantine: bool,

    // Duplicados
    dup_root: PathBuf,
    dup_min_kb: u64,
    dup_protect_programs: bool,
    dup_rule: AutoCleanRule,
    dup_results: DuplicateResults,
    dup_selected_group: Option<usize>,
    dup_keep_path: Option<PathBuf>,

    // Mapa y Arbol
    tree_root: PathBuf,
    tree_sub_view: TreeSubView,
    tree_report: Option<StorageHierarchyReport>,
    treemap_state: TreemapState,
    tree_selected_format: Option<usize>,

    // Residuos
    orphan_custom_root: Option<PathBuf>,
    orphan_stale_days: u64,
    orphans: Vec<OrphanCandidate>,
    orphan_selected: Vec<bool>,

    // OneDrive Local
    onedrive_roots: Vec<OneDriveRoot>,
    onedrive_min_mb: f64,
    onedrive_days: u64,
    onedrive_protect_git: bool,
    onedrive_items: Vec<OneDriveCandidate>,
    onedrive_selected: Vec<bool>,

    // Cuarentena
    quarantine_loaded: bool,
    quarantine_items: Vec<QuarantineRecord>,
    quarantine_filter: String,

    preview: FilePreviewState,
}

impl Default for StorageViewState {
    fn default() -> Self {
        let dl = default_user_folder(Some("Downloads"));
        Self {
            sub_tab: StorageSubTab::Temporales,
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
            dup_root: dl.clone(),
            dup_min_kb: 100,
            dup_protect_programs: true,
            dup_rule: AutoCleanRule::KeepOutsideDownloads,
            dup_results: DuplicateResults::default(),
            dup_selected_group: None,
            dup_keep_path: None,
            tree_root: dl,
            tree_sub_view: TreeSubView::Treemap,
            tree_report: None,
            treemap_state: TreemapState::default(),
            tree_selected_format: None,
            orphan_custom_root: None,
            orphan_stale_days: 45,
            orphans: Vec::new(),
            orphan_selected: Vec::new(),
            onedrive_roots: Vec::new(),
            onedrive_min_mb: 25.0,
            onedrive_days: 30,
            onedrive_protect_git: true,
            onedrive_items: Vec::new(),
            onedrive_selected: Vec::new(),
            quarantine_loaded: false,
            quarantine_items: Vec::new(),
            quarantine_filter: String::new(),
            preview: FilePreviewState::default(),
        }
    }
}

impl StorageViewState {
    pub fn is_busy(&self) -> bool {
        self.active_task.is_some()
    }

    pub fn poll_bg(&mut self) {
        let Some((_, _, rx)) = self.active_task.as_ref() else {
            return;
        };
        let mut finished = false;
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
                StorageBgMsg::JunkCleaned { updated, msg } => {
                    self.junk_targets = updated;
                    self.junk_selected = vec![false; self.junk_targets.len()];
                    self.status_banner = msg;
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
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
                    self.dup_keep_path = self
                        .dup_results
                        .groups
                        .first()
                        .and_then(|g| g.paths.first().cloned());
                    finished = true;
                }
                StorageBgMsg::DupsActionDone { msg, rescan_hint } => {
                    self.status_banner = msg;
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
                    if rescan_hint {
                        self.dup_results.groups.clear();
                        self.dup_selected_group = None;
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
                StorageBgMsg::OrphansQuarantined(msg) => {
                    self.status_banner = msg;
                    self.orphans.clear();
                    self.orphan_selected.clear();
                    self.quarantine_loaded = false;
                    self.audit_dirty = true;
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

    pub fn ui(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Almacenamiento Inteligente")
                    .size(19.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.is_busy() {
                    draw_status_tag(ui, "EN CURSO", TagTone::Warn, pal);
                } else {
                    draw_status_tag(ui, "M2 NATIVO", TagTone::Ok, pal);
                }
            });
        });
        ui.add_space(6.0);

        // Sub-pestanas 0px sin acentos cian
        ui.horizontal_wrapped(|ui| {
            for tab in StorageSubTab::ALL {
                let sel = self.sub_tab == tab;
                let btn =
                    egui::Button::new(egui::RichText::new(tab.title()).size(12.0).color(if sel {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    }))
                    .fill(if sel { pal.bg_active } else { pal.bg_glass })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if sel {
                            pal.border_selected
                        } else {
                            pal.border_hairline
                        },
                    ))
                    .rounding(Rounding::ZERO);
                if ui.add(btn).clicked() {
                    self.sub_tab = tab;
                    if tab == StorageSubTab::Cuarentena && !self.quarantine_loaded {
                        self.reload_quarantine_ro();
                    }
                }
            }
        });
        ui.add_space(6.0);

        // Barra de estado y progreso cooperativo
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let msg = self
                        .progress
                        .as_ref()
                        .map(|p| format!("[{}%] {}", p.percent, p.message))
                        .unwrap_or_else(|| self.status_banner.clone());
                    ui.label(
                        egui::RichText::new(msg)
                            .font(FontId::monospace(11.0))
                            .color(pal.text_secondary),
                    );
                    if let Some((_, ctrl, _)) = &self.active_task {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new("Cancelar")
                                        .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
                                )
                                .clicked()
                            {
                                ctrl.cancel();
                                self.status_banner =
                                    "Cancelando operacion de forma segura...".to_string();
                            }
                        });
                    }
                });
                if let Some(p) = &self.progress {
                    ui.add_space(4.0);
                    let frac = (p.percent as f32 / 100.0).clamp(0.0, 1.0);
                    let (bar_r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 5.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(bar_r, 0.0, pal.bg_track);
                    let fill_r = egui::Rect::from_min_size(
                        bar_r.min,
                        Vec2::new(bar_r.width() * frac, bar_r.height()),
                    );
                    ui.painter().rect_filled(fill_r, 0.0, pal.border_selected);
                }
            });
        ui.add_space(8.0);

        match self.sub_tab {
            StorageSubTab::Temporales => self.ui_junk(ui, pal),
            StorageSubTab::Duplicados => self.ui_duplicates(ctx, ui, pal),
            StorageSubTab::MapaArbol => self.ui_tree(ctx, ui, pal),
            StorageSubTab::Residuos => self.ui_orphans(ctx, ui, pal),
            StorageSubTab::OneDrive => self.ui_onedrive(ui, pal),
            StorageSubTab::Cuarentena => self.ui_quarantine(ctx, ui, pal),
        }

        self.draw_confirm_modal(ctx, pal);
    }

    fn ui_junk(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Escanear temporales")
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected)),
                )
                .clicked()
            {
                self.start_task("Analizando temporales...", |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let cb = |pct: u8, msg: &str| {
                        let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                    };
                    let targets = scan_junk_targets(None, Some(&flag), Some(&cb));
                    let _ = tx.send(StorageBgMsg::JunkScanned(targets));
                });
            }
            if ui
                .add_enabled(
                    !busy && !self.junk_targets.is_empty(),
                    egui::Button::new("Sel. seguros"),
                )
                .clicked()
            {
                for (i, t) in self.junk_targets.iter().enumerate() {
                    if let Some(s) = self.junk_selected.get_mut(i) {
                        *s = !t.requires_admin && t.file_count > 0;
                    }
                }
            }
            if ui
                .add_enabled(
                    !busy && !self.junk_targets.is_empty(),
                    egui::Button::new("Limpiar sel."),
                )
                .clicked()
            {
                self.junk_selected.fill(false);
            }
            ui.checkbox(
                &mut self.junk_use_quarantine,
                "Respaldar en Cuarentena (30d)",
            );

            let any_sel = self.junk_selected.iter().any(|&v| v);
            if ui
                .add_enabled(
                    !busy && any_sel,
                    egui::Button::new("Limpiar seleccionados")
                        .fill(pal.tag_ok_bg)
                        .stroke(Stroke::new(1.0_f32, pal.tag_ok)),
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
                    let msg = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let rep = clean_junk_targets(
                                &mut chosen,
                                &vault,
                                use_q,
                                Some(&flag),
                                Some(&cb),
                            );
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
                            format!(
                                "Limpieza terminada: {} archivos, {} liberados, {} omitidos.",
                                rep.removed,
                                format_bytes(rep.freed_bytes),
                                rep.skipped_locked
                            )
                        }
                        Err(e) => format!("No se pudo abrir la boveda de Cuarentena: {e}"),
                    };
                    let _ = tx.send(StorageBgMsg::JunkCleaned {
                        updated: targets,
                        msg,
                    });
                });
            }
        });
        ui.add_space(8.0);

        egui::Frame::none()
            .fill(pal.bg_table)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("junk_table_scroll")
                    .show(ui, |ui| {
                        if self.junk_targets.is_empty() {
                            ui.label(
                                egui::RichText::new("Pulsa 'Escanear temporales' para listar caches seguros y archivos residuales.")
                                    .color(pal.text_muted),
                            );
                            return;
                        }
                        for (idx, t) in self.junk_targets.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if let Some(chk) = self.junk_selected.get_mut(idx) {
                                    ui.checkbox(chk, "");
                                }
                                draw_status_tag(
                                    ui,
                                    &t.category,
                                    if t.requires_admin { TagTone::Warn } else { TagTone::Neutral },
                                    pal,
                                );
                                ui.label(egui::RichText::new(&t.label).strong().color(pal.text_primary));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Ver").clicked() {
                                        let _ = reveal_in_explorer(&t.path);
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} archivos | {}",
                                            t.file_count,
                                            format_bytes(t.reclaimable_bytes)
                                        ))
                                        .font(FontId::monospace(11.0))
                                        .color(pal.text_secondary),
                                    );
                                });
                            });
                            ui.label(
                                egui::RichText::new(format!(
                                    "  {} (antiguedad min. {}d)",
                                    t.path.display(),
                                    t.min_age_days
                                ))
                                .font(FontId::monospace(10.0))
                                .color(pal.text_muted),
                            );
                            ui.separator();
                        }
                    });
            });
    }

    fn ui_duplicates(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if ui.add_enabled(!busy, egui::Button::new(lbl)).clicked() {
                    self.dup_root = default_user_folder(sub);
                }
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Elegir carpeta..."))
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
            ui.checkbox(&mut self.dup_protect_programs, "Proteger programas y carpetas copiadas");
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Buscar duplicados")
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected)),
                )
                .clicked()
            {
                let root = self.dup_root.clone();
                let min_bytes = self.dup_min_kb.saturating_mul(1024);
                let prot = self.dup_protect_programs;
                self.start_task("Buscando duplicados BLAKE3...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let cb = |pct: u8, msg: &str| {
                        let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                    };
                    let mut cache = HashCache::open(None, 200).ok();
                    let res = find_duplicates(&[root], min_bytes, prot, cache.as_mut(), Some(&flag), Some(&cb));
                    let _ = tx.send(StorageBgMsg::DupsScanned(res));
                });
            }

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
            if ui
                .add_enabled(
                    !busy && !safe_plan.is_empty(),
                    egui::Button::new(format!("Autolimpiar ({} grupos)", safe_plan.len()))
                        .fill(pal.tag_ok_bg)
                        .stroke(Stroke::new(1.0_f32, pal.tag_ok)),
                )
                .clicked()
            {
                let plan_own = safe_plan;
                self.start_task("Moviendo duplicados seguros a Cuarentena...", move |ctrl, tx| {
                    let flag = ctrl.clone_flag();
                    let msg = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let cb = |done: usize, tot: usize| {
                                let pct = (10 + (done * 88) / tot.max(1)).min(98) as u8;
                                let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(
                                    pct,
                                    format!("Asegurando duplicados ({done}/{tot})..."),
                                )));
                            };
                            let res = quarantine_duplicates_plan(&plan_own, &vault, Some(&flag), Some(&cb));
                            log_audit_action(
                                "Depuracion",
                                "quarantine_duplicates",
                                &format!("{} copias a Cuarentena ({})", res.moved, format_bytes(res.freed_bytes)),
                                res.freed_bytes,
                            );
                            format!(
                                "Autolimpieza completada: {} movidos a Cuarentena ({}), {} omitidos.",
                                res.moved,
                                format_bytes(res.freed_bytes),
                                res.skipped
                            )
                        }
                        Err(e) => format!("Error abriendo Cuarentena: {e}"),
                    };
                    let _ = tx.send(StorageBgMsg::DupsActionDone {
                        msg,
                        rescan_hint: true,
                    });
                });
            }
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            // Columna izquierda: lista de grupos
            egui::Frame::none()
                .fill(pal.bg_table)
                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                .inner_margin(egui::Margin::same(8.0))
                .show(&mut cols[0], |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("dup_groups_scroll")
                        .show(ui, |ui| {
                            if self.dup_results.groups.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin grupos duplicados cargados.")
                                        .color(pal.text_muted),
                                );
                                return;
                            }
                            for (idx, g) in self.dup_results.groups.iter().enumerate() {
                                let sel = self.dup_selected_group == Some(idx);
                                let fname = g
                                    .paths
                                    .first()
                                    .and_then(|p| p.file_name())
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("archivo");
                                let row_lbl = format!(
                                    "{} ({} copias | {} desp.)",
                                    fname,
                                    g.paths.len(),
                                    format_bytes(g.wasted_bytes)
                                );
                                ui.horizontal(|ui| {
                                    if !g.protected_reason.is_empty() {
                                        draw_status_tag(ui, "PROTEGIDO", TagTone::Warn, pal);
                                    }
                                    if ui.selectable_label(sel, row_lbl).clicked() {
                                        self.dup_selected_group = Some(idx);
                                        self.dup_keep_path = g.paths.first().cloned();
                                        self.preview.set_path(ctx, g.paths.first().cloned());
                                    }
                                });
                            }
                        });
                });

            // Columna derecha: copias del grupo + hardlink + vista previa
            let Some(g_idx) = self.dup_selected_group else {
                cols[1].label(egui::RichText::new("Selecciona un grupo para ver sus copias.").color(pal.text_muted));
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
                                if ui
                                    .add_enabled(!busy && !prot, egui::Button::new("Enlace duro NTFS"))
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
                                        });
                                    });
                                }
                                if ui
                                    .add_enabled(!busy && !prot, egui::Button::new("Mover copias a Cuarentena"))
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
                                        let msg = match QuarantineVault::new(None) {
                                            Ok(vault) => {
                                                let r = quarantine_duplicates_plan(&plan_one, &vault, Some(&flag), None);
                                                format!(
                                                    "Grupo asegurado en Cuarentena: {} copias ({}).",
                                                    r.moved,
                                                    format_bytes(r.freed_bytes)
                                                )
                                            }
                                            Err(e) => format!("Error en Cuarentena: {e}"),
                                        };
                                        let _ = tx.send(StorageBgMsg::DupsActionDone {
                                            msg,
                                            rescan_hint: true,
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

    fn ui_tree(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            for (lbl, sub) in [
                ("Descargas", Some("Downloads")),
                ("Documentos", Some("Documents")),
                ("Perfil", None),
            ] {
                if ui.add_enabled(!busy, egui::Button::new(lbl)).clicked() {
                    self.tree_root = default_user_folder(sub);
                }
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Elegir carpeta..."))
                .clicked()
            {
                if let Some(chosen) = pick_folder_dialog(
                    "Seleccionar carpeta para Mapa de Espacio",
                    Some(&self.tree_root),
                ) {
                    self.tree_root = chosen;
                }
            }
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Analizar espacio")
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected)),
                )
                .clicked()
            {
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
            ui.separator();
            for (sv, lbl) in [
                (TreeSubView::Treemap, "Treemap"),
                (TreeSubView::Formatos, "Formatos"),
                (TreeSubView::TopPesados, "Top 100 pesados"),
            ] {
                let sel = self.tree_sub_view == sv;
                if ui
                    .add(
                        egui::Button::new(lbl)
                            .fill(if sel {
                                pal.bg_active
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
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
                egui::RichText::new("Pulsa 'Analizar espacio' para inspeccionar carpetas, formatos y los 100 archivos mas pesados.")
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
                    egui::ScrollArea::vertical().id_salt("formats_scroll").show(
                        &mut cols[0],
                        |ui| {
                            for (idx, fg) in rep.formats.iter().enumerate() {
                                let sel = self.tree_selected_format == Some(idx);
                                let lbl = format!(
                                    "{} [{}] | {} arch | {}",
                                    fg.extension,
                                    fg.category,
                                    fg.file_count,
                                    format_bytes(fg.total_bytes)
                                );
                                if ui.selectable_label(sel, lbl).clicked() {
                                    self.tree_selected_format = Some(idx);
                                }
                            }
                        },
                    );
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
                                                        let (ok, msg, _) = vault.quarantine_path(
                                                            p,
                                                            "Mapa:Formato",
                                                            false,
                                                            false,
                                                        );
                                                        self.status_banner = msg;
                                                        if ok {
                                                            moved_to_subtract.push(p.clone());
                                                            self.quarantine_loaded = false;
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
                ui.columns(2, |cols| {
                    egui::ScrollArea::vertical().id_salt("top100_scroll").show(
                        &mut cols[0],
                        |ui| {
                            for item in &rep.heaviest_files {
                                ui.horizontal(|ui| {
                                    if ui.button("Ver").clicked() {
                                        self.preview.set_path(ctx, Some(item.path.clone()));
                                    }
                                    if ui.button("Cuarentena").clicked() {
                                        if let Ok(vault) = QuarantineVault::new(None) {
                                            let (ok, msg, _) = vault.quarantine_path(
                                                &item.path,
                                                "Mapa:Pesado",
                                                false,
                                                false,
                                            );
                                            self.status_banner = msg;
                                            if ok {
                                                moved_to_subtract.push(item.path.clone());
                                                self.quarantine_loaded = false;
                                            }
                                        }
                                    }
                                    let name = item
                                        .path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("archivo");
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{} | {} | {}",
                                            format_bytes(item.size_bytes),
                                            name,
                                            item.path.display()
                                        ))
                                        .font(FontId::monospace(10.5)),
                                    );
                                });
                            }
                        },
                    );
                    self.preview.ui(&mut cols[1], pal);
                });
            }
        }

        if !moved_to_subtract.is_empty() {
            subtract_moved_from_tree(&mut rep, &moved_to_subtract);
        }
        self.tree_report = Some(rep);
    }

    fn ui_orphans(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("Perfil completo + AppData"))
                .clicked()
            {
                self.orphan_custom_root = None;
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Elegir carpeta..."))
                .clicked()
            {
                if let Some(p) = pick_folder_dialog("Seleccionar carpeta para Residuos", None) {
                    self.orphan_custom_root = Some(p);
                }
            }
            ui.label("Inactivos dias:");
            ui.add(egui::DragValue::new(&mut self.orphan_stale_days).range(7..=365));
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Buscar residuos")
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected)),
                )
                .clicked()
            {
                let custom = self.orphan_custom_root.clone().map(|p| vec![p]);
                let days = self.orphan_stale_days;
                self.start_task(
                    "Buscando residuos y entornos inactivos...",
                    move |ctrl, tx| {
                        let flag = ctrl.clone_flag();
                        let cb = |pct: u8, msg: &str| {
                            let _ = tx.send(StorageBgMsg::Progress(TaskProgress::new(pct, msg)));
                        };
                        let items =
                            scan_orphan_artifacts(custom.as_deref(), days, Some(&flag), Some(&cb));
                        let _ = tx.send(StorageBgMsg::OrphansScanned(items));
                    },
                );
            }
            let any_sel = self.orphan_selected.iter().any(|&v| v);
            if ui
                .add_enabled(
                    !busy && any_sel,
                    egui::Button::new("Mover seleccionados a Cuarentena")
                        .fill(pal.tag_ok_bg)
                        .stroke(Stroke::new(1.0_f32, pal.tag_ok)),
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
                    let msg = match QuarantineVault::new(None) {
                        Ok(vault) => {
                            let res = quarantine_orphans(&chosen, &vault, Some(&flag), None);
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
                            format!(
                                "Residuos asegurados en Cuarentena: {} ({}), {} omitidos.",
                                res.moved,
                                format_bytes(res.freed_bytes),
                                res.skipped
                            )
                        }
                        Err(e) => format!("Error en Cuarentena: {e}"),
                    };
                    let _ = tx.send(StorageBgMsg::OrphansQuarantined(msg));
                });
            }
        });
        ui.add_space(6.0);

        ui.columns(2, |cols| {
            egui::ScrollArea::vertical()
                .id_salt("orphans_scroll")
                .show(&mut cols[0], |ui| {
                    if self.orphans.is_empty() {
                        ui.label(
                            egui::RichText::new("Sin residuos detectados todavia.")
                                .color(pal.text_muted),
                        );
                        return;
                    }
                    for (idx, item) in self.orphans.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let can_select = item.confidence != "EN_USO";
                            if let Some(chk) = self.orphan_selected.get_mut(idx) {
                                ui.add_enabled(can_select, egui::Checkbox::new(chk, ""));
                            }
                            let tone = match item.confidence.as_str() {
                                "SEGURO" => TagTone::Ok,
                                "EN_USO" => TagTone::Risk,
                                _ => TagTone::Warn,
                            };
                            draw_status_tag(ui, &item.confidence, tone, pal);
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} | {} | {}",
                                        item.kind,
                                        format_bytes(item.size_bytes),
                                        item.path.display()
                                    ),
                                )
                                .clicked()
                            {
                                self.preview.set_path(ctx, Some(item.path.clone()));
                            }
                        });
                    }
                });
            self.preview.ui(&mut cols[1], pal);
        });
    }

    fn ui_onedrive(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        let busy = self.is_busy();
        ui.horizontal_wrapped(|ui| {
            ui.label("Min MB:");
            ui.add(egui::DragValue::new(&mut self.onedrive_min_mb).range(1.0..=50_000.0));
            ui.label("Dias sin uso:");
            ui.add(egui::DragValue::new(&mut self.onedrive_days).range(1..=365));
            ui.checkbox(&mut self.onedrive_protect_git, "Proteger repos .git / .venv");
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new("Escanear OneDrive local")
                        .fill(pal.bg_active)
                        .stroke(Stroke::new(1.0_f32, pal.border_selected)),
                )
                .clicked()
            {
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
            let any_sel = self.onedrive_selected.iter().any(|&v| v);
            if ui
                .add_enabled(
                    !busy && any_sel,
                    egui::Button::new("Liberar espacio local (+U -P)")
                        .fill(pal.tag_ok_bg)
                        .stroke(Stroke::new(1.0_f32, pal.tag_ok)),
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
                        &format!("{} archivos solo en nube ({})", rep.dehydrated, format_bytes(rep.freed_bytes)),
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
        });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new("Nota: OneDrive Local deshidrata archivos inactivos en SSD sin borrarlos de la nube. OneDrive Nube (Microsoft Graph OAuth) llegara en v1.1.")
                .size(11.0)
                .color(pal.text_muted),
        );
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .id_salt("onedrive_scroll")
            .show(ui, |ui| {
                if self.onedrive_items.is_empty() {
                    ui.label(egui::RichText::new("Pulsa 'Escanear OneDrive local' para listar archivos pesados hidratados.").color(pal.text_muted));
                    return;
                }
                for (idx, item) in self.onedrive_items.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if let Some(chk) = self.onedrive_selected.get_mut(idx) {
                            ui.checkbox(chk, "");
                        }
                        draw_status_tag(ui, &item.reason, TagTone::Neutral, pal);
                        ui.label(
                            egui::RichText::new(format!("{} | {}", format_bytes(item.size_bytes), item.location))
                                .font(FontId::monospace(10.5)),
                        );
                    });
                }
            });
    }

    fn ui_quarantine(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        if !self.quarantine_loaded {
            self.reload_quarantine_ro();
        }
        let total_bytes: u64 = self.quarantine_items.iter().map(|r| r.size_bytes).sum();

        ui.horizontal_wrapped(|ui| {
            ui.label("Buscar:");
            ui.add(egui::TextEdit::singleline(&mut self.quarantine_filter).desired_width(220.0));
            if ui.button("Actualizar").clicked() {
                self.reload_quarantine_ro();
            }
            if ui.button("Purgar basura >30d").clicked() {
                if let Ok(vault) = QuarantineVault::new(None) {
                    let (purged, freed) = vault.purge_expired_items(30, true);
                    self.status_banner = format!(
                        "Purga >30d: {purged} lotes antiguos eliminados ({}).",
                        format_bytes(freed)
                    );
                    self.reload_quarantine_ro();
                }
            }
            if ui
                .add_enabled(
                    !self.quarantine_items.is_empty(),
                    egui::Button::new("Vaciar boveda")
                        .fill(pal.tag_risk_bg)
                        .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
                )
                .clicked()
            {
                self.confirm_modal = Some(ConfirmAction::EmptyQuarantineVault {
                    count: self.quarantine_items.len(),
                    total_bytes,
                });
            }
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

        let needle = self.quarantine_filter.trim().to_ascii_lowercase();
        let filtered: Vec<QuarantineRecord> = self
            .quarantine_items
            .iter()
            .filter(|r| {
                needle.is_empty()
                    || r.original_path.to_ascii_lowercase().contains(&needle)
                    || r.category.to_ascii_lowercase().contains(&needle)
            })
            .cloned()
            .collect();

        ui.columns(2, |cols| {
            egui::ScrollArea::vertical()
                .id_salt("quarantine_scroll")
                .show(&mut cols[0], |ui| {
                    if filtered.is_empty() {
                        ui.label(
                            egui::RichText::new("Boveda de Cuarentena vacia.")
                                .color(pal.text_muted),
                        );
                        return;
                    }
                    for rec in filtered {
                        ui.horizontal(|ui| {
                            draw_status_tag(ui, &rec.category, TagTone::Neutral, pal);
                            if ui.button("Restaurar").clicked() {
                                if let Ok(vault) = QuarantineVault::new(None) {
                                    let (_, msg) = vault.restore_item(&rec.item_id);
                                    self.status_banner = msg;
                                    self.reload_quarantine_ro();
                                }
                            }
                            if ui.button("Eliminar").clicked() {
                                self.confirm_modal = Some(ConfirmAction::DeleteQuarantineItem {
                                    item_id: rec.item_id.clone(),
                                    name: rec.original_path.clone(),
                                });
                            }
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} | {}",
                                        format_bytes(rec.size_bytes),
                                        rec.original_path
                                    ),
                                )
                                .clicked()
                            {
                                self.preview
                                    .set_path(ctx, Some(PathBuf::from(&rec.vault_path)));
                            }
                        });
                    }
                });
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
                            egui::Button::new("Eliminar definitivamente")
                                .fill(pal.tag_risk_bg)
                                .stroke(Stroke::new(1.0_f32, pal.tag_risk)),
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
