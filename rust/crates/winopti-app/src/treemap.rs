//! Mapa jerarquico (Treemap) interactivo TRODAI con algoritmo squarified (Bruls et al.).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use winopti_storage::tree_analyzer::FolderNode;
use winopti_win32::reveal_in_explorer;

use crate::folder_panel::PanelRequest;
use crate::help::WithHelp;
use crate::theme::TrodaiPalette;

const MAX_TILES: usize = 60;
const MIN_LABEL_W: f32 = 68.0;
const MIN_LABEL_H: f32 = 34.0;

pub const LEGEND_ITEMS: &[(&str, &str)] = &[
    ("Video", "Video"),
    ("Modelos IA / Binarios", "IA / Binarios"),
    ("Documentos", "Documentos"),
    ("Archivos Comprimidos", "Comprimidos"),
    ("Imágenes", "Imágenes"),
    ("Otros", "Otros / Mixto"),
];

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn hex(h: &str, alpha: u8) -> Color32 {
    let raw = h.trim_start_matches('#');
    if raw.len() == 6 {
        let r = u8::from_str_radix(&raw[0..2], 16).unwrap_or(30);
        let g = u8::from_str_radix(&raw[2..4], 16).unwrap_or(40);
        let b = u8::from_str_radix(&raw[4..6], 16).unwrap_or(60);
        Color32::from_rgba_unmultiplied(r, g, b, alpha)
    } else {
        Color32::from_rgba_unmultiplied(30, 40, 60, alpha)
    }
}

pub fn treemap_category_colors(category: &str, is_dark: bool) -> (Color32, Color32) {
    let (fd, bd, fl, bl) = match category {
        "Video" => ("#15375C", "#0EA5E9", "#BFDBFE", "#2563EB"),
        "Modelos IA / Binarios" => ("#232959", "#6366F1", "#C7D2FE", "#4F46E5"),
        "Documentos" => ("#123E38", "#10B981", "#A7F3D0", "#059669"),
        "Datos y Código" => ("#16403B", "#14B8A6", "#99F6E4", "#0D9488"),
        "Archivos Comprimidos" => ("#453013", "#F59E0B", "#FDE68A", "#D97706"),
        "Instaladores y Ejecutables" => ("#462A16", "#FB923C", "#FED7AA", "#EA580C"),
        "Imágenes" => ("#47212C", "#F43F5E", "#FECDD3", "#E11D48"),
        "Audio" => ("#3C234B", "#A855F7", "#E9D5FF", "#9333EA"),
        "Correo (Outlook)" => ("#1E3A5F", "#38BDF8", "#BAE6FD", "#0284C7"),
        "Máquinas virtuales" => ("#3A2449", "#8B5CF6", "#DDD6FE", "#7C3AED"),
        "Registros y temporales" => ("#333845", "#94A3B8", "#E2E8F0", "#64748B"),
        _ => ("#17233E", "#3B82F6", "#CBD5E1", "#475569"),
    };
    if is_dark {
        (hex(fd, 242), hex(bd, 210))
    } else {
        (hex(fl, 242), hex(bl, 210))
    }
}

#[derive(Clone)]
struct TileEntry {
    name: String,
    path: PathBuf,
    size: u64,
    category: String,
    node_idx: Option<usize>,
}

pub fn squarify(sizes: &[f64], rect: Rect) -> Vec<Rect> {
    let mut out = vec![Rect::NOTHING; sizes.len()];
    let total: f64 = sizes.iter().copied().filter(|&s| s > 0.0).sum();
    if total <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return out;
    }
    let scale = (rect.width() as f64) * (rect.height() as f64) / total;
    let areas: Vec<f64> = sizes.iter().map(|s| s.max(0.0) * scale).collect();
    let mut x = rect.left() as f64;
    let mut y = rect.top() as f64;
    let mut w = rect.width() as f64;
    let mut h = rect.height() as f64;

    let worst = |row: &[f64], side: f64| -> f64 {
        let s: f64 = row.iter().sum();
        if s <= 0.0 || side <= 0.0 {
            return f64::INFINITY;
        }
        let mut mx = 0.0_f64;
        for &r in row {
            if r > 0.0 {
                let a = (side * side * r) / (s * s);
                let b = (s * s) / (side * side * r);
                mx = mx.max(a.max(b));
            }
        }
        mx
    };

    let mut i = 0usize;
    let n = areas.len();
    while i < n {
        if areas[i] <= 0.0 {
            i += 1;
            continue;
        }
        let side = w.min(h);
        let mut row = vec![areas[i]];
        let mut j = i + 1;
        while j < n && areas[j] > 0.0 {
            let mut next = row.clone();
            next.push(areas[j]);
            if worst(&next, side) <= worst(&row, side) {
                row = next;
                j += 1;
            } else {
                break;
            }
        }
        let s: f64 = row.iter().sum();
        if w >= h {
            let col_w = if h > 0.0 { s / h } else { 0.0 };
            let mut yy = y;
            for (offset, &a) in row.iter().enumerate() {
                let hh = if col_w > 0.0 { a / col_w } else { 0.0 };
                out[i + offset] = Rect::from_min_size(
                    Pos2::new(x as f32, yy as f32),
                    Vec2::new(col_w as f32, hh as f32),
                );
                yy += hh;
            }
            x += col_w;
            w = (w - col_w).max(0.0);
        } else {
            let row_h = if w > 0.0 { s / w } else { 0.0 };
            let mut xx = x;
            for (offset, &a) in row.iter().enumerate() {
                let ww = if row_h > 0.0 { a / row_h } else { 0.0 };
                out[i + offset] = Rect::from_min_size(
                    Pos2::new(xx as f32, y as f32),
                    Vec2::new(ww as f32, row_h as f32),
                );
                xx += ww;
            }
            y += row_h;
            h = (h - row_h).max(0.0);
        }
        i = j;
    }
    out
}

#[derive(Default)]
pub struct TreemapState {
    pub breadcrumbs: Vec<usize>,
    /// Carpeta del bloque elegido (clic en una carpeta sin subcarpetas): el panel lateral
    /// muestra su contenido.
    pub selected: Option<PathBuf>,
    /// Bloque sobre el que se abrio el menu de clic derecho.
    menu_target: Option<MenuTarget>,
    /// Momento del ultimo clic que entro a una carpeta: evita que un doble clic baje dos niveles.
    last_enter: Option<Instant>,
}

#[derive(Clone)]
struct MenuTarget {
    path: PathBuf,
    /// Hijo del nodo actual al que se puede entrar (tiene subcarpetas).
    enter_idx: Option<usize>,
    /// Bloque "Archivos sueltos": su ruta es la carpeta actual, solo admite ver y copiar.
    loose: bool,
}

impl TreemapState {
    pub fn reset(&mut self) {
        self.breadcrumbs.clear();
        self.selected = None;
        self.menu_target = None;
    }

    pub fn current_node<'a>(&self, root: &'a FolderNode) -> &'a FolderNode {
        let mut cur = root;
        for &idx in &self.breadcrumbs {
            if let Some(child) = cur.children.get(idx) {
                cur = child;
            } else {
                break;
            }
        }
        cur
    }

    pub fn stack_nodes<'a>(&self, root: &'a FolderNode) -> Vec<&'a FolderNode> {
        let mut nodes = vec![root];
        let mut cur = root;
        for &idx in &self.breadcrumbs {
            if let Some(child) = cur.children.get(idx) {
                nodes.push(child);
                cur = child;
            } else {
                break;
            }
        }
        nodes
    }

    /// Dibuja el mapa. Clic en carpeta = bajar un nivel; clic derecho = menu de acciones, que
    /// devuelve lo que Almacenamiento debe hacer (mismas acciones del panel lateral).
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        root: &FolderNode,
        pal: &TrodaiPalette,
    ) -> Option<PanelRequest> {
        // Barra de navegacion / breadcrumbs
        let stack = self.stack_nodes(root);
        let mut jump_to: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            let can_up = !self.breadcrumbs.is_empty();
            if ui
                .add_enabled(can_up, egui::Button::new("Subir"))
                .help("Subir")
                .clicked()
            {
                self.breadcrumbs.pop();
                self.selected = None;
                self.menu_target = None;
            }
            for (depth, node) in stack.iter().enumerate() {
                if depth > 0 {
                    ui.label(egui::RichText::new("/").color(pal.text_muted));
                }
                let is_cur = depth + 1 == stack.len();
                let txt = egui::RichText::new(&node.name).size(11.5).color(if is_cur {
                    pal.text_primary
                } else {
                    pal.text_secondary
                });
                if ui
                    .add(egui::Button::new(txt).fill(if is_cur {
                        pal.bg_active
                    } else {
                        Color32::TRANSPARENT
                    }))
                    .help("Volver a esta carpeta")
                    .clicked()
                    && !is_cur
                {
                    jump_to = Some(depth);
                }
            }
        });
        if let Some(d) = jump_to {
            self.breadcrumbs.truncate(d);
            self.selected = None;
            self.menu_target = None;
        }

        // Leyenda compacta
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for &(cat, lbl) in LEGEND_ITEMS {
                let (fill, bd) = treemap_category_colors(cat, pal.is_dark);
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().rect_filled(dot, 0.0, fill);
                ui.painter().rect_stroke(dot, 0.0, Stroke::new(1.0_f32, bd));
                ui.label(
                    egui::RichText::new(lbl)
                        .size(10.5)
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
            }
        });
        ui.add_space(4.0);

        let cur = self.current_node(root);
        let avail = ui.available_size();
        let map_h = avail.y.max(260.0);
        let (canvas, mut response) =
            ui.allocate_exact_size(Vec2::new(avail.x.max(240.0), map_h), Sense::click());
        let painter = ui.painter_at(canvas);
        let bg = if pal.is_dark {
            Color32::from_rgb(10, 15, 29)
        } else {
            Color32::from_rgb(238, 242, 247)
        };
        painter.rect_filled(canvas, 0.0, bg);
        painter.rect_stroke(canvas, 0.0, Stroke::new(1.0_f32, pal.border_hairline));

        let children_sum: u64 = cur.children.iter().map(|c| c.size_bytes).sum();
        let loose_bytes = cur.size_bytes.saturating_sub(children_sum);
        let mut entries: Vec<TileEntry> = cur
            .children
            .iter()
            .enumerate()
            .take(MAX_TILES)
            .map(|(i, c)| TileEntry {
                name: c.name.clone(),
                path: c.path.clone(),
                size: c.size_bytes,
                category: c.dominant_category.clone(),
                node_idx: Some(i),
            })
            .collect();
        if loose_bytes > 0 {
            entries.push(TileEntry {
                name: "Archivos sueltos".to_string(),
                path: cur.path.clone(),
                size: loose_bytes,
                category: cur.dominant_category.clone(),
                node_idx: None,
            });
        }
        if entries.is_empty() {
            painter.text(
                canvas.center(),
                Align2::CENTER_CENTER,
                "Carpeta vacía o protegida.",
                FontId::proportional(12.0),
                pal.text_muted,
            );
            return None;
        }

        let sizes: Vec<f64> = entries.iter().map(|e| e.size as f64).collect();
        let inner = canvas.shrink(3.0);
        let rects = squarify(&sizes, inner);
        let hover_pos = response.hover_pos();
        let mut hovered_info: Option<(usize, Rect)> = None;

        for (idx, (entry, r)) in entries.iter().zip(rects.iter()).enumerate() {
            let tile_r = r.shrink(1.5);
            if tile_r.width() <= 1.0 || tile_r.height() <= 1.0 {
                continue;
            }
            let (fill, bd) = treemap_category_colors(&entry.category, pal.is_dark);
            let is_hov = hover_pos.is_some_and(|p| tile_r.contains(p));
            let is_sel = self.selected.as_ref() == Some(&entry.path);
            painter.rect_filled(tile_r, 0.0, fill);
            painter.rect_stroke(
                tile_r,
                0.0,
                Stroke::new(
                    if is_hov { 2.0_f32 } else { 1.0_f32 },
                    if is_hov { pal.border_selected } else { bd },
                ),
            );
            if tile_r.width() >= MIN_LABEL_W && tile_r.height() >= MIN_LABEL_H {
                let text_rect = tile_r.shrink(4.0);
                let title =
                    truncate_chars(&entry.name, ((text_rect.width() / 7.2) as usize).max(6));
                let sz_txt = format_bytes(entry.size);
                painter.text(
                    Pos2::new(text_rect.left() + 2.0, text_rect.top() + 2.0),
                    Align2::LEFT_TOP,
                    title,
                    FontId::proportional(11.0),
                    pal.text_primary,
                );
                if text_rect.height() >= 34.0 {
                    painter.text(
                        Pos2::new(text_rect.left() + 2.0, text_rect.top() + 18.0),
                        Align2::LEFT_TOP,
                        sz_txt,
                        FontId::monospace(10.0),
                        pal.text_secondary,
                    );
                }
            }
            if is_sel {
                painter.rect_stroke(tile_r.shrink(1.0), 0.0, Stroke::new(2.0_f32, pal.accent));
            }
            if is_hov {
                hovered_info = Some((idx, tile_r));
            }
        }

        // Decision del propietario (1.0.1, revisada): clic en una carpeta baja de nivel (si no
        // tiene subcarpetas, el panel lateral muestra sus archivos); el Explorador y las demas
        // acciones van solo en el menu de clic derecho.
        let mut request: Option<PanelRequest> = None;
        let mut enter_child: Option<usize> = None;
        if let Some((idx, _)) = hovered_info {
            let entry = &entries[idx];
            let enter_idx = entry
                .node_idx
                .filter(|&i| cur.children.get(i).is_some_and(|c| !c.children.is_empty()));
            let recently_entered = self
                .last_enter
                .is_some_and(|t| t.elapsed() < Duration::from_millis(450));
            if response.clicked() && !recently_entered {
                if let Some(i) = enter_idx {
                    enter_child = Some(i);
                } else if entry.node_idx.is_some() {
                    self.selected = Some(entry.path.clone());
                } else {
                    // "Archivos sueltos": el panel vuelve a la carpeta actual.
                    self.selected = None;
                }
            }
            if response.secondary_clicked() {
                self.menu_target = Some(MenuTarget {
                    path: entry.path.clone(),
                    enter_idx,
                    loose: entry.node_idx.is_none(),
                });
            }
            let action_hint = if enter_idx.is_some() {
                "Clic: entrar | Clic derecho: más opciones"
            } else {
                "Clic: ver sus archivos al lado | Clic derecho: más opciones"
            };
            response = response.on_hover_text(format!(
                "{}
{} | {}
{}
{}",
                entry.name,
                format_bytes(entry.size),
                entry.category,
                entry.path.display(),
                action_hint
            ));
        }
        if let Some(target) = self.menu_target.clone() {
            let ctx = ui.ctx().clone();
            response.context_menu(|m| {
                let item = |m: &mut egui::Ui, label: &str| {
                    let hit = crate::widgets::button(m, label).clicked();
                    if hit {
                        m.close_menu();
                    }
                    hit
                };
                if let Some(i) = target.enter_idx {
                    if item(m, "Entrar") {
                        enter_child = Some(i);
                    }
                }
                if !target.loose && item(m, "Ver sus archivos al lado") {
                    self.selected = Some(target.path.clone());
                }
                if item(m, "Ver en Explorador") {
                    let _ = reveal_in_explorer(&target.path);
                }
                if item(m, "Copiar ruta") {
                    ctx.copy_text(target.path.display().to_string());
                }
                if !target.loose {
                    m.separator();
                    if item(m, "Buscar duplicados aquí") {
                        request = Some(PanelRequest::FindDuplicates(target.path.clone()));
                    }
                    if item(m, "Analizar esta carpeta en el mapa") {
                        request = Some(PanelRequest::MapFolder(target.path.clone()));
                    }
                    if item(m, "Buscar residuos aquí") {
                        request = Some(PanelRequest::FindResidues(target.path.clone()));
                    }
                    m.separator();
                    if item(m, "Mover carpeta a Cuarentena") {
                        request = Some(PanelRequest::Quarantine(target.path.clone()));
                    }
                }
            });
        }
        if let Some(i) = enter_child {
            self.breadcrumbs.push(i);
            self.selected = None;
            self.menu_target = None;
            self.last_enter = Some(Instant::now());
        }
        request
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else if max_chars <= 3 {
        s.chars().take(max_chars).collect()
    } else {
        let mut out: String = s.chars().take(max_chars - 3).collect();
        out.push_str("...");
        out
    }
}
