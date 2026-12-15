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

use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId, IconTint};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::task_queue::{Progress, TaskMessage, ViewTasks};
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

impl TaskMessage for AppsBgMsg {
    fn progress(&self) -> Option<Progress> {
        match self {
            AppsBgMsg::Progress(pct, text) => Some(Progress {
                pct: *pct,
                detail: text.clone(),
            }),
            _ => None,
        }
    }
}

/// Porcentaje real de un lote de actualizaciones: apps terminadas sobre el total, leido del
/// prefijo "(k/n)" que pone `upgrade_apps_winget`. winget no informa el avance de cada
/// instalacion, asi que una sola app va sin porcentaje (barra animada).
fn batch_done_pct(msg: &str) -> Option<u8> {
    let inner = msg.strip_prefix('(')?.split(')').next()?;
    let (k, n) = inner.split_once('/')?;
    let k: usize = k.trim().parse().ok()?;
    let n: usize = n.trim().parse().ok()?;
    (n >= 2 && (1..=n).contains(&k)).then(|| ((k - 1) * 100 / n) as u8)
}

enum AppsBgMsg {
    /// Etapa en palabras y el porcentaje solo si es real (nunca el calculado por tiempo).
    Progress(Option<u8>, String),
    InventoryLoaded(Vec<InstalledApp>),
    UpdatesChecked {
        apps: Vec<InstalledApp>,
        msg: String,
        /// `true` si viene de un inventario nuevo (reemplaza la lista).
        replace: bool,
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
    /// Antes de actualizar (como la version Python): que se hara, que se omite, saltos mayores,
    /// componentes compartidos (Visual C++/.NET) y apps abiertas.
    ConfirmUpgrades {
        apps: Vec<InstalledApp>,
        batch: bool,
        skipped: Vec<String>,
        warnings: Vec<String>,
        runtimes: Vec<String>,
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

/// winget, Windows Installer y los desinstaladores van de a uno (un MSI a la vez: error 1618).
const WINGET_LANE: Option<&str> = Some("winget");

const APPS_COLUMNS: &[TableColumn] = &[
    TableColumn::new("ESTADO", 118.0, CellAlign::Center).min_width(88.0),
    TableColumn::new("APLICACIÓN", 285.0, CellAlign::Left).min_width(140.0),
    TableColumn::new("VERSIÓN", 125.0, CellAlign::Left).min_width(76.0),
    TableColumn::new("NUEVA VERSIÓN", 132.0, CellAlign::Left).min_width(86.0),
    TableColumn::new("TAMAÑO", 94.0, CellAlign::Right).min_width(68.0),
    TableColumn::new("ÚLTIMO USO", 136.0, CellAlign::Left).min_width(88.0),
    TableColumn::new("EDITOR", 210.0, CellAlign::Left).min_width(100.0),
];

/// Visual C++ / .NET los usan WinOptiAI y casi todos los programas (caso real 30/11: al
/// reemplazarlos con la app abierta, la app se cerro). Se actualizan, pero con aviso.
fn is_shared_runtime(app: &InstalledApp) -> bool {
    let low = app.name.to_ascii_lowercase();
    ["visual c++", ".net", "desktop runtime"]
        .iter()
        .any(|k| low.contains(k))
}

/// "a, b, c y 2 mas": lista corta para los avisos.
fn short_list<S: AsRef<str>>(items: &[S], max: usize) -> String {
    let shown: Vec<&str> = items.iter().take(max).map(|s| s.as_ref()).collect();
    let more = items.len().saturating_sub(max);
    if more > 0 {
        format!("{} y {more} más", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// Avisos previos a actualizar: (saltos mayores o entornos de desarrollo, componentes
/// compartidos, procesos abiertos de esas apps).
fn upgrade_warnings(apps: &[InstalledApp]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let warnings = apps
        .iter()
        .filter_map(|a| {
            let reason = bulk_upgrade_skip_reason(a);
            (!reason.is_empty()).then(|| format!("{}: {reason}", a.name))
        })
        .collect();
    let runtimes = apps
        .iter()
        .filter(|a| is_shared_runtime(a))
        .map(|a| a.name.clone())
        .collect();
    let mut procs: Vec<String> = Vec::new();
    for app in apps {
        for p in running_app_processes(app) {
            if !procs.contains(&p) {
                procs.push(p);
            }
        }
    }
    (warnings, runtimes, procs)
}

fn clean_icon_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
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
    tasks: ViewTasks<AppsBgMsg>,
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
            status_banner: "Desinstala apps con seguridad y busca nuevas versiones vía winget."
                .to_string(),
            tasks: ViewTasks::new("Aplicaciones"),
            batch_cancel: None,
            modal: None,
            audit_dirty: false,
        }
    }
}

impl AppsViewState {
    pub fn busy_label(&self) -> Option<String> {
        self.tasks.busy_label()
    }

    pub fn has_scanned(&self) -> bool {
        !self.apps.is_empty()
    }

    pub fn update_count(&self) -> usize {
        self.apps.iter().filter(|a| can_upgrade(a)).count()
    }

    pub fn poll_bg(&mut self) {
        let mut spawn_icons = false;
        for msg in self.tasks.drain() {
            match msg {
                AppsBgMsg::Progress(_, txt) => {
                    self.status_banner = txt;
                }
                AppsBgMsg::InventoryLoaded(list) => {
                    self.status_banner = format!("{} aplicaciones inventariadas.", list.len());
                    self.apps = list;
                    // Las filas se identifican por posicion: una lista nueva anula la seleccion.
                    self.table_state.clear_selection();
                    spawn_icons = true;
                }
                AppsBgMsg::UpdatesChecked { apps, msg, replace } => {
                    if replace {
                        self.apps = apps;
                        self.table_state.clear_selection();
                    } else {
                        // Se combinan por app: lo desinstalado o actualizado mientras tanto no se pisa.
                        for fresh in apps {
                            if let Some(slot) =
                                self.apps.iter_mut().find(|a| a.app_id == fresh.app_id)
                            {
                                slot.winget_id = fresh.winget_id;
                                slot.available_version = fresh.available_version;
                                slot.upgrade_status = fresh.upgrade_status;
                                slot.upgrade_note = fresh.upgrade_note;
                                slot.upgrade_url = fresh.upgrade_url;
                            }
                        }
                    }
                    self.status_banner = msg;
                    spawn_icons = true;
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
                    self.audit_dirty = true;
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
                        self.table_state.clear_selection();
                        self.audit_dirty = true;
                        if !leftovers.is_empty() {
                            self.modal = Some(AppsModal::ConfirmLeftovers {
                                app_name: app.name.clone(),
                                paths: leftovers,
                            });
                        }
                    }
                    self.status_banner = msg;
                }
                AppsBgMsg::IconsBatch(_) => {}
            }
        }
        if !self.tasks.has("lote") {
            self.batch_cancel = None;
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
                    if !p.is_dir() {
                        return None;
                    }
                    let mut exes: Vec<PathBuf> = std::fs::read_dir(&p)
                        .ok()?
                        .filter_map(|e| e.ok())
                        .map(|e| e.path())
                        .filter(|f| {
                            f.is_file()
                                && f.extension()
                                    .and_then(|x| x.to_str())
                                    .map(|x| x.eq_ignore_ascii_case("exe"))
                                    .unwrap_or(false)
                        })
                        .take(32)
                        .collect();
                    exes.sort();
                    let preferred = exes
                        .iter()
                        .find(|f| {
                            let stem = f
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            !stem.starts_with("unins")
                                && !stem.contains("uninstall")
                                && stem != "setup"
                                && stem != "update"
                        })
                        .or_else(|| exes.first());
                    preferred.map(|f| f.to_string_lossy().into_owned())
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
        let title = if check_updates {
            "Leyendo inventario y consultando winget upgrade..."
        } else {
            "Escaneando registro de aplicaciones instaladas..."
        };
        self.tasks
            .spawn("inventario", title, WINGET_LANE, false, move |tx| {
                let mut apps = list_installed_apps(|_, msg| {
                    let _ = tx.send(AppsBgMsg::Progress(None, msg.to_string()));
                });
                if check_updates {
                    let _ = tx.send(AppsBgMsg::Progress(
                        None,
                        "Consultando el catálogo de winget...".to_string(),
                    ));
                    let (_, msg) = check_app_updates_winget(&mut apps);
                    let _ = tx.send(AppsBgMsg::UpdatesChecked {
                        apps,
                        msg,
                        replace: true,
                    });
                } else {
                    let _ = tx.send(AppsBgMsg::InventoryLoaded(apps));
                }
            });
    }

    fn spawn_check_updates(&mut self) {
        if self.apps.is_empty() {
            self.spawn_inventory(true);
            return;
        }
        let mut apps = self.apps.clone();
        self.tasks.spawn(
            "buscar",
            "Consultando actualizaciones en winget...",
            WINGET_LANE,
            false,
            move |tx| {
                let (_, msg) = check_app_updates_winget(&mut apps);
                let _ = tx.send(AppsBgMsg::UpdatesChecked {
                    apps,
                    msg,
                    replace: false,
                });
            },
        );
    }

    /// Cada app va en su propia tarea: se ve en la cola y se puede quitar de a una.
    fn spawn_upgrade_single(&mut self, mut app: InstalledApp) {
        let key = format!("upgrade:{}", app.app_id);
        let label = format!("Actualizando {}...", app.name);
        self.tasks.spawn(key, label, WINGET_LANE, false, move |tx| {
            let (ok, msg) = upgrade_app_winget(&mut app, None, |_, line| {
                let _ = tx.send(AppsBgMsg::Progress(None, line.to_string()));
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

    /// `winget upgrade` con UAC: espera el resultado real fuera de la ventana (sin congelarla).
    fn spawn_upgrade_elevated(&mut self, mut app: InstalledApp) {
        let key = format!("upgrade:{}", app.app_id);
        let label = format!("Actualizando {} (Administrador)...", app.name);
        self.tasks.spawn(key, label, WINGET_LANE, false, move |tx| {
            let (ok, msg) = upgrade_app_winget_elevated(&mut app);
            if ok {
                if let Ok(eng) = SREPolicyEngine::new(None) {
                    let _ = eng.record_audit_event("USER", "APP_UPGRADE_ADMIN", &msg, 0.0);
                }
            }
            let _ = tx.send(AppsBgMsg::SingleUpgraded {
                app: Box::new(app),
                ok,
                msg,
            });
        });
    }

    /// Apps elegidas a mano: si hay algo que avisar (salto mayor, componente compartido o app
    /// abierta) pide confirmacion; si no, encola cada una.
    fn request_upgrades(&mut self, apps: Vec<InstalledApp>) {
        let (warnings, runtimes, procs) = upgrade_warnings(&apps);
        if warnings.is_empty() && runtimes.is_empty() && procs.is_empty() {
            for app in apps {
                self.spawn_upgrade_single(app);
            }
        } else {
            self.modal = Some(AppsModal::ConfirmUpgrades {
                apps,
                batch: false,
                skipped: Vec::new(),
                warnings,
                runtimes,
                procs,
            });
        }
    }

    /// "Actualizar Seguras": siempre pide confirmacion antes (son varias instalaciones reales
    /// seguidas); antes empezaba con un solo clic.
    fn request_batch_upgrade(&mut self) {
        let candidates: Vec<InstalledApp> = self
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
        let skipped: Vec<String> = self
            .apps
            .iter()
            .filter(|a| can_upgrade(a) && !bulk_upgrade_skip_reason(a).is_empty())
            .map(|a| a.name.clone())
            .collect();
        let (warnings, runtimes, procs) = upgrade_warnings(&candidates);
        self.modal = Some(AppsModal::ConfirmUpgrades {
            apps: candidates,
            batch: true,
            skipped,
            warnings,
            runtimes,
            procs,
        });
    }

    fn spawn_batch_upgrade(&mut self, mut candidates: Vec<InstalledApp>) {
        if candidates.is_empty() {
            return;
        }
        let ctrl = TaskControl::new();
        let label = format!(
            "Actualizando {} app(s) seguras en lote...",
            candidates.len()
        );
        let queued = self.tasks.spawn_ctrl(
            "lote",
            label,
            WINGET_LANE,
            false,
            ctrl.clone(),
            move |ctrl, tx| {
                let results = upgrade_apps_winget(&mut candidates, Some(&ctrl), |_, msg| {
                    let _ = tx.send(AppsBgMsg::Progress(batch_done_pct(msg), msg.to_string()));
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
            },
        );
        if queued {
            self.batch_cancel = Some(ctrl);
        }
    }

    fn spawn_package_info(&mut self, app: InstalledApp) {
        self.modal = Some(AppsModal::PackageInfo {
            app_name: app.name.clone(),
            winget_id: app.winget_id.clone(),
            loading: true,
            info: None,
        });
        // Solo lectura: no espera a que terminen las instalaciones.
        let key = format!("info:{}", app.app_id);
        let label = format!("Consultando winget show {}...", app.name);
        self.tasks.spawn(key, label, None, false, move |tx| {
            let info = winget_package_info(&app);
            let _ = tx.send(AppsBgMsg::PackageInfoLoaded {
                app_name: app.name,
                info: Box::new(info),
            });
        });
    }

    fn spawn_uninstall(&mut self, app: InstalledApp) {
        let key = format!("uninstall:{}", app.app_id);
        let label = format!("Desinstalando {}...", app.name);
        self.tasks.spawn(key, label, WINGET_LANE, false, move |tx| {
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

        let scanning = self.tasks.has("inventario");
        draw_view_header(
            ui,
            pal,
            "Administrador de Aplicaciones",
            "Desinstala apps con seguridad y busca nuevas versiones vía winget.",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Escanear Aplicaciones",
                    Some(IconId::Apps),
                    ActionRole::Primary,
                    !scanning,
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
            "Qué mejora esta vista (Administrador de Aplicaciones)",
            &[
                "Muestra todas tus aplicaciones reales con su icono, peso, editor y último uso sin lecturas destructivas.",
                "Detecta actualizaciones vía winget (descarga WinINet con reintentos, sin detener entornos dev).",
                "Clic derecho sobre cualquier fila abre acciones directas: Actualizar, UAC, Info, Abrir carpeta o Desinstalar.",
            ],
            &mut self.guide_expanded,
        );

        // Seleccion multiple: "Actualizar" toma todas las elegidas que tengan nueva version;
        // desinstalar sigue siendo de a una (decision v0.6.5).
        let selected: Vec<&InstalledApp> = self
            .table_state
            .selected_ids()
            .into_iter()
            .filter_map(|id| self.apps.get(id))
            .collect();
        let sel_upgradable: Vec<InstalledApp> = selected
            .iter()
            .filter(|a| can_upgrade(a))
            .map(|a| (*a).clone())
            .collect();
        let single_selected: Option<InstalledApp> = match selected.as_slice() {
            [one] => Some((*one).clone()),
            _ => None,
        };
        let multi_selected = selected.len() > 1;
        let batch_eligible = self
            .apps
            .iter()
            .filter(|a| can_upgrade(a) && bulk_upgrade_skip_reason(a).is_empty())
            .count();

        let mut pending_upgrade: Vec<InstalledApp> = Vec::new();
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
                Some(IconId::Search),
                ActionRole::Analyze,
                !self.tasks.has("buscar") && !scanning,
            )
            .clicked()
            {
                self.spawn_check_updates();
            }

            let up_lbl = match sel_upgradable.len() {
                0 | 1 => "Actualizar App".to_string(),
                n => format!("Actualizar seleccionadas ({n})"),
            };
            if trodai_button(
                ui,
                icons,
                pal,
                &up_lbl,
                Some(IconId::Check),
                ActionRole::Restore,
                !sel_upgradable.is_empty(),
            )
            .clicked()
            {
                pending_upgrade = sel_upgradable.clone();
            }

            if batch_eligible > 0
                && trodai_button(
                    ui,
                    icons,
                    pal,
                    &format!("Actualizar Seguras ({batch_eligible})"),
                    None,
                    ActionRole::Restore,
                    !self.tasks.has("lote"),
                )
                .clicked()
            {
                self.request_batch_upgrade();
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

            let can_uninst = single_selected
                .as_ref()
                .is_some_and(|a| a.protected_reason.is_empty());
            let uninst_resp = trodai_button(
                ui,
                icons,
                pal,
                "Desinstalar",
                Some(IconId::Quarantine),
                ActionRole::Risk,
                can_uninst,
            );
            let uninst_resp = if multi_selected {
                uninst_resp.on_disabled_hover_text("Las aplicaciones se desinstalan de a una.")
            } else {
                uninst_resp
            };
            if uninst_resp.clicked() {
                if let Some(app) = single_selected.clone() {
                    pending_uninstall = Some(app);
                }
            }

            for (flt, label) in [
                (AppsFilter::All, "Todas"),
                (AppsFilter::WithUpdates, "Con actualización"),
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
        let busy_lbl = self.busy_label();
        draw_summary_bar(
            ui,
            pal,
            sum_tone,
            &summary,
            busy_lbl.as_deref(),
            "Aplicaciones",
        );

        let fallback_ico = icons.get(ui.ctx(), IconId::Apps, IconTint::Muted, pal);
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
                    ("AL DÍA", pal.tag_ok)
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
                let ico_tid = self
                    .app_icons
                    .get(&app.app_id)
                    .map(|t| t.id())
                    .or(fallback_ico);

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
            |menu_ui, row_id, sel: &[usize]| {
                // Varias filas: solo lo que aplica a todas (decision v0.6.5).
                if sel.len() > 1 {
                    let picked: Vec<&InstalledApp> =
                        sel.iter().filter_map(|id| self.apps.get(*id)).collect();
                    let upgradable: Vec<InstalledApp> = picked
                        .iter()
                        .filter(|a| can_upgrade(a))
                        .map(|a| (*a).clone())
                        .collect();
                    if !upgradable.is_empty()
                        && crate::widgets::button(
                            menu_ui,
                            format!("Actualizar seleccionadas ({})", upgradable.len()),
                        )
                        .clicked()
                    {
                        pending_upgrade = upgradable;
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(
                        menu_ui,
                        format!("Copiar nombres e ID ({})", picked.len()),
                    )
                    .clicked()
                    {
                        let text = picked
                            .iter()
                            .map(|a| format!("{} | {}", a.name, a.winget_id))
                            .collect::<Vec<_>>()
                            .join("\n");
                        menu_ui.ctx().copy_text(text);
                        menu_ui.close_menu();
                    }
                    return;
                }
                let Some(app) = self.apps.get(row_id).cloned() else {
                    return;
                };
                if can_upgrade(&app)
                    && crate::widgets::button(menu_ui, "Actualizar ahora").clicked()
                {
                    pending_upgrade = vec![app.clone()];
                    menu_ui.close_menu();
                }
                if app.upgrade_status == "needs_admin"
                    && crate::widgets::button(menu_ui, "Actualizar (Admin UAC)").clicked()
                {
                    pending_elevated = Some(row_id);
                    menu_ui.close_menu();
                }
                if matches!(
                    app.upgrade_status.as_str(),
                    "needs_interactive" | "uninstall_failed"
                ) && crate::widgets::button(menu_ui, "Actualizar modo interactivo").clicked()
                {
                    pending_interactive = Some(row_id);
                    menu_ui.close_menu();
                }
                if !app.winget_id.is_empty()
                    && crate::widgets::button(menu_ui, "Información del paquete").clicked()
                {
                    pending_info = Some(app.clone());
                    menu_ui.close_menu();
                }
                if !app.upgrade_url.is_empty()
                    && crate::widgets::button(menu_ui, "Abrir sitio oficial").clicked()
                {
                    let _ = open_uri_or_tool(&app.upgrade_url);
                    menu_ui.close_menu();
                }
                if !app.install_location.is_empty()
                    && crate::widgets::button(menu_ui, "Ver carpeta en Explorador").clicked()
                {
                    let _ = reveal_in_explorer(&PathBuf::from(&app.install_location));
                    menu_ui.close_menu();
                }
                if crate::widgets::button(menu_ui, "Copiar nombre e ID").clicked() {
                    menu_ui
                        .ctx()
                        .copy_text(format!("{} | {}", app.name, app.winget_id));
                    menu_ui.close_menu();
                }
                if app.protected_reason.is_empty()
                    && crate::widgets::button(menu_ui, "Desinstalar...").clicked()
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

        if !pending_upgrade.is_empty() {
            self.request_upgrades(pending_upgrade);
        }
        if let Some(app) = pending_elevated.and_then(|idx| self.apps.get(idx).cloned()) {
            self.spawn_upgrade_elevated(app);
        }
        if let Some(idx) = pending_interactive {
            if let Some(app) = self.apps.get_mut(idx) {
                let (_, msg) = upgrade_app_winget_interactive(app);
                self.status_banner = msg;
            }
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
                                    .help("Abrir sitio oficial")
                                    .clicked()
                            {
                                let _ = open_uri_or_tool(&inf.homepage);
                            }
                        } else {
                            ui.label("Sin metadatos adicionales en el catálogo de winget.");
                        }
                        ui.add_space(8.0);
                        if ui
                            .add(egui::Button::new("Cerrar").rounding(Rounding::ZERO))
                            .help("Cerrar")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                if close {
                    keep_modal = None;
                }
            }
            Some(AppsModal::ConfirmUpgrades {
                ref apps,
                batch,
                ref skipped,
                ref warnings,
                ref runtimes,
                ref procs,
            }) => {
                let mut action: Option<bool> = None;
                let apps_clone = apps.clone();
                let n = apps_clone.len();
                let names: Vec<String> = apps_clone.iter().map(|a| a.name.clone()).collect();
                let title = if batch {
                    "Actualizar apps seguras"
                } else {
                    "Confirmar actualización"
                };
                egui::Window::new(title)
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
                        ui.set_max_width(460.0);
                        let line = |ui: &mut egui::Ui, text: String, color: egui::Color32| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(text).size(12.0).color(color),
                                )
                                .wrap(),
                            );
                        };
                        if batch {
                            line(
                                ui,
                                format!(
                                    "Se actualizarán {n} aplicaciones con winget, una por una: {}.",
                                    short_list(&names, 8)
                                ),
                                pal.text_primary,
                            );
                        } else {
                            line(
                                ui,
                                format!("Vas a actualizar {n} app(s): {}.", short_list(&names, 8)),
                                pal.text_primary,
                            );
                        }
                        if !skipped.is_empty() {
                            line(
                                ui,
                                format!(
                                    "Se omiten {} para revisar a mano (entornos de desarrollo o versión mayor): {}.",
                                    skipped.len(),
                                    short_list(skipped, 6)
                                ),
                                pal.text_secondary,
                            );
                        }
                        if !warnings.is_empty() {
                            ui.add_space(4.0);
                            line(ui, "Revisa estas antes de continuar:".to_string(), pal.tag_warn);
                            for w in warnings.iter().take(8) {
                                line(ui, format!("- {w}"), pal.text_secondary);
                            }
                            line(
                                ui,
                                "Si un proyecto depende de esa versión, podría dejar de funcionar."
                                    .to_string(),
                                pal.text_secondary,
                            );
                        }
                        if !runtimes.is_empty() {
                            ui.add_space(4.0);
                            line(
                                ui,
                                format!(
                                    "{} lo usan WinOptiAI y muchos otros programas: guarda tu trabajo. Al terminar conviene reiniciar el equipo (o al menos cerrar y abrir WinOptiAI).",
                                    short_list(runtimes, 3)
                                ),
                                pal.tag_warn,
                            );
                        }
                        if !procs.is_empty() {
                            ui.add_space(4.0);
                            line(
                                ui,
                                format!(
                                    "Están abiertas ({}): su instalador podría fallar o quedarse esperando. Guarda tu trabajo y ciérralas antes de continuar.",
                                    short_list(procs, 6)
                                ),
                                pal.tag_warn,
                            );
                        }
                        ui.add_space(4.0);
                        line(
                            ui,
                            "Windows puede pedir permiso de administrador en algunas.".to_string(),
                            pal.text_muted,
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let go_lbl = if n == 1 {
                                "Actualizar".to_string()
                            } else {
                                format!("Actualizar {n} apps")
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(go_lbl).color(pal.primary_fg),
                                    )
                                    .fill(pal.primary_bg)
                                    .rounding(Rounding::ZERO),
                                )
                                .help("Confirmar actualización")
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .help("Cancelar")
                                .clicked()
                            {
                                action = Some(false);
                            }
                        });
                    });
                if let Some(go) = action {
                    keep_modal = None;
                    if go {
                        if batch {
                            self.spawn_batch_upgrade(apps_clone);
                        } else {
                            for app in apps_clone {
                                self.spawn_upgrade_single(app);
                            }
                        }
                    }
                }
            }
            Some(AppsModal::ConfirmUninstall { ref app }) => {
                let mut action: Option<bool> = None;
                let app_clone = (**app).clone();
                egui::Window::new("Confirmar desinstalación")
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
                                "¿Desinstalar '{}' ({})? Luego de desinstalar se buscarán restos seguros en AppData.",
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
                                    .rounding(Rounding::ZERO),
                                )
                                .help("Confirmar desinstalación")
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Cancelar").rounding(Rounding::ZERO))
                                .help("Cancelar")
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
                                "Carpetas residuales asociadas a '{name_clone}' (se moverán a Cuarentena reversible):"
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
                                    .help("Ver restos")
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
                                .help("Mover a Cuarentena")
                                .clicked()
                            {
                                action = Some(true);
                            }
                            if ui
                                .add(egui::Button::new("Conservar").rounding(Rounding::ZERO))
                                .help("Conservar")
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

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, version: &str, available: &str) -> InstalledApp {
        InstalledApp {
            app_id: name.to_ascii_lowercase(),
            name: name.to_string(),
            version: version.to_string(),
            available_version: available.to_string(),
            winget_id: format!("Test.{}", name.replace(' ', "")),
            scope: "winget".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn batch_upgrade_asks_before_installing_anything() {
        let mut st = AppsViewState {
            apps: vec![
                app("Editor Uno", "1.2.0", "1.3.0"),
                app("Visor Dos", "4.0.1", "4.0.2"),
                app("Herramienta Tres", "2.0.0", "3.0.0"),
            ],
            ..Default::default()
        };
        st.request_batch_upgrade();
        assert!(!st.tasks.has("lote"), "no debe empezar sin confirmar");
        match &st.modal {
            Some(AppsModal::ConfirmUpgrades {
                apps,
                batch,
                skipped,
                ..
            }) => {
                assert!(*batch);
                assert_eq!(apps.len(), 2);
                assert_eq!(skipped, &vec!["Herramienta Tres".to_string()]);
            }
            _ => panic!("se esperaba la confirmacion del lote"),
        }
    }

    #[test]
    fn manual_upgrade_warns_about_major_jumps_and_shared_runtimes() {
        let mut st = AppsViewState::default();
        st.request_upgrades(vec![
            app("Herramienta Tres", "2.0.0", "3.0.0"),
            app(
                "Microsoft Visual C++ 2015-2022 Redistributable (x64)",
                "14.40",
                "14.44",
            ),
        ]);
        match &st.modal {
            Some(AppsModal::ConfirmUpgrades {
                batch,
                warnings,
                runtimes,
                ..
            }) => {
                assert!(!*batch);
                assert!(warnings.iter().any(|w| w.contains("de 2 a 3")));
                assert_eq!(runtimes.len(), 1);
            }
            _ => panic!("se esperaba la confirmacion"),
        }
    }

    #[test]
    fn batch_progress_counts_finished_apps_only() {
        assert_eq!(batch_done_pct("(1/4) Actualizando Chrome..."), Some(0));
        assert_eq!(batch_done_pct("(3/4) Zoom: descargando (1:05)"), Some(50));
        // Una sola app: winget no da avance real, va con barra animada.
        assert_eq!(batch_done_pct("(1/1) Actualizando Git..."), None);
        assert_eq!(batch_done_pct("2/4 actualizadas"), None);
        assert_eq!(batch_done_pct("(9/4) fuera de rango"), None);
    }

    #[test]
    fn short_list_counts_the_rest() {
        let items = ["a", "b", "c", "d"];
        assert_eq!(short_list(&items, 2), "a, b y 2 más");
        assert_eq!(short_list(&items, 8), "a, b, c, d");
    }
}
