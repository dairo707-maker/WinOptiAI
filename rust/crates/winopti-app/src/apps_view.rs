//! Vista nativa M5 homologada: Administrador de Aplicaciones con tabla ordenable, iconos reales y menu contextual.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{ColorImage, FontId, Rounding, Stroke, TextureHandle, TextureOptions, Vec2};
use winopti_apps::app_manager::{
    bulk_upgrade_skip_reason, can_upgrade, check_app_updates_winget, find_app_leftovers,
    list_installed_apps, retired_reason, running_app_processes, uninstall_installed_app,
    upgrade_app_winget, upgrade_app_winget_elevated, upgrade_app_winget_interactive,
    upgrade_apps_winget, upgrade_block_reason, winget_package_info, InstalledApp,
    WingetPackageInfo,
};
use winopti_apps::usage_telemetry::format_app_last_used;
use winopti_core::safety_guard::QuarantineVault;
use winopti_core::sre_policy::SREPolicyEngine;
use winopti_core::task_control::TaskControl;
use winopti_win32::{extract_file_icon_rgba, open_uri_or_tool, reveal_in_explorer};

use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{TagTone, TrodaiPalette};
use crate::treemap::format_bytes;
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppsFilter {
    All,
    WithUpdates,
    UnusedRecent,
    Protected,
}

enum AppsBgMsg {
    Progress(String),
    InventoryLoaded(Vec<InstalledApp>),
    UpdatesChecked {
        apps: Vec<InstalledApp>,
        msg: String,
    },
    SingleUpgraded {
        app: Box<InstalledApp>,
        ok: bool,
        msg: String,
    },
    BatchUpgraded {
        apps: Vec<InstalledApp>,
        summary: String,
    },
    PackageInfoLoaded {
        app_name: String,
        info: Box<WingetPackageInfo>,
    },
    Uninstalled {
        app_id: String,
        app: Box<InstalledApp>,
        ok: bool,
        msg: String,
        leftovers: Vec<PathBuf>,
    },
    IconsBatch(Vec<(String, Vec<u8>, u32, u32)>),
}

enum AppsModal {
    PackageInfo {
        app_name: String,
        winget_id: String,
        loading: bool,
        info: Option<WingetPackageInfo>,
    },
    ConfirmRunningProcs {
        app: Box<InstalledApp>,
        procs: Vec<String>,
    },
    ConfirmUninstall {
        app: Box<InstalledApp>,
    },
    ConfirmLeftovers {
        app_name: String,
        paths: Vec<PathBuf>,
    },
}

const APPS_COLUMNS: &[TableColumn] = &[
    TableColumn::new("ESTADO", 118.0, CellAlign::Center).min_width(88.0),
    TableColumn::new("APLICACION", 285.0, CellAlign::Left).min_width(140.0),
    TableColumn::new("VERSION", 125.0, CellAlign::Left).min_width(76.0),
    TableColumn::new("NUEVA VERSION", 132.0, CellAlign::Left).min_width(86.0),
    TableColumn::new("TAMANO", 94.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("ULTIMO USO", 136.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("EDITOR", 210.0, CellAlign::Left).min_width(100.0),
];

fn clean_icon_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    if let Some((left, right)) = trimmed.rsplit_once(',') {
        if right
            .trim()
            .trim_start_matches('-')
            .chars()
            .all(|c| c.is_ascii_digit())
        {
            return Some(left.trim().trim_matches('"').to_string());
        }
    }
    Some(trimmed.to_string())
}

pub struct AppsViewState {
    loaded_once: bool,
    guide_expanded: bool,
    filter: AppsFilter,
    search: String,
    apps: Vec<InstalledApp>,
    table_state: DataTableState,
    app_icons: HashMap<String, TextureHandle>,
    icon_rx: Option<Receiver<AppsBgMsg>>,
    status_banner: String,
    bg_rx: Option<(String, Receiver<AppsBgMsg>)>,
    batch_cancel: Option<TaskControl>,
    modal: Option<AppsModal>,
    pub audit_dirty: bool,
}

impl Default for AppsViewState {
    fn default() -> Self {
        Self {
            loaded_once: false,
            guide_expanded: false,
            filter: AppsFilter::All,
            search: String::new(),
            apps: Vec::new(),
            table_state: DataTableState::default(),
            app_icons: HashMap::new(),
            icon_rx: None,
            status_banner: "Desinstala apps con seguridad y busca nuevas versiones via winget."
                .to_string(),
            bg_rx: None,
            batch_cancel: None,
            modal: None,
            audit_dirty: false,
        }
    }
}

impl AppsViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn busy_label(&self) -> Option<&str> {
        self.bg_rx.as_ref().map(|(lbl, _)| lbl.as_str())
    }

    pub fn has_scanned(&self) -> bool {
        !self.apps.is_empty()
    }

    pub fn update_count(&self) -> usize {
        self.apps.iter().filter(|a| can_upgrade(a)).count()
    }

    pub fn poll_bg(&mut self) {
        let mut done = false;
        let mut spawn_icons = false;
        if let Some((_, ref rx)) = self.bg_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    AppsBgMsg::Progress(txt) => {
                        self.status_banner = txt;
                    }
                    AppsBgMsg::InventoryLoaded(list) => {
                        self.status_banner = format!("{} aplicaciones inventariadas.", list.len());
                        self.apps = list;
                        spawn_icons = true;
                        done = true;
                    }
                    AppsBgMsg::UpdatesChecked { apps, msg } => {
                        self.apps = apps;
                        self.status_banner = msg;
                        spawn_icons = true;
                        done = true;
                    }
                    AppsBgMsg::SingleUpgraded { app, ok, msg } => {
                        if let Some(slot) = self.apps.iter_mut().find(|a| a.app_id == app.app_id) {
                            *slot = *app;
                            if ok && !slot.available_version.is_empty() {
                                slot.version = slot.available_version.clone();
                                slot.available_version.clear();
                            }
                        }
                        self.status_banner = msg;
                        if ok {
                            self.audit_dirty = true;
                        }
                        done = true;
                    }
                    AppsBgMsg::BatchUpgraded { apps, summary } => {
                        for updated in apps {
                            if let Some(slot) =
                                self.apps.iter_mut().find(|a| a.app_id == updated.app_id)
                            {
                                *slot = updated;
                            }
                        }
                        self.status_banner = summary;
                        self.batch_cancel = None;
                        self.audit_dirty = true;
                        done = true;
                    }
                    AppsBgMsg::PackageInfoLoaded { app_name, info } => {
                        if let Some(AppsModal::PackageInfo {
                            app_name: ref cur_name,
                            ref mut loading,
                            info: ref mut slot,
                            ..
                        }) = self.modal
                        {
                            if *cur_name == app_name {
                                *loading = false;
                                *slot = Some(*info);
                            }
                        }
                        done = true;
                    }
                    AppsBgMsg::Uninstalled {
                        app_id,
                        app,
                        ok,
                        msg,
                        leftovers,
                    } => {
                        if ok {
                            self.apps.retain(|a| a.app_id != app_id);
                            self.audit_dirty = true;
                            if !leftovers.is_empty() {
                                self.modal = Some(AppsModal::ConfirmLeftovers {
                                    app_name: app.name.clone(),
                                    paths: leftovers,
                                });
                            }
                        }
                        self.status_banner = msg;
                        done = true;
                    }
                    AppsBgMsg::IconsBatch(_) => {}
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
        if spawn_icons {
            self.spawn_icon_extraction();
        }
    }

    fn poll_icons_with_ctx(&mut self, ctx: &egui::Context) {
        let Some(ref rx) = self.icon_rx else {
            return;
        };
        let mut finished = false;
        while let Ok(msg) = rx.try_recv() {
            if let AppsBgMsg::IconsBatch(batch) = msg {
                for (app_id, rgba, w, h) in batch {
                    let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    let tex =
                        ctx.load_texture(format!("app_ico_{app_id}"), img, TextureOptions::LINEAR);
                    self.app_icons.insert(app_id, tex);
                }
                finished = true;
            }
        }
        if finished {
            self.icon_rx = None;
        }
    }

    fn spawn_icon_extraction(&mut self) {
        let jobs: Vec<(String, String, String)> = self
            .apps
            .iter()
            .filter(|a| !self.app_icons.contains_key(&a.app_id))
            .map(|a| {
                (
                    a.app_id.clone(),
                    a.icon_path.clone(),
                    a.install_location.clone(),
                )
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.icon_rx = Some(rx);
        thread::spawn(move || {
            let mut out = Vec::with_capacity(jobs.len().min(140));
            for (id, ico, loc) in jobs {
                let candidate = clean_icon_candidate(&ico).or_else(|| {
                    let p = PathBuf::from(loc.trim().trim_matches('"'));
                    if p.is_dir() {
                        std::fs::read_dir(&p)
                            .ok()
                            .and_then(|rd| {
                                rd.filter_map(|e| e.ok()).map(|e| e.path()).find(|f| {
                                    f.extension()
                                        .and_then(|x| x.to_str())
                                        .map(|x| x.eq_ignore_ascii_case("exe"))
                                        .unwrap_or(false)
                                })
                            })
                            .map(|f| f.to_string_lossy().into_owned())
                    } else {
                        None
                    }
                });
                if let Some(path) = candidate {
                    if let Some((px, w, h)) = extract_file_icon_rgba(&path, false) {
                        out.push((id, px, w, h));
                    }
                }
            }
            let _ = tx.send(AppsBgMsg::IconsBatch(out));
        });
    }

    fn spawn_inventory(&mut self, check_updates: bool) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let title = if check_updates {
            "Leyendo inventario y consultando winget upgrade...".to_string()
        } else {
            "Escaneando registro de aplicaciones instaladas...".to_string()
        };
        self.bg_rx = Some((title, rx));
        thread::spawn(move || {
            let mut apps = list_installed_apps(|_, msg| {
                let _ = tx.send(AppsBgMsg::Progress(msg.to_string()));
            });
            if check_updates {
                let _ = tx.send(AppsBgMsg::Progress(
                    "Consultando catalogo winget upgrade...".to_string(),
                ));
                let (_, msg) = check_app_updates_winget(&mut apps);
                let _ = tx.send(AppsBgMsg::UpdatesChecked { apps, msg });
            } else {
                let _ = tx.send(AppsBgMsg::InventoryLoaded(apps));
            }
        });
    }

    fn spawn_check_updates(&mut self) {
        if self.is_busy() {
            return;
        }
        if self.apps.is_empty() {
            self.spawn_inventory(true);
            return;
        }
        let mut apps = self.apps.clone();
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(("Consultando actualizaciones en winget...".to_string(), rx));
        thread::spawn(move || {
            let (_, msg) = check_app_updates_winget(&mut apps);
            let _ = tx.send(AppsBgMsg::UpdatesChecked { apps, msg });
        });
    }

    fn spawn_upgrade_single(&mut self, mut app: InstalledApp) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Actualizando {}...", app.name), rx));
        thread::spawn(move || {
            let (ok, msg) = upgrade_app_winget(&mut app, None, |_, line| {
                let _ = tx.send(AppsBgMsg::Progress(line.to_string()));
            });
            if ok {
                if let Ok(eng) = SREPolicyEngine::new(None) {
                    let _ = eng.record_audit_event("USER", "APP_UPGRADE", &msg, 0.0);
                }
            }
            let _ = tx.send(AppsBgMsg::SingleUpgraded {
                app: Box::new(app),
                ok,
                msg,
            });
        });
    }

    fn spawn_batch_upgrade(&mut self) {
        if self.is_busy() {
            return;
        }
        let mut candidates: Vec<InstalledApp> = self
            .apps
            .iter()
            .filter(|a| can_upgrade(a) && bulk_upgrade_skip_reason(a).is_empty())
            .cloned()
            .collect();
        if candidates.is_empty() {
            self.status_banner =
                "No hay actualizaciones seguras elegibles para lote (entornos dev/saltos mayores se actualizan manualmente)."
                    .to_string();
            return;
        }
        let ctrl = TaskControl::new();
        self.batch_cancel = Some(ctrl.clone());
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!(
                "Actualizando {} app(s) seguras en lote...",
                candidates.len()
            ),
            rx,
        ));
        thread::spawn(move || {
            let results = upgrade_apps_winget(&mut candidates, Some(&ctrl), |_, msg| {
                let _ = tx.send(AppsBgMsg::Progress(msg.to_string()));
            });
            let ok_n = results.iter().filter(|r| r.1).count();
            let summary = format!(
                "Lote finalizado: {ok_n}/{} aplicaciones actualizadas.",
                candidates.len()
            );
            if let Ok(eng) = SREPolicyEngine::new(None) {
                let _ = eng.record_audit_event("USER", "APP_UPGRADE_BATCH", &summary, 0.0);
            }
            let _ = tx.send(AppsBgMsg::BatchUpgraded {
                apps: candidates,
                summary,
            });
        });
    }

    fn spawn_package_info(&mut self, app: InstalledApp) {
        self.modal = Some(AppsModal::PackageInfo {
            app_name: app.name.clone(),
            winget_id: app.winget_id.clone(),
            loading: true,
            info: None,
        });
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Consultando winget show {}...", app.name), rx));
        thread::spawn(move || {
            let info = winget_package_info(&app);
            let _ = tx.send(AppsBgMsg::PackageInfoLoaded {
                app_name: app.name,
                info: Box::new(info),
            });
        });
    }

    fn spawn_uninstall(&mut self, app: InstalledApp) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((format!("Desinstalando {}...", app.name), rx));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(mut eng) => uninstall_installed_app(&app, &mut eng),
                Err(e) => (false, format!("Error SREPolicyEngine: {e}")),
            };
            let leftovers = if ok {
                find_app_leftovers(&app, None)
            } else {
                Vec::new()
            };
            let _ = tx.send(AppsBgMsg::Uninstalled {
                app_id: app.app_id.clone(),
                app: Box::new(app),
                ok,
                msg,
                leftovers,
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
        self.poll_icons_with_ctx(ctx);
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_inventory(false);
        }

        let busy = self.is_busy();
        draw_view_header(
            ui,
            pal,
            "Administrador de Aplicaciones",
            "Desinstala apps con seguridad y busca nuevas versiones via winget.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Escanear Aplicaciones",
                    Some(IconId::Apps),
                    ActionRole::Primary,
                    !busy,
                )
                .clicked()
                {
                    self.spawn_inventory(false);
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Que mejora esta vista (Administrador de Aplicaciones)",
            &[
                "Muestra todas tus aplicaciones reales con su icono, peso, editor y ultimo uso sin lecturas destructivas.",
                "Detecta actualizaciones via winget (descarga WinINet con reintentos, sin detener entornos dev).",
                "Clic derecho sobre cualquier fila abre acciones directas: Actualizar, UAC, Info, Abrir carpeta o Desinstalar.",
            ],
            &mut self.guide_expanded,
        );

        let selected_app = self
            .table_state
            .selected_row
            .and_then(|id| self.apps.get(id).cloned());
        let batch_eligible = self
            .apps
            .iter()
            .filter(|a| can_upgrade(a) && bulk_upgrade_skip_reason(a).is_empty())
            .count();

        let mut pending_upgrade: Option<InstalledApp> = None;
        let mut pending_elevated: Option<usize> = None;
        let mut pending_interactive: Option<usize> = None;
        let mut pending_info: Option<InstalledApp> = None;
        let mut pending_uninstall: Option<InstalledApp> = None;

        // Fila de botones semanticos + filtro rapido (identico a v062_apps_dark_980x650)
        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                "Buscar Actualizaciones",
                Some(IconId::Refresh),
                ActionRole::Ghost,
                !busy,
            )
            .clicked()
            {
                self.spawn_check_updates();
            }

            let sel_can_up = selected_app.as_ref().map(can_upgrade).unwrap_or(false);
            if trodai_button(
                ui,
                icons,
                pal,
                "Actualizar App",
                Some(IconId::Check),
                ActionRole::Restore,
                !busy && sel_can_up,
            )
            .clicked()
            {
                if let Some(app) = selected_app.clone() {
                    pending_upgrade = Some(app);
                }
            }

            if batch_eligible > 0
                && trodai_button(
                    ui,
                    icons,
                    pal,
                    &format!("Actualizar Seguras ({batch_eligible})"),
                    None,
                    ActionRole::Restore,
                    !busy,
                )
                .clicked()
            {
                self.spawn_batch_upgrade();
            }

            if let Some(ref ctrl) = self.batch_cancel {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Cancelar Lote",
                    Some(IconId::Close),
                    ActionRole::Risk,
                    true,
                )
                .clicked()
                {
                    ctrl.cancel();
                }
            }

            let can_uninst = selected_app
                .as_ref()
                .map(|a| a.protected_reason.is_empty())
                .unwrap_or(false);
            if trodai_button(
                ui,
                icons,
                pal,
                "Desinstalar",
                Some(IconId::Quarantine),
                ActionRole::Risk,
                !busy && can_uninst,
            )
            .clicked()
            {
                if let Some(app) = selected_app.clone() {
                    pending_uninstall = Some(app);
                }
            }

            for (flt, label) in [
                (AppsFilter::All, "Todas"),
                (AppsFilter::WithUpdates, "Con actualizacion"),
                (AppsFilter::UnusedRecent, "Sin uso >30d"),
                (AppsFilter::Protected, "Protegidas"),
            ] {
                let role = if self.filter == flt {
                    ActionRole::GhostSelected
                } else {
                    ActionRole::Ghost
                };
                if trodai_button(ui, icons, pal, label, None, role, true).clicked() {
                    self.filter = flt;
                }
            }

            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(210.0)
                    .hint_text("Filtrar app o editor..."),
            );
        });
        ui.add_space(6.0);

        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let q = self.search.trim().to_ascii_lowercase();
        let mut filtered_indices: Vec<usize> = self
            .apps
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                let match_filter = match self.filter {
                    AppsFilter::All => true,
                    AppsFilter::WithUpdates => !a.available_version.is_empty(),
                    AppsFilter::UnusedRecent => {
                        a.last_used_ts <= 0.0 || (now_s - a.last_used_ts) > 30.0 * 86_400.0
                    }
                    AppsFilter::Protected => !a.protected_reason.is_empty(),
                };
                if !match_filter {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                a.name.to_ascii_lowercase().contains(&q)
                    || a.publisher.to_ascii_lowercase().contains(&q)
                    || a.winget_id.to_ascii_lowercase().contains(&q)
            })
            .map(|(idx, _)| idx)
            .collect();

        // Ordenar por columna seleccionada
        if let Some(col) = self.table_state.sort_col {
            let asc = self.table_state.sort_asc;
            filtered_indices.sort_by(|&ia, &ib| {
                let a = &self.apps[ia];
                let b = &self.apps[ib];
                let ord = match col {
                    0 => {
                        let sa = if can_upgrade(a) {
                            0
                        } else if !a.protected_reason.is_empty() {
                            2
                        } else {
                            1
                        };
                        let sb = if can_upgrade(b) {
                            0
                        } else if !b.protected_reason.is_empty() {
                            2
                        } else {
                            1
                        };
                        sa.cmp(&sb)
                    }
                    1 => a
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase()),
                    2 => a.version.cmp(&b.version),
                    3 => a.available_version.cmp(&b.available_version),
                    4 => a.size_bytes.cmp(&b.size_bytes),
                    5 => a.last_used_ts.total_cmp(&b.last_used_ts),
                    _ => a
                        .publisher
                        .to_ascii_lowercase()
                        .cmp(&b.publisher.to_ascii_lowercase()),
                };
                if asc {
                    ord
                } else {
                    ord.reverse()
                }
            });
        }

        let updates_cnt = self.update_count();
        let unused_cnt = self
            .apps
            .iter()
            .filter(|a| a.last_used_ts <= 0.0 || (now_s - a.last_used_ts) > 30.0 * 86_400.0)
            .count();
        let summary = if self.apps.is_empty() {
            self.status_banner.clone()
        } else {
            format!(
                "Mostrando {} de {} apps | Actualizaciones: {} | Sin uso >30d: {} | {}",
                filtered_indices.len(),
                self.apps.len(),
                updates_cnt,
                unused_cnt,
                self.status_banner
            )
        };
        let sum_tone = if updates_cnt > 0 {
            TagTone::Warn
        } else if !self.apps.is_empty() {
            TagTone::Ok
        } else {
            TagTone::Neutral
        };
        draw_summary_bar(ui, pal, sum_tone, &summary, self.busy_label());

        let rows: Vec<TableRow> = filtered_indices
            .iter()
            .map(|&idx| {
                let app = &self.apps[idx];
                let retired = retired_reason(app);
                let block = upgrade_block_reason(app);
                let (state_txt, state_col) = if !retired.is_empty() {
                    ("RETIRADA", pal.tag_risk)
                } else if !app.protected_reason.is_empty() && block == app.protected_reason {
                    ("PROTEGIDA", pal.text_muted)
                } else if app.upgrade_status == "editor_only" {
                    ("SOLO EDITOR", pal.tag_warn)
                } else if app.upgrade_status == "needs_admin" {
                    ("ADMIN UAC", pal.tag_warn)
                } else if matches!(
                    app.upgrade_status.as_str(),
                    "needs_interactive" | "uninstall_failed"
                ) {
                    ("INTERACTIVO", pal.tag_warn)
                } else if can_upgrade(app) {
                    ("ACTUALIZAR", pal.tag_warn)
                } else {
                    ("AL DIA", pal.tag_ok)
                };

                let new_ver = if app.available_version.is_empty() {
                    "--".to_string()
                } else {
                    app.available_version.clone()
                };
                let new_col = if can_upgrade(app) {
                    pal.tag_warn
                } else {
                    pal.text_muted
                };
                let size_lbl = if app.size_bytes > 0 {
                    format_bytes(app.size_bytes)
                } else {
                    "--".to_string()
                };
                let last_use = format_app_last_used(app.last_used_ts, app.install_date_ts, None);
                let pub_txt = if app.publisher.is_empty() {
                    "--".to_string()
                } else {
                    app.publisher.clone()
                };
                let tip = if !app.upgrade_note.is_empty() {
                    format!("{} ({})\n{}", app.name, app.winget_id, app.upgrade_note)
                } else if !retired.is_empty() {
                    retired
                } else if !app.winget_id.is_empty() {
                    format!("{} | ID winget: {}", app.name, app.winget_id)
                } else {
                    app.name.clone()
                };
                let ico_tid = self.app_icons.get(&app.app_id).map(|t| t.id());

                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::mono(state_txt).with_color(state_col).with_bold(),
                        TableCell::text(&app.name)
                            .with_icon(ico_tid)
                            .with_tooltip(tip),
                        TableCell::mono(if app.version.is_empty() {
                            "--"
                        } else {
                            &app.version
                        })
                        .with_color(pal.text_secondary),
                        TableCell::mono(new_ver).with_color(new_col),
                        TableCell::mono(size_lbl)
                            .with_color(pal.text_secondary)
                            .with_sort_num(app.size_bytes as f64),
                        TableCell::text(last_use)
                            .with_color(pal.text_secondary)
                            .with_sort_num(app.last_used_ts),
                        TableCell::text(pub_txt).with_color(pal.text_secondary),
                    ],
                }
            })
            .collect();

        let tbl_out = draw_data_table(
            ui,
            "apps_main_table",
            pal,
            APPS_COLUMNS,
            &rows,
            &mut self.table_state,
            240.0,
            None,
            "No hay aplicaciones que coincidan con el filtro.",
            |menu_ui, row_id| {
                let Some(app) = self.apps.get(row_id).cloned() else {
                    return;
                };
                if can_upgrade(&app)
                    && menu_ui
                        .add_enabled(!busy, egui::Button::new("Actualizar ahora"))
                        .clicked()
                {
                    pending_upgrade = Some(app.clone());
                    menu_ui.close_menu();
                }
                if app.upgrade_status == "needs_admin"
                    && menu_ui
                        .add_enabled(!busy, egui::Button::new("Actualizar (Admin UAC)"))
                        .clicked()
                {
                    pending_elevated = Some(row_id);
                    menu_ui.close_menu();
                }
                if matches!(
                    app.upgrade_status.as_str(),
                    "needs_interactive" | "uninstall_failed"
                ) && menu_ui
                    .add_enabled(!busy, egui::Button::new("Actualizar modo interactivo"))
                    .clicked()
                {
                    pending_interactive = Some(row_id);
                    menu_ui.close_menu();
                }
                if !app.winget_id.is_empty()
                    && menu_ui
                        .add_enabled(!busy, egui::Button::new("Informacion del paquete"))
                        .clicked()
                {
                    pending_info = Some(app.clone());
                    menu_ui.close_menu();
                }
                if !app.upgrade_url.is_empty() && menu_ui.button("Abrir sitio oficial").clicked() {
                    let _ = open_uri_or_tool(&app.upgrade_url);
                    menu_ui.close_menu();
                }
                if !app.install_location.is_empty()
                    && menu_ui.button("Ver carpeta en Explorador").clicked()
                {
                    let _ = reveal_in_explorer(&PathBuf::from(&app.install_location));
                    menu_ui.close_menu();
                }
                if menu_ui.button("Copiar nombre e ID").clicked() {
                    menu_ui
                        .ctx()
                        .copy_text(format!("{} | {}", app.name, app.winget_id));
                    menu_ui.close_menu();
                }
                if app.protected_reason.is_empty()
                    && menu_ui
                        .add_enabled(!busy, egui::Button::new("Desinstalar..."))
                        .clicked()
                {
                    pending_uninstall = Some(app);
                    menu_ui.close_menu();
                }
            },
        );

        if let Some(row_id) = tbl_out.double_clicked_row {
            if let Some(app) = self.apps.get(row_id).cloned() {
                if !app.winget_id.is_empty() {
                    pending_info = Some(app);
                }
            }
        }

        if let Some(app) = pending_upgrade {
            let procs = running_app_processes(&app);
            if procs.is_empty() {
                self.spawn_upgrade_single(app);
            } else {
                self.modal = Some(AppsModal::ConfirmRunningProcs {
                    app: Box::new(app),
                    procs,
                });
            }
        }
        if let Some(idx) = pending_elevated {
            let (_, msg) = upgrade_app_winget_elevated(&mut self.apps[idx]);
            self.status_banner = msg;
        }
        if let Some(idx) = pending_interactive {
            let (_, msg) = upgrade_app_winget_interactive(&mut self.apps[idx]);
            self.status_banner = msg;
        }
        if let Some(app) = pending_info {
            self.spawn_package_info(app);
        }
        if let Some(app) = pending_uninstall {
            self.modal = Some(AppsModal::ConfirmUninstall { app: Box::new(app) });
        }

        self.draw_modals(ctx, pal);
    }

    fn draw_modals(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        let mut keep_modal = Some(modal);
        match keep_modal {
            Some(AppsModal::PackageInfo {
                ref app_name,
                ref winget_id,
                loading,
                ref info,
            }) => {
                let mut close = false;
                egui::Window::new(format!("Info: {app_name}"))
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
                            egui::RichText::new(format!("ID winget: {winget_id}"))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_muted),
                        );
                        ui.add_space(6.0);
                        if loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Consultando metadatos de winget show...");
                            });
                        } else if let Some(inf) = info {
                            if !inf.short_description.is_empty() {
                                ui.label(
                                    egui::RichText::new(&inf.short_description)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                            }
                            if !inf.description.is_empty() {
                                ui.label(
                                    egui::RichText::new(&inf.description)
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                );
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "Editor: {} | Licencia: {} | Autor: {}",
                                    inf.publisher, inf.license, inf.author
                                ))
                                .font(FontId::monospace(11.0))
                                .color(pal.text_muted),
                            );
                            if !inf.homepage.is_empty()
                                && ui
                                    .add(
                                        egui::Button::new("Abrir sitio oficial")
                                            .rounding(Rounding::ZERO),
                                    )
                                    .clicked()
                            {
                                let _ = open_uri_or_tool(&inf.homepage);
                            }
                        } else {
                            ui.label("Sin metadatos adicionales en el catalogo winget.");
                        }
                        ui.add_space(8.0);
                        if ui
                            .add(egui::Button::new("Cerrar").rounding(Rounding::ZERO))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                if close {
                    keep_modal = None;
                }
            }
            Some(AppsModal::ConfirmRunningProcs { ref app, ref procs }) => {
                let mut action: Option<bool> = None;
                let app_clone = (**app).clone();
                egui::Window::new("Procesos abiertos detectados")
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
                                "{} tiene procesos en ejecucion ({}). Conviene cerrarlos antes de actualizar.",
                                app_clone.name,
                                procs.join(", ")
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Continuar igual")
                                            .color(pal.primary_fg),
                                    )
                                    .fill(pal.primary_bg)
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        self.spawn_upgrade_single(app_clone);
                    }
                }
            }
            Some(AppsModal::ConfirmUninstall { ref app }) => {
                let mut action: Option<bool> = None;
                let app_clone = (**app).clone();
                egui::Window::new("Confirmar desinstalacion")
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
                                "Desinstalar '{}' ({})? Luego de desinstalar se buscaran restos seguros en AppData.",
                                app_clone.name, app_clone.version
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Desinstalar").color(pal.tag_risk),
                                    )
                                    .fill(pal.tag_risk_bg)
                                    .stroke(Stroke::new(1.0_f32, pal.tag_risk_bd))
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        self.spawn_uninstall(app_clone);
                    }
                }
            }
            Some(AppsModal::ConfirmLeftovers {
                ref app_name,
                ref paths,
            }) => {
                let mut action: Option<bool> = None;
                let paths_clone = paths.clone();
                let name_clone = app_name.clone();
                egui::Window::new("Restos detectados en AppData")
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
                                "Carpetas residuales asociadas a '{name_clone}' (se moveran a Cuarentena reversible):"
                            ))
                            .size(12.0)
                            .color(pal.text_primary),
                        );
                        for p in &paths_clone {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(p.to_string_lossy().as_ref())
                                        .font(FontId::monospace(10.5))
                                        .color(pal.text_secondary),
                                );
                                if ui
                                    .add(egui::Button::new("Ver").rounding(Rounding::ZERO))
                                    .clicked()
                                {
                                    let _ = reveal_in_explorer(p);
                                }
                            });
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("Mover a Cuarentena")
                                            .color(pal.primary_fg),
                                    )
                                    .fill(pal.primary_bg)
                                    .rounding(Rounding::ZERO),
                                )
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Conservar").rounding(Rounding::ZERO))
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        if let Ok(vault) = QuarantineVault::new(None) {
                            let mut moved = 0usize;
                            for p in &paths_clone {
                                let (ok, _, _) =
                                    vault.quarantine_path(p, "Restos:Apps", false, true);
                                if ok {
                                    moved += 1;
                                }
                            }
                            self.status_banner =
                                format!("Movidos {moved} resto(s) de '{name_clone}' a Cuarentena.");
                            if moved > 0 {
                                self.audit_dirty = true;
                            }
                        }
                    }
                }
            }
            None => {}
        }
        self.modal = keep_modal;
    }
}
