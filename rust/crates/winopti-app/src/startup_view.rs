//! Vista nativa M5 homologada: Inicio de Windows Inteligente con tabla semaforo y sugerencias seguras.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use winopti_apps::startup_manager::{
    read_last_boot_summary, scan_startup_items, set_startup_item_enabled, BootSummary, StartupItem,
};
use winopti_apps::usage_telemetry::format_last_used;
use winopti_core::safety_guard::PreOpBackupManager;
use winopti_core::sre_policy::SREPolicyEngine;

use crate::icons::{IconAtlas, IconId};
use crate::table::{draw_data_table, CellAlign, DataTableState, TableCell, TableColumn, TableRow};
use crate::theme::{TagTone, TrodaiPalette};
use crate::widgets::{
    draw_guide_strip, draw_summary_bar, draw_view_header, trodai_button, ActionRole,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupFilter {
    All,
    RunFolders,
    Tasks,
    Services,
    OnlyEnabled,
}

enum StartupBgMsg {
    Progress(String),
    Scanned {
        items: Vec<StartupItem>,
        boot: BootSummary,
    },
    Toggled {
        item: Box<StartupItem>,
        ok: bool,
        msg: String,
    },
    BatchDisabled {
        updated: Vec<StartupItem>,
        summary: String,
    },
}

const STARTUP_COLUMNS: &[TableColumn] = &[
    TableColumn::new("SEMAFORO", 112.0, CellAlign::Center).min_width(86.0),
    TableColumn::new("APLICACION", 215.0, CellAlign::Left).min_width(120.0),
    TableColumn::new("ESTADO", 96.0, CellAlign::Center).min_width(74.0),
    TableColumn::new("ORIGEN", 115.0, CellAlign::Left).min_width(78.0),
    TableColumn::new("RAM EST.", 88.0, CellAlign::Right).min_width(66.0),
    TableColumn::new("ULTIMO USO", 118.0, CellAlign::Left).min_width(84.0),
    TableColumn::new("MOTIVO INTELIGENTE", 320.0, CellAlign::Left).min_width(140.0),
];

pub struct StartupViewState {
    loaded_once: bool,
    guide_expanded: bool,
    filter: StartupFilter,
    search: String,
    items: Vec<StartupItem>,
    table_state: DataTableState,
    boot: BootSummary,
    status_banner: String,
    bg_rx: Option<(String, Receiver<StartupBgMsg>)>,
    pub audit_dirty: bool,
}

impl Default for StartupViewState {
    fn default() -> Self {
        Self {
            loaded_once: false,
            guide_expanded: false,
            filter: StartupFilter::All,
            search: String::new(),
            items: Vec::new(),
            table_state: DataTableState::default(),
            boot: BootSummary::default(),
            status_banner: "Desactiva o pausa apps de arranque segun uso real (100% reversible)."
                .to_string(),
            bg_rx: None,
            audit_dirty: false,
        }
    }
}

impl StartupViewState {
    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn busy_label(&self) -> Option<&str> {
        self.bg_rx.as_ref().map(|(lbl, _)| lbl.as_str())
    }

    pub fn has_scanned(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn suggested_disable_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.enabled && i.recommendation == "DESACTIVAR" && !i.protected)
            .count()
    }

    pub fn poll_bg(&mut self) {
        let mut done = false;
        if let Some((_, ref rx)) = self.bg_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    StartupBgMsg::Progress(txt) => {
                        self.status_banner = txt;
                    }
                    StartupBgMsg::Scanned { items, boot } => {
                        self.status_banner = format!(
                            "{} entradas analizadas (Uptime: {}).",
                            items.len(),
                            boot.uptime_label
                        );
                        self.items = items;
                        self.boot = boot;
                        done = true;
                    }
                    StartupBgMsg::Toggled { item, ok, msg } => {
                        if let Some(slot) =
                            self.items.iter_mut().find(|x| x.item_id == item.item_id)
                        {
                            *slot = *item;
                        }
                        self.status_banner = msg;
                        if ok {
                            self.audit_dirty = true;
                        }
                        done = true;
                    }
                    StartupBgMsg::BatchDisabled { updated, summary } => {
                        for it in updated {
                            if let Some(slot) =
                                self.items.iter_mut().find(|x| x.item_id == it.item_id)
                            {
                                *slot = it;
                            }
                        }
                        self.status_banner = summary;
                        self.audit_dirty = true;
                        done = true;
                    }
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
    }

    fn spawn_scan(&mut self) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            "Analizando Run, carpetas Startup, tareas programadas y servicios...".to_string(),
            rx,
        ));
        thread::spawn(move || {
            let boot = read_last_boot_summary();
            let items = scan_startup_items(|_, msg| {
                let _ = tx.send(StartupBgMsg::Progress(msg.to_string()));
            });
            let _ = tx.send(StartupBgMsg::Scanned { items, boot });
        });
    }

    fn spawn_toggle(&mut self, mut item: StartupItem, enable: bool) {
        if self.is_busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!(
                "{} {}...",
                if enable {
                    "Reactivando"
                } else {
                    "Desactivando"
                },
                item.name
            ),
            rx,
        ));
        thread::spawn(move || {
            let (ok, msg) = match SREPolicyEngine::new(None) {
                Ok(eng) => {
                    let bmgr = PreOpBackupManager::new(None).ok();
                    set_startup_item_enabled(&mut item, enable, &eng, bmgr.as_ref())
                }
                Err(e) => (false, format!("Error SREPolicyEngine: {e}")),
            };
            let _ = tx.send(StartupBgMsg::Toggled {
                item: Box::new(item),
                ok,
                msg,
            });
        });
    }

    fn spawn_apply_safe_suggestions(&mut self) {
        if self.is_busy() {
            return;
        }
        let mut candidates: Vec<StartupItem> = self
            .items
            .iter()
            .filter(|i| i.enabled && i.recommendation == "DESACTIVAR" && !i.protected)
            .cloned()
            .collect();
        if candidates.is_empty() {
            self.status_banner =
                "No hay entradas activas con recomendacion segura DESACTIVAR.".to_string();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some((
            format!(
                "Desactivando {} sugerencia(s) segura(s)...",
                candidates.len()
            ),
            rx,
        ));
        thread::spawn(move || {
            let mut ok_n = 0usize;
            if let Ok(eng) = SREPolicyEngine::new(None) {
                let bmgr = PreOpBackupManager::new(None).ok();
                for it in &mut candidates {
                    let (ok, _) = set_startup_item_enabled(it, false, &eng, bmgr.as_ref());
                    if ok {
                        ok_n += 1;
                    }
                }
                let _ = eng.record_audit_event(
                    "USER",
                    "STARTUP_SAFE_BATCH",
                    &format!("{ok_n} entrada(s) de arranque pausadas/desactivadas."),
                    0.0,
                );
            }
            let summary = format!(
                "Sugerencias aplicadas: {ok_n}/{} entrada(s) desactivadas de forma reversible.",
                candidates.len()
            );
            let _ = tx.send(StartupBgMsg::BatchDisabled {
                updated: candidates,
                summary,
            });
        });
    }

    pub fn ui(
        &mut self,
        _ctx: &egui::Context,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
    ) {
        if !self.loaded_once {
            self.loaded_once = true;
            self.spawn_scan();
        }

        let enabled_cnt = self.items.iter().filter(|i| i.enabled).count();
        let active_ram: f64 = self
            .items
            .iter()
            .filter(|i| i.enabled)
            .map(|i| i.ram_mb)
            .sum();
        let dis_rec = self.suggested_disable_count();
        let busy = self.is_busy();

        draw_view_header(
            ui,
            pal,
            "Inicio de Windows Inteligente",
            "Desactiva o pausa apps de arranque segun uso real (100% reversible).",
            |ui| {
                if trodai_button(
                    ui,
                    icons,
                    pal,
                    "Analizar Inicio",
                    Some(IconId::Startup),
                    ActionRole::Primary,
                    !busy,
                )
                .clicked()
                {
                    self.spawn_scan();
                }
            },
        );

        draw_guide_strip(
            ui,
            icons,
            pal,
            "Que mejora esta vista (Inicio Inteligente de Windows)",
            &[
                "Cruza Run/StartupApproved, Tareas programadas y Servicios de terceros con tu uso real y antivirus protegido.",
                "Semaforo automatico: DESACTIVAR (sin uso reciente), PAUSAR (uso ocasional), MANTENER (uso diario o proteccion).",
                "Todas las desactivaciones respaldan el estado previo y pueden reactivarse en un clic.",
            ],
            &mut self.guide_expanded,
        );

        let selected_item = self
            .table_state
            .selected_row
            .and_then(|id| self.items.get(id).cloned());
        let mut toggle_req: Option<(StartupItem, bool)> = None;

        ui.horizontal_wrapped(|ui| {
            if trodai_button(
                ui,
                icons,
                pal,
                &format!("Aplicar Sugerencias Seguras ({dis_rec})"),
                Some(IconId::Check),
                ActionRole::Move,
                !busy && dis_rec > 0,
            )
            .clicked()
            {
                self.spawn_apply_safe_suggestions();
            }

            let can_disable = selected_item
                .as_ref()
                .map(|it| it.enabled && !it.protected)
                .unwrap_or(false);
            if trodai_button(
                ui,
                icons,
                pal,
                "Desactivar",
                None,
                ActionRole::Move,
                !busy && can_disable,
            )
            .clicked()
            {
                if let Some(it) = selected_item.clone() {
                    toggle_req = Some((it, false));
                }
            }

            let can_enable = selected_item
                .as_ref()
                .map(|it| !it.enabled)
                .unwrap_or(false);
            if trodai_button(
                ui,
                icons,
                pal,
                "Reactivar",
                None,
                ActionRole::Restore,
                !busy && can_enable,
            )
            .clicked()
            {
                if let Some(it) = selected_item.clone() {
                    toggle_req = Some((it, true));
                }
            }

            for (flt, label) in [
                (StartupFilter::All, "Todas"),
                (StartupFilter::RunFolders, "Run / Carpetas"),
                (StartupFilter::Tasks, "Tareas"),
                (StartupFilter::Services, "Servicios"),
                (StartupFilter::OnlyEnabled, "Solo activas"),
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
                    .desired_width(180.0)
                    .hint_text("Nombre o comando..."),
            );
        });
        ui.add_space(6.0);

        let boot_info = if !self.boot.boot_label.is_empty() {
            format!(" | Arranque: {}", self.boot.boot_label)
        } else if !self.boot.uptime_label.is_empty() {
            format!(" | Uptime: {}", self.boot.uptime_label)
        } else {
            String::new()
        };
        let summary = format!(
            "Activas al inicio: {} de {} | RAM activa: {:.0} MB | Desactivar sugerido: {}{}",
            enabled_cnt,
            self.items.len(),
            active_ram,
            dis_rec,
            boot_info
        );
        let sum_tone = if dis_rec > 0 {
            TagTone::Warn
        } else if !self.items.is_empty() {
            TagTone::Ok
        } else {
            TagTone::Neutral
        };
        draw_summary_bar(ui, pal, sum_tone, &summary, self.busy_label());

        let q = self.search.trim().to_ascii_lowercase();
        let mut filtered_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let flt_ok = match self.filter {
                    StartupFilter::All => true,
                    StartupFilter::RunFolders => {
                        it.location_kind != "SCHTASK" && it.location_kind != "SERVICE"
                    }
                    StartupFilter::Tasks => it.location_kind == "SCHTASK",
                    StartupFilter::Services => it.location_kind == "SERVICE",
                    StartupFilter::OnlyEnabled => it.enabled,
                };
                if !flt_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                it.name.to_ascii_lowercase().contains(&q)
                    || it.command.to_ascii_lowercase().contains(&q)
                    || it.reason.to_ascii_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();

        if let Some(col) = self.table_state.sort_col {
            let asc = self.table_state.sort_asc;
            filtered_indices.sort_by(|&ia, &ib| {
                let a = &self.items[ia];
                let b = &self.items[ib];
                let ord = match col {
                    0 => a.recommendation.cmp(&b.recommendation),
                    1 => a
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase()),
                    2 => b.enabled.cmp(&a.enabled),
                    3 => a.scope.cmp(&b.scope),
                    4 => a.ram_mb.total_cmp(&b.ram_mb),
                    5 => a.last_used_ts.total_cmp(&b.last_used_ts),
                    _ => a.reason.cmp(&b.reason),
                };
                if asc {
                    ord
                } else {
                    ord.reverse()
                }
            });
        }

        let rows: Vec<TableRow> = filtered_indices
            .iter()
            .map(|&idx| {
                let it = &self.items[idx];
                let sem_col = match it.rec_tone.as_str() {
                    "risk" => pal.tag_risk,
                    "warn" => pal.tag_warn,
                    _ => pal.tag_ok,
                };
                let (state_lbl, state_col) = if it.enabled {
                    ("ACTIVA", pal.tag_ok)
                } else {
                    ("PAUSADA", pal.text_muted)
                };
                let ram_lbl = if it.ram_mb > 0.0 {
                    format!("{:.0} MB", it.ram_mb)
                } else {
                    "--".to_string()
                };
                TableRow {
                    id: idx,
                    cells: vec![
                        TableCell::mono(&it.recommendation)
                            .with_color(sem_col)
                            .with_bold(),
                        TableCell::text(&it.name).with_tooltip(&it.command),
                        TableCell::mono(state_lbl).with_color(state_col),
                        TableCell::text(&it.scope).with_color(pal.text_secondary),
                        TableCell::mono(ram_lbl).with_color(pal.text_secondary),
                        TableCell::text(format_last_used(it.last_used_ts, None))
                            .with_color(pal.text_secondary),
                        TableCell::text(&it.reason)
                            .with_color(pal.text_secondary)
                            .with_tooltip(&it.command),
                    ],
                }
            })
            .collect();

        draw_data_table(
            ui,
            "startup_main_table",
            pal,
            STARTUP_COLUMNS,
            &rows,
            &mut self.table_state,
            240.0,
            None,
            "No hay entradas de inicio con el filtro actual.",
            |menu_ui, row_id| {
                let Some(it) = self.items.get(row_id).cloned() else {
                    return;
                };
                let action_lbl = if it.enabled {
                    "Desactivar inicio"
                } else {
                    "Reactivar inicio"
                };
                let allowed = !busy && !(it.enabled && it.protected);
                if menu_ui
                    .add_enabled(allowed, egui::Button::new(action_lbl))
                    .clicked()
                {
                    toggle_req = Some((it.clone(), !it.enabled));
                    menu_ui.close_menu();
                }
                if menu_ui.button("Copiar comando").clicked() {
                    menu_ui.ctx().copy_text(it.command.clone());
                    menu_ui.close_menu();
                }
                if menu_ui.button("Copiar fila").clicked() {
                    menu_ui.ctx().copy_text(format!(
                        "{} | {} | {} | {}",
                        it.recommendation, it.name, it.scope, it.reason
                    ));
                    menu_ui.close_menu();
                }
            },
        );

        if let Some((item, enable)) = toggle_req {
            self.spawn_toggle(item, enable);
        }
    }
}
