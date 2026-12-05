//! Dibuja con egui las notas en Markdown (Novedades y actualizador) con formato de lectura:
//! titulos, listas con viñetas cuadradas, negritas, codigo, citas y enlaces web.
//! La negrita se simula con un segundo trazo desplazado medio pixel, porque la fuente
//! embebida (Space Grotesk variable) llega a egui en un solo peso.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Margin, Rect, RichText, Rounding, Sense,
    Stroke, TextWrapMode, Ui,
};
use winopti_core::markdown::{
    format_date_es, is_web_url, plain_text, version_heading, Block, ListMarker, Span,
};
use winopti_win32::open_uri_or_tool;

use crate::theme::TrodaiPalette;

const BODY_SIZE: f32 = 13.0;
const LIST_INDENT: f32 = 18.0;
const FAUX_BOLD_OFFSET: f32 = 0.6;

/// Dibuja una lista de bloques en el `ui` actual (normalmente dentro de un `ScrollArea`).
pub fn show_blocks(ui: &mut Ui, blocks: &[Block], pal: &TrodaiPalette) {
    let mut prev: Option<&Block> = None;
    for block in blocks {
        if let Some(p) = prev {
            ui.add_space(gap_before(p, block));
        }
        match block {
            Block::Heading { level, spans } => heading(ui, *level, spans, pal),
            Block::Paragraph(spans) => {
                paragraph(ui, spans, BODY_SIZE, pal.text_secondary, false, pal)
            }
            Block::ListItem {
                depth,
                marker,
                spans,
            } => list_item(ui, *depth, *marker, spans, pal),
            Block::Quote(inner) => quote(ui, inner, pal),
            Block::Code(code) => code_block(ui, code, pal),
            Block::Rule => hairline(ui, pal),
            Block::Table { header, rows } => table(ui, header, rows, pal),
        }
        prev = Some(block);
    }
}

fn gap_before(prev: &Block, next: &Block) -> f32 {
    match (prev, next) {
        (_, Block::Heading { level, .. }) if *level <= 2 => 18.0,
        (_, Block::Heading { .. }) => 12.0,
        (Block::Heading { .. }, _) => 6.0,
        (Block::ListItem { .. }, Block::ListItem { .. }) => 4.0,
        _ => 8.0,
    }
}

fn heading(ui: &mut Ui, level: u8, spans: &[Span], pal: &TrodaiPalette) {
    if level <= 2 {
        if let Some((version, date)) = version_heading(&plain_text(spans)) {
            ui.horizontal_wrapped(|ui| {
                bold_text(ui, &format!("Versión {version}"), 17.0, pal.text_primary);
                if !date.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format_date_es(&date))
                            .font(FontId::monospace(11.0))
                            .color(pal.text_muted),
                    );
                }
            });
            ui.add_space(4.0);
            hairline(ui, pal);
            return;
        }
    }
    let size = match level {
        1 => 20.0,
        2 => 17.0,
        3 => 14.5,
        _ => 13.5,
    };
    paragraph(ui, spans, size, pal.text_primary, true, pal);
    if level <= 2 {
        ui.add_space(4.0);
        hairline(ui, pal);
    }
}

fn bold_text(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    let (pos, galley, response) = egui::Label::new(RichText::new(text).size(size).color(color))
        .selectable(false)
        .layout_in_ui(ui);
    if ui.is_rect_visible(response.rect) {
        ui.painter().galley(pos, galley.clone(), color);
        ui.painter()
            .galley(pos + vec2(FAUX_BOLD_OFFSET, 0.0), galley, color);
    }
}

/// Parrafo que fluye: cada fragmento continua en la misma linea y salta solo al llenarla.
fn paragraph(
    ui: &mut Ui,
    spans: &[Span],
    size: f32,
    color: Color32,
    all_bold: bool,
    pal: &TrodaiPalette,
) {
    let row_h = ui.fonts(|f| f.row_height(&FontId::proportional(size)));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        ui.spacing_mut().interact_size.y = row_h;
        ui.horizontal_wrapped(|ui| {
            for span in spans {
                draw_span(ui, span, size, color, all_bold, pal);
            }
        });
    });
}

fn draw_span(
    ui: &mut Ui,
    span: &Span,
    size: f32,
    color: Color32,
    all_bold: bool,
    pal: &TrodaiPalette,
) {
    let web_link = span.link.as_deref().filter(|u| is_web_url(u));
    let bold = (span.bold || all_bold) && !span.code;
    let text_color = if web_link.is_some() {
        pal.accent
    } else if span.code || bold {
        pal.text_primary
    } else {
        color
    };
    let mut rich = if span.code {
        RichText::new(&span.text)
            .font(FontId::monospace((size - 1.5).max(10.0)))
            .background_color(pal.bg_table_alt)
    } else {
        RichText::new(&span.text).size(size)
    }
    .color(text_color);
    if span.italic {
        rich = rich.italics();
    }
    if web_link.is_some() {
        rich = rich.underline();
    }
    let mut label = egui::Label::new(rich).selectable(false);
    if web_link.is_some() {
        label = label.sense(Sense::click());
    }
    let (pos, galley, response) = label.layout_in_ui(ui);
    if ui.is_rect_visible(response.rect) {
        ui.painter().galley(pos, galley.clone(), text_color);
        if bold {
            ui.painter()
                .galley(pos + vec2(FAUX_BOLD_OFFSET, 0.0), galley, text_color);
        }
    }
    if let Some(url) = web_link {
        let response = response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(url);
        if response.clicked() {
            let _ = open_uri_or_tool(url.trim());
        }
    }
}

fn list_item(ui: &mut Ui, depth: usize, marker: ListMarker, spans: &[Span], pal: &TrodaiPalette) {
    let row_h = ui.fonts(|f| f.row_height(&FontId::proportional(BODY_SIZE)));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(4.0 + depth as f32 * LIST_INDENT);
        let marker_w = match marker {
            ListMarker::Bullet => 14.0,
            ListMarker::Number(n) if n >= 10 => 26.0,
            ListMarker::Number(_) => 20.0,
        };
        let (rect, _) = ui.allocate_exact_size(vec2(marker_w, row_h), Sense::hover());
        let painter = ui.painter();
        match marker {
            ListMarker::Bullet => {
                let square = Rect::from_center_size(
                    pos2(rect.left() + 3.0, rect.center().y),
                    vec2(4.0, 4.0),
                );
                if depth == 0 {
                    painter.rect_filled(square, Rounding::ZERO, pal.accent);
                } else {
                    painter.rect_stroke(
                        square,
                        Rounding::ZERO,
                        Stroke::new(1.0_f32, pal.text_muted),
                    );
                }
            }
            ListMarker::Number(n) => {
                painter.text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    format!("{n}."),
                    FontId::monospace(11.5),
                    pal.text_muted,
                );
            }
        }
        ui.vertical(|ui| {
            paragraph(ui, spans, BODY_SIZE, pal.text_secondary, false, pal);
        });
    });
}

fn quote(ui: &mut Ui, inner: &[Block], pal: &TrodaiPalette) {
    let response = egui::Frame::none()
        .fill(pal.bg_glass)
        .rounding(Rounding::ZERO)
        .inner_margin(Margin {
            left: 14.0,
            right: 10.0,
            top: 8.0,
            bottom: 8.0,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            show_blocks(ui, inner, pal);
        })
        .response;
    let bar = Rect::from_min_max(
        response.rect.left_top(),
        pos2(response.rect.left() + 2.0, response.rect.bottom()),
    );
    ui.painter().rect_filled(bar, Rounding::ZERO, pal.accent);
}

fn code_block(ui: &mut Ui, code: &str, pal: &TrodaiPalette) {
    egui::Frame::none()
        .fill(pal.bg_table)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .rounding(Rounding::ZERO)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(code)
                        .font(FontId::monospace(11.5))
                        .color(pal.text_primary),
                )
                .wrap_mode(TextWrapMode::Wrap),
            );
        });
}

fn hairline(ui: &mut Ui, pal: &TrodaiPalette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0_f32, pal.border_hairline),
    );
}

fn table(ui: &mut Ui, header: &[Vec<Span>], rows: &[Vec<Vec<Span>>], pal: &TrodaiPalette) {
    egui::Grid::new(ui.next_auto_id())
        .striped(true)
        .spacing(vec2(14.0, 6.0))
        .show(ui, |ui| {
            for cell in header {
                bold_text(ui, &plain_text(cell), BODY_SIZE, pal.text_primary);
            }
            ui.end_row();
            for row in rows {
                for cell in row {
                    ui.label(
                        RichText::new(plain_text(cell))
                            .size(BODY_SIZE)
                            .color(pal.text_secondary),
                    );
                }
                ui.end_row();
            }
        });
}
