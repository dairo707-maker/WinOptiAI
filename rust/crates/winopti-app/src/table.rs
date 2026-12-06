//! Componente DataTable 0px estilo QTableWidget + QHeaderView para todas las vistas TRODAI.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use egui::{
    Align2, Color32, CursorIcon, FontId, Pos2, Rect, Rounding, Sense, Stroke, TextureId, Ui, Vec2,
};

use crate::theme::{TagTone, TrodaiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy)]
pub struct TableColumn {
    pub title: &'static str,
    pub default_width: f32,
    pub min_width: f32,
    pub align: CellAlign,
    pub sortable: bool,
}

impl TableColumn {
    pub const fn new(title: &'static str, default_width: f32, align: CellAlign) -> Self {
        Self {
            title,
            default_width,
            min_width: 48.0,
            align,
            sortable: true,
        }
    }

    pub const fn unsortable(mut self) -> Self {
        self.sortable = false;
        self
    }

    pub const fn min_width(mut self, min_w: f32) -> Self {
        self.min_width = min_w;
        self
    }
}

#[derive(Debug, Clone)]
pub struct TableCell {
    pub text: String,
    pub color: Option<Color32>,
    pub monospace: bool,
    pub bold: bool,
    pub badge: Option<TagTone>,
    pub icon: Option<TextureId>,
    pub trash_icon: Option<TextureId>,
    pub checkbox: Option<bool>,
    pub tooltip: Option<String>,
    pub sort_num: Option<f64>,
}

impl TableCell {
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            text: value.into(),
            color: None,
            monospace: false,
            bold: false,
            badge: None,
            icon: None,
            trash_icon: None,
            checkbox: None,
            tooltip: None,
            sort_num: None,
        }
    }

    pub fn mono(value: impl Into<String>) -> Self {
        Self {
            text: value.into(),
            color: None,
            monospace: true,
            bold: false,
            badge: None,
            icon: None,
            trash_icon: None,
            checkbox: None,
            tooltip: None,
            sort_num: None,
        }
    }

    pub fn badge(value: impl Into<String>, tone: TagTone) -> Self {
        Self {
            text: value.into(),
            color: None,
            monospace: true,
            bold: true,
            badge: Some(tone),
            icon: None,
            trash_icon: None,
            checkbox: None,
            tooltip: None,
            sort_num: None,
        }
    }

    pub fn checkbox(checked: bool, label: impl Into<String>) -> Self {
        Self {
            text: label.into(),
            color: None,
            monospace: false,
            bold: false,
            badge: None,
            icon: None,
            trash_icon: None,
            checkbox: Some(checked),
            tooltip: None,
            sort_num: None,
        }
    }

    pub fn with_color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn with_icon(mut self, icon: Option<TextureId>) -> Self {
        self.icon = icon;
        self
    }

    pub fn with_trash_icon(mut self, icon: Option<TextureId>) -> Self {
        self.trash_icon = icon;
        self
    }

    pub fn with_sort_num(mut self, val: f64) -> Self {
        self.sort_num = Some(val);
        self
    }

    pub fn with_tooltip(mut self, tip: impl Into<String>) -> Self {
        let s = tip.into();
        if !s.is_empty() {
            self.tooltip = Some(s);
        }
        self
    }
}

pub fn parse_display_sort_key(text: &str) -> Option<f64> {
    let raw = text.trim();
    if raw.is_empty() || matches!(raw, "-" | "--" | "N/D" | "n/d") {
        return None;
    }
    let low = raw.to_ascii_lowercase();
    let units: &[(&str, f64)] = &[
        ("gb/s", 1024.0),
        ("mb/s", 1.0),
        ("kb/s", 1.0 / 1024.0),
        ("b/s", 1.0 / (1024.0 * 1024.0)),
        ("tb", 1024.0 * 1024.0 * 1024.0 * 1024.0),
        ("gb", 1024.0 * 1024.0 * 1024.0),
        ("mb", 1024.0 * 1024.0),
        ("kb", 1024.0),
        ("ms", 1.0),
        ("°c", 1.0),
        ("°f", 1.0),
        (" c", 1.0),
        ("%", 1.0),
        (" d", 1.0),
        (" h", 1.0),
        (" s", 1.0),
        (" b", 1.0),
    ];
    for &(sfx, mult) in units {
        if let Some(num_part) = low.strip_suffix(sfx) {
            let cleaned = num_part.trim().replace(',', "");
            if let Ok(v) = cleaned.parse::<f64>() {
                if v.is_finite() {
                    return Some(v * mult);
                }
            }
            return None;
        }
    }
    if let Some(num_part) = low.strip_suffix('b') {
        let cleaned = num_part.trim().replace(',', "");
        if let Ok(v) = cleaned.parse::<f64>() {
            if v.is_finite() {
                return Some(v);
            }
        }
    }
    let cleaned = low.replace(',', "");
    if let Ok(v) = cleaned.parse::<f64>() {
        if v.is_finite() {
            return Some(v);
        }
    }
    None
}

pub struct TableRow {
    pub id: usize,
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone)]
pub struct DataTableState {
    pub sort_col: Option<usize>,
    pub sort_asc: bool,
    /// Fila principal (ultimo clic): la usan las acciones de una sola fila.
    pub selected_row: Option<usize>,
    /// Seleccion multiple (Ctrl, Mayus, Ctrl+A). Vacia = solo cuenta `selected_row`.
    pub selected_rows: BTreeSet<usize>,
    pub col_widths: Vec<f32>,
    /// Orden visible del ultimo dibujo (rangos con Mayus y orden de la seleccion).
    visible_order: Vec<usize>,
    /// La tabla recibio el ultimo clic: Ctrl+A y Supr son suyos.
    focused: bool,
}

impl Default for DataTableState {
    fn default() -> Self {
        Self {
            sort_col: None,
            sort_asc: true,
            selected_row: None,
            selected_rows: BTreeSet::new(),
            col_widths: Vec::new(),
            visible_order: Vec::new(),
            focused: false,
        }
    }
}

/// Anchos de columna guardados por tabla (`SREPolicyConfig.table_column_widths`, v0.6.2).
static SAVED_WIDTHS: Mutex<Option<HashMap<String, Vec<f32>>>> = Mutex::new(None);
static WIDTHS_DIRTY: AtomicBool = AtomicBool::new(false);

/// Carga los anchos guardados en la configuracion (al abrir la app).
pub fn load_saved_column_widths(saved: &HashMap<String, Vec<i32>>) {
    let map = saved
        .iter()
        .map(|(k, v)| (k.clone(), v.iter().map(|w| *w as f32).collect()))
        .collect();
    if let Ok(mut guard) = SAVED_WIDTHS.lock() {
        *guard = Some(map);
    }
}

/// Anchos cambiados desde la ultima llamada, listos para guardarse en la configuracion.
pub fn take_changed_column_widths() -> Option<HashMap<String, Vec<i32>>> {
    if !WIDTHS_DIRTY.swap(false, Ordering::SeqCst) {
        return None;
    }
    let guard = SAVED_WIDTHS.lock().ok()?;
    guard.as_ref().map(|m| {
        m.iter()
            .map(|(k, v)| (k.clone(), v.iter().map(|w| w.round() as i32).collect()))
            .collect()
    })
}

fn saved_widths_for(key: &str, cols: usize) -> Option<Vec<f32>> {
    let guard = SAVED_WIDTHS.lock().ok()?;
    guard
        .as_ref()?
        .get(key)
        .filter(|w| w.len() == cols && w.iter().all(|x| x.is_finite() && *x >= 36.0))
        .cloned()
}

fn remember_widths(key: &str, widths: &[f32]) {
    if let Ok(mut guard) = SAVED_WIDTHS.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(key.to_string(), widths.to_vec());
        WIDTHS_DIRTY.store(true, Ordering::SeqCst);
    }
}

/// Clave de un divisor redimensionable dentro de `table_column_widths` (se guarda como milesimas).
fn split_key(key: &str) -> String {
    format!("split:{key}")
}

/// Proporcion guardada del panel izquierdo de un divisor (0.15 a 0.85), si la hay.
pub fn saved_split(key: &str) -> Option<f32> {
    let guard = SAVED_WIDTHS.lock().ok()?;
    let v = guard.as_ref()?.get(&split_key(key))?;
    let permille = *v.first()?;
    (150.0..=850.0)
        .contains(&permille)
        .then_some(permille / 1000.0)
}

/// Guarda la proporcion de un divisor; se escribe en la configuracion con los anchos de columna.
pub fn remember_split(key: &str, ratio: f32) {
    let permille = (ratio.clamp(0.15, 0.85) * 1000.0).round();
    remember_widths(&split_key(key), &[permille]);
}

impl DataTableState {
    /// Tabla que arranca ordenada por una columna.
    pub fn sorted_by(col: usize, asc: bool) -> Self {
        Self {
            sort_col: Some(col),
            sort_asc: asc,
            ..Self::default()
        }
    }

    fn ensure_columns_for(&mut self, key: &str, cols: &[TableColumn]) {
        if self.col_widths.len() != cols.len() {
            self.col_widths = saved_widths_for(key, cols.len())
                .map(|saved| {
                    saved
                        .iter()
                        .zip(cols)
                        .map(|(w, c)| w.clamp(c.min_width.max(36.0), 960.0))
                        .collect()
                })
                .unwrap_or_else(|| cols.iter().map(|c| c.default_width).collect());
        }
    }

    /// `true` si la fila esta seleccionada (sola o dentro de una seleccion multiple).
    pub fn is_selected(&self, id: usize) -> bool {
        if self.selected_rows.is_empty() {
            self.selected_row == Some(id)
        } else {
            self.selected_rows.contains(&id)
        }
    }

    /// Cuantas filas hay seleccionadas.
    pub fn selection_len(&self) -> usize {
        if self.selected_rows.is_empty() {
            usize::from(self.selected_row.is_some())
        } else {
            self.selected_rows.len()
        }
    }

    /// Filas seleccionadas en el orden en que se ven.
    pub fn selected_ids(&self) -> Vec<usize> {
        if self.selected_rows.is_empty() {
            return self.selected_row.into_iter().collect();
        }
        let mut out: Vec<usize> = self
            .visible_order
            .iter()
            .copied()
            .filter(|id| self.selected_rows.contains(id))
            .collect();
        if out.len() < self.selected_rows.len() {
            let seen: HashSet<usize> = out.iter().copied().collect();
            out.extend(self.selected_rows.iter().filter(|id| !seen.contains(id)));
        }
        out
    }

    pub fn clear_selection(&mut self) {
        self.selected_row = None;
        self.selected_rows.clear();
    }

    /// Deja seleccionada solo esa fila (o ninguna).
    pub fn select_only(&mut self, id: Option<usize>) {
        self.selected_rows.clear();
        self.selected_row = id;
        if let Some(id) = id {
            self.selected_rows.insert(id);
        }
    }

    /// Clic sobre una fila: solo, con Ctrl (suma o quita) o con Mayus (rango desde la principal).
    pub fn apply_click(&mut self, id: usize, ctrl: bool, shift: bool) {
        if shift {
            let anchor = self.selected_row.unwrap_or(id);
            let pa = self.visible_order.iter().position(|&x| x == anchor);
            let pb = self.visible_order.iter().position(|&x| x == id);
            if let (Some(a), Some(b)) = (pa, pb) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                if !ctrl {
                    self.selected_rows.clear();
                }
                self.selected_rows
                    .extend(self.visible_order[lo..=hi].iter().copied());
                self.selected_row = Some(anchor);
                return;
            }
        }
        if ctrl {
            if self.selected_rows.is_empty() {
                if let Some(cur) = self.selected_row {
                    self.selected_rows.insert(cur);
                }
            }
            if self.selected_rows.remove(&id) {
                if self.selected_row == Some(id) {
                    self.selected_row = self
                        .visible_order
                        .iter()
                        .rev()
                        .copied()
                        .find(|x| self.selected_rows.contains(x))
                        .or_else(|| self.selected_rows.iter().next_back().copied());
                }
            } else {
                self.selected_rows.insert(id);
                self.selected_row = Some(id);
            }
            return;
        }
        self.select_only(Some(id));
    }

    /// Ctrl+A: todas las filas visibles.
    pub fn select_all_visible(&mut self) {
        self.selected_rows = self.visible_order.iter().copied().collect();
        if self
            .selected_row
            .is_none_or(|r| !self.selected_rows.contains(&r))
        {
            self.selected_row = self.visible_order.first().copied();
        }
    }

    /// Olvida las filas que ya no estan (otro analisis, filtro o elemento quitado): una accion
    /// nunca debe aplicarse a una fila que no se ve.
    fn retain_present(&mut self, present: &HashSet<usize>) {
        self.selected_rows.retain(|id| present.contains(id));
        if self.selected_row.is_some_and(|r| !present.contains(&r)) {
            self.selected_row = self
                .visible_order
                .iter()
                .copied()
                .find(|id| self.selected_rows.contains(id));
        }
    }

    pub fn toggle_sort(&mut self, col_idx: usize) {
        if self.sort_col == Some(col_idx) {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_col = Some(col_idx);
            self.sort_asc = true;
        }
    }

    pub fn resize_col(&mut self, col_idx: usize, delta_x: f32, min_width: f32) {
        if let Some(w) = self.col_widths.get_mut(col_idx) {
            *w = (*w + delta_x).clamp(min_width.max(36.0), 960.0);
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TableOutput {
    pub clicked_row: Option<usize>,
    pub double_clicked_row: Option<usize>,
    pub toggled_checkbox_row: Option<usize>,
    pub trash_clicked_row: Option<usize>,
    pub sort_changed: bool,
    /// Cambio la seleccion (clic, Ctrl, Mayus o Ctrl+A).
    pub selection_changed: bool,
    /// Supr con la tabla activa (p. ej. enviar la seleccion a Cuarentena).
    pub delete_pressed: bool,
}

/// Ancho que muestra completo el contenido de una columna (doble clic en su borde).
fn fit_column_width(ui: &Ui, col: &TableColumn, c_idx: usize, rows: &[TableRow]) -> f32 {
    let header_font = FontId::monospace(10.0);
    let mut best = ui.fonts(|f| {
        f.layout_no_wrap(format!("{} ^", col.title), header_font, Color32::WHITE)
            .size()
            .x
    }) + 18.0;
    for row in rows.iter().take(2_000) {
        let Some(cell) = row.cells.get(c_idx) else {
            continue;
        };
        let font = if cell.badge.is_some() {
            FontId::monospace(10.5)
        } else if cell.monospace {
            FontId::monospace(11.0)
        } else {
            FontId::proportional(12.0)
        };
        let mut w = ui.fonts(|f| {
            f.layout_no_wrap(cell.text.clone(), font, Color32::WHITE)
                .size()
                .x
        }) + 18.0;
        if cell.badge.is_some() {
            w += 10.0;
        }
        if cell.checkbox.is_some() {
            w += 22.0;
        }
        if cell.icon.is_some() {
            w += 22.0;
        }
        if cell.trash_icon.is_some() {
            w += 26.0;
        }
        best = best.max(w);
    }
    best.ceil().clamp(col.min_width.max(36.0), 960.0)
}

const HEADER_H: f32 = 28.0;
const ROW_H: f32 = 30.0;

fn compare_cells(a: Option<&TableCell>, b: Option<&TableCell>, asc: bool) -> std::cmp::Ordering {
    let ord = match (a, b) {
        (None, None) => return std::cmp::Ordering::Equal,
        (None, Some(_)) => return std::cmp::Ordering::Greater,
        (Some(_), None) => return std::cmp::Ordering::Less,
        (Some(ca), Some(cb)) => {
            let na = ca.sort_num.or_else(|| parse_display_sort_key(&ca.text));
            let nb = cb.sort_num.or_else(|| parse_display_sort_key(&cb.text));
            match (na, nb) {
                (Some(va), Some(vb)) => va.total_cmp(&vb),
                (Some(_), None) => return std::cmp::Ordering::Less,
                (None, Some(_)) => return std::cmp::Ordering::Greater,
                (None, None) => {
                    if let (Some(ba), Some(bb)) = (ca.checkbox, cb.checkbox) {
                        ba.cmp(&bb)
                    } else {
                        ca.text.to_lowercase().cmp(&cb.text.to_lowercase())
                    }
                }
            }
        }
    };
    if asc {
        ord
    } else {
        ord.reverse()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_data_table(
    ui: &mut Ui,
    id_salt: &str,
    pal: &TrodaiPalette,
    columns: &[TableColumn],
    rows: &[TableRow],
    state: &mut DataTableState,
    min_height: f32,
    max_height: Option<f32>,
    empty_text: &str,
    mut row_context_menu: impl FnMut(&mut Ui, usize, &[usize]),
) -> TableOutput {
    state.ensure_columns_for(id_salt, columns);
    let mut out = TableOutput::default();

    // Orden visible: la vista ya ordena por la columna activa; aqui se respeta ese criterio.
    let mut ordered: Vec<&TableRow> = rows.iter().collect();
    if let Some(sc) = state.sort_col {
        let asc = state.sort_asc;
        ordered.sort_by(|a, b| {
            compare_cells(a.cells.get(sc), b.cells.get(sc), asc).then_with(|| a.id.cmp(&b.id))
        });
    }
    state.visible_order = ordered.iter().map(|r| r.id).collect();
    let present: HashSet<usize> = state.visible_order.iter().copied().collect();
    let before = state.selection_len();
    state.retain_present(&present);
    if state.selection_len() != before {
        out.selection_changed = true;
    }

    // Teclado: Ctrl+A selecciona todo y Supr avisa a la vista, solo si la tabla esta activa
    // y ningun cuadro de texto esta escribiendo.
    if state.focused && !ui.ctx().wants_keyboard_input() {
        let (select_all, delete) = ui.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::Delete),
            )
        });
        if select_all && !state.visible_order.is_empty() {
            state.select_all_visible();
            out.selection_changed = true;
        }
        if delete && state.selection_len() > 0 {
            out.delete_pressed = true;
        }
    }
    let modifiers = ui.input(|i| i.modifiers);
    let ctrl_click = modifiers.command || modifiers.ctrl;

    // La ultima columna ocupa el espacio que sobre; si las columnas no caben, aparece la
    // barra horizontal.
    let avail_w = ui.available_width().max(260.0);
    let base_sum: f32 = state.col_widths.iter().sum();
    let mut render_widths = state.col_widths.clone();
    if base_sum < avail_w && !render_widths.is_empty() {
        if let Some(last) = render_widths.last_mut() {
            *last += avail_w - base_sum;
        }
    }
    let total_w: f32 = render_widths.iter().sum::<f32>().max(avail_w);
    let avail_h = (ui.available_height() - 2.0).max(88.0);
    let safe_min = min_height.min(avail_h);
    let target_h = match max_height {
        Some(mh) => mh.min(avail_h).max(safe_min),
        None => avail_h.max(safe_min),
    };

    let last_col = columns.len().saturating_sub(1);
    let frame_resp = egui::Frame::none()
        .fill(pal.bg_table)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .inner_margin(egui::Margin::ZERO)
        .rounding(Rounding::ZERO)
        .show(ui, |ui| {
            ui.set_min_height(target_h);
            ui.set_max_height(target_h);

            egui::ScrollArea::both()
                .id_salt(id_salt)
                .auto_shrink([false, false])
                .max_height(target_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Cabecera fija superior
                    let (hdr_rect, _) =
                        ui.allocate_exact_size(Vec2::new(total_w, HEADER_H), Sense::hover());
                    ui.painter()
                        .rect_filled(hdr_rect, Rounding::ZERO, pal.bg_header);
                    ui.painter().line_segment(
                        [
                            Pos2::new(hdr_rect.left(), hdr_rect.bottom() - 0.5),
                            Pos2::new(hdr_rect.right(), hdr_rect.bottom() - 0.5),
                        ],
                        Stroke::new(1.0_f32, pal.border_hairline),
                    );

                    let mut x = hdr_rect.left();
                    for (c_idx, col) in columns.iter().enumerate() {
                        let cw = render_widths
                            .get(c_idx)
                            .copied()
                            .unwrap_or(col.default_width);
                        let cell_rect = Rect::from_min_size(
                            Pos2::new(x, hdr_rect.top()),
                            Vec2::new(cw, HEADER_H),
                        );
                        let click_rect = Rect::from_min_max(
                            cell_rect.min,
                            Pos2::new(cell_rect.right() - 4.0, cell_rect.bottom()),
                        );
                        let hdr_resp = ui.interact(
                            click_rect,
                            ui.make_persistent_id((id_salt, "hdr", c_idx)),
                            if col.sortable {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        if hdr_resp.hovered() && col.sortable {
                            ui.painter()
                                .rect_filled(cell_rect, Rounding::ZERO, pal.bg_hover);
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if hdr_resp.clicked() && col.sortable {
                            state.toggle_sort(c_idx);
                            out.sort_changed = true;
                        }

                        // Arrastrar borde derecho para redimensionar columna
                        let grip_rect = Rect::from_min_max(
                            Pos2::new(cell_rect.right() - 4.0, cell_rect.top()),
                            Pos2::new(cell_rect.right() + 2.0, cell_rect.bottom()),
                        );
                        let grip_resp = ui
                            .interact(
                                grip_rect,
                                ui.make_persistent_id((id_salt, "grip", c_idx)),
                                Sense::click_and_drag(),
                            )
                            .on_hover_text(
                                "Arrastra para cambiar el ancho; doble clic lo ajusta al contenido",
                            );
                        if grip_resp.hovered() || grip_resp.dragged() {
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        }
                        if grip_resp.drag_started() && c_idx == last_col {
                            // La ultima columna se ve estirada: se parte del ancho que se ve.
                            if let Some(w) = state.col_widths.get_mut(c_idx) {
                                *w = w.max(cw);
                            }
                        }
                        if grip_resp.dragged() {
                            state.resize_col(c_idx, grip_resp.drag_delta().x, col.min_width);
                        }
                        if grip_resp.double_clicked() {
                            let fit = fit_column_width(ui, col, c_idx, rows);
                            if let Some(w) = state.col_widths.get_mut(c_idx) {
                                *w = fit;
                            }
                            remember_widths(id_salt, &state.col_widths);
                        } else if grip_resp.drag_stopped() {
                            remember_widths(id_salt, &state.col_widths);
                        }

                        let sort_arrow = if state.sort_col == Some(c_idx) {
                            if state.sort_asc {
                                " ^"
                            } else {
                                " v"
                            }
                        } else {
                            ""
                        };
                        let label = format!("{}{}", col.title, sort_arrow);
                        let text_pos = match col.align {
                            CellAlign::Left => {
                                Pos2::new(cell_rect.left() + 9.0, cell_rect.center().y)
                            }
                            CellAlign::Right => {
                                Pos2::new(cell_rect.right() - 9.0, cell_rect.center().y)
                            }
                            CellAlign::Center => cell_rect.center(),
                        };
                        let align2 = match col.align {
                            CellAlign::Left => Align2::LEFT_CENTER,
                            CellAlign::Right => Align2::RIGHT_CENTER,
                            CellAlign::Center => Align2::CENTER_CENTER,
                        };
                        ui.painter().with_clip_rect(cell_rect).text(
                            text_pos,
                            align2,
                            label,
                            FontId::monospace(10.0),
                            if state.sort_col == Some(c_idx) {
                                pal.text_primary
                            } else {
                                pal.text_secondary
                            },
                        );

                        // Separador vertical derecho
                        ui.painter().line_segment(
                            [
                                Pos2::new(cell_rect.right() - 0.5, cell_rect.top()),
                                Pos2::new(cell_rect.right() - 0.5, cell_rect.bottom()),
                            ],
                            Stroke::new(
                                1.0_f32,
                                if grip_resp.hovered() || grip_resp.dragged() {
                                    pal.border_selected
                                } else {
                                    pal.border_hairline
                                },
                            ),
                        );
                        x += cw;
                    }

                    if rows.is_empty() {
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            ui.add_space(14.0);
                            ui.label(
                                egui::RichText::new(empty_text)
                                    .size(12.0)
                                    .color(pal.text_muted),
                            );
                        });
                        return;
                    }

                    // Seleccion vigente para el menu contextual (se calcula una vez por cuadro).
                    let mut menu_selection: Vec<usize> = state.selected_ids();

                    // Filas zebra
                    for (vis_idx, row) in ordered.iter().enumerate() {
                        let (row_rect, row_resp) =
                            ui.allocate_exact_size(Vec2::new(total_w, ROW_H), Sense::click());
                        if !ui.is_rect_visible(row_rect) {
                            continue;
                        }
                        // Clic derecho fuera de la seleccion: pasa a ser la unica seleccionada.
                        if row_resp.secondary_clicked() && !state.is_selected(row.id) {
                            state.select_only(Some(row.id));
                            menu_selection = vec![row.id];
                            out.selection_changed = true;
                        }
                        let is_selected = state.is_selected(row.id);
                        let hovered = row_resp.hovered();

                        let row_bg = if is_selected {
                            pal.bg_active
                        } else if hovered {
                            pal.bg_hover
                        } else if vis_idx % 2 == 1 {
                            pal.bg_table_alt
                        } else {
                            pal.bg_table
                        };

                        ui.painter().rect_filled(row_rect, Rounding::ZERO, row_bg);
                        ui.painter().line_segment(
                            [
                                Pos2::new(row_rect.left(), row_rect.bottom() - 0.5),
                                Pos2::new(row_rect.right(), row_rect.bottom() - 0.5),
                            ],
                            Stroke::new(1.0_f32, pal.border_hairline),
                        );
                        if is_selected {
                            ui.painter().rect_stroke(
                                row_rect,
                                Rounding::ZERO,
                                Stroke::new(1.0_f32, pal.border_selected),
                            );
                        }

                        row_resp.context_menu(|ui| {
                            if menu_selection.contains(&row.id) {
                                row_context_menu(ui, row.id, &menu_selection);
                            } else {
                                row_context_menu(ui, row.id, std::slice::from_ref(&row.id));
                            }
                        });

                        let mut cx = row_rect.left();
                        let mut hovered_tip: Option<String> = None;
                        let mut child_clicked = false;

                        for (c_idx, col) in columns.iter().enumerate() {
                            let cw = render_widths
                                .get(c_idx)
                                .copied()
                                .unwrap_or(col.default_width);
                            let cell_rect = Rect::from_min_size(
                                Pos2::new(cx, row_rect.top()),
                                Vec2::new(cw, ROW_H),
                            );
                            if let Some(cell) = row.cells.get(c_idx) {
                                let cell_clipped = ui.painter().with_clip_rect(cell_rect);
                                let mut content_left = cell_rect.left() + 9.0;

                                // Checkbox opcional
                                if let Some(checked) = cell.checkbox {
                                    let box_rect = Rect::from_center_size(
                                        Pos2::new(content_left + 7.5, cell_rect.center().y),
                                        Vec2::splat(14.0),
                                    );
                                    let cb_resp = ui.interact(
                                        box_rect.expand(4.0),
                                        ui.make_persistent_id((id_salt, "cb", row.id, c_idx)),
                                        Sense::click(),
                                    );
                                    cell_clipped.rect_filled(
                                        box_rect,
                                        Rounding::ZERO,
                                        if checked { pal.bg_active } else { pal.bg_glass },
                                    );
                                    cell_clipped.rect_stroke(
                                        box_rect,
                                        Rounding::ZERO,
                                        Stroke::new(
                                            1.0_f32,
                                            if checked {
                                                pal.text_primary
                                            } else {
                                                pal.border_strong
                                            },
                                        ),
                                    );
                                    if checked {
                                        let c = box_rect.center();
                                        cell_clipped.line_segment(
                                            [
                                                Pos2::new(c.x - 3.5, c.y),
                                                Pos2::new(c.x - 1.0, c.y + 3.0),
                                            ],
                                            Stroke::new(1.5_f32, pal.tag_ok),
                                        );
                                        cell_clipped.line_segment(
                                            [
                                                Pos2::new(c.x - 1.0, c.y + 3.0),
                                                Pos2::new(c.x + 4.0, c.y - 3.0),
                                            ],
                                            Stroke::new(1.5_f32, pal.tag_ok),
                                        );
                                    }
                                    if cb_resp.clicked() {
                                        out.toggled_checkbox_row = Some(row.id);
                                        child_clicked = true;
                                    }
                                    content_left += 22.0;
                                }

                                // Icono opcional (16x16)
                                if let Some(tid) = cell.icon {
                                    let ico_rect = Rect::from_center_size(
                                        Pos2::new(content_left + 8.0, cell_rect.center().y),
                                        Vec2::splat(16.0),
                                    );
                                    cell_clipped.image(
                                        tid,
                                        ico_rect,
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    content_left += 22.0;
                                }

                                // Icono caneca inline al final de celda (opacidad 0.55 -> 1.0 en hover)
                                let trash_reserve = if cell.trash_icon.is_some() {
                                    26.0_f32
                                } else {
                                    0.0
                                };
                                if let Some(tid) = cell.trash_icon {
                                    let t_rect = Rect::from_center_size(
                                        Pos2::new(cell_rect.right() - 14.0, cell_rect.center().y),
                                        Vec2::splat(15.0),
                                    );
                                    let t_resp = ui.interact(
                                        t_rect.expand(3.0),
                                        ui.make_persistent_id((id_salt, "trash", row.id, c_idx)),
                                        Sense::click(),
                                    );
                                    let t_hover = t_resp.hovered();
                                    if t_hover {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    let tint = if t_hover {
                                        Color32::WHITE
                                    } else {
                                        Color32::from_white_alpha(140)
                                    };
                                    cell_clipped.image(
                                        tid,
                                        t_rect,
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        tint,
                                    );
                                    if t_resp.clicked() {
                                        out.trash_clicked_row = Some(row.id);
                                        child_clicked = true;
                                    }
                                    let _ = t_resp.on_hover_text("Enviar a Cuarentena reversible");
                                }

                                // Badge / Pill o texto normal/monospace
                                if let Some(tone) = cell.badge {
                                    let (bg, bd, fg) = tone.colors(pal);
                                    let txt_col = cell.color.unwrap_or(fg);
                                    let font = FontId::monospace(10.5);
                                    let galley = cell_clipped.layout_no_wrap(
                                        cell.text.clone(),
                                        font,
                                        txt_col,
                                    );
                                    let pad_w = 10.0;
                                    let b_w = (galley.size().x + pad_w).min((cw - 10.0).max(20.0));
                                    let b_h = 20.0;
                                    let center_x = match col.align {
                                        CellAlign::Left => content_left + b_w * 0.5,
                                        CellAlign::Right => cell_rect.right() - 9.0 - b_w * 0.5,
                                        CellAlign::Center => cell_rect.center().x,
                                    };
                                    let b_rect = Rect::from_center_size(
                                        Pos2::new(center_x, cell_rect.center().y),
                                        Vec2::new(b_w, b_h),
                                    );
                                    cell_clipped.rect_filled(b_rect, Rounding::ZERO, bg);
                                    cell_clipped.rect_stroke(
                                        b_rect,
                                        Rounding::ZERO,
                                        Stroke::new(1.0_f32, bd),
                                    );
                                    cell_clipped.galley(
                                        Pos2::new(
                                            b_rect.center().x - galley.size().x * 0.5,
                                            b_rect.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        txt_col,
                                    );
                                } else if !cell.text.is_empty() {
                                    let font = if cell.monospace {
                                        FontId::monospace(11.0)
                                    } else {
                                        FontId::proportional(12.0)
                                    };
                                    let txt_col = cell.color.unwrap_or(pal.text_primary);
                                    let avail_txt_w =
                                        (cell_rect.right() - 8.0 - trash_reserve - content_left)
                                            .max(16.0);
                                    let mut galley = cell_clipped.layout_no_wrap(
                                        cell.text.clone(),
                                        font.clone(),
                                        txt_col,
                                    );
                                    let truncated = galley.size().x > avail_txt_w;
                                    if truncated && cell.text.chars().count() > 4 {
                                        let mut clipped_str = String::new();
                                        for ch in cell.text.chars() {
                                            clipped_str.push(ch);
                                            let test_g = cell_clipped.layout_no_wrap(
                                                format!("{clipped_str}..."),
                                                font.clone(),
                                                txt_col,
                                            );
                                            if test_g.size().x > avail_txt_w {
                                                clipped_str.pop();
                                                break;
                                            }
                                        }
                                        clipped_str.push_str("...");
                                        galley =
                                            cell_clipped.layout_no_wrap(clipped_str, font, txt_col);
                                    }
                                    let text_pos = match col.align {
                                        CellAlign::Left => Pos2::new(
                                            content_left,
                                            cell_rect.center().y - galley.size().y * 0.5,
                                        ),
                                        CellAlign::Right => Pos2::new(
                                            (cell_rect.right() - 9.0 - galley.size().x)
                                                .max(content_left),
                                            cell_rect.center().y - galley.size().y * 0.5,
                                        ),
                                        CellAlign::Center => Pos2::new(
                                            cell_rect.center().x - galley.size().x * 0.5,
                                            cell_rect.center().y - galley.size().y * 0.5,
                                        ),
                                    };
                                    if cell.bold {
                                        cell_clipped.galley(
                                            Pos2::new(text_pos.x + 0.35, text_pos.y),
                                            galley.clone(),
                                            txt_col,
                                        );
                                    }
                                    cell_clipped.galley(text_pos, galley, txt_col);

                                    if hovered
                                        && ui.rect_contains_pointer(cell_rect)
                                        && (truncated || cell.tooltip.is_some())
                                    {
                                        hovered_tip = Some(
                                            cell.tooltip
                                                .clone()
                                                .unwrap_or_else(|| cell.text.clone()),
                                        );
                                    }
                                }
                            }

                            // Gridline vertical sutil
                            ui.painter().line_segment(
                                [
                                    Pos2::new(cell_rect.right() - 0.5, cell_rect.top()),
                                    Pos2::new(cell_rect.right() - 0.5, cell_rect.bottom()),
                                ],
                                Stroke::new(1.0_f32, pal.border_hairline),
                            );
                            cx += cw;
                        }

                        if !child_clicked {
                            if row_resp.clicked() {
                                state.apply_click(row.id, ctrl_click, modifiers.shift);
                                state.focused = true;
                                out.clicked_row = Some(row.id);
                                out.selection_changed = true;
                            } else if row_resp.secondary_clicked() {
                                state.focused = true;
                                out.clicked_row = Some(row.id);
                            }
                            if row_resp.double_clicked() {
                                state.select_only(Some(row.id));
                                out.double_clicked_row = Some(row.id);
                                out.selection_changed = true;
                            }
                        }

                        if let Some(tip) = hovered_tip {
                            let _ = row_resp.on_hover_text(tip);
                        }
                    }
                });
        });

    // Un clic fuera de la tabla le quita el foco (Ctrl+A y Supr dejan de ser suyos).
    let frame_rect = frame_resp.response.rect;
    let clicked_outside = ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !frame_rect.contains(p))
    });
    if clicked_outside {
        state.focused = false;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_toggle_and_column_resize_clamp() {
        let cols = [
            TableColumn::new("COL1", 100.0, CellAlign::Left),
            TableColumn::new("COL2", 140.0, CellAlign::Right).min_width(60.0),
        ];
        let mut st = DataTableState::default();
        st.ensure_columns_for("tabla_orden_prueba", &cols);
        assert_eq!(st.col_widths, vec![100.0, 140.0]);

        st.toggle_sort(1);
        assert_eq!(st.sort_col, Some(1));
        assert!(st.sort_asc);
        st.toggle_sort(1);
        assert!(!st.sort_asc);
        st.toggle_sort(0);
        assert_eq!(st.sort_col, Some(0));
        assert!(st.sort_asc);

        st.resize_col(1, -200.0, cols[1].min_width);
        assert_eq!(st.col_widths[1], 60.0);
    }

    #[test]
    fn multi_selection_with_ctrl_shift_and_select_all() {
        let mut st = DataTableState {
            visible_order: vec![10, 11, 12, 13, 14],
            ..Default::default()
        };
        st.apply_click(11, false, false);
        assert_eq!(st.selected_ids(), vec![11]);
        // Mayus: rango desde la principal.
        st.apply_click(13, false, true);
        assert_eq!(st.selected_ids(), vec![11, 12, 13]);
        assert_eq!(st.selected_row, Some(11));
        // Ctrl quita y suma filas sueltas.
        st.apply_click(12, true, false);
        assert_eq!(st.selected_ids(), vec![11, 13]);
        st.apply_click(14, true, false);
        assert_eq!(st.selected_ids(), vec![11, 13, 14]);
        assert_eq!(st.selected_row, Some(14));
        // Quitar la principal: pasa a otra seleccionada.
        st.apply_click(14, true, false);
        assert_eq!(st.selected_row, Some(13));
        // Ctrl+A.
        st.select_all_visible();
        assert_eq!(st.selection_len(), 5);
        // Filtro o nuevo analisis: lo que ya no se ve sale de la seleccion.
        st.retain_present(&[10, 12].into_iter().collect());
        assert_eq!(st.selected_ids(), vec![10, 12]);
        assert_eq!(st.selected_row, Some(10));
        // Clic simple: una sola fila.
        st.apply_click(12, false, false);
        assert_eq!(st.selected_ids(), vec![12]);
        st.clear_selection();
        assert_eq!(st.selection_len(), 0);
        // Seleccion fijada por la vista sin pasar por clics.
        st.select_only(Some(10));
        assert!(st.is_selected(10) && !st.is_selected(12));
        // Ctrl sobre una seleccion fijada sin clics conserva la anterior.
        st.selected_rows.clear();
        st.selected_row = Some(11);
        st.apply_click(13, true, false);
        assert_eq!(st.selected_ids(), vec![11, 13]);
    }

    #[test]
    fn saved_column_widths_are_restored_and_reported_once() {
        let cols = [
            TableColumn::new("A", 100.0, CellAlign::Left),
            TableColumn::new("B", 120.0, CellAlign::Left).min_width(80.0),
        ];
        let mut saved = HashMap::new();
        saved.insert("tabla_prueba".to_string(), vec![150, 40]);
        load_saved_column_widths(&saved);
        let mut st = DataTableState::default();
        st.ensure_columns_for("tabla_prueba", &cols);
        assert_eq!(st.col_widths, vec![150.0, 80.0]);
        // Si cambia la cantidad de columnas se usan los anchos de fabrica.
        let mut st2 = DataTableState::default();
        st2.ensure_columns_for("tabla_prueba", &cols[..1]);
        assert_eq!(st2.col_widths, vec![100.0]);

        remember_widths("tabla_prueba", &[160.0, 90.0]);
        let changed = take_changed_column_widths().expect("cambios");
        assert_eq!(changed["tabla_prueba"], vec![160, 90]);
        assert!(take_changed_column_widths().is_none());
    }

    #[test]
    fn sort_parses_sizes_rates_and_percentages() {
        let a = parse_display_sort_key("12 KB").expect("kb");
        let b = parse_display_sort_key("3.5 MB").expect("mb");
        let c = parse_display_sort_key("1.2 GB").expect("gb");
        assert!(a < b && b < c);

        assert!(parse_display_sort_key("9%").unwrap() < parse_display_sort_key("100%").unwrap());
        assert!(parse_display_sort_key("15 d").unwrap() < parse_display_sort_key("90 d").unwrap());
        assert!(
            parse_display_sort_key("512 KB/s").unwrap()
                < parse_display_sort_key("12.5 MB/s").unwrap()
        );
        assert!(parse_display_sort_key("--").is_none());
        assert!(parse_display_sort_key("1.2.3").is_none());

        let r_small = TableCell::mono("12 KB");
        let r_large = TableCell::mono("2.0 MB");
        let r_none = TableCell::mono("--");
        assert_eq!(
            compare_cells(Some(&r_small), Some(&r_large), true),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_cells(Some(&r_large), Some(&r_small), false),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_cells(Some(&r_small), Some(&r_none), false),
            std::cmp::Ordering::Less
        );
    }
}
