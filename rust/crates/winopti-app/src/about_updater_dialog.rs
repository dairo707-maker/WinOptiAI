//! Dialogo Acerca de WinOptiAI v1.0.0 y Auto-Actualizador GitHub Releases SHA-256.

use std::sync::mpsc::{self, Receiver};
use std::thread;

use egui::{Align2, FontId, Rounding, Stroke, Vec2};
use winopti_core::i18n::{tr, Lang};
use winopti_core::updater::{
    check_for_updates, download_and_launch_update, ReleaseInfo, APP_VERSION, REPO_WEB_URL,
};
use winopti_win32::open_uri_or_tool;

use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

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
    bg_rx: Option<Receiver<UpdaterBgMsg>>,
    should_close_app_on_install: bool,
}

impl Default for AboutUpdaterDialogState {
    fn default() -> Self {
        Self {
            open: false,
            status_text: format!("Version instalada: v{APP_VERSION} (Motor nativo Rust)."),
            release: None,
            bg_rx: None,
            should_close_app_on_install: false,
        }
    }
}

impl AboutUpdaterDialogState {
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

        egui::Window::new(tr(lang, "about_title"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size([520.0, 310.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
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

                if let Some(ref rel) = self.release {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(120.0)
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&rel.notes)
                                    .font(FontId::monospace(11.0))
                                    .color(pal.text_secondary),
                            );
                        });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                egui::RichText::new(tr(lang, "about_check_updates"))
                                    .color(pal.text_primary),
                            )
                            .fill(pal.bg_active)
                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                            .rounding(Rounding::ZERO),
                        )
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
                                .clicked()
                        {
                            download_req = Some(rel.clone());
                        }
                    }
                    if ui
                        .add(egui::Button::new("GitHub").rounding(Rounding::ZERO))
                        .clicked()
                    {
                        let _ = open_uri_or_tool(REPO_WEB_URL);
                    }
                    if ui
                        .add(egui::Button::new(tr(lang, "close")).rounding(Rounding::ZERO))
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
