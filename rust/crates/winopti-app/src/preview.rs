//! Previsualizador nativo de archivos locales en egui (imagenes y texto) sin WebView ni descargas cloud.

use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;

use egui::{ColorImage, FontId, Stroke, TextureHandle, Vec2};
use winopti_win32::{is_cloud_only_file, open_with_default_app, reveal_in_explorer};

use crate::theme::TrodaiPalette;
use crate::treemap::format_bytes;

const PREVIEW_TEXT_MAX_BYTES: usize = 3500;
const PREVIEW_IMAGE_MAX_BYTES: u64 = 25 * 1024 * 1024;

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        ".png" | ".jpg" | ".jpeg" | ".bmp" | ".gif" | ".webp" | ".ico"
    )
}

fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        ".txt"
            | ".md"
            | ".rs"
            | ".py"
            | ".json"
            | ".csv"
            | ".log"
            | ".yaml"
            | ".yml"
            | ".xml"
            | ".ini"
            | ".toml"
            | ".iss"
    )
}

#[derive(Default)]
pub struct FilePreviewState {
    selected_path: Option<PathBuf>,
    image_tex: Option<TextureHandle>,
    text_snippet: String,
    status_note: String,
    file_meta: String,
}

impl FilePreviewState {
    pub fn set_path(&mut self, ctx: &egui::Context, path: Option<PathBuf>) {
        if self.selected_path == path {
            return;
        }
        self.selected_path = path.clone();
        self.image_tex = None;
        self.text_snippet.clear();
        self.status_note.clear();
        self.file_meta.clear();

        let Some(p) = path else {
            return;
        };
        if !p.exists() {
            self.status_note = "El elemento ya no existe en disco.".to_string();
            return;
        }
        if is_cloud_only_file(&p) {
            self.status_note =
                "Archivo solo en nube (OneDrive): no se descarga automaticamente.".to_string();
            return;
        }
        let Ok(meta) = fs::metadata(&p) else {
            self.status_note = "No se pudo leer la metadata del archivo.".to_string();
            return;
        };
        if meta.is_dir() {
            self.file_meta = format!("Carpeta: {}", p.display());
            self.status_note = "Vista previa de carpeta: abrela en el Explorador.".to_string();
            return;
        }
        self.file_meta = format!("{} | {}", format_bytes(meta.len()), p.display());
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();

        if is_image_ext(&ext) {
            if meta.len() > PREVIEW_IMAGE_MAX_BYTES {
                self.status_note = "Imagen superior a 25 MB: abrela externamente.".to_string();
                return;
            }
            match fs::read(&p)
                .ok()
                .and_then(|bytes| image::load_from_memory(&bytes).ok())
            {
                Some(img) => {
                    let thumb = img.thumbnail(420, 260).to_rgba8();
                    let size = [thumb.width() as usize, thumb.height() as usize];
                    let ci = ColorImage::from_rgba_unmultiplied(size, thumb.as_raw());
                    self.image_tex =
                        Some(ctx.load_texture("preview_thumb", ci, egui::TextureOptions::LINEAR));
                }
                None => {
                    self.status_note =
                        "Vista previa en linea disponible para PNG; usa 'Abrir con app predeterminada' para otros formatos de imagen."
                            .to_string();
                }
            }
        } else if is_text_ext(&ext) {
            match File::open(&p) {
                Ok(fh) => {
                    let mut buf = Vec::new();
                    let _ = fh.take(PREVIEW_TEXT_MAX_BYTES as u64).read_to_end(&mut buf);
                    self.text_snippet = String::from_utf8_lossy(&buf).to_string();
                }
                Err(e) => {
                    self.status_note = format!("No se pudo leer el texto: {e}");
                }
            }
        } else {
            self.status_note =
                "Formato binario/documento: usa 'Abrir con app predeterminada'.".to_string();
        }
    }

    pub fn ui(&self, ui: &mut egui::Ui, pal: &TrodaiPalette) {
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
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if !path.is_dir()
                        && ui
                            .add(
                                egui::Button::new("Abrir con app predeterminada")
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                            )
                            .clicked()
                    {
                        let _ = open_with_default_app(path);
                    }
                    if ui
                        .add(
                            egui::Button::new("Mostrar en Explorador")
                                .stroke(Stroke::new(1.0_f32, pal.border_hairline)),
                        )
                        .clicked()
                    {
                        let _ = reveal_in_explorer(path);
                    }
                });
                ui.add_space(8.0);
                if let Some(tex) = &self.image_tex {
                    let max_sz = Vec2::new(ui.available_width().min(380.0), 210.0);
                    let ts = tex.size_vec2();
                    let scale = (max_sz.x / ts.x.max(1.0))
                        .min(max_sz.y / ts.y.max(1.0))
                        .min(1.0);
                    ui.image((tex.id(), ts * scale));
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
    }
}
