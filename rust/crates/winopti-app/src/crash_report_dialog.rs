//! Informe de fallos: al abrir la app despues de un cierre inesperado (o desde Acerca de) muestra
//! lo que quedo anotado, sin el nombre de usuario ni el del equipo, y deja copiarlo o enviarlo por
//! correo o GitHub. Nada se envia solo: el correo y GitHub abren un borrador que la persona revisa.

use std::path::PathBuf;

use egui::{Align2, FontId, Rounding, Stroke};
use winopti_core::crash_guard::{github_issue_url, mailto_url, save_report, REPORT_EMAIL};
use winopti_core::safety_guard::default_app_data_dir;
use winopti_win32::open_uri_or_tool;

use crate::help::WithHelp;
use crate::theme::TrodaiPalette;
use crate::widgets::RaiseRequest;

#[derive(Default)]
pub struct CrashReportState {
    pub open: bool,
    /// Se abrio sola al arrancar porque la app se cerro de golpe la vez anterior.
    after_crash: bool,
    report: String,
    /// Donde quedo guardado el informe completo (se guarda la primera vez que se usa).
    saved: Option<PathBuf>,
    status: String,
    raise: RaiseRequest,
}

impl CrashReportState {
    /// Al abrir la app despues de un cierre inesperado.
    pub fn show_after_crash(&mut self, report: String) {
        self.reset(report);
        self.after_crash = true;
    }

    /// Desde Acerca de: los ultimos fallos anotados, si los hay.
    pub fn show_latest(&mut self, report: Option<String>) {
        self.reset(report.unwrap_or_default());
        self.after_crash = false;
    }

    fn reset(&mut self, report: String) {
        self.report = report;
        self.saved = None;
        self.status.clear();
        self.open = true;
        self.raise.request();
    }

    /// Copia el informe y lo guarda en la carpeta reports (una vez). Devuelve la frase para el
    /// estado ("También quedó guardado en ...").
    fn copy_and_save(&mut self, ctx: &egui::Context) -> String {
        ctx.copy_text(self.report.clone());
        if self.saved.is_none() {
            self.saved = save_report(&default_app_data_dir(), &self.report);
        }
        match &self.saved {
            Some(path) => format!("También quedó guardado en {}.", path.display()),
            None => String::new(),
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        if !self.open {
            return;
        }
        let mut keep_open = true;
        let mut close_clicked = false;
        let has_report = !self.report.trim().is_empty();
        let title = if self.after_crash {
            "WinOptiAI se cerró de forma inesperada"
        } else {
            "Informe de fallos"
        };
        let intro = if self.after_crash {
            "La última vez la app se cerró por un fallo. Quedó anotado en este informe, sin tu nombre de usuario ni el del equipo. Si lo envías, ayudas a corregirlo; nada se envía solo."
        } else if has_report {
            "Estos son los últimos fallos que anotó la app, sin tu nombre de usuario ni el del equipo. Si los envías, ayudas a corregirlos; nada se envía solo."
        } else {
            "La app no ha anotado ningún fallo. Si algo no funciona bien, puedes contarlo en GitHub."
        };
        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("crash_report_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new(title)
            .id(window_id)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_width(600.0)
            .min_width(480.0)
            .max_size([screen.width() - 40.0, screen.height() - 40.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(intro)
                            .size(12.5)
                            .color(pal.text_primary),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                if has_report {
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(8.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("crash_report_text")
                                .auto_shrink([false, true])
                                .max_height((screen.height() * 0.4).clamp(140.0, 320.0))
                                .show(ui, |ui| {
                                    // Solo lectura: el informe se envia tal como se ve.
                                    let mut text = self.report.as_str();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut text)
                                            .font(FontId::monospace(11.5))
                                            .desired_width(f32::INFINITY),
                                    );
                                });
                        });
                    ui.add_space(10.0);
                }
                // Fila que pasa a otra linea si no cabe: ningun boton queda recortado.
                ui.horizontal_wrapped(|ui| {
                    if has_report {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Copiar informe").color(pal.text_primary),
                                )
                                .fill(pal.bg_active)
                                .rounding(Rounding::ZERO),
                            )
                            .help("Copiar informe")
                            .clicked()
                        {
                            let saved = self.copy_and_save(ctx);
                            self.status = format!("Informe copiado. {saved}");
                        }
                        if ui
                            .add(egui::Button::new("Enviar por correo").rounding(Rounding::ZERO))
                            .help("Enviar por correo")
                            .clicked()
                        {
                            let saved = self.copy_and_save(ctx);
                            self.status = if open_uri_or_tool(&mailto_url(&self.report)) {
                                format!("Se abrió un borrador de correo: revísalo y envíalo si estás de acuerdo. El informe también quedó copiado. {saved}")
                            } else {
                                format!("No se encontró un programa de correo. El informe quedó copiado: pégalo en un correo a {REPORT_EMAIL}. {saved}")
                            };
                        }
                    }
                    if ui
                        .add(egui::Button::new("Enviar por GitHub").rounding(Rounding::ZERO))
                        .help("Enviar por GitHub")
                        .clicked()
                    {
                        let saved = if has_report {
                            self.copy_and_save(ctx)
                        } else {
                            String::new()
                        };
                        self.status = if open_uri_or_tool(&github_issue_url(&self.report)) {
                            format!("Se abrió GitHub con el informe; necesitas una cuenta y nada se publica sin que lo confirmes. {saved}")
                        } else {
                            "No se pudo abrir el navegador.".to_string()
                        };
                    }
                    if ui
                        .add(egui::Button::new("Cerrar").rounding(Rounding::ZERO))
                        .help("Cerrar")
                        .clicked()
                    {
                        close_clicked = true;
                    }
                });
                if !self.status.is_empty() {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(self.status.trim())
                                .size(11.5)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                }
            });
        if close_clicked || !keep_open {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_after_a_crash_or_from_about_without_report() {
        let mut st = CrashReportState::default();
        st.show_after_crash("Informe de fallo de WinOptiAI".into());
        assert!(st.open && st.after_crash && st.raise.pending());
        assert!(!st.report.is_empty());

        // Desde Acerca de sin fallos anotados: se abre igual y lo dice.
        st.open = false;
        st.status = "viejo".into();
        st.show_latest(None);
        assert!(st.open && !st.after_crash);
        assert!(st.report.is_empty() && st.status.is_empty() && st.saved.is_none());
    }
}
