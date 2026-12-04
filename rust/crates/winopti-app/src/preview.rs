//! Previsualizador de archivos locales dentro de la app: imagenes (JPEG, PNG, GIF, BMP, TIFF, ICO
//! y, si Windows tiene el codec, WebP, HEIC y AVIF), PDF y texto, sin WebView ni descargas.
//!
//! Imagenes y PDF los dibuja Windows (`winopti_win32::preview_render`) en un hilo propio: la
//! interfaz nunca espera a un archivo grande y, si la persona pasa rapido por varios archivos,
//! solo se dibuja el ultimo. Nunca se abren archivos solo-nube ni rutas de red. El PDF completo
//! (y la imagen en grande) se ven en una ventana propia ([`DocViewer`]).

use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use egui::{
    Align2, ColorImage, FontId, Rounding, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use winopti_win32::{
    decode_image_scaled, is_local_disk_path, open_with_default_app, preview_block_reason,
    render_pdf_page, reveal_in_explorer, RenderedImage, WinRtThread,
};

use crate::theme::TrodaiPalette;
use crate::treemap::format_bytes;
use crate::widgets::RaiseRequest;

const PREVIEW_TEXT_MAX_BYTES: usize = 3500;
/// Una imagen mas pesada se abre con su app: decodificarla solo para una miniatura no compensa.
const PREVIEW_IMAGE_MAX_BYTES: u64 = 60 * 1024 * 1024;
/// Caja de la miniatura del panel, en puntos de la interfaz.
const THUMB_BOX: Vec2 = Vec2::new(380.0, 210.0);
/// Lado maximo, en pixeles, de una pagina o imagen dibujada para el visor.
const VIEWER_MAX_SIDE_PX: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewKind {
    Image,
    Pdf,
    Text,
    Other,
}

fn preview_kind(ext: &str) -> PreviewKind {
    match ext {
        ".png" | ".jpg" | ".jpeg" | ".jfif" | ".bmp" | ".gif" | ".webp" | ".ico" | ".tif"
        | ".tiff" | ".heic" | ".heif" | ".avif" => PreviewKind::Image,
        ".pdf" => PreviewKind::Pdf,
        ".txt" | ".md" | ".csv" | ".tsv" | ".json" | ".xml" | ".log" | ".ini" | ".cfg"
        | ".yaml" | ".yml" | ".toml" | ".iss" | ".rs" | ".py" | ".r" | ".do" | ".sql" | ".js"
        | ".ts" | ".html" | ".css" | ".bat" | ".ps1" | ".sh" | ".tex" | ".bib" => PreviewKind::Text,
        _ => PreviewKind::Other,
    }
}

// ---------------------------------------------------------------------------------------------
// Hilo de vista previa
// ---------------------------------------------------------------------------------------------

enum Job {
    /// Miniatura del panel: imagen o primera pagina de un PDF.
    Thumb {
        serial: u64,
        path: PathBuf,
        pdf: bool,
        max_px: [u32; 2],
    },
    /// Pagina del visor (las imagenes tienen una sola).
    Page {
        serial: u64,
        path: PathBuf,
        pdf: bool,
        page: u32,
        width_px: u32,
        max_h_px: u32,
    },
}

struct PageDone {
    image: ColorImage,
    page_index: u32,
    page_count: u32,
}

enum JobDone {
    Thumb {
        serial: u64,
        result: Result<(ColorImage, Option<u32>), String>,
    },
    Page {
        serial: u64,
        result: Result<PageDone, String>,
    },
}

/// Un solo hilo dibuja miniaturas y paginas; termina cuando se cierra la app (se suelta el canal).
struct PreviewWorker {
    jobs: Sender<Job>,
    done: Receiver<JobDone>,
}

impl PreviewWorker {
    fn spawn(ctx: &egui::Context) -> Option<Self> {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel::<JobDone>();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("winopti-preview".to_string())
            .spawn(move || {
                let _winrt = WinRtThread::enter();
                while let Ok(first) = job_rx.recv() {
                    // Solo cuenta el pedido mas reciente de cada tipo: si la persona paso rapido
                    // por varios archivos o paginas, los intermedios no se dibujan.
                    let mut thumb = None;
                    let mut page = None;
                    for job in std::iter::once(first).chain(job_rx.try_iter()) {
                        match job {
                            Job::Thumb { .. } => thumb = Some(job),
                            Job::Page { .. } => page = Some(job),
                        }
                    }
                    for job in [thumb, page].into_iter().flatten() {
                        if done_tx.send(run_job(job)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, done })
    }
}

fn to_color_image(img: RenderedImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba)
}

fn run_job(job: Job) -> JobDone {
    match job {
        Job::Thumb {
            serial,
            path,
            pdf,
            max_px,
        } => {
            let result = if pdf {
                render_pdf_page(&path, 0, max_px[0], max_px[1])
                    .map(|p| (to_color_image(p.image), Some(p.page_count)))
            } else {
                decode_image_scaled(&path, max_px[0], max_px[1])
                    .map(|img| (to_color_image(img), None))
            };
            JobDone::Thumb { serial, result }
        }
        Job::Page {
            serial,
            path,
            pdf,
            page,
            width_px,
            max_h_px,
        } => {
            let result = if pdf {
                render_pdf_page(&path, page, width_px, max_h_px).map(|p| PageDone {
                    image: to_color_image(p.image),
                    page_index: p.page_index,
                    page_count: p.page_count,
                })
            } else {
                decode_image_scaled(&path, width_px, max_h_px).map(|img| PageDone {
                    image: to_color_image(img),
                    page_index: 0,
                    page_count: 1,
                })
            };
            JobDone::Page { serial, result }
        }
    }
}

fn primary_button(text: &str, pal: &TrodaiPalette) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(pal.text_primary))
        .fill(pal.bg_active)
        .stroke(Stroke::new(1.0_f32, pal.border_selected))
        .rounding(Rounding::ZERO)
}

fn ghost_button(text: &str, pal: &TrodaiPalette) -> egui::Button<'static> {
    egui::Button::new(text.to_string())
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .rounding(Rounding::ZERO)
}

// ---------------------------------------------------------------------------------------------
// Panel de vista previa
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct FilePreviewState {
    selected_path: Option<PathBuf>,
    kind: Option<PreviewKind>,
    image_tex: Option<TextureHandle>,
    text_snippet: String,
    status_note: String,
    file_meta: String,
    /// Esperando la miniatura del hilo de vista previa.
    loading: bool,
    pdf_pages: Option<u32>,
    /// Pedido vigente de miniatura: un resultado con otro numero es de un archivo anterior.
    serial: u64,
    worker: Option<PreviewWorker>,
    viewer: DocViewer,
}

impl FilePreviewState {
    pub fn set_path(&mut self, ctx: &egui::Context, path: Option<PathBuf>) {
        if self.selected_path == path {
            return;
        }
        self.selected_path = path.clone();
        self.kind = None;
        self.image_tex = None;
        self.text_snippet.clear();
        self.status_note.clear();
        self.file_meta.clear();
        self.loading = false;
        self.pdf_pages = None;
        self.serial = self.serial.wrapping_add(1);

        let Some(p) = path else {
            return;
        };
        // Antes de tocar el disco: una ruta de red se rechaza sin consultarla (fuga NTLM).
        if !is_local_disk_path(&p.to_string_lossy()) {
            self.status_note = "Solo se previsualizan archivos de discos locales.".to_string();
            return;
        }
        if !p.exists() {
            self.status_note = "El elemento ya no existe en disco.".to_string();
            return;
        }
        let Ok(meta) = fs::metadata(&p) else {
            self.status_note = "No se pudo leer la información del archivo.".to_string();
            return;
        };
        if meta.is_dir() {
            self.file_meta = format!("Carpeta: {}", p.display());
            self.status_note = "Vista previa de carpeta: ábrela en el Explorador.".to_string();
            return;
        }
        self.file_meta = format!("{} | {}", format_bytes(meta.len()), p.display());
        if let Some(reason) = preview_block_reason(&p) {
            self.status_note = reason.to_string();
            return;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();
        let kind = preview_kind(&ext);
        self.kind = Some(kind);

        match kind {
            PreviewKind::Image if meta.len() > PREVIEW_IMAGE_MAX_BYTES => {
                self.status_note = "Imagen de más de 60 MB: ábrela con su app.".to_string();
            }
            PreviewKind::Image | PreviewKind::Pdf => {
                let ppp = ctx.pixels_per_point();
                let max_px = [
                    (THUMB_BOX.x * ppp).round() as u32,
                    (THUMB_BOX.y * ppp).round() as u32,
                ];
                let job = Job::Thumb {
                    serial: self.serial,
                    path: p,
                    pdf: kind == PreviewKind::Pdf,
                    max_px,
                };
                if self.send(ctx, job) {
                    self.loading = true;
                } else {
                    self.status_note = "No se pudo iniciar la vista previa.".to_string();
                }
            }
            PreviewKind::Text => match File::open(&p) {
                Ok(fh) => {
                    let mut buf = Vec::new();
                    let _ = fh.take(PREVIEW_TEXT_MAX_BYTES as u64).read_to_end(&mut buf);
                    self.text_snippet = String::from_utf8_lossy(&buf).to_string();
                }
                Err(e) => {
                    self.status_note = format!("No se pudo leer el texto: {e}");
                }
            },
            PreviewKind::Other => {
                self.status_note =
                    "Este tipo de archivo no tiene vista previa interna: usa «Abrir con app predeterminada»."
                        .to_string();
            }
        }
    }

    /// Envia un pedido al hilo de vista previa (lo crea la primera vez).
    fn send(&mut self, ctx: &egui::Context, job: Job) -> bool {
        if self.worker.is_none() {
            self.worker = PreviewWorker::spawn(ctx);
        }
        let sent = self
            .worker
            .as_ref()
            .is_some_and(|w| w.jobs.send(job).is_ok());
        if !sent {
            self.worker = None;
        }
        sent
    }

    /// Recoge lo que termino el hilo de vista previa.
    fn poll(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        let mut lost = false;
        if let Some(worker) = &self.worker {
            loop {
                match worker.done.try_recv() {
                    Ok(done) => finished.push(done),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        lost = true;
                        break;
                    }
                }
            }
        }
        for done in finished {
            match done {
                JobDone::Thumb { serial, result } => {
                    if serial != self.serial {
                        continue;
                    }
                    self.loading = false;
                    match result {
                        Ok((image, pages)) => {
                            self.image_tex = Some(ctx.load_texture(
                                "preview_thumb",
                                image,
                                TextureOptions::LINEAR,
                            ));
                            self.pdf_pages = pages;
                        }
                        Err(msg) => self.status_note = msg,
                    }
                }
                JobDone::Page { serial, result } => self.viewer.accept(ctx, serial, result),
            }
        }
        if lost {
            // El hilo se detuvo (no deberia): se vuelve a crear con el proximo pedido.
            self.worker = None;
            if self.loading {
                self.loading = false;
                self.status_note =
                    "La vista previa se detuvo: vuelve a seleccionar el archivo.".to_string();
            }
            self.viewer
                .fail("La vista previa se detuvo: vuelve a abrir el archivo.");
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
        self.poll(ui.ctx());
        let mut open_viewer = false;
        egui::Frame::none()
            .fill(pal.bg_glass)
            .stroke(Stroke::new(1.0_f32, pal.border_hairline))
            .inner_margin(egui::Margin::same(10.0))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("VISTA PREVIA")
                        .size(11.0)
                        .strong()
                        .color(pal.text_secondary),
                );
                let Some(path) = self.selected_path.as_ref() else {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Selecciona un archivo para inspeccionarlo.")
                            .size(11.5)
                            .color(pal.text_muted),
                    );
                    return;
                };
                if !self.file_meta.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(&self.file_meta)
                            .font(FontId::monospace(10.0))
                            .color(pal.text_secondary),
                    );
                }
                let viewer_label = match self.kind {
                    Some(PreviewKind::Pdf) if self.pdf_pages.is_some() => Some("Ver PDF"),
                    Some(PreviewKind::Image) if self.image_tex.is_some() => Some("Ver en grande"),
                    _ => None,
                };
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(label) = viewer_label {
                        if ui
                            .add(primary_button(label, pal))
                            .on_hover_text("Verlo completo dentro de WinOptiAI")
                            .clicked()
                        {
                            open_viewer = true;
                        }
                    }
                    if !path.is_dir()
                        && ui
                            .add(ghost_button("Abrir con app predeterminada", pal))
                            .clicked()
                    {
                        let _ = open_with_default_app(path);
                    }
                    if ui.add(ghost_button("Mostrar en Explorador", pal)).clicked() {
                        let _ = reveal_in_explorer(path);
                    }
                });
                ui.add_space(8.0);
                if self.loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Preparando la vista previa...")
                                .size(11.5)
                                .color(pal.text_muted),
                        );
                    });
                } else if let Some(tex) = &self.image_tex {
                    let ppp = ui.ctx().pixels_per_point();
                    let max_sz = Vec2::new(ui.available_width().min(THUMB_BOX.x), THUMB_BOX.y);
                    let ts = tex.size_vec2() / ppp;
                    let scale = (max_sz.x / ts.x.max(1.0))
                        .min(max_sz.y / ts.y.max(1.0))
                        .min(1.0);
                    let resp =
                        ui.add(egui::Image::new((tex.id(), ts * scale)).sense(Sense::click()));
                    ui.painter().rect_stroke(
                        resp.rect,
                        0.0,
                        Stroke::new(1.0_f32, pal.border_hairline),
                    );
                    if viewer_label.is_some()
                        && resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        open_viewer = true;
                    }
                    if let Some(pages) = self.pdf_pages {
                        let caption = if pages == 1 {
                            "PDF · 1 página".to_string()
                        } else {
                            format!("PDF · {pages} páginas")
                        };
                        ui.label(
                            egui::RichText::new(caption)
                                .font(FontId::monospace(10.5))
                                .color(pal.text_secondary),
                        );
                    }
                } else if !self.text_snippet.is_empty() {
                    egui::ScrollArea::vertical()
                        .max_height(190.0)
                        .id_salt("preview_text_scroll")
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&self.text_snippet)
                                        .font(FontId::monospace(10.5))
                                        .color(pal.text_primary),
                                )
                                .wrap(),
                            );
                        });
                } else if !self.status_note.is_empty() {
                    ui.label(
                        egui::RichText::new(&self.status_note)
                            .size(11.5)
                            .color(pal.text_muted),
                    );
                }
            });
        if open_viewer {
            if let Some(path) = self.selected_path.clone() {
                let pdf = self.kind == Some(PreviewKind::Pdf);
                self.viewer.open_for(path, pdf, self.pdf_pages.unwrap_or(1));
            }
        }
    }

    /// Ventana del visor (PDF completo o imagen en grande). Llamar una vez por cuadro.
    pub fn window_ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) {
        self.poll(ctx);
        if let Some(job) = self.viewer.ui(ctx, pal) {
            if !self.send(ctx, job) {
                self.viewer.fail("No se pudo iniciar la vista previa.");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Visor: PDF pagina por pagina o imagen en grande
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct DocViewer {
    open: bool,
    path: Option<PathBuf>,
    file_name: String,
    pdf: bool,
    /// Pagina mostrada o pedida (0 = primera).
    page: u32,
    page_count: u32,
    tex: Option<TextureHandle>,
    loading: bool,
    error: String,
    serial: u64,
    /// Ancho pedido al hilo (no el obtenido: una imagen pequena nunca se agranda y, comparando
    /// contra lo obtenido, se volveria a pedir en cada cuadro).
    requested_width_px: u32,
    raise: RaiseRequest,
}

impl DocViewer {
    fn open_for(&mut self, path: PathBuf, pdf: bool, page_count: u32) {
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.path = Some(path);
        self.pdf = pdf;
        self.page = 0;
        self.page_count = page_count.max(1);
        self.tex = None;
        self.loading = false;
        self.error.clear();
        self.requested_width_px = 0;
        self.open = true;
        self.raise.request();
    }

    fn close(&mut self) {
        self.open = false;
        self.path = None;
        self.tex = None;
        self.loading = false;
        self.error.clear();
    }

    fn fail(&mut self, msg: &str) {
        if self.open && self.loading {
            self.loading = false;
            self.error = msg.to_string();
        }
    }

    fn accept(&mut self, ctx: &egui::Context, serial: u64, result: Result<PageDone, String>) {
        if !self.open || serial != self.serial {
            return;
        }
        self.loading = false;
        match result {
            Ok(done) => {
                self.page = done.page_index;
                self.page_count = done.page_count.max(1);
                self.tex =
                    Some(ctx.load_texture("doc_viewer_page", done.image, TextureOptions::LINEAR));
                self.error.clear();
            }
            Err(msg) => {
                self.tex = None;
                self.error = msg;
            }
        }
    }

    fn request(&mut self, page: u32, width_px: u32, max_side: u32) -> Option<Job> {
        let path = self.path.clone()?;
        self.serial = self.serial.wrapping_add(1);
        self.loading = true;
        self.page = page;
        self.requested_width_px = width_px;
        Some(Job::Page {
            serial: self.serial,
            path,
            pdf: self.pdf,
            page,
            width_px,
            max_h_px: max_side,
        })
    }

    /// Dibuja la ventana y devuelve el pedido de pagina que haga falta.
    fn ui(&mut self, ctx: &egui::Context, pal: &TrodaiPalette) -> Option<Job> {
        if !self.open {
            return None;
        }
        let window_id = egui::Id::new("doc_viewer_window");
        self.raise.apply(ctx, window_id);
        let screen = ctx.screen_rect();
        let ppp = ctx.pixels_per_point();
        let max_side = (ctx.input(|i| i.max_texture_side) as u32).min(VIEWER_MAX_SIDE_PX);
        let mut keep_open = true;
        let mut close_clicked = false;
        let mut want_page: Option<u32> = None;
        let mut want_width_px = 0u32;

        egui::Window::new(format!("Vista previa · {}", self.file_name))
            .id(window_id)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .default_size([720.0, (screen.height() - 120.0).clamp(320.0, 760.0)])
            .min_size([440.0, 300.0])
            .max_size([screen.width() - 40.0, screen.height() - 40.0])
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .rounding(Rounding::ZERO),
            )
            .show(ctx, |ui| {
                ui.set_min_width(ui.available_width());
                if self.pdf {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.page > 0 && !self.loading,
                                ghost_button("Anterior", pal),
                            )
                            .clicked()
                        {
                            want_page = Some(self.page - 1);
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "Página {} de {}",
                                self.page + 1,
                                self.page_count
                            ))
                            .font(FontId::monospace(11.5))
                            .color(pal.text_primary),
                        );
                        if ui
                            .add_enabled(
                                self.page + 1 < self.page_count && !self.loading,
                                ghost_button("Siguiente", pal),
                            )
                            .clicked()
                        {
                            want_page = Some(self.page + 1);
                        }
                        if self.loading {
                            ui.spinner();
                        }
                    });
                    ui.add_space(6.0);
                }

                let footer_h = 44.0;
                // Margen a la derecha para la barra de desplazamiento.
                let view_w = (ui.available_width() - 14.0).max(120.0);
                want_width_px = ((view_w * ppp).round() as u32).clamp(240, max_side.max(240));
                egui::ScrollArea::vertical()
                    .id_salt("doc_viewer_scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - footer_h).max(120.0))
                    .show(ui, |ui| {
                        if let Some(tex) = &self.tex {
                            let ts = tex.size_vec2();
                            // El PDF se ajusta al ancho; una imagen nunca pasa de su tamano real.
                            let disp_w = if self.pdf {
                                view_w
                            } else {
                                view_w.min(ts.x / ppp)
                            };
                            let disp = Vec2::new(disp_w, disp_w * ts.y / ts.x.max(1.0));
                            ui.vertical_centered(|ui| {
                                let resp = ui.image((tex.id(), disp));
                                ui.painter().rect_stroke(
                                    resp.rect,
                                    0.0,
                                    Stroke::new(1.0_f32, pal.border_hairline),
                                );
                            });
                        } else if !self.error.is_empty() {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(&self.error)
                                    .size(12.0)
                                    .color(pal.text_secondary),
                            );
                        } else {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new("Preparando la vista previa...")
                                        .size(11.5)
                                        .color(pal.text_muted),
                                );
                            });
                        }
                    });
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if ui.add(primary_button("Cerrar", pal)).clicked() {
                        close_clicked = true;
                    }
                    if let Some(path) = &self.path {
                        if ui
                            .add(ghost_button("Abrir con app predeterminada", pal))
                            .clicked()
                        {
                            let _ = open_with_default_app(path);
                        }
                        if ui.add(ghost_button("Mostrar en Explorador", pal)).clicked() {
                            let _ = reveal_in_explorer(path);
                        }
                    }
                });
            });

        if close_clicked || !keep_open {
            self.close();
            return None;
        }
        if let Some(page) = want_page {
            return self.request(page, want_width_px, max_side);
        }
        if self.loading {
            return None;
        }
        let first = self.tex.is_none() && self.error.is_empty();
        // Al cambiar mucho el ancho de la ventana se vuelve a dibujar nitido (no en cada pixel).
        let resized = self.tex.is_some()
            && self.requested_width_px > 0
            && !(0.8..=1.25).contains(&(want_width_px as f32 / self.requested_width_px as f32));
        if first || resized {
            return self.request(self.page, want_width_px, max_side);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_cover_photos_pdf_and_text() {
        assert_eq!(preview_kind(".jpg"), PreviewKind::Image);
        assert_eq!(preview_kind(".heic"), PreviewKind::Image);
        assert_eq!(preview_kind(".pdf"), PreviewKind::Pdf);
        assert_eq!(preview_kind(".csv"), PreviewKind::Text);
        assert_eq!(preview_kind(".do"), PreviewKind::Text);
        assert_eq!(preview_kind(".exe"), PreviewKind::Other);
        assert_eq!(preview_kind(""), PreviewKind::Other);
    }

    #[test]
    fn viewer_requests_once_and_ignores_stale_pages() {
        let ctx = egui::Context::default();
        let mut viewer = DocViewer::default();
        viewer.open_for(PathBuf::from(r"C:\docs\informe.pdf"), true, 3);
        assert!(viewer.raise.pending());
        assert_eq!(viewer.file_name, "informe.pdf");

        let job = viewer.request(1, 800, 4096).expect("pedido");
        assert!(matches!(
            job,
            Job::Page {
                page: 1,
                pdf: true,
                ..
            }
        ));
        assert!(viewer.loading);

        // Un resultado de un pedido anterior no reemplaza la pagina pedida.
        let stale = viewer.serial.wrapping_sub(1);
        viewer.accept(&ctx, stale, Err("viejo".to_string()));
        assert!(viewer.loading && viewer.error.is_empty());

        viewer.accept(
            &ctx,
            viewer.serial,
            Err("No se pudo leer el PDF".to_string()),
        );
        assert!(!viewer.loading);
        assert_eq!(viewer.error, "No se pudo leer el PDF");

        viewer.close();
        assert!(!viewer.open && viewer.path.is_none());
        assert!(viewer.request(0, 800, 4096).is_none());
    }
}
