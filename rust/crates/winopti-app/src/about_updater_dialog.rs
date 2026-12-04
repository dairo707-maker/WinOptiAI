//! Dialogo Acerca de WinOptiAI v1.0.0 y Auto-Actualizador GitHub Releases SHA-256.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align2, Rounding, Stroke};
use winopti_core::i18n::{tr, Lang};
use winopti_core::markdown::{parse, Block};
use winopti_core::updater::{
    check_for_updates, download_and_launch_update, ReleaseInfo, APP_VERSION, REPO_WEB_URL,
};
use winopti_win32::open_uri_or_tool;

use crate::help::WithHelp;
use crate::markdown_view::show_blocks;
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::widgets::RaiseRequest;

enum UpdaterBgMsg {
    Progress(String),
    Checked {
        ok: bool,
        info: Option<Box<ReleaseInfo>>,
        msg: String,
    },
    DownloadDone {
        ok: bool,
        msg: String,
    },
}

pub struct AboutUpdaterDialogState {
    pub open: bool,
    status_text: String,
    release: Option<ReleaseInfo>,
    /// Notas de la version publicada, ya convertidas para dibujarlas con formato.
    release_blocks: Vec<Block>,
    bg_rx: Option<Receiver<UpdaterBgMsg>>,
    should_close_app_on_install: bool,
    /// La persona pidio ver las Novedades de la version instalada.
    pub request_whats_new: bool,
    /// La persona pidio ver el informe de los ultimos fallos anotados.
    pub request_crash_report: bool,
    /// La persona la pidio: subirla al frente aunque ya estuviera abierta y tapada.
    raise: RaiseRequest,
}

impl Default for AboutUpdaterDialogState {
    fn default() -> Self {
        Self {
            open: false,
            status_text: format!("Versión instalada: v{APP_VERSION} (Motor nativo Rust)."),
            release: None,
            release_blocks: Vec::new(),
            bg_rx: None,
            should_close_app_on_install: false,
            request_whats_new: false,
            request_crash_report: false,
            raise: RaiseRequest::default(),
        }
    }
}

impl AboutUpdaterDialogState {
    /// Abre Acerca de y la trae al frente, aunque ya estuviera abierta detras de otra ventana.
    pub fn show(&mut self) {
        self.open = true;
        self.raise.request();
    }

    pub fn is_busy(&self) -> bool {
        self.bg_rx.is_some()
    }

    pub fn poll_bg(&mut self) -> bool {
        let mut done = false;
        if let Some(ref rx) = self.bg_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    UpdaterBgMsg::Progress(txt) => {
                        self.status_text = txt;
                    }
                    UpdaterBgMsg::Checked { ok, info, msg } => {
                        let _ = ok;
                        self.release = info.map(|b| *b);
                        self.release_blocks = self
                            .release
                            .as_ref()
                            .map(|r| parse(&r.notes))
                            .unwrap_or_default();
                        self.status_text = msg;
                        done = true;
                    }
                    UpdaterBgMsg::DownloadDone { ok, msg } => {
                        self.status_text = msg;
                        if ok {
                            self.should_close_app_on_install = true;
                        }
                        done = true;
                    }
                }
            }
        }
        if done {
            self.bg_rx = None;
        }
        let close_req = self.should_close_app_on_install;
        self.should_close_app_on_install = false;
        close_req
    }

    pub fn spawn_check(&mut self) {
        if self.is_busy() {
            return;
        }
        self.status_text = "Consultando GitHub Releases (/releases/latest)...".to_string();
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(rx);
        thread::spawn(move || {
            let (ok, info, msg) = check_for_updates(APP_VERSION);
            let _ = tx.send(UpdaterBgMsg::Checked {
                ok,
                info: info.map(Box::new),
                msg,
            });
        });
    }

    fn spawn_download(&mut self, info: ReleaseInfo) {
        if self.is_busy() {
            return;
        }
        self.status_text = format!("Iniciando descarga de {}...", info.tag);
        let (tx, rx) = mpsc::channel();
        self.bg_rx = Some(rx);
        thread::spawn(move || {
            let (ok, msg) = download_and_launch_update(&info, |_, txt| {
                let _ = tx.send(UpdaterBgMsg::Progress(txt.to_string()));
            });
            let _ = tx.send(UpdaterBgMsg::DownloadDone { ok, msg });
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette, lang: Lang) {
        if !self.open {
            return;
        }
        let busy = self.is_busy();
        let mut download_req: Option<ReleaseInfo> = None;

        let screen = ctx.screen_rect();
        let window_id = egui::Id::new("about_updater_window");
        self.raise.apply(ctx, window_id);
        egui::Window::new(tr(lang, "about_title"))
            .id(window_id)
            .collapsible(false)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_width(560.0)
            .min_width(520.0)
            .max_size([screen.width() - 40.0, screen.height() - 40.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                // egui ajusta la ventana a su contenido: sin esto se encoge a los textos cortos
                // (ignora `min_width`) y cambia de ancho cuando llegan las notas de la version.
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("WinOptiAI v{APP_VERSION}"))
                            .size(16.0)
                            .strong()
                            .color(pal.text_primary),
                    );
                    draw_status_tag(ui, "100% RUST", TagTone::Ok, pal);
                });
                ui.label(
                    egui::RichText::new(
                        "Producto de TRODAI · Autor: Dairo (dairo707-maker) · Licencia MIT",
                    )
                    .size(11.5)
                    .color(pal.text_secondary),
                );
                ui.add_space(8.0);

                egui::Frame::none()
                    .fill(pal.bg_glass)
                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                    .inner_margin(10.0)
                    .rounding(Rounding::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if busy {
                                ui.spinner();
                            }
                            ui.label(
                                egui::RichText::new(&self.status_text)
                                    .size(12.0)
                                    .color(pal.text_primary),
                            );
                        });
                    });

                // Solo las notas de una version nueva: las de la instalada estan en Novedades, y las de
                // un release mas viejo (compilacion de prueba) confundirian.
                if self.release.as_ref().is_some_and(|r| r.update_available)
                    && !self.release_blocks.is_empty()
                {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(pal.bg_glass)
                        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                        .inner_margin(10.0)
                        .rounding(Rounding::ZERO)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("about_release_notes")
                                .auto_shrink([false, true])
                                .max_height((screen.height() * 0.45).clamp(160.0, 360.0))
                                .show(ui, |ui| {
                                    show_blocks(ui, &self.release_blocks, pal);
                                });
                        });
                }

                ui.add_space(10.0);
                // Fila que pasa a otra linea si no cabe: ningun boton queda recortado.
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "about_check_updates"))
                                    .color(pal.text_primary),
                            )
                            .fill(pal.bg_active)
                            .rounding(Rounding::ZERO),
                        )
                        .help("Buscar actualizaciones de WinOptiAI")
                        .clicked()
                    {
                        self.spawn_check();
                    }
                    if let Some(ref rel) = self.release {
                        if rel.update_available
                            && rel.setup_url.is_some()
                            && ui
                                .add_enabled(
                                    !busy,
                                    egui::Button::new(tr(lang, "about_install_update"))
                                        .rounding(Rounding::ZERO),
                                )
                                .help("Descargar e instalar")
                                .clicked()
                        {
                            download_req = Some(rel.clone());
                        }
                    }
                    if ui
                        .add(egui::Button::new(tr(lang, "whats_new_btn")).rounding(Rounding::ZERO))
                        .help("Novedades")
                        .clicked()
                    {
                        self.request_whats_new = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(tr(lang, "about_crash_report"))
                                .rounding(Rounding::ZERO),
                        )
                        .help("Informe de fallos")
                        .clicked()
                    {
                        self.request_crash_report = true;
                    }
                    if ui
                        .add(egui::Button::new("GitHub").rounding(Rounding::ZERO))
                        .help("GitHub")
                        .clicked()
                    {
                        let _ = open_uri_or_tool(REPO_WEB_URL);
                    }
                    if ui
                        .add(egui::Button::new(tr(lang, "close")).rounding(Rounding::ZERO))
                        .help("Cerrar")
                        .clicked()
                    {
                        self.open = false;
                    }
                });
            });

        if let Some(rel) = download_req {
            self.spawn_download(rel);
        }
    }
}
