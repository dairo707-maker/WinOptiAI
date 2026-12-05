//! Panel lateral del Mapa jerarquico (decision del propietario, 1.0.1): al elegir un bloque del
//! treemap muestra al lado lo que contiene esa carpeta, archivo por archivo, y deja navegar.
//!
//! La carpeta se lee del disco en un hilo aparte (primer nivel, solo nombres, tamanos y fechas):
//! listar no abre ni hidrata nada. Los archivos solo-nube de OneDrive se marcan y nunca se abren;
//! la vista previa tambien los rechaza. Solo discos locales (nunca rutas de red).

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use egui::{Align2, FontId, Pos2, Rect, Sense, Vec2};
use winopti_storage::tree_analyzer::FolderNode;
use winopti_win32::{
    attrs_is_cloud_only, is_local_disk_path, open_with_default_app, reveal_in_explorer,
};

use crate::icons::{IconAtlas, IconId, IconTint};
use crate::preview::FilePreviewState;
use crate::theme::TrodaiPalette;
use crate::treemap::format_bytes;
use crate::widgets::{icon_button, trodai_button, ActionRole};

/// Tope de elementos listados por carpeta: una carpeta con cientos de miles de archivos no
/// debe llenar la memoria ni hacer lenta la lista.
pub const MAX_LISTED: usize = 3000;

#[derive(Debug, Clone, PartialEq)]
pub struct PanelEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Tamano: el del archivo, o el de la subcarpeta si el analisis lo conoce.
    pub size: Option<u64>,
    pub modified: Option<i64>,
    pub cloud_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub path: PathBuf,
    pub entries: Vec<PanelEntry>,
    pub dirs: usize,
    pub files: usize,
    pub files_bytes: u64,
    pub truncated: bool,
    pub error: Option<String>,
}

/// Lee el primer nivel de `path`. Carpetas primero y luego archivos, de mayor a menor.
pub fn read_listing(path: &Path, dir_sizes: &HashMap<PathBuf, u64>) -> Listing {
    let mut out = Listing {
        path: path.to_path_buf(),
        ..Listing::default()
    };
    if !is_local_disk_path(&path.to_string_lossy()) {
        out.error = Some("Solo se listan carpetas de discos locales.".to_string());
        return out;
    }
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(e) => {
            out.error = Some(format!("No se pudo leer la carpeta: {e}"));
            return out;
        }
    };
    for entry in rd.flatten() {
        // DirEntry::metadata en Windows usa los datos del listado: no abre el archivo.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let entry_path = entry.path();
        let attrs = Some(meta.file_attributes());
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        if is_dir {
            out.dirs += 1;
        } else {
            out.files += 1;
            out.files_bytes += meta.len();
        }
        if out.entries.len() >= MAX_LISTED {
            out.truncated = true;
            continue;
        }
        out.entries.push(PanelEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            size: if is_dir {
                dir_sizes.get(&entry_path).copied()
            } else {
                Some(meta.len())
            },
            path: entry_path,
            is_dir,
            modified,
            cloud_only: !is_dir && attrs_is_cloud_only(attrs),
        });
    }
    out.entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then(b.size.unwrap_or(0).cmp(&a.size.unwrap_or(0)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Tamanos de las subcarpetas directas de `folder` que el analisis ya conoce.
pub fn known_child_sizes(root: &FolderNode, folder: &Path) -> HashMap<PathBuf, u64> {
    fn find<'a>(node: &'a FolderNode, folder: &Path) -> Option<&'a FolderNode> {
        if node.path == folder {
            return Some(node);
        }
        if !folder.starts_with(&node.path) {
            return None;
        }
        node.children.iter().find_map(|c| find(c, folder))
    }
    find(root, folder)
        .map(|n| {
            n.children
                .iter()
                .map(|c| (c.path.clone(), c.size_bytes))
                .collect()
        })
        .unwrap_or_default()
}

/// Lo que el panel pide a Almacenamiento desde el clic derecho (o la tecla Supr). Almacenamiento
/// lo hace con sus mismas funciones: la Cuarentena con Deshacer y los analisis de siempre.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelRequest {
    /// Mover a Cuarentena (archivo o carpeta). Reversible desde la Boveda.
    Quarantine(PathBuf),
    /// Buscar duplicados en esta carpeta (pestana Duplicados).
    FindDuplicates(PathBuf),
    /// Volver a analizar el mapa con esta carpeta como raiz.
    MapFolder(PathBuf),
    /// Buscar residuos y entornos inactivos en esta carpeta (pestana Residuos).
    FindResidues(PathBuf),
}

#[derive(Default)]
pub struct FolderPanelState {
    /// Carpeta que pidio el treemap la ultima vez (si cambia, el panel la sigue).
    followed: Option<PathBuf>,
    /// Carpeta que se muestra (puede ser otra si la persona navega dentro del panel).
    shown: Option<PathBuf>,
    listing: Option<Listing>,
    rx: Option<mpsc::Receiver<Listing>>,
    selected_file: Option<PathBuf>,
}

impl FolderPanelState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Quita del listado lo que ya se movio a Cuarentena (sin volver a leer el disco).
    pub fn forget_moved(&mut self, moved: &[PathBuf]) {
        if let Some(listing) = self.listing.as_mut() {
            listing.entries.retain(|e| !moved.contains(&e.path));
        }
        if self
            .selected_file
            .as_ref()
            .is_some_and(|p| moved.contains(p))
        {
            self.selected_file = None;
        }
    }

    fn open(&mut self, ctx: &egui::Context, root: &FolderNode, folder: PathBuf) {
        let sizes = known_child_sizes(root, &folder);
        let (tx, rx) = mpsc::channel();
        let target = folder.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("winopti-panel-carpeta".into())
            .spawn(move || {
                let _ = tx.send(read_listing(&target, &sizes));
                repaint.request_repaint();
            });
        self.shown = Some(folder);
        self.selected_file = None;
        self.rx = spawned.ok().map(|_| rx);
    }

    /// Dibuja el panel. `target` es la carpeta elegida en el treemap; `limit` la raiz analizada
    /// (no se sube por encima de ella).
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
        root: &FolderNode,
        target: &Path,
        preview: &mut FilePreviewState,
    ) -> Option<PanelRequest> {
        let mut request: Option<PanelRequest> = None;
        let ctx = ui.ctx().clone();
        if self.followed.as_deref() != Some(target) {
            self.followed = Some(target.to_path_buf());
            self.open(&ctx, root, target.to_path_buf());
            preview.set_path(&ctx, None);
        }
        if let Some(rx) = &self.rx {
            if let Ok(listing) = rx.try_recv() {
                self.listing = Some(listing);
                self.rx = None;
            }
        }
        let shown = self.shown.clone()?;

        let mut go_to: Option<PathBuf> = None;
        ui.horizontal(|ui| {
            let can_up = shown != root.path && shown.starts_with(&root.path);
            if trodai_button(ui, icons, pal, "Subir", None, ActionRole::Ghost, can_up).clicked() {
                go_to = shown.parent().map(Path::to_path_buf);
            }
            if icon_button(
                ui,
                icons,
                pal,
                IconId::Folder,
                "Ver en Explorador",
                ActionRole::Open,
                true,
            )
            .clicked()
            {
                let _ = reveal_in_explorer(self.selected_file.as_deref().unwrap_or(&shown));
            }
            if icon_button(
                ui,
                icons,
                pal,
                IconId::Copy,
                "Copiar ruta",
                ActionRole::Open,
                true,
            )
            .clicked()
            {
                let p = self.selected_file.as_deref().unwrap_or(&shown);
                ui.ctx().copy_text(p.display().to_string());
            }
            let name = shown
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| shown.display().to_string());
            ui.add(
                egui::Label::new(egui::RichText::new(name).strong().color(pal.text_primary))
                    .truncate(),
            )
            .on_hover_text(shown.display().to_string());
        });

        match (&self.listing, &self.rx) {
            (_, Some(_)) => {
                ui.label(egui::RichText::new("Leyendo la carpeta...").color(pal.text_muted));
            }
            (Some(listing), None) if listing.path == shown => {
                if let Some(err) = &listing.error {
                    ui.label(egui::RichText::new(err).color(pal.tag_warn));
                } else {
                    let more = if listing.truncated {
                        format!(" (se muestran los primeros {MAX_LISTED})")
                    } else {
                        String::new()
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "{} carpetas · {} archivos ({}){more}",
                            listing.dirs,
                            listing.files,
                            format_bytes(listing.files_bytes)
                        ))
                        .size(11.0)
                        .color(pal.text_muted),
                    );
                    let list_h = (ui.available_height() * 0.55).max(140.0);
                    egui::ScrollArea::vertical()
                        .id_salt("panel_carpeta")
                        .max_height(list_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if listing.entries.is_empty() {
                                ui.label(
                                    egui::RichText::new("Carpeta vacía.").color(pal.text_muted),
                                );
                            }
                            for e in &listing.entries {
                                let sel = self.selected_file.as_deref() == Some(e.path.as_path());
                                let resp = entry_row(ui, icons, pal, e, sel);
                                if resp.clicked() {
                                    if e.is_dir {
                                        go_to = Some(e.path.clone());
                                    } else {
                                        self.selected_file = Some(e.path.clone());
                                        preview.set_path(&ctx, Some(e.path.clone()));
                                    }
                                }
                                if resp.double_clicked() && !e.is_dir {
                                    let _ = reveal_in_explorer(&e.path);
                                }
                                resp.context_menu(|m| match entry_menu(m, e, &ctx, preview) {
                                    Some(MenuPick::Enter) => go_to = Some(e.path.clone()),
                                    Some(MenuPick::Preview) => {
                                        self.selected_file = Some(e.path.clone())
                                    }
                                    Some(MenuPick::Request(req)) => request = Some(req),
                                    None => {}
                                });
                            }
                        });
                }
            }
            _ => {}
        }
        // Supr con el mouse sobre el panel: el archivo elegido va a Cuarentena (como en las listas).
        if request.is_none()
            && ui.ui_contains_pointer()
            && ui.input(|i| i.key_pressed(egui::Key::Delete))
        {
            let cloud = self.listing.as_ref().is_some_and(|l| {
                l.entries
                    .iter()
                    .any(|e| Some(&e.path) == self.selected_file.as_ref() && e.cloud_only)
            });
            if let (Some(p), false) = (self.selected_file.clone(), cloud) {
                request = Some(PanelRequest::Quarantine(p));
            }
        }
        if let Some(dir) = go_to {
            self.open(&ctx, root, dir);
            preview.set_path(&ctx, None);
        }
        ui.add_space(6.0);
        preview.ui(ui, pal);
        request
    }
}

#[derive(Debug, Clone, PartialEq)]
enum MenuPick {
    Enter,
    Preview,
    Request(PanelRequest),
}

/// Menu de clic derecho de una fila: solo lo que aplica (regla del menu contextual, v0.6.5).
/// Lo solo-nube nunca ofrece nada que lo abra, lo lea o lo descargue.
fn entry_menu(
    m: &mut egui::Ui,
    e: &PanelEntry,
    ctx: &egui::Context,
    preview: &mut FilePreviewState,
) -> Option<MenuPick> {
    let mut pick = None;
    let item = |m: &mut egui::Ui, label: &str| {
        let hit = crate::widgets::button(m, label).clicked();
        if hit {
            m.close_menu();
        }
        hit
    };
    if e.is_dir {
        if item(m, "Ver su contenido") {
            pick = Some(MenuPick::Enter);
        }
    } else if !e.cloud_only {
        if item(m, "Vista previa") {
            preview.set_path(ctx, Some(e.path.clone()));
            pick = Some(MenuPick::Preview);
        }
        if item(m, "Abrir con su programa") {
            let _ = open_with_default_app(&e.path);
        }
    }
    if item(m, "Ver en Explorador") {
        let _ = reveal_in_explorer(&e.path);
    }
    if item(m, "Copiar ruta") {
        ctx.copy_text(e.path.display().to_string());
    }
    if e.is_dir {
        m.separator();
        if item(m, "Buscar duplicados aquí") {
            pick = Some(MenuPick::Request(PanelRequest::FindDuplicates(
                e.path.clone(),
            )));
        }
        if item(m, "Analizar esta carpeta en el mapa") {
            pick = Some(MenuPick::Request(PanelRequest::MapFolder(e.path.clone())));
        }
        if item(m, "Buscar residuos aquí") {
            pick = Some(MenuPick::Request(PanelRequest::FindResidues(
                e.path.clone(),
            )));
        }
    }
    if !e.cloud_only {
        m.separator();
        let lbl = if e.is_dir {
            "Mover carpeta a Cuarentena"
        } else {
            "Mover a Cuarentena"
        };
        if item(m, lbl) {
            pick = Some(MenuPick::Request(PanelRequest::Quarantine(e.path.clone())));
        }
    }
    pick
}

/// Una fila del panel: icono, nombre, tamano y fecha. Clic: carpeta = entrar, archivo = vista
/// previa; doble clic en archivo o clic derecho: Explorador.
fn entry_row(
    ui: &mut egui::Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    e: &PanelEntry,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 0.0, pal.bg_active);
    } else if hovered {
        painter.rect_filled(rect, 0.0, pal.bg_hover);
    }
    let icon = if e.is_dir {
        IconId::Folder
    } else {
        IconId::Eye
    };
    let tint = if e.is_dir {
        IconTint::Open
    } else {
        IconTint::Secondary
    };
    if let Some(tid) = icons.get(ui.ctx(), icon, tint, pal) {
        painter.image(
            tid,
            Rect::from_center_size(
                Pos2::new(rect.left() + 11.0, rect.center().y),
                Vec2::splat(13.0),
            ),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    let size_txt = e.size.map(format_bytes).unwrap_or_else(|| "—".to_string());
    let date_txt = e
        .modified
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default();
    let right_w = 170.0_f32.min(w * 0.45);
    let name_w = (w - 24.0 - right_w - 6.0).max(40.0);
    let name_col = if e.cloud_only {
        pal.text_muted
    } else {
        pal.text_primary
    };
    let mut name = e.name.clone();
    if e.cloud_only {
        name.push_str("  (solo en la nube)");
    }
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout(name, font, name_col, f32::INFINITY);
    let clipped = painter.with_clip_rect(Rect::from_min_size(
        Pos2::new(rect.left() + 24.0, rect.top()),
        Vec2::new(name_w, rect.height()),
    ));
    clipped.galley(
        Pos2::new(rect.left() + 24.0, rect.center().y - galley.size().y * 0.5),
        galley,
        name_col,
    );
    painter.text(
        Pos2::new(rect.right() - 82.0, rect.center().y),
        Align2::RIGHT_CENTER,
        size_txt,
        FontId::monospace(10.5),
        pal.text_secondary,
    );
    painter.text(
        Pos2::new(rect.right() - 4.0, rect.center().y),
        Align2::RIGHT_CENTER,
        date_txt,
        FontId::monospace(10.0),
        pal.text_muted,
    );
    let tip = if e.is_dir {
        format!(
            "{}\nClic: ver su contenido | Clic derecho: más opciones",
            e.path.display()
        )
    } else if e.cloud_only {
        format!(
            "{}\nSolo en la nube: no se abre ni se descarga. Clic derecho: más opciones",
            e.path.display()
        )
    } else {
        format!(
            "{}\nClic: vista previa | Doble clic: Explorador | Clic derecho: más opciones",
            e.path.display()
        )
    };
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_puts_folders_first_and_files_by_size() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("chico.txt"), b"a").unwrap();
        std::fs::write(dir.path().join("grande.bin"), vec![0u8; 4096]).unwrap();
        let mut sizes = HashMap::new();
        sizes.insert(dir.path().join("sub"), 77u64);
        let l = read_listing(dir.path(), &sizes);
        assert!(l.error.is_none());
        assert_eq!((l.dirs, l.files), (1, 2));
        let names: Vec<&str> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "grande.bin", "chico.txt"]);
        assert_eq!(l.entries[0].size, Some(77));
        assert_eq!(l.files_bytes, 4097);
    }

    #[test]
    fn listing_never_reads_network_paths() {
        let l = read_listing(Path::new(r"\\servidor\compartido"), &HashMap::new());
        assert!(l.error.is_some());
        assert!(l.entries.is_empty());
    }
}
