//! Widget flotante Mini-HUD en segundo plano: minigraficas en vivo de RAM, CPU, Disco/Red y alertas SRE.

use std::collections::VecDeque;

use egui::{
    Color32, CursorIcon, FontId, Painter, Pos2, Rect, Rounding, Sense, Shape, Stroke, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId,
};

use crate::icons::IconAtlas;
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

struct MetricColSpec<'a> {
    title: &'a str,
    primary_val: &'a str,
    sub_val: &'a str,
    data: &'a VecDeque<f32>,
    color: Color32,
    max_val: f32,
}

fn draw_metric_col(ui: &mut egui::Ui, pal: &TrodaiPalette, spec: &MetricColSpec<'_>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(spec.title)
                    .font(FontId::monospace(9.0))
                    .color(pal.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(spec.primary_val)
                        .font(FontId::monospace(10.5))
                        .strong()
                        .color(spec.color),
                );
            });
        });
        let w = ui.available_width().max(48.0);
        let (sp_rect, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        draw_mini_sparkline(
            ui.painter(),
            sp_rect,
            spec.data,
            spec.color,
            spec.max_val,
            pal,
        );
        ui.label(
            egui::RichText::new(spec.sub_val)
                .font(FontId::monospace(8.8))
                .color(pal.text_secondary),
        );
    });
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
    let hud_h = if show_footer { 120.0 } else { 96.0 };

    let mut builder = ViewportBuilder::default()
        .with_title("WinOptiAI HUD")
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false)
        .with_resizable(false)
        .with_inner_size([292.0, hud_h]);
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

        let border_col = if snap.alert_is_risk {
            pal.tag_risk
        } else if snap.alert_label.is_some() || snap.ram_low_alert {
            pal.tag_warn
        } else {
            pal.border_strong
        };
        let status_col = if snap.alert_is_risk {
            pal.tag_risk
        } else if snap.alert_label.is_some() || snap.ram_low_alert {
            pal.tag_warn
        } else {
            pal.tag_ok
        };
        let bg_fill = if pal.is_dark {
            Color32::from_rgba_unmultiplied(10, 15, 29, 238)
        } else {
            Color32::from_rgba_unmultiplied(248, 250, 252, 242)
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

                // Se registra primero el area de arrastre/contexto para que los botones encima tengan prioridad.
                let bg_resp = ui.interact(
                    outer,
                    egui::Id::new("winopti_hud_drag_bg"),
                    Sense::click_and_drag(),
                );
                if bg_resp.hovered() {
                    vctx.set_cursor_icon(CursorIcon::Grab);
                    if vctx.input(|i| i.pointer.primary_pressed()) {
                        vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                }
                if bg_resp.drag_started_by(egui::PointerButton::Primary) {
                    vctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if bg_resp.double_clicked() {
                    action = HudAction::RestoreMain;
                }
                bg_resp.context_menu(|menu_ui| {
                    if menu_ui.button("Abrir WinOptiAI").clicked() {
                        action = HudAction::RestoreMain;
                        menu_ui.close_menu();
                    }
                    if menu_ui.button("Ocultar widget (solo reloj)").clicked() {
                        action = HudAction::HideHud;
                        menu_ui.close_menu();
                    }
                    menu_ui.separator();
                    if menu_ui.button("Salir de WinOptiAI").clicked() {
                        action = HudAction::QuitApp;
                        menu_ui.close_menu();
                    }
                });

                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.add_space(1.0);

                        // Cabecera con titulo de estado y 3 controles: Abrir, Ocultar (-), Salir (x)
                        ui.horizontal(|ui| {
                            let hdr_w = (ui.available_width() - 88.0).max(96.0);
                            let (hdr_rect, _) =
                                ui.allocate_exact_size(Vec2::new(hdr_w, 18.0), Sense::hover());

                            let mut x = hdr_rect.left();
                            if let Some(tid) = logo_tid {
                                let lrect = Rect::from_center_size(
                                    Pos2::new(x + 6.0, hdr_rect.center().y),
                                    Vec2::splat(12.0),
                                );
                                ui.painter().image(
                                    tid,
                                    lrect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                x += 16.0;
                            }
                            ui.painter().text(
                                Pos2::new(x, hdr_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                "WinOptiAI",
                                FontId::monospace(10.0),
                                pal.text_primary,
                            );
                            x += 64.0;
                            ui.painter().circle_filled(
                                Pos2::new(x, hdr_rect.center().y),
                                3.0,
                                status_col,
                            );
                            let status_lbl = if snap.alert_is_risk {
                                "ALERTA"
                            } else if snap.alert_label.is_some() || snap.ram_low_alert {
                                "AVISO"
                            } else {
                                "OK"
                            };
                            ui.painter().text(
                                Pos2::new(x + 7.0, hdr_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                status_lbl,
                                FontId::monospace(9.0),
                                status_col,
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    let quit_btn = egui::Button::new(
                                        egui::RichText::new("x")
                                            .font(FontId::monospace(9.5))
                                            .color(pal.tag_risk),
                                    )
                                    .min_size(Vec2::new(18.0, 16.0))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                    .rounding(Rounding::ZERO);
                                    if ui
                                        .add(quit_btn)
                                        .on_hover_text("Salir completamente de WinOptiAI")
                                        .clicked()
                                    {
                                        action = HudAction::QuitApp;
                                    }

                                    let hide_btn = egui::Button::new(
                                        egui::RichText::new("-")
                                            .font(FontId::monospace(9.5))
                                            .color(pal.text_secondary),
                                    )
                                    .min_size(Vec2::new(18.0, 16.0))
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                    .rounding(Rounding::ZERO);
                                    if ui
                                        .add(hide_btn)
                                        .on_hover_text("Ocultar widget (sigue en el reloj)")
                                        .clicked()
                                    {
                                        action = HudAction::HideHud;
                                    }

                                    let open_btn = egui::Button::new(
                                        egui::RichText::new("Abrir")
                                            .font(FontId::monospace(9.0))
                                            .color(pal.text_primary),
                                    )
                                    .min_size(Vec2::new(38.0, 16.0))
                                    .fill(pal.bg_glass)
                                    .stroke(Stroke::new(1.0_f32, pal.border_hairline))
                                    .rounding(Rounding::ZERO);
                                    if ui
                                        .add(open_btn)
                                        .on_hover_text("Restaurar ventana principal")
                                        .clicked()
                                    {
                                        action = HudAction::RestoreMain;
                                    }
                                },
                            );
                        });

                        // 3 minigraficas simetricas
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
                        let cpu_sub = match snap.cpu_temp_c {
                            Some(t) if t > 0.0 => format!("{t:.0} C"),
                            _ => format!("C:{:.0}G", snap.disk_free_gb),
                        };
                        ui.columns(3, |cols| {
                            draw_metric_col(
                                &mut cols[0],
                                pal,
                                &MetricColSpec {
                                    title: "RAM",
                                    primary_val: &format!("{:.0}%", snap.ram_pct),
                                    sub_val: &format!("{:.1}G lib.", snap.ram_free_gb),
                                    data: &history.ram_pct,
                                    color: ram_col,
                                    max_val: 100.0,
                                },
                            );
                            draw_metric_col(
                                &mut cols[1],
                                pal,
                                &MetricColSpec {
                                    title: "CPU",
                                    primary_val: &format!("{:.0}%", snap.cpu_pct),
                                    sub_val: &cpu_sub,
                                    data: &history.cpu_pct,
                                    color: cpu_col,
                                    max_val: 100.0,
                                },
                            );
                            draw_metric_col(
                                &mut cols[2],
                                pal,
                                &MetricColSpec {
                                    title: "DISCO",
                                    primary_val: &format!("{:.0}%", snap.disk_pct),
                                    sub_val: &format!("{:.1}M/s", snap.net_mbps),
                                    data: &history.disk_pct,
                                    color: disk_col,
                                    max_val: 100.0,
                                },
                            );
                        });

                        // Franja sutil de alertas y modos
                        if show_footer {
                            let msg = if let Some(ref lbl) = snap.alert_label {
                                lbl.clone()
                            } else if snap.ram_low_alert {
                                format!(
                                    "RAM libre bajo umbral ({:.1} / {:.1} GB)",
                                    snap.ram_free_gb, snap.ram_threshold_gb
                                )
                            } else if snap.focus_active && snap.cool_active {
                                "Enfoque + Enfriar activos".to_string()
                            } else if snap.focus_active {
                                "Modo Enfoque activo".to_string()
                            } else {
                                "Modo Enfriar activo".to_string()
                            };
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [
                                        ui.available_width()
                                            - if snap.ram_low_alert { 48.0 } else { 4.0 },
                                        16.0,
                                    ],
                                    egui::Label::new(
                                        egui::RichText::new(msg)
                                            .font(FontId::monospace(9.0))
                                            .color(status_col),
                                    )
                                    .truncate(),
                                );
                                if snap.ram_low_alert {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let boost_btn = egui::Button::new(
                                                egui::RichText::new("Boost")
                                                    .font(FontId::monospace(9.0))
                                                    .color(pal.text_primary),
                                            )
                                            .min_size(Vec2::new(42.0, 16.0))
                                            .fill(pal.bg_active)
                                            .stroke(Stroke::new(1.0_f32, pal.border_selected))
                                            .rounding(Rounding::ZERO);
                                            if ui.add(boost_btn).clicked() {
                                                action = HudAction::TriggerAiBoost;
                                            }
                                        },
                                    );
                                }
                            });
                        }
                    });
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
