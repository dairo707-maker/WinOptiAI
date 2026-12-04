//! Componentes reutilizables TRODAI 0px (cuadricula, botones por rol, cabeceras, guias y KPIs).

use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, Response, Rounding, Sense,
    Stroke, Ui, Vec2,
};

use crate::icons::{IconAtlas, IconId, IconTint};
use crate::theme::{draw_status_tag, TagTone, TrodaiPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionRole {
    Primary,
    Ghost,
    GhostSelected,
    Restore,
    Move,
    Risk,
    ModeTab { selected: bool },
}

/// Pedido de subir una ventana egui al frente cuando la persona la abre a proposito.
///
/// egui sube sola una ventana que aparece, pero en el cuadro del clic tambien sube la ventana
/// donde se hizo clic; si ambas lo piden a la vez, conserva el orden viejo (Novedades abierta
/// desde Acerca de quedaba detras). Tampoco sube una ventana que ya estaba abierta y tapada.
/// Por eso el pedido dura dos cuadros: en el segundo ya nadie compite.
#[derive(Debug, Default)]
pub struct RaiseRequest {
    frames: u8,
}

impl RaiseRequest {
    pub fn request(&mut self) {
        self.frames = 2;
    }

    #[cfg(test)]
    pub fn pending(&self) -> bool {
        self.frames > 0
    }

    /// Llamar justo antes de `.show()`, con el mismo id de `Window::id`.
    pub fn apply(&mut self, ctx: &egui::Context, window_id: egui::Id) {
        if self.frames > 0 {
            self.frames -= 1;
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window_id));
            ctx.request_repaint();
        }
    }
}

/// Dibuja el lienzo opaco TRODAI con brillo diagonal sutil y cuadricula arquitectonica cada 24 px.
pub fn draw_acrylic_notebook_backdrop(painter: &egui::Painter, rect: Rect, pal: &TrodaiPalette) {
    painter.rect_filled(rect, Rounding::ZERO, pal.bg_window);

    let glow_tl = if pal.is_dark {
        Color32::from_rgba_unmultiplied(14, 165, 233, 11)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 38)
    };
    let glow_br = if pal.is_dark {
        Color32::from_rgba_unmultiplied(59, 130, 246, 13)
    } else {
        Color32::from_rgba_unmultiplied(59, 130, 246, 11)
    };
    let mid = rect.center();
    painter.add(egui::Shape::convex_polygon(
        vec![
            rect.left_top(),
            Pos2::new(mid.x + 80.0, rect.top()),
            Pos2::new(rect.left(), mid.y + 80.0),
        ],
        glow_tl,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            rect.right_bottom(),
            Pos2::new(mid.x - 80.0, rect.bottom()),
            Pos2::new(rect.right(), mid.y - 80.0),
        ],
        glow_br,
        Stroke::NONE,
    ));

    let step = 24.0_f32;
    let line_col = Color32::from_rgba_unmultiplied(
        pal.grid_line.r(),
        pal.grid_line.g(),
        pal.grid_line.b(),
        if pal.is_dark { 190 } else { 205 },
    );
    let stroke = Stroke::new(1.0_f32, line_col);
    let mut x = rect.left() + step;
    while x < rect.right() {
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            stroke,
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            stroke,
        );
        y += step;
    }
}

/// Cuadro semaforo 8x8 0px identico a SemaphoreDot de Python.
pub fn draw_semaphore_dot(ui: &mut Ui, tone: TagTone, pal: &TrodaiPalette) {
    let col = match tone {
        TagTone::Neutral => pal.text_muted,
        TagTone::Ok => pal.tag_ok,
        TagTone::Warn => pal.tag_warn,
        TagTone::Risk => pal.tag_risk,
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::ZERO, col);
    ui.painter().rect_stroke(
        rect,
        Rounding::ZERO,
        Stroke::new(1.0_f32, pal.border_strong),
    );
}

/// Boton TRODAI 0px con icono SVG opcional y jerarquia semantica sin acentos cian en reposo.
#[allow(clippy::too_many_arguments)]
pub fn trodai_button(
    ui: &mut Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    label: &str,
    icon: Option<IconId>,
    role: ActionRole,
    enabled: bool,
) -> Response {
    let (pad_x, pad_y, font_size, bold) = match role {
        ActionRole::Primary => (14.0_f32, 7.0_f32, 12.0_f32, true),
        ActionRole::Restore | ActionRole::Move | ActionRole::Risk => (11.0, 6.0, 11.5, true),
        ActionRole::ModeTab { selected } => (12.0, 6.5, 12.0, selected),
        ActionRole::GhostSelected => (11.0, 6.0, 11.5, true),
        ActionRole::Ghost => (11.0, 6.0, 11.5, false),
    };

    let text_col = if !enabled {
        pal.text_muted
    } else {
        match role {
            ActionRole::Primary => pal.primary_fg,
            ActionRole::Restore => pal.tag_ok,
            ActionRole::Move => pal.tag_warn,
            ActionRole::Risk => pal.tag_risk,
            ActionRole::ModeTab { selected: false } => pal.text_secondary,
            _ => pal.text_primary,
        }
    };

    let font = FontId::proportional(font_size);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), text_col);
    let icon_sz = if icon.is_some() { 14.0_f32 } else { 0.0 };
    let icon_gap = if icon.is_some() && !label.is_empty() {
        6.0_f32
    } else {
        0.0
    };
    let w = (pad_x * 2.0 + icon_sz + icon_gap + galley.size().x).ceil();
    let h = (pad_y * 2.0 + galley.size().y.max(icon_sz))
        .ceil()
        .max(27.0);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();

    let (bg, bd_col, left_bar) = if !enabled {
        (Color32::TRANSPARENT, pal.border_hairline, None)
    } else {
        match role {
            ActionRole::Primary => (
                if hovered || down {
                    pal.primary_hover
                } else {
                    pal.primary_bg
                },
                Color32::TRANSPARENT,
                None,
            ),
            ActionRole::Ghost => (
                if down {
                    pal.bg_active
                } else if hovered {
                    pal.bg_hover
                } else {
                    pal.bg_glass
                },
                if hovered {
                    pal.border_strong
                } else {
                    pal.border_hairline
                },
                None,
            ),
            ActionRole::GhostSelected => (pal.bg_active, pal.border_selected, None),
            ActionRole::Restore => (
                if hovered {
                    pal.restore_hover
                } else {
                    pal.tag_ok_bg
                },
                pal.tag_ok_bd,
                Some(pal.tag_ok),
            ),
            ActionRole::Move => (
                if hovered {
                    pal.move_hover
                } else {
                    pal.tag_warn_bg
                },
                pal.tag_warn_bd,
                Some(pal.tag_warn),
            ),
            ActionRole::Risk => (
                if hovered {
                    pal.risk_hover
                } else {
                    pal.tag_risk_bg
                },
                pal.tag_risk_bd,
                Some(pal.tag_risk),
            ),
            ActionRole::ModeTab { selected } => (
                if selected {
                    pal.bg_active
                } else if hovered {
                    pal.bg_hover
                } else {
                    Color32::TRANSPARENT
                },
                if selected {
                    pal.border_hairline
                } else {
                    Color32::TRANSPARENT
                },
                None,
            ),
        }
    };

    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, Rounding::ZERO, bg);
    }
    if bd_col != Color32::TRANSPARENT {
        painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, bd_col));
    }
    if let Some(bar_col) = left_bar {
        let bar_rect = Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height()));
        painter.rect_filled(bar_rect, Rounding::ZERO, bar_col);
    }
    if let ActionRole::ModeTab { selected: true } = role {
        let bottom_y = rect.bottom() - 1.0;
        painter.line_segment(
            [
                Pos2::new(rect.left(), bottom_y),
                Pos2::new(rect.right(), bottom_y),
            ],
            Stroke::new(2.0_f32, pal.border_selected),
        );
    }

    let content_w = icon_sz + icon_gap + galley.size().x;
    let mut x_cursor = rect.center().x - content_w * 0.5;
    if let Some(ic) = icon {
        let tint = if !enabled {
            IconTint::Muted
        } else {
            match role {
                ActionRole::Primary => IconTint::Inverted,
                ActionRole::Restore => IconTint::Ok,
                ActionRole::Move => IconTint::Warn,
                ActionRole::Risk => IconTint::Risk,
                ActionRole::ModeTab { selected: false } => IconTint::Secondary,
                _ => IconTint::Primary,
            }
        };
        if let Some(tid) = icons.get(ui.ctx(), ic, tint, pal) {
            let icon_rect = Rect::from_center_size(
                Pos2::new(x_cursor + icon_sz * 0.5, rect.center().y),
                Vec2::splat(icon_sz),
            );
            painter.image(
                tid,
                icon_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        x_cursor += icon_sz + icon_gap;
    }

    let text_pos = Pos2::new(x_cursor, rect.center().y - galley.size().y * 0.5);
    if bold {
        painter.galley(text_pos, galley.clone(), text_col);
        painter.galley(Pos2::new(text_pos.x + 0.35, text_pos.y), galley, text_col);
    } else {
        painter.galley(text_pos, galley, text_col);
    }
    resp
}

/// Cabecera estandar de cada seccion: titulo 19px + subtitulo + accion(es) a la derecha.
/// Los botones se colocan primero y el texto usa solo el ancho que queda: con la ventana angosta
/// el subtitulo pasa a otra linea en vez de quedar tapado por los botones.
pub fn draw_view_header(
    ui: &mut Ui,
    pal: &TrodaiPalette,
    title: &str,
    subtitle: &str,
    right_actions: impl FnOnce(&mut Ui),
) {
    // Alto del titulo con una linea de subtitulo: los botones quedan centrados en ese bloque.
    let block_h = ui.fonts(|f| {
        f.row_height(&FontId::proportional(19.0)) + f.row_height(&FontId::proportional(12.0))
    }) + ui.spacing().item_spacing.y;
    ui.horizontal(|ui| {
        ui.set_min_height(block_h);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            right_actions(ui);
            ui.add_space(12.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(19.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(subtitle)
                            .size(12.0)
                            .color(pal.text_secondary),
                    )
                    .wrap(),
                );
            });
        });
    });
    ui.add_space(6.0);
}

/// Tira colapsable "GUIA | Que mejora esta vista" homologada a SectionBenefitStrip.
pub fn draw_guide_strip(
    ui: &mut Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    title: &str,
    bullets: &[&str],
    expanded: &mut bool,
) {
    egui::Frame::none()
        .fill(pal.bg_glass)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .rounding(Rounding::ZERO)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Alto del boton: etiqueta, titulo y boton quedan centrados en la misma linea.
                ui.set_min_height(27.0);
                draw_status_tag(ui, "GUÍA", TagTone::Neutral, pal);
                ui.add_space(4.0);
                // Primero el boton; el titulo usa el ancho que queda y pasa a otra linea si no cabe.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let toggle_lbl = if *expanded {
                        "Ocultar"
                    } else {
                        "Ver qué mejora"
                    };
                    if trodai_button(ui, icons, pal, toggle_lbl, None, ActionRole::Ghost, true)
                        .clicked()
                    {
                        *expanded = !*expanded;
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .size(12.0)
                                    .strong()
                                    .color(pal.text_primary),
                            )
                            .wrap(),
                        );
                    });
                });
            });
            if *expanded {
                ui.add_space(4.0);
                for line in bullets {
                    ui.label(
                        egui::RichText::new(format!("  - {line}"))
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                }
            }
        });
    ui.add_space(6.0);
}

/// Franja resumen encima de la tabla principal con SemaphoreDot o spinner en curso.
pub fn draw_summary_bar(
    ui: &mut Ui,
    pal: &TrodaiPalette,
    tone: TagTone,
    summary: &str,
    busy_label: Option<&str>,
) {
    egui::Frame::none()
        .fill(pal.bg_glass_elevated)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
        .rounding(Rounding::ZERO)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(busy) = busy_label {
                    ui.spinner();
                    ui.label(egui::RichText::new(busy).size(12.0).color(pal.text_primary));
                } else {
                    draw_semaphore_dot(ui, tone, pal);
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(summary)
                            .size(12.0)
                            .color(pal.text_secondary),
                    );
                }
            });
        });
    ui.add_space(6.0);
}

/// Tarjeta KPI compacta identica a SharpMetricCell (icono SVG + SemaphoreDot + badge + barra 3px).
#[allow(clippy::too_many_arguments)]
pub fn draw_kpi_card_v2(
    ui: &mut Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    icon: IconId,
    title: &str,
    value: &str,
    subtitle: &str,
    frac: f32,
    tag_text: &str,
    tone: TagTone,
) {
    egui::Frame::none()
        .fill(pal.bg_glass)
        .stroke(Stroke::new(1.0_f32, pal.border_hairline))
        .inner_margin(egui::Margin::same(10.0))
        .rounding(Rounding::ZERO)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Primero la etiqueta (derecha); el titulo usa el ancho que queda y pasa a otra
                // linea si la tarjeta es angosta, en vez de quedar debajo de la etiqueta.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    draw_status_tag(ui, tag_text, tone, pal);
                    ui.add_space(4.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if let Some(tid) = icons.get(ui.ctx(), icon, IconTint::Secondary, pal) {
                            ui.image((tid, Vec2::splat(13.0)));
                        }
                        draw_semaphore_dot(ui, tone, pal);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .font(FontId::monospace(10.5))
                                    .color(pal.text_secondary),
                            )
                            .wrap(),
                        );
                    });
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(value)
                    .font(FontId::monospace(15.0))
                    .color(pal.text_primary),
            );
            ui.label(
                egui::RichText::new(subtitle)
                    .size(11.0)
                    .color(pal.text_secondary),
            );
            ui.add_space(5.0);
            let (bar_rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
            ui.painter()
                .rect_filled(bar_rect, Rounding::ZERO, pal.bg_track);
            let fill_w = bar_rect.width() * frac.clamp(0.0, 1.0);
            let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
            ui.painter()
                .rect_filled(fill_rect, Rounding::ZERO, tone.colors(pal).2);
        });
}

/// Dibuja texto truncado centrado verticalmente si excede ancho.
#[allow(dead_code)]
pub fn paint_clipped_label(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    align: Align2,
) {
    let clipped = painter.with_clip_rect(rect);
    let pos = match align {
        Align2::LEFT_CENTER => Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::RIGHT_CENTER => Pos2::new(rect.right() - 8.0, rect.center().y),
        _ => rect.center(),
    };
    clipped.text(pos, align, text, font, color);
}
