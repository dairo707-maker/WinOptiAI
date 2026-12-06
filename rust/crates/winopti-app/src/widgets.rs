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
    /// Analizar, escanear, buscar o revisar (azul).
    Analyze,
    /// Abrir, ver o mostrar en el Explorador (cian).
    Open,
    ModeTab {
        selected: bool,
    },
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
        ActionRole::Restore
        | ActionRole::Move
        | ActionRole::Risk
        | ActionRole::Analyze
        | ActionRole::Open => (11.0, 6.0, 11.5, true),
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
            ActionRole::Analyze => pal.analyze,
            ActionRole::Open => pal.open,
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

    // Botones flotantes sin borde (decision del propietario, v1.0.0): el principal va relleno y
    // el resto queda transparente hasta que pasa el mouse; el color del texto indica el efecto.
    let bg = if !enabled {
        match role {
            ActionRole::Primary => pal.bg_active,
            _ => Color32::TRANSPARENT,
        }
    } else {
        match role {
            ActionRole::Primary => {
                if hovered || down {
                    pal.primary_hover
                } else {
                    pal.primary_bg
                }
            }
            ActionRole::Ghost | ActionRole::ModeTab { selected: false } => {
                if down {
                    pal.bg_active
                } else if hovered {
                    pal.bg_hover
                } else {
                    Color32::TRANSPARENT
                }
            }
            ActionRole::GhostSelected | ActionRole::ModeTab { selected: true } => pal.bg_active,
            ActionRole::Restore => tinted(hovered, down, pal.tag_ok_bg, pal.restore_hover),
            ActionRole::Move => tinted(hovered, down, pal.tag_warn_bg, pal.move_hover),
            ActionRole::Risk => tinted(hovered, down, pal.tag_risk_bg, pal.risk_hover),
            ActionRole::Analyze => tinted(hovered, down, pal.analyze_bg, pal.analyze_hover),
            ActionRole::Open => tinted(hovered, down, pal.open_bg, pal.open_hover),
        }
    };

    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, Rounding::ZERO, bg);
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
                ActionRole::Analyze => IconTint::Analyze,
                ActionRole::Open => IconTint::Open,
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
    crate::help::attach(resp, label)
}

/// Dos columnas con un divisor que se arrastra (decision del propietario, 1.0.1): resultados a la
/// izquierda y detalle o vista previa a la derecha. Doble clic en el divisor vuelve a mitad y
/// mitad. La proporcion de cada `key` se recuerda en la configuracion.
pub fn resizable_columns<R>(
    ui: &mut Ui,
    pal: &TrodaiPalette,
    key: &str,
    add: impl FnOnce(&mut [Ui]) -> R,
) -> R {
    const HANDLE: f32 = 10.0;
    const MIN_SIDE: f32 = 240.0;
    let id = egui::Id::new(("split", key));
    let total_w = ui.available_width();
    let usable = (total_w - HANDLE).max(2.0);
    let min_r = (MIN_SIDE / usable).min(0.5);
    let mut ratio: f32 = ui
        .data(|d| d.get_temp(id))
        .unwrap_or_else(|| crate::table::saved_split(key).unwrap_or(0.5));
    ratio = ratio.clamp(min_r, 1.0 - min_r);
    let left_w = (usable * ratio).floor();
    let top_left = ui.cursor().min;
    let avail_h = ui.available_height();
    let layout = Layout::top_down_justified(Align::LEFT);
    let left_rect = Rect::from_min_size(top_left, Vec2::new(left_w, avail_h));
    let right_rect = Rect::from_min_size(
        Pos2::new(top_left.x + left_w + HANDLE, top_left.y),
        Vec2::new(usable - left_w, avail_h),
    );
    let mut cols = [
        ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(layout)),
        ui.new_child(egui::UiBuilder::new().max_rect(right_rect).layout(layout)),
    ];
    let result = add(&mut cols);
    let bottom = cols
        .iter()
        .map(|c| c.min_rect().bottom())
        .fold(top_left.y + 40.0, f32::max);
    let h = bottom - top_left.y;

    let handle_rect = Rect::from_min_size(
        Pos2::new(top_left.x + left_w, top_left.y),
        Vec2::new(HANDLE, h),
    );
    let resp = ui
        .interact(handle_rect, id.with("handle"), Sense::click_and_drag())
        .on_hover_text(
            "Arrastra para cambiar el ancho de la lista y del detalle. Doble clic: mitad y mitad.",
        );
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            ratio = ((p.x - top_left.x - HANDLE * 0.5) / usable).clamp(min_r, 1.0 - min_r);
        }
    }
    if resp.double_clicked() {
        ratio = 0.5_f32.clamp(min_r, 1.0 - min_r);
    }
    ui.data_mut(|d| d.insert_temp(id, ratio));
    if resp.drag_stopped() || resp.double_clicked() {
        crate::table::remember_split(key, ratio);
    }
    let line_col = if resp.dragged() {
        pal.accent
    } else if resp.hovered() {
        pal.border_selected
    } else {
        pal.border_hairline
    };
    let x = handle_rect.center().x;
    let painter = ui.painter();
    painter.line_segment(
        [
            Pos2::new(x, handle_rect.top()),
            Pos2::new(x, handle_rect.bottom()),
        ],
        Stroke::new(1.0_f32, line_col),
    );
    // Asa: tres marcas cortas a media altura (visible aunque el divisor sea fino).
    let mid = handle_rect.top() + (h * 0.5).min(160.0);
    for dy in [-6.0_f32, 0.0, 6.0] {
        painter.line_segment(
            [Pos2::new(x - 2.5, mid + dy), Pos2::new(x + 2.5, mid + dy)],
            Stroke::new(1.0_f32, line_col),
        );
    }
    ui.advance_cursor_after_rect(Rect::from_min_size(top_left, Vec2::new(total_w, h)));
    result
}

/// Boton solo con icono para acciones secundarias o repetidas (ver, abrir, Explorador, copiar,
/// actualizar lista; decision del propietario, 1.0.1). `help_label` es el texto que antes llevaba
/// el boton: da la ayuda al pasar el mouse (que hace y si se deshace).
pub fn icon_button(
    ui: &mut Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    icon: IconId,
    help_label: &str,
    role: ActionRole,
    enabled: bool,
) -> Response {
    let resp = trodai_button(ui, icons, pal, "", Some(icon), role, enabled);
    crate::help::attach(resp, help_label)
}

/// Fondo de los botones con efecto (restaurar, mover, riesgo): transparente en reposo, tono suave
/// al pasar el mouse y mas marcado al pulsar.
fn tinted(hovered: bool, down: bool, soft: Color32, strong: Color32) -> Color32 {
    if down {
        strong
    } else if hovered {
        soft
    } else {
        Color32::TRANSPARENT
    }
}

/// `ui.button(texto)` con la ayuda al pasar el mouse que corresponde a ese texto.
pub fn button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    let text = text.into();
    let label = text.text().to_string();
    crate::help::attach(ui.button(text), &label)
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
/// Barra de estado de cada vista. Si el resumen cuenta un error de la app, el cuadro se pone en
/// rojo, el error queda anotado en crash.log (una vez por sesion) y aparece «Reportar» a la
/// derecha; el texto pasa a otra linea en vez de quedar tapado. `place` es el nombre de la vista.
pub fn draw_summary_bar(
    ui: &mut Ui,
    pal: &TrodaiPalette,
    tone: TagTone,
    summary: &str,
    busy_label: Option<&str>,
    place: &str,
) {
    let error = busy_label
        .is_none()
        .then(|| crate::error_report::error_segment(summary))
        .flatten();
    if let Some(err) = error {
        crate::error_report::note_shown(place, err);
    }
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
                } else if let Some(err) = error {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        crate::error_report::report_button(ui, pal, place, err);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            draw_semaphore_dot(ui, TagTone::Risk, pal);
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(summary)
                                        .size(12.0)
                                        .color(pal.text_primary),
                                )
                                .wrap(),
                            );
                        });
                    });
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
    let card = egui::Frame::none()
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
    crate::help::attach(card.response, title);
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

/// Opcion "Animaciones de la app" de Configuracion (encendida por defecto).
static APP_ANIMATIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Enciende o apaga las animaciones propias de la app (ventana Configuracion).
pub fn set_app_animations(on: bool) {
    APP_ANIMATIONS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// La persona deja las animaciones encendidas en Configuracion.
pub fn app_animations() -> bool {
    APP_ANIMATIONS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Se puede animar: la opcion de la app esta encendida y "Mostrar animaciones en Windows"
/// tambien (esta se lee como mucho cada 2 s: las barras se pintan cada cuadro).
pub fn windows_animations_cached() -> bool {
    if !app_animations() {
        return false;
    }
    static CACHE: std::sync::Mutex<Option<(std::time::Instant, bool)>> =
        std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match *cache {
        Some((at, on)) if at.elapsed() < std::time::Duration::from_secs(2) => on,
        _ => {
            let on = winopti_win32::windows_animations_enabled();
            *cache = Some((std::time::Instant::now(), on));
            on
        }
    }
}

/// Tramo relleno de una barra de avance de ancho `w`, como (desde, hasta) en pixeles. Con
/// porcentaje real se llena hasta ese punto. Sin porcentaje, un tramo del 30 % recorre la barra
/// cada 1,6 s; con las animaciones de Windows apagadas queda quieto al centro.
pub fn progress_span(w: f32, pct: Option<u8>, time: f64, animate: bool) -> (f32, f32) {
    let w = w.max(0.0);
    match pct {
        Some(p) => (0.0, w * f32::from(p.min(100)) / 100.0),
        None => {
            let seg = (w * 0.3).max(12.0).min(w);
            if !animate {
                let x = (w - seg) / 2.0;
                return (x, x + seg);
            }
            let x = (time / 1.6).fract() as f32 * (w + seg) - seg;
            (x.max(0.0), (x + seg).min(w))
        }
    }
}

/// Tramo tenue que recorre la parte sin llenar cuando el porcentaje real lleva un rato quieto,
/// como (desde, hasta) en pixeles: un 30 % de lo que falta (minimo 12 px) cada 1,6 s. `None` sin
/// porcentaje (ya se ve el tramo animado normal), con la barra llena o si falta muy poco.
pub fn stalled_span(w: f32, pct: Option<u8>, time: f64) -> Option<(f32, f32)> {
    let p = pct?;
    let w = w.max(0.0);
    let start = w * f32::from(p.min(100)) / 100.0;
    let rest = w - start;
    if rest < 4.0 {
        return None;
    }
    let seg = (rest * 0.3).max(12.0).min(rest);
    let x = start + (time / 1.6).fract() as f32 * (rest + seg) - seg;
    let (a, b) = (x.max(start), (x + seg).min(w));
    (b > a).then_some((a, b))
}

/// Pinta una barra de avance en `rect`: pista opcional y tramo relleno (ver [`progress_span`]).
/// Con `stalled` (el porcentaje real no se mueve hace un rato) un tramo tenue recorre lo que
/// falta, para que una etapa larga no parezca congelada; con las animaciones de Windows apagadas
/// no se pinta (el texto de la etapa sigue cambiando).
pub fn paint_progress(
    painter: &egui::Painter,
    rect: Rect,
    pct: Option<u8>,
    stalled: bool,
    time: f64,
    track: Option<Color32>,
    fill: Color32,
) {
    if let Some(track) = track {
        painter.rect_filled(rect, Rounding::ZERO, track);
    }
    let part = |(a, b): (f32, f32)| {
        Rect::from_min_max(
            Pos2::new(rect.left() + a, rect.top()),
            Pos2::new(rect.left() + b, rect.bottom()),
        )
    };
    let animate = windows_animations_cached();
    let (a, b) = progress_span(rect.width(), pct, time, animate);
    if b > a {
        painter.rect_filled(part((a, b)), Rounding::ZERO, fill);
    }
    if stalled && animate {
        if let Some(seg) = stalled_span(rect.width(), pct, time) {
            painter.rect_filled(part(seg), Rounding::ZERO, fill.gamma_multiply(0.45));
        }
    }
}

/// Barra de avance de 4 px a todo el ancho disponible (Centro de avisos y listas de tareas).
pub fn task_progress_bar(
    ui: &mut Ui,
    pal: &TrodaiPalette,
    pct: Option<u8>,
    stalled: bool,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    let time = ui.input(|i| i.time);
    paint_progress(
        ui.painter(),
        rect,
        pct,
        stalled,
        time,
        Some(pal.bg_track),
        pal.accent,
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_bar_fills_to_the_real_percent() {
        assert_eq!(progress_span(200.0, Some(45), 0.0, true), (0.0, 90.0));
        assert_eq!(progress_span(200.0, Some(0), 3.0, true), (0.0, 0.0));
        // Un dato fuera de rango nunca se sale de la barra.
        assert_eq!(progress_span(200.0, Some(250), 0.0, true), (0.0, 200.0));
    }

    #[test]
    fn progress_bar_without_percent_moves_or_stays_centered() {
        // Sin animaciones: tramo quieto y centrado, igual en cualquier momento.
        let still = progress_span(200.0, None, 0.3, false);
        assert_eq!(still, (70.0, 130.0));
        assert_eq!(progress_span(200.0, None, 1.1, false), still);
        // Con animaciones: el tramo avanza con el tiempo y nunca se sale de la barra.
        let a = progress_span(200.0, None, 0.4, true);
        let b = progress_span(200.0, None, 0.8, true);
        assert!(b.0 > a.0, "{a:?} {b:?}");
        for i in 0..40 {
            let (x0, x1) = progress_span(200.0, None, f64::from(i) * 0.1, true);
            assert!((0.0..=200.0).contains(&x0) && (0.0..=200.0).contains(&x1) && x0 <= x1);
        }
    }

    #[test]
    fn stalled_bar_keeps_its_fill_and_moves_only_over_what_is_left() {
        // Sin porcentaje (ya hay tramo animado) o con la barra llena no hay tramo extra.
        assert_eq!(stalled_span(200.0, None, 0.5), None);
        assert_eq!(stalled_span(200.0, Some(100), 0.5), None);
        assert_eq!(stalled_span(200.0, Some(99), 0.5), None);
        // Con 18 % (caso real: indexando temporales) el tramo vive entre el relleno (36 px) y el
        // final, y avanza con el tiempo; el relleno real no cambia.
        let mut starts = Vec::new();
        for i in 0..32 {
            if let Some((a, b)) = stalled_span(200.0, Some(18), f64::from(i) * 0.05) {
                assert!(a >= 36.0 && b <= 200.0 && a < b, "{a} {b}");
                starts.push(a);
            }
        }
        assert!(starts.len() > 20, "{starts:?}");
        assert!(starts.windows(2).all(|w| w[1] >= w[0]), "{starts:?}");
        assert!(starts.last() > starts.first(), "{starts:?}");
        assert_eq!(progress_span(200.0, Some(18), 0.7, true), (0.0, 36.0));
    }
}
