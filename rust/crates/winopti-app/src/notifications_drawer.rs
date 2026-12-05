//! Panel flotante M6: Centro de Avisos (`notifications.json`) compatible con Python.

use std::time::Duration;

use egui::{Align, Align2, FontId, Layout, Rounding, Stroke, Vec2};
use winopti_core::i18n::{tr, Lang};
use winopti_core::notifications::{NotificationCenter, NotificationItem};

use crate::error_report;
use crate::help::WithHelp;
use crate::task_queue::{self, format_elapsed};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

#[derive(Default)]
pub struct NotificationsDrawerState {
    pub open: bool,
    loaded_once: bool,
    items: Vec<NotificationItem>,
    unread: usize,
}

impl NotificationsDrawerState {
    pub fn ensure_loaded_ro(&mut self) {
        if self.loaded_once {
            return;
        }
        self.loaded_once = true;
        self.reload_ro();
    }

    pub fn reload_ro(&mut self) {
        let ro = NotificationCenter::open_readonly(None);
        self.unread = ro.unread_count();
        self.items = ro.list_items().to_vec();
    }

    pub fn unread_count(&self) -> usize {
        self.unread
    }

    /// Dibuja el centro de notificaciones; devuelve `Some(tab_idx)` si el usuario pulsa un aviso.
    pub fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette, lang: Lang) -> Option<usize> {
        self.ensure_loaded_ro();
        if !self.open {
            return None;
        }

        let mut jump_tab = None;
        let mut mark_read = false;
        let mut clear_all = false;
        let mut remove_id: Option<String> = None;
        let mut cancel_task: Option<u64> = None;

        egui::Window::new(tr(lang, "notif_title"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_TOP, Vec2::new(-18.0, 52.0))
            .fixed_size([430.0, 420.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.unread > 0,
                            egui::Button::new("Marcar leídos").rounding(Rounding::ZERO),
                        )
                        .help("Marcar leídos")
                        .clicked()
                    {
                        mark_read = true;
                    }
                    if ui
                        .add_enabled(
                            !self.items.is_empty(),
                            egui::Button::new("Limpiar").rounding(Rounding::ZERO),
                        )
                        .help("Limpiar")
                        .clicked()
                    {
                        clear_all = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(tr(lang, "close")).rounding(Rounding::ZERO))
                            .help("Cerrar")
                            .clicked()
                        {
                            self.open = false;
                        }
                    });
                });
                ui.add_space(6.0);

                // Tareas en segundo plano de toda la app (hasta 3 a la vez; el resto espera).
                let tasks = task_queue::hub().snapshot();
                if !tasks.is_empty() {
                    let running = tasks.iter().filter(|t| t.running).count();
                    ui.label(
                        egui::RichText::new(format!(
                            "TAREAS: {running} en marcha, {} en cola (hasta {} a la vez)",
                            tasks.len() - running,
                            task_queue::MAX_RUNNING
                        ))
                        .font(FontId::monospace(10.5))
                        .strong()
                        .color(pal.text_secondary),
                    );
                    ui.add_space(2.0);
                    let mut queue_pos = 0usize;
                    for t in &tasks {
                        // En marcha: porcentaje real (si la tarea lo informa), vista y tiempo.
                        let detail = if t.running {
                            match t.pct {
                                Some(p) => {
                                    format!("{p} % | {} | {}", t.view, format_elapsed(t.secs))
                                }
                                None => format!("{} | {}", t.view, format_elapsed(t.secs)),
                            }
                        } else {
                            queue_pos += 1;
                            format!("{} | puesto {queue_pos} en la cola", t.view)
                        };
                        egui::Frame::none()
                            .fill(pal.bg_glass)
                            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                            .inner_margin(6.0)
                            .rounding(Rounding::ZERO)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let (tag, tone) = if t.running {
                                        ("EN MARCHA", TagTone::Ok)
                                    } else {
                                        ("EN COLA", TagTone::Warn)
                                    };
                                    draw_status_tag(ui, tag, tone, pal);
                                    ui.label(
                                        egui::RichText::new(&t.label)
                                            .size(11.5)
                                            .color(pal.text_primary),
                                    );
                                });
                                if t.running {
                                    // Porcentaje real o, sin dato, un tramo que se mueve (si la
                                    // cifra se queda quieta en una etapa larga, un tramo tenue
                                    // recorre lo que falta).
                                    ui.add_space(3.0);
                                    crate::widgets::task_progress_bar(ui, pal, t.pct, t.stalled);
                                    if !t.detail.is_empty() && t.detail != t.label {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&t.detail)
                                                    .size(10.5)
                                                    .color(pal.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                    }
                                }
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&detail)
                                            .font(FontId::monospace(10.0))
                                            .color(pal.text_muted),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let lbl = if t.running {
                                            "Cancelar"
                                        } else {
                                            "Quitar de la cola"
                                        };
                                        if (!t.running || t.cancellable)
                                            && ui
                                                .add(
                                                    egui::Button::new(lbl).rounding(Rounding::ZERO),
                                                )
                                                .help(if t.running {
                                                    "Cancelar tarea"
                                                } else {
                                                    "Quitar de la cola"
                                                })
                                                .clicked()
                                        {
                                            cancel_task = Some(t.id);
                                        }
                                    });
                                });
                            });
                        ui.add_space(3.0);
                    }
                    ui.add_space(4.0);
                    ctx.request_repaint_after(Duration::from_secs(1));
                }

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.items.is_empty() {
                            ui.label(
                                egui::RichText::new(tr(lang, "notif_empty"))
                                    .size(12.0)
                                    .color(pal.text_muted),
                            );
                            return;
                        }
                        for it in &self.items {
                            let tone = match it.kind.as_str() {
                                "ERROR" => TagTone::Risk,
                                "AVISO" | "SUGERENCIA" => TagTone::Warn,
                                _ => TagTone::Ok,
                            };
                            egui::Frame::none()
                                .fill(pal.bg_glass)
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                .inner_margin(8.0)
                                .rounding(Rounding::ZERO)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        draw_status_tag(ui, &it.kind, tone, pal);
                                        ui.label(
                                            egui::RichText::new(&it.title)
                                                .size(12.0)
                                                .strong()
                                                .color(pal.text_primary),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new("X")
                                                            .rounding(Rounding::ZERO),
                                                    )
                                                    .help("Quitar aviso")
                                                    .clicked()
                                                {
                                                    remove_id = Some(it.notif_id.clone());
                                                }
                                                if let Some(tab) = it.action_tab {
                                                    if ui
                                                        .add(
                                                            egui::Button::new("Abrir")
                                                                .rounding(Rounding::ZERO),
                                                        )
                                                        .help("Abrir aviso")
                                                        .clicked()
                                                    {
                                                        jump_tab = Some(tab);
                                                        self.open = false;
                                                    }
                                                }
                                                // Un error: su informe, listo para copiar o
                                                // enviar. El de una tarea detenida muestra los
                                                // fallos anotados, donde esta el detalle.
                                                if it.kind == "ERROR"
                                                    && error_report::report_button(
                                                        ui,
                                                        pal,
                                                        &format!("Centro de avisos: {}", it.title),
                                                        &it.detail,
                                                    )
                                                    .clicked()
                                                {
                                                    if it.title == error_report::TASK_FAILED_TITLE {
                                                        error_report::request(
                                                            error_report::ReportRequest::Latest,
                                                        );
                                                    }
                                                    self.open = false;
                                                }
                                            },
                                        );
                                    });
                                    ui.label(
                                        egui::RichText::new(&it.detail)
                                            .size(11.0)
                                            .color(pal.text_secondary),
                                    );
                                    ui.label(
                                        egui::RichText::new(&it.timestamp)
                                            .font(FontId::monospace(10.0))
                                            .color(pal.text_muted),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                    });
            });

        if let Some(id) = cancel_task {
            task_queue::hub().cancel(id);
        }
        if mark_read || clear_all || remove_id.is_some() {
            if let Ok(mut nc) = NotificationCenter::new(None, 80) {
                if mark_read {
                    let _ = nc.mark_all_read();
                }
                if clear_all {
                    let _ = nc.clear_all();
                }
                if let Some(id) = remove_id {
                    let _ = nc.remove(&id);
                }
                self.unread = nc.unread_count();
                self.items = nc.list_items().to_vec();
            }
        }

        jump_tab
    }
}
