//! Dialogo Acerca de WinOptiAI v1.0.0 y Auto-Actualizador GitHub Releases SHA-256.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use egui::{Align2, Rounding, Stroke};
use winopti_core::i18n::{tr, Lang};
use winopti_core::markdown::{parse, Block};
use winopti_core::updater::{
    check_for_updates, download_and_launch_update, ReleaseInfo, APP_VERSION, REPO_WEB_URL,
};
use winopti_win32::open_uri_or_tool;

use crate::error_report;
use crate::help::WithHelp;
use crate::markdown_view::show_blocks;
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};
use crate::widgets::{draw_semaphore_dot, RaiseRequest};

/// Donde paso cada error de Acerca de (crash.log y boton «Reportar»).
const PLACE_CHECK: &str = "Acerca de: buscar actualizaciones";
const PLACE_DOWNLOAD: &str = "Acerca de: descargar e instalar";

/// Pagina de la ultima version publicada, para bajarla a mano si la app no puede.
fn latest_release_page() -> String {
    format!("{REPO_WEB_URL}/releases/latest")
}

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
    /// Que esta haciendo el hilo de fondo (para nombrar el error si termina sin responder).
    bg_place: &'static str,
    /// Ultimo error al buscar o al descargar (donde y mensaje): muestra que hacer, la descarga
    /// desde GitHub y «Reportar». Se borra al volver a intentarlo.
    last_error: Option<(&'static str, String)>,
    /// Una busqueda hecha aqui salio bien (con el release que encontro): la ventana principal la
    /// guarda como «Última consulta» con [`Self::take_checked`].
    checked: Option<Option<ReleaseInfo>>,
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
            bg_place: PLACE_CHECK,
            last_error: None,
            checked: None,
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

    /// Resultado de la ultima busqueda hecha aqui que salio bien, una sola vez.
    pub fn take_checked(&mut self) -> Option<Option<ReleaseInfo>> {
        self.checked.take()
    }

    pub fn poll_bg(&mut self) -> bool {
        let mut done = false;
        let mut msgs: Vec<UpdaterBgMsg> = Vec::new();
        let mut disconnected = false;
        if let Some(ref rx) = self.bg_rx {
            loop {
                match rx.try_recv() {
                    Ok(msg) => msgs.push(msg),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for msg in msgs {
            match msg {
                UpdaterBgMsg::Progress(txt) => {
                    self.status_text = txt;
                }
                UpdaterBgMsg::Checked { ok, info, msg } => {
                    self.set_result(ok, PLACE_CHECK, &msg);
                    self.release = info.map(|b| *b);
                    if ok {
                        self.checked = Some(self.release.clone());
                    }
                    self.release_blocks = self
                        .release
                        .as_ref()
                        .map(|r| parse(&r.notes))
                        .unwrap_or_default();
                    self.status_text = msg;
                    done = true;
                }
                UpdaterBgMsg::DownloadDone { ok, msg } => {
                    self.set_result(ok, PLACE_DOWNLOAD, &msg);
                    self.status_text = msg;
                    if ok {
                        self.should_close_app_on_install = true;
                    }
                    done = true;
                }
            }
        }
        if disconnected && !done {
            // El hilo termino sin responder (un fallo interno, que ya quedo en crash.log): sin
            // esto la ventana seguiria "consultando" para siempre.
            let msg = "La operación se detuvo por un fallo interno. Inténtalo de nuevo; el detalle quedó en «Informe de fallos».".to_string();
            self.set_result(false, self.bg_place, &msg);
            self.status_text = msg;
            done = true;
        }
        if done {
            self.bg_rx = None;
        }
        let close_req = self.should_close_app_on_install;
        self.should_close_app_on_install = false;
        close_req
    }

    /// Guarda el error (y lo anota en crash.log una vez por sesion) o lo borra si salio bien.
    fn set_result(&mut self, ok: bool, place: &'static str, msg: &str) {
        if ok {
            self.last_error = None;
        } else {
            error_report::note_shown(place, msg);
            self.last_error = Some((place, msg.to_string()));
        }
    }

    pub fn spawn_check(&mut self) {
        if self.is_busy() {
            return;
        }
        self.last_error = None;
        self.bg_place = PLACE_CHECK;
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
        self.last_error = None;
        self.bg_place = PLACE_DOWNLOAD;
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
                            } else if self.last_error.is_some() {
                                draw_semaphore_dot(ui, TagTone::Risk, pal);
                            }
                            // El motivo completo, en varias lineas si hace falta (antes quedaba
                            // cortado a la derecha).
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&self.status_text)
                                        .size(12.0)
                                        .color(pal.text_primary),
                                )
                                .wrap(),
                            );
                        });
                        if let Some((place, msg)) = self.last_error.clone() {
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(
                                        "Si sigue igual, revisa la conexión a internet y que el antivirus o el firewall no bloqueen WinOptiAI.exe. También puedes bajar la versión nueva desde GitHub e instalarla tú mismo.",
                                    )
                                    .size(11.5)
                                    .color(pal.text_secondary),
                                )
                                .wrap(),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Descargar desde GitHub")
                                                .color(pal.text_primary),
                                        )
                                        .fill(pal.bg_active)
                                        .rounding(Rounding::ZERO),
                                    )
                                    .help("Descargar desde GitHub")
                                    .clicked()
                                {
                                    let _ = open_uri_or_tool(&latest_release_page());
                                }
                                error_report::report_button(ui, pal, place, &msg);
                            });
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_offers_github_and_report_until_the_next_try() {
        let mut st = AboutUpdaterDialogState::default();
        let (tx, rx) = mpsc::channel();
        st.bg_rx = Some(rx);
        tx.send(UpdaterBgMsg::Checked {
            ok: false,
            info: None,
            msg: "No se pudo conectar con GitHub: envío: no se pudo conectar con el servidor (código 12029)".into(),
        })
        .unwrap();
        assert!(!st.poll_bg());
        let (place, msg) = st.last_error.clone().expect("error guardado");
        assert_eq!(place, PLACE_CHECK);
        assert!(msg.ends_with("(código 12029)"));
        assert_eq!(st.status_text, msg);
        assert!(!st.is_busy());
        assert_eq!(st.take_checked(), None, "una busqueda fallida no cuenta");

        // Una busqueda que sale bien cuenta como «Última consulta» una sola vez.
        let (tx, rx) = mpsc::channel();
        st.bg_rx = Some(rx);
        tx.send(UpdaterBgMsg::Checked {
            ok: true,
            info: None,
            msg: "No hay actualización disponible".into(),
        })
        .unwrap();
        assert!(!st.poll_bg());
        assert!(st.last_error.is_none());
        assert_eq!(st.take_checked(), Some(None));
        assert_eq!(st.take_checked(), None);

        // Una descarga que sale bien borra el error y pide cerrar la app para instalar.
        let (tx, rx) = mpsc::channel();
        st.bg_rx = Some(rx);
        tx.send(UpdaterBgMsg::DownloadDone {
            ok: true,
            msg: "Instalador abierto".into(),
        })
        .unwrap();
        assert!(st.poll_bg());
        assert!(st.last_error.is_none());

        // Un hilo que termina sin responder no deja la ventana ocupada para siempre.
        let (tx, rx) = mpsc::channel::<UpdaterBgMsg>();
        st.bg_rx = Some(rx);
        st.bg_place = PLACE_DOWNLOAD;
        drop(tx);
        assert!(!st.poll_bg());
        assert!(!st.is_busy());
        assert_eq!(st.last_error.as_ref().map(|e| e.0), Some(PLACE_DOWNLOAD));
        assert_eq!(
            latest_release_page(),
            format!("{REPO_WEB_URL}/releases/latest")
        );
    }
}
