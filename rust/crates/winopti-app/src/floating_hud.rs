//! Widget flotante Mini-HUD en segundo plano: minigraficas en vivo de RAM, CPU, Disco/Red y alertas SRE.

use std::collections::VecDeque;

use egui::{
    Color32, CursorIcon, FontId, Painter, Pos2, Rect, Rounding, Sense, Shape, Stroke, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId,
};

use crate::icons::{IconAtlas, IconId, IconTint};
use crate::theme::TrodaiPalette;

const HUD_CAPACITY: usize = 40;

#[derive(Debug, Default, Clone)]
pub struct HudRingHistory {
    pub ram_pct: VecDeque<f32>,
    pub cpu_pct: VecDeque<f32>,
    pub disk_pct: VecDeque<f32>,
    pub net_mbps: VecDeque<f32>,
}

impl HudRingHistory {
    pub fn push_sample(&mut self, ram_pct: f32, cpu_pct: f32, disk_pct: f32, net_mbps: f32) {
        let push_bounded = |q: &mut VecDeque<f32>, v: f32, cap_100: bool| {
            let mut safe = if v.is_finite() { v.max(0.0) } else { 0.0 };
            if cap_100 {
                safe = safe.min(100.0);
            }
            if q.len() >= HUD_CAPACITY {
                q.pop_front();
            }
            q.push_back(safe);
        };
        push_bounded(&mut self.ram_pct, ram_pct, true);
        push_bounded(&mut self.cpu_pct, cpu_pct, true);
        push_bounded(&mut self.disk_pct, disk_pct, true);
        push_bounded(&mut self.net_mbps, net_mbps, false);
    }
}

#[derive(Debug, Clone)]
pub struct HudSnapshot {
    pub ram_pct: f32,
    pub ram_free_gb: f64,
    pub ram_threshold_gb: f64,
    pub cpu_pct: f32,
    pub cpu_temp_c: Option<f64>,
    pub disk_pct: f32,
    pub disk_free_gb: f64,
    pub net_mbps: f32,
    pub alert_label: Option<String>,
    pub alert_is_risk: bool,
    pub ram_low_alert: bool,
    pub focus_active: bool,
    pub cool_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudAction {
    None,
    RestoreMain,
    HideHud,
    TriggerAiBoost,
    QuitApp,
}

fn draw_mini_sparkline(
    painter: &Painter,
    rect: Rect,
    data: &VecDeque<f32>,
    color: Color32,
    max_val: f32,
    pal: &TrodaiPalette,
) {
    let track_bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 14);
    painter.rect_filled(rect, Rounding::ZERO, track_bg);
    painter.rect_stroke(
        rect,
        Rounding::ZERO,
        Stroke::new(1.0_f32, pal.border_hairline),
    );
    if data.is_empty() {
        return;
    }

    let inner = rect.shrink2(Vec2::new(2.0, 2.0));
    if inner.width() <= 4.0 || inner.height() <= 4.0 {
        return;
    }

    let peak = max_val.max(1.0);
    let n = data.len();
    let mut pts = Vec::with_capacity(n.max(2));
    if n == 1 {
        let v = (data[0] / peak).clamp(0.0, 1.0);
        let y = inner.bottom() - v * inner.height();
        pts.push(Pos2::new(inner.left(), y));
        pts.push(Pos2::new(inner.right(), y));
    } else {
        for (i, &val) in data.iter().enumerate() {
            let x = inner.left() + (i as f32 / (n - 1) as f32) * inner.width();
            let norm = (val / peak).clamp(0.0, 1.0);
            let y = inner.bottom() - norm * inner.height();
            pts.push(Pos2::new(x, y));
        }
    }

    let fill_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34);
    for w in pts.windows(2) {
        let p0 = w[0];
        let p1 = w[1];
        let b1 = Pos2::new(p1.x, inner.bottom());
        let b0 = Pos2::new(p0.x, inner.bottom());
        painter.add(Shape::convex_polygon(
            vec![p0, p1, b1, b0],
            fill_col,
            Stroke::NONE,
        ));
    }
    painter.add(Shape::line(pts.clone(), Stroke::new(1.3_f32, color)));
    if let Some(&last) = pts.last() {
        painter.circle_filled(last, 2.0, color);
    }
}

/// Tamano del widget compacto (1.0.1): cabe en una esquina sin tapar nada.
pub const HUD_W: f32 = 196.0;
pub const HUD_H: f32 = 58.0;
/// Alto extra cuando hay un aviso (una linea).
pub const HUD_FOOTER_H: f32 = 16.0;

/// Una columna compacta: "RAM 87%" arriba y la minigrafica debajo. El detalle va en la ayuda.
#[allow(clippy::too_many_arguments)]
fn draw_metric(
    ui: &mut egui::Ui,
    rect: Rect,
    pal: &TrodaiPalette,
    title: &str,
    value: &str,
    data: &VecDeque<f32>,
    color: Color32,
    tip: &str,
) {
    let painter = ui.painter_at(rect);
    painter.text(
        Pos2::new(rect.left(), rect.top() + 6.0),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::monospace(8.5),
        pal.text_muted,
    );
    painter.text(
        Pos2::new(rect.right(), rect.top() + 6.0),
        egui::Align2::RIGHT_CENTER,
        value,
        FontId::monospace(10.0),
        color,
    );
    let spark = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 13.0), rect.max);
    draw_mini_sparkline(&painter, spark, data, color, 100.0, pal);
    // Ayuda con el detalle; la zona no captura clics para no estorbar el arrastre.
    ui.interact(rect, ui.id().with(title), Sense::hover())
        .on_hover_text(tip);
}

/// Boton de icono de 16 px pintado a mano (el widget es muy pequeno para botones normales).
fn hud_icon_button(
    ui: &mut egui::Ui,
    icons: &mut IconAtlas,
    pal: &TrodaiPalette,
    rect: Rect,
    icon: IconId,
    tint: IconTint,
    tip: &str,
) -> egui::Response {
    let resp = ui
        .interact(rect, ui.id().with(tip), Sense::click())
        .on_hover_text(tip);
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::ZERO, pal.bg_hover);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if let Some(tid) = icons.get(ui.ctx(), icon, tint, pal) {
        ui.painter().image(
            tid,
            rect.shrink(3.0),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    resp
}

#[allow(clippy::too_many_arguments)]
pub fn draw_floating_hud(
    ctx: &egui::Context,
    hud_id: ViewportId,
    pal: &TrodaiPalette,
    icons: &mut IconAtlas,
    snap: &HudSnapshot,
    history: &HudRingHistory,
    initial_pos: Option<[f32; 2]>,
) -> (HudAction, Option<[f32; 2]>) {
    let show_footer =
        snap.alert_label.is_some() || snap.ram_low_alert || snap.focus_active || snap.cool_active;
    let hud_h = if show_footer {
        HUD_H + HUD_FOOTER_H
    } else {
        HUD_H
    };

    let mut builder = ViewportBuilder::default()
        .with_title("WinOptiAI HUD")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_inner_size([HUD_W, hud_h]);
    if let Some([x, y]) = initial_pos {
        builder = builder.with_position(Pos2::new(x, y));
    }

    let mut action = HudAction::None;
    let mut cur_pos: Option<[f32; 2]> = None;
    let logo_tid = icons.logo(ctx);

    ctx.show_viewport_immediate(hud_id, builder, |vctx, _class| {
        cur_pos = vctx.input(|i| i.viewport().outer_rect.map(|r| [r.min.x, r.min.y]));
        if vctx.input(|i| i.viewport().close_requested()) {
            action = HudAction::HideHud;
        }

        let warn = snap.alert_label.is_some() || snap.ram_low_alert;
        let status_col = if snap.alert_is_risk {
            pal.tag_risk
        } else if warn {
            pal.tag_warn
        } else {
            pal.tag_ok
        };
        let border_col = if snap.alert_is_risk || warn {
            status_col
        } else {
            pal.border_strong
        };
        let bg_fill = if pal.is_dark {
            Color32::from_rgba_unmultiplied(10, 15, 29, 240)
        } else {
            Color32::from_rgba_unmultiplied(248, 250, 252, 244)
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::TRANSPARENT))
            .show(vctx, |ui| {
                let outer = ui.max_rect();
                ui.painter().rect_filled(outer, Rounding::ZERO, bg_fill);
                ui.painter()
                    .rect_stroke(outer, Rounding::ZERO, Stroke::new(1.0_f32, border_col));
                ui.painter().rect_filled(
                    Rect::from_min_size(outer.min, Vec2::new(outer.width(), 2.0)),
                    Rounding::ZERO,
                    status_col,
                );

                // Fondo: arrastrar mueve el widget, doble clic abre la app y clic derecho da el
                // menu. Se registra primero para que los botones de encima tengan prioridad. El
                // arrastre empieza al mover el mouse (no al presionar) para no robar los clics.
                let bg_resp = ui.interact(
                    outer,
                    egui::Id::new("winopti_hud_drag_bg"),
                    Sense::click_and_drag(),
                );
                if bg_resp.hovered() {
                    vctx.set_cursor_icon(CursorIcon::Grab);
                }
                if bg_resp.drag_started_by(egui::PointerButton::Primary) {
                    vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if bg_resp.double_clicked() {
                    action = HudAction::RestoreMain;
                }
                // Sin ayuda general: taparia casi todo el widget (decision del propietario);
                // solo las minigraficas y los iconos muestran la suya.
                bg_resp.context_menu(|menu_ui| {
                    if crate::widgets::button(menu_ui, "Abrir WinOptiAI").clicked() {
                        action = HudAction::RestoreMain;
                        menu_ui.close_menu();
                    }
                    if crate::widgets::button(menu_ui, "Ocultar widget (solo reloj)").clicked() {
                        action = HudAction::HideHud;
                        menu_ui.close_menu();
                    }
                    menu_ui.separator();
                    if crate::widgets::button(menu_ui, "Salir de WinOptiAI").clicked() {
                        action = HudAction::QuitApp;
                        menu_ui.close_menu();
                    }
                });

                let inner = outer.shrink2(Vec2::new(7.0, 5.0));
                // Cabecera: logo, punto de estado y dos iconos (abrir y ocultar).
                let hdr_y = inner.top() + 8.0;
                let mut x = inner.left();
                if let Some(tid) = logo_tid {
                    ui.painter().image(
                        tid,
                        Rect::from_center_size(Pos2::new(x + 5.5, hdr_y), Vec2::splat(11.0)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    x += 15.0;
                }
                ui.painter()
                    .circle_filled(Pos2::new(x + 3.0, hdr_y), 3.0, status_col);
                let status_lbl = if snap.alert_is_risk {
                    "ALERTA"
                } else if warn {
                    "AVISO"
                } else {
                    "OK"
                };
                ui.painter().text(
                    Pos2::new(x + 10.0, hdr_y),
                    egui::Align2::LEFT_CENTER,
                    status_lbl,
                    FontId::monospace(8.5),
                    status_col,
                );
                let close_r = Rect::from_center_size(
                    Pos2::new(inner.right() - 8.0, hdr_y),
                    Vec2::splat(16.0),
                );
                let open_r = close_r.translate(Vec2::new(-18.0, 0.0));
                if hud_icon_button(
                    ui,
                    icons,
                    pal,
                    open_r,
                    IconId::Overview,
                    IconTint::Open,
                    "Abrir WinOptiAI",
                )
                .clicked()
                {
                    action = HudAction::RestoreMain;
                }
                if hud_icon_button(
                    ui,
                    icons,
                    pal,
                    close_r,
                    IconId::Close,
                    IconTint::Secondary,
                    "Ocultar el widget (vuelve desde el icono de la bandeja). Salir: clic derecho",
                )
                .clicked()
                {
                    action = HudAction::HideHud;
                }

                // 3 metricas en una fila.
                let ram_col = if snap.ram_low_alert {
                    pal.tag_risk
                } else {
                    pal.accent
                };
                let cpu_col = if snap.cpu_pct >= 80.0 {
                    pal.tag_warn
                } else {
                    pal.motion_blue
                };
                let disk_col = if snap.disk_pct >= 85.0 {
                    pal.tag_warn
                } else {
                    pal.tag_ok
                };
                let row_top = inner.top() + 18.0;
                let gap = 6.0;
                let col_w = (inner.width() - gap * 2.0) / 3.0;
                let col = |i: f32| {
                    Rect::from_min_size(
                        Pos2::new(inner.left() + i * (col_w + gap), row_top),
                        Vec2::new(col_w, 30.0),
                    )
                };
                let cpu_tip = match snap.cpu_temp_c {
                    Some(t) if t > 0.0 => format!("Procesador: {:.0} % | {t:.0} °C", snap.cpu_pct),
                    _ => format!("Procesador: {:.0} % de uso", snap.cpu_pct),
                };
                draw_metric(
                    ui,
                    col(0.0),
                    pal,
                    "RAM",
                    &format!("{:.0}%", snap.ram_pct),
                    &history.ram_pct,
                    ram_col,
                    &format!(
                        "Memoria en uso: {:.0} % | {:.1} GB libres",
                        snap.ram_pct, snap.ram_free_gb
                    ),
                );
                draw_metric(
                    ui,
                    col(1.0),
                    pal,
                    "CPU",
                    &format!("{:.0}%", snap.cpu_pct),
                    &history.cpu_pct,
                    cpu_col,
                    &cpu_tip,
                );
                draw_metric(
                    ui,
                    col(2.0),
                    pal,
                    "C:",
                    &format!("{:.0}%", snap.disk_pct),
                    &history.disk_pct,
                    disk_col,
                    &format!(
                        "Disco C: {:.0} % ocupado | {:.0} GB libres | Red {:.1} MB/s",
                        snap.disk_pct, snap.disk_free_gb, snap.net_mbps
                    ),
                );

                // Linea de aviso o modo activo.
                if show_footer {
                    let msg = if let Some(ref lbl) = snap.alert_label {
                        lbl.clone()
                    } else if snap.ram_low_alert {
                        format!(
                            "RAM libre baja ({:.1} / {:.1} GB)",
                            snap.ram_free_gb, snap.ram_threshold_gb
                        )
                    } else if snap.focus_active && snap.cool_active {
                        "Enfoque + Enfriar activos".to_string()
                    } else if snap.focus_active {
                        "Modo Enfoque activo".to_string()
                    } else {
                        "Modo Enfriar activo".to_string()
                    };
                    let line_y = inner.bottom() - 6.0;
                    let boost_r = Rect::from_center_size(
                        Pos2::new(inner.right() - 8.0, line_y),
                        Vec2::splat(16.0),
                    );
                    let text_w = if snap.ram_low_alert {
                        inner.width() - 22.0
                    } else {
                        inner.width()
                    };
                    let clip = Rect::from_min_size(
                        Pos2::new(inner.left(), line_y - 7.0),
                        Vec2::new(text_w, 14.0),
                    );
                    ui.painter_at(clip).text(
                        Pos2::new(inner.left(), line_y),
                        egui::Align2::LEFT_CENTER,
                        msg,
                        FontId::monospace(8.5),
                        status_col,
                    );
                    if snap.ram_low_alert
                        && hud_icon_button(
                            ui,
                            icons,
                            pal,
                            boost_r,
                            IconId::Power,
                            IconTint::Warn,
                            "AI Boost: libera memoria ahora",
                        )
                        .clicked()
                    {
                        action = HudAction::TriggerAiBoost;
                    }
                }
            });
    });

    (action, cur_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_history_caps_and_sanitizes() {
        let mut h = HudRingHistory::default();
        for i in 0..60 {
            h.push_sample(i as f32 * 2.0, f32::NAN, -5.0, 12.5);
        }
        assert_eq!(h.ram_pct.len(), HUD_CAPACITY);
        assert_eq!(h.cpu_pct.len(), HUD_CAPACITY);
        assert_eq!(h.disk_pct.len(), HUD_CAPACITY);
        assert!(h.ram_pct.iter().all(|&v| v.is_finite() && v <= 100.0));
        assert!(h.cpu_pct.iter().all(|&v| v == 0.0));
        assert!(h.disk_pct.iter().all(|&v| v == 0.0));
    }
}
