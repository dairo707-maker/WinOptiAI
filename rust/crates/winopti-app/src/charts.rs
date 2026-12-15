//! Graficas de historial 24h/7d y medidores radiales 2x2 pintados nativamente con egui::Painter.

use chrono::{DateTime, Local};
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Vec2};
use winopti_core::metrics_history::{AuditEvent, EventCategory, MetricSample, RANGE_24H};

use crate::theme::TrodaiPalette;

pub struct TimeSeriesChartArgs<'a> {
    pub samples: &'a [MetricSample],
    pub events: &'a [AuditEvent],
    pub now_ts: i64,
    pub range_s: i64,
    pub threshold_gb: f64,
    pub total_ram_gb: f64,
    pub secondary_io: bool,
    pub pal: &'a TrodaiPalette,
}

/// Porcentaje de RAM usada para una muestra historica (`0..=100`).
pub fn sample_ram_used_pct(sample: &MetricSample, fallback_total_gb: f64) -> f64 {
    let total = if sample.ram_total_gb > 0.1 {
        sample.ram_total_gb
    } else {
        fallback_total_gb
    };
    if total <= 0.1 {
        return 0.0;
    }
    let used = (total - sample.ram_free_gb).clamp(0.0, total);
    ((used / total) * 100.0).clamp(0.0, 100.0)
}

/// Convierte el umbral de RAM libre (GB) al porcentaje equivalente de RAM usada donde actua SRE.
pub fn sre_threshold_used_pct(threshold_gb: f64, total_ram_gb: f64) -> Option<f64> {
    if threshold_gb <= 0.0 || total_ram_gb <= 0.1 || threshold_gb >= total_ram_gb {
        return None;
    }
    Some(((total_ram_gb - threshold_gb) / total_ram_gb * 100.0).clamp(0.0, 100.0))
}

pub fn draw_time_series_chart(ui: &mut egui::Ui, rect: Rect, args: TimeSeriesChartArgs<'_>) {
    let TimeSeriesChartArgs {
        samples,
        events,
        now_ts,
        range_s,
        threshold_gb,
        total_ram_gb,
        secondary_io,
        pal,
    } = args;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg_table);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, pal.border_hairline));

    let effective_total_ram = samples
        .iter()
        .rev()
        .find(|s| s.ram_total_gb > 0.1)
        .map(|s| s.ram_total_gb)
        .unwrap_or(total_ram_gb);

    let left = rect.left() + 44.0;
    let right = rect.right() - 12.0;
    let top = rect.top() + 8.0;
    let axis_h = 16.0;
    let strip_h = 16.0;
    let legend_h = 16.0;
    let gap = 16.0;
    let plot_h = (rect.height() - 16.0 - axis_h - strip_h - legend_h).max(40.0);
    let ram_h = (plot_h - gap) * 0.54;
    let cpu_h = (plot_h - gap - ram_h).max(20.0);

    let ram_band = Rect::from_min_size(
        Pos2::new(left, top),
        Vec2::new((right - left).max(20.0), ram_h),
    );
    let cpu_band = Rect::from_min_size(
        Pos2::new(left, ram_band.bottom() + gap),
        Vec2::new((right - left).max(20.0), cpu_h),
    );
    let strip_band = Rect::from_min_size(
        Pos2::new(left, cpu_band.bottom() + 2.0),
        Vec2::new((right - left).max(20.0), strip_h - 2.0),
    );
    let legend_band = Rect::from_min_size(
        Pos2::new(left, strip_band.bottom() + axis_h),
        Vec2::new((right - left).max(20.0), legend_h),
    );

    let grid_col = Color32::from_rgba_unmultiplied(
        pal.text_muted.r(),
        pal.text_muted.g(),
        pal.text_muted.b(),
        55,
    );
    painter.rect_stroke(ram_band, 0.0, Stroke::new(1.0_f32, grid_col));
    painter.rect_stroke(cpu_band, 0.0, Stroke::new(1.0_f32, grid_col));

    let thr_used_pct = sre_threshold_used_pct(threshold_gb, effective_total_ram);
    if let Some(thr_pct) = thr_used_pct {
        let y_thr = ram_band.bottom() - ((thr_pct / 100.0) as f32) * ram_band.height();
        let warn_zone = Rect::from_min_max(ram_band.left_top(), Pos2::new(ram_band.right(), y_thr));
        painter.rect_filled(
            warn_zone,
            0.0,
            Color32::from_rgba_unmultiplied(
                pal.tag_warn.r(),
                pal.tag_warn.g(),
                pal.tag_warn.b(),
                16,
            ),
        );
    }

    for pct in [0, 50, 100] {
        let frac = pct as f32 / 100.0;
        let yr = ram_band.bottom() - frac * ram_band.height();
        let yc = cpu_band.bottom() - frac * cpu_band.height();
        if pct == 50 {
            painter.line_segment(
                [
                    Pos2::new(ram_band.left(), yr),
                    Pos2::new(ram_band.right(), yr),
                ],
                Stroke::new(1.0_f32, grid_col),
            );
            painter.line_segment(
                [
                    Pos2::new(cpu_band.left(), yc),
                    Pos2::new(cpu_band.right(), yc),
                ],
                Stroke::new(1.0_f32, grid_col),
            );
        }
        painter.text(
            Pos2::new(ram_band.left() - 6.0, yr),
            Align2::RIGHT_CENTER,
            format!("{pct}%"),
            FontId::monospace(9.5),
            pal.text_muted,
        );
        painter.text(
            Pos2::new(cpu_band.left() - 6.0, yc),
            Align2::RIGHT_CENTER,
            format!("{pct}%"),
            FontId::monospace(9.5),
            pal.text_muted,
        );
    }

    let start_ts = now_ts - range_s;
    let x_for = |ts: f64| -> f32 {
        let frac = ((ts - start_ts as f64) / (range_s.max(1) as f64)).clamp(0.0, 1.0) as f32;
        ram_band.left() + frac * ram_band.width()
    };

    // Ticks de tiempo
    let ticks = if range_s <= RANGE_24H + 3600 { 6 } else { 7 };
    for i in 0..=ticks {
        let ts = start_ts + (range_s * i) / ticks;
        let x = x_for(ts as f64);
        painter.line_segment(
            [
                Pos2::new(x, ram_band.top()),
                Pos2::new(x, cpu_band.bottom()),
            ],
            Stroke::new(1.0_f32, grid_col),
        );
        let lbl = if i == ticks {
            "ahora".to_string()
        } else if i > 0 {
            format_axis_ts(ts, range_s)
        } else {
            String::new()
        };
        if !lbl.is_empty() {
            painter.text(
                Pos2::new(x, strip_band.bottom() + 8.0),
                if i == ticks {
                    Align2::RIGHT_CENTER
                } else {
                    Align2::CENTER_CENTER
                },
                lbl,
                FontId::monospace(9.5),
                pal.text_muted,
            );
        }
    }

    // Titulos de bandas
    painter.text(
        Pos2::new(ram_band.left() + 6.0, ram_band.top() + 3.0),
        Align2::LEFT_TOP,
        "RAM usada (%) — sube con mayor carga",
        FontId::proportional(10.5),
        pal.text_secondary,
    );
    let sec_title = if secondary_io {
        "Disco activo % (ámbar) · Mem. virtual % (azul)"
    } else {
        "CPU (%)"
    };
    painter.text(
        Pos2::new(cpu_band.left() + 6.0, cpu_band.top() + 3.0),
        Align2::LEFT_TOP,
        sec_title,
        FontId::proportional(10.5),
        pal.text_secondary,
    );

    // Linea umbral SRE discontinua (equivalente en % de RAM usada)
    if let Some(thr_pct) = thr_used_pct {
        let y = ram_band.bottom() - ((thr_pct / 100.0) as f32) * ram_band.height();
        draw_dashed_hline(
            &painter,
            ram_band.left(),
            ram_band.right(),
            y,
            Stroke::new(1.0_f32, pal.tag_warn),
        );
        painter.text(
            Pos2::new(ram_band.right() - 6.0, (y - 3.0).max(ram_band.top() + 14.0)),
            Align2::RIGHT_BOTTOM,
            format!("alerta SRE >= {thr_pct:.0}% (<{threshold_gb:.1} GB lib.)"),
            FontId::monospace(9.0),
            pal.tag_warn,
        );
    }

    // Series con corte en huecos > 3 cubetas
    let bucket = 60.0_f64.max((range_s as f64) / 720.0);
    let mut segs: Vec<&[MetricSample]> = Vec::new();
    let mut start_idx = 0usize;
    for i in 1..samples.len() {
        if (samples[i].ts - samples[i - 1].ts) as f64 > 3.0 * bucket {
            segs.push(&samples[start_idx..i]);
            start_idx = i;
        }
    }
    if !samples.is_empty() {
        segs.push(&samples[start_idx..]);
    }

    let area_alpha = if pal.is_dark { 30 } else { 22 };
    for seg in segs {
        let ram_pts: Vec<Pos2> = seg
            .iter()
            .map(|s| {
                let pct = sample_ram_used_pct(s, effective_total_ram);
                let frac = (pct / 100.0).clamp(0.0, 1.0) as f32;
                Pos2::new(
                    x_for(s.ts as f64),
                    ram_band.bottom() - frac * ram_band.height(),
                )
            })
            .collect();
        draw_filled_series(
            &painter,
            &ram_pts,
            ram_band.bottom(),
            pal.chart_ram,
            area_alpha,
        );

        if secondary_io {
            let commit_pts: Vec<Pos2> = seg
                .iter()
                .map(|s| {
                    let frac = (s.commit_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32;
                    Pos2::new(
                        x_for(s.ts as f64),
                        cpu_band.bottom() - frac * cpu_band.height(),
                    )
                })
                .collect();
            let disk_pts: Vec<Pos2> = seg
                .iter()
                .map(|s| {
                    let frac = (s.disk_active_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32;
                    Pos2::new(
                        x_for(s.ts as f64),
                        cpu_band.bottom() - frac * cpu_band.height(),
                    )
                })
                .collect();
            draw_filled_series(
                &painter,
                &commit_pts,
                cpu_band.bottom(),
                pal.chart_cpu,
                area_alpha,
            );
            draw_filled_series(&painter, &disk_pts, cpu_band.bottom(), pal.tag_warn, 18);
        } else {
            let cpu_pts: Vec<Pos2> = seg
                .iter()
                .map(|s| {
                    let frac = (s.cpu_pct / 100.0).clamp(0.0, 1.0) as f32;
                    Pos2::new(
                        x_for(s.ts as f64),
                        cpu_band.bottom() - frac * cpu_band.height(),
                    )
                })
                .collect();
            draw_filled_series(
                &painter,
                &cpu_pts,
                cpu_band.bottom(),
                pal.chart_cpu,
                area_alpha,
            );
        }
    }

    // Ultimo valor visible (callout compacto)
    if let Some(last) = samples.last() {
        let last_x = x_for(last.ts as f64);
        let ram_pct = sample_ram_used_pct(last, effective_total_ram);
        let ram_y =
            ram_band.bottom() - ((ram_pct / 100.0).clamp(0.0, 1.0) as f32) * ram_band.height();
        painter.circle_filled(Pos2::new(last_x, ram_y), 3.2, pal.chart_ram);
        painter.text(
            Pos2::new(ram_band.right() - 6.0, ram_band.top() + 3.0),
            Align2::RIGHT_TOP,
            format!("{ram_pct:.0}% · {:.1} GB lib.", last.ram_free_gb),
            FontId::monospace(10.0),
            pal.chart_ram,
        );

        if secondary_io {
            let disk_p = last.disk_active_pct.unwrap_or(0.0);
            let virt_p = last.commit_pct.unwrap_or(0.0);
            let y_v =
                cpu_band.bottom() - ((virt_p / 100.0).clamp(0.0, 1.0) as f32) * cpu_band.height();
            let y_d =
                cpu_band.bottom() - ((disk_p / 100.0).clamp(0.0, 1.0) as f32) * cpu_band.height();
            painter.circle_filled(Pos2::new(last_x, y_v), 3.0, pal.chart_cpu);
            painter.circle_filled(Pos2::new(last_x, y_d), 3.0, pal.tag_warn);
            painter.text(
                Pos2::new(cpu_band.right() - 6.0, cpu_band.top() + 3.0),
                Align2::RIGHT_TOP,
                format!("Disco {disk_p:.0}% · Virtual {virt_p:.0}%"),
                FontId::monospace(10.0),
                pal.text_secondary,
            );
        } else {
            let cpu_y = cpu_band.bottom()
                - ((last.cpu_pct / 100.0).clamp(0.0, 1.0) as f32) * cpu_band.height();
            painter.circle_filled(Pos2::new(last_x, cpu_y), 3.2, pal.chart_cpu);
            let cpu_callout = match last.cpu_temp_c {
                Some(t) => format!("{:.0}% · {t:.0} °C", last.cpu_pct),
                None => format!("{:.0}%", last.cpu_pct),
            };
            painter.text(
                Pos2::new(cpu_band.right() - 6.0, cpu_band.top() + 3.0),
                Align2::RIGHT_TOP,
                cpu_callout,
                FontId::monospace(10.0),
                pal.chart_cpu,
            );
        }
    }

    // Marcadores de eventos B / L / D / E
    let mut badge_hits: Vec<(Rect, &AuditEvent, EventCategory, Color32)> = Vec::new();
    for ev in events {
        if ev.ts < start_ts as f64 {
            continue;
        }
        let Some(cat) = ev.category.clone() else {
            continue;
        };
        let (glyph, col) = event_badge_style(&cat, pal);
        let x = x_for(ev.ts);
        let box_rect = Rect::from_min_size(
            Pos2::new(x - 6.0, strip_band.top()),
            Vec2::new(12.0, strip_band.height()),
        );
        painter.rect_filled(box_rect, 0.0, pal.bg_glass_elevated);
        painter.rect_stroke(box_rect, 0.0, Stroke::new(1.0_f32, col));
        painter.text(
            box_rect.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::monospace(9.0),
            col,
        );
        badge_hits.push((box_rect, ev, cat, col));
    }

    // Leyenda fija de eventos al pie
    draw_event_legend(&painter, legend_band, pal);

    // Hover interactivo: badge de evento o crosshair sobre muestra
    let hover_pos = ui.ctx().pointer_hover_pos();
    if let Some(pos) = hover_pos {
        if let Some((b_rect, ev, cat, col)) = badge_hits
            .iter()
            .rev()
            .find(|(r, _, _, _)| r.expand(3.0).contains(pos))
        {
            painter.rect_stroke(*b_rect, 0.0, Stroke::new(1.6_f32, *col));
            let title = format!(
                "{} — {}",
                event_cat_label(cat),
                format_full_ts(ev.ts as i64)
            );
            egui::show_tooltip_at_pointer(
                ui.ctx(),
                ui.layer_id(),
                egui::Id::new("ts_event_tooltip"),
                |ui| {
                    ui.set_max_width(280.0);
                    ui.label(egui::RichText::new(title).strong().color(*col));
                    if !ev.action.is_empty() {
                        ui.label(&ev.action);
                    }
                    if !ev.detail.is_empty() {
                        ui.label(
                            egui::RichText::new(&ev.detail)
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    }
                    if ev.freed_mb > 0.0 {
                        ui.label(
                            egui::RichText::new(format!(
                                "Espacio recuperado: {:.1} MB",
                                ev.freed_mb
                            ))
                            .size(11.5)
                            .color(pal.tag_ok),
                        );
                    }
                },
            );
        } else {
            let plot_area = Rect::from_min_max(
                Pos2::new(ram_band.left(), ram_band.top()),
                Pos2::new(ram_band.right(), cpu_band.bottom()),
            );
            if plot_area.contains(pos) && !samples.is_empty() {
                let hover_ts = start_ts as f64
                    + ((pos.x - ram_band.left()) / ram_band.width().max(1.0)) as f64
                        * (range_s.max(1) as f64);
                if let Some(nearest) = samples.iter().min_by(|a, b| {
                    ((a.ts as f64) - hover_ts)
                        .abs()
                        .total_cmp(&((b.ts as f64) - hover_ts).abs())
                }) {
                    let sx = x_for(nearest.ts as f64);
                    painter.line_segment(
                        [
                            Pos2::new(sx, ram_band.top()),
                            Pos2::new(sx, cpu_band.bottom()),
                        ],
                        Stroke::new(1.0_f32, pal.border_selected),
                    );
                    let ram_pct = sample_ram_used_pct(nearest, effective_total_ram);
                    let ry = ram_band.bottom()
                        - ((ram_pct / 100.0).clamp(0.0, 1.0) as f32) * ram_band.height();
                    painter.circle_filled(Pos2::new(sx, ry), 4.0, pal.chart_ram);

                    if secondary_io {
                        let vy = cpu_band.bottom()
                            - ((nearest.commit_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32)
                                * cpu_band.height();
                        let dy = cpu_band.bottom()
                            - ((nearest.disk_active_pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)
                                as f32)
                                * cpu_band.height();
                        painter.circle_filled(Pos2::new(sx, vy), 3.8, pal.chart_cpu);
                        painter.circle_filled(Pos2::new(sx, dy), 3.8, pal.tag_warn);
                    } else {
                        let cy = cpu_band.bottom()
                            - ((nearest.cpu_pct / 100.0).clamp(0.0, 1.0) as f32)
                                * cpu_band.height();
                        painter.circle_filled(Pos2::new(sx, cy), 4.0, pal.chart_cpu);
                    }

                    let ram_state = if threshold_gb > 0.0 && nearest.ram_free_gb <= threshold_gb {
                        ("Bajo umbral SRE", pal.tag_warn)
                    } else if threshold_gb > 0.0 && nearest.ram_free_gb <= threshold_gb * 1.25 {
                        ("Cerca del límite", pal.tag_warn)
                    } else {
                        ("Holgada", pal.tag_ok)
                    };
                    let nearby_ev = events.iter().find(|e| {
                        e.category.is_some() && (e.ts - nearest.ts as f64).abs() <= bucket
                    });

                    egui::show_tooltip_at_pointer(
                        ui.ctx(),
                        ui.layer_id(),
                        egui::Id::new("ts_sample_tooltip"),
                        |ui| {
                            ui.set_max_width(270.0);
                            ui.label(
                                egui::RichText::new(format_full_ts(nearest.ts))
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "RAM usada: {ram_pct:.0}% ({:.2} GB libres)",
                                    nearest.ram_free_gb
                                ))
                                .color(pal.chart_ram),
                            );
                            ui.label(
                                egui::RichText::new(format!("Estado memoria: {}", ram_state.0))
                                    .size(11.5)
                                    .color(ram_state.1),
                            );
                            if secondary_io {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Disco activo: {:.0}% | Mem. virtual: {:.0}%",
                                        nearest.disk_active_pct.unwrap_or(0.0),
                                        nearest.commit_pct.unwrap_or(0.0)
                                    ))
                                    .color(pal.text_secondary),
                                );
                            } else {
                                let cpu_line = match nearest.cpu_temp_c {
                                    Some(t) => format!(
                                        "Procesador (CPU): {:.0}% | Temp.: {t:.0} °C",
                                        nearest.cpu_pct
                                    ),
                                    None => format!("Procesador (CPU): {:.0}%", nearest.cpu_pct),
                                };
                                ui.label(egui::RichText::new(cpu_line).color(pal.chart_cpu));
                            }
                            if let Some(ev) = nearby_ev {
                                if let Some(cat) = &ev.category {
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}: {}",
                                            event_cat_label(cat),
                                            ev.action
                                        ))
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                    );
                                }
                            }
                        },
                    );
                }
            }
        }
    }

    if samples.is_empty() {
        painter.text(
            ram_band.center(),
            Align2::CENTER_CENTER,
            "Sin muestras aún en este rango de tiempo.",
            FontId::proportional(11.5),
            pal.text_muted,
        );
    }
}

fn event_badge_style(cat: &EventCategory, pal: &TrodaiPalette) -> (&'static str, Color32) {
    match cat {
        EventCategory::Boost => ("B", pal.accent),
        EventCategory::Clean => ("L", pal.tag_ok),
        EventCategory::Purge => ("D", pal.tag_warn),
        EventCategory::Error => ("E", pal.tag_risk),
    }
}

fn event_cat_label(cat: &EventCategory) -> &'static str {
    match cat {
        EventCategory::Boost => "AI Boost",
        EventCategory::Clean => "Limpieza",
        EventCategory::Purge => "Depuración",
        EventCategory::Error => "Error",
    }
}

fn draw_event_legend(painter: &egui::Painter, rect: Rect, pal: &TrodaiPalette) {
    let items = [
        ("B", "AI Boost", pal.accent),
        ("L", "Limpieza", pal.tag_ok),
        ("D", "Depuración", pal.tag_warn),
        ("E", "Error", pal.tag_risk),
    ];
    let mut x = rect.left();
    let cy = rect.center().y;
    for (glyph, label, col) in items {
        if x + 72.0 > rect.right() {
            break;
        }
        let b = Rect::from_center_size(Pos2::new(x + 6.0, cy), Vec2::new(11.0, 11.0));
        painter.rect_filled(b, 0.0, pal.bg_glass_elevated);
        painter.rect_stroke(b, 0.0, Stroke::new(1.0_f32, col));
        painter.text(
            b.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::monospace(8.5),
            col,
        );
        painter.text(
            Pos2::new(b.right() + 4.0, cy),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(9.5),
            pal.text_muted,
        );
        x += 22.0 + (label.len() as f32) * 5.6 + 8.0;
    }
}

fn draw_filled_series(
    painter: &egui::Painter,
    pts: &[Pos2],
    baseline_y: f32,
    col: Color32,
    alpha: u8,
) {
    if pts.len() == 1 {
        painter.rect_filled(Rect::from_center_size(pts[0], Vec2::splat(3.0)), 0.0, col);
        return;
    }
    let fill = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha);
    for win in pts.windows(2) {
        let p0 = win[0];
        let p1 = win[1];
        if (p1.x - p0.x).abs() > 0.25 && (p0.y < baseline_y || p1.y < baseline_y) {
            painter.add(Shape::convex_polygon(
                vec![
                    p0,
                    p1,
                    Pos2::new(p1.x, baseline_y),
                    Pos2::new(p0.x, baseline_y),
                ],
                fill,
                Stroke::NONE,
            ));
        }
    }
    for win in pts.windows(2) {
        painter.line_segment([win[0], win[1]], Stroke::new(1.6_f32, col));
    }
}

fn format_full_ts(ts: i64) -> String {
    let Some(dt_utc) = DateTime::from_timestamp(ts.max(0), 0) else {
        return String::new();
    };
    let dt: DateTime<Local> = dt_utc.with_timezone(&Local);
    dt.format("%d/%m %H:%M").to_string()
}

fn draw_dashed_hline(painter: &egui::Painter, x0: f32, x1: f32, y: f32, stroke: Stroke) {
    let mut x = x0;
    while x < x1 {
        let nx = (x + 6.0).min(x1);
        painter.line_segment([Pos2::new(x, y), Pos2::new(nx, y)], stroke);
        x += 10.0;
    }
}

fn format_axis_ts(ts: i64, range_s: i64) -> String {
    let Some(dt_utc) = DateTime::from_timestamp(ts.max(0), 0) else {
        return String::new();
    };
    let dt: DateTime<Local> = dt_utc.with_timezone(&Local);
    if range_s <= 36 * 3600 {
        dt.format("%H:%M").to_string()
    } else {
        dt.format("%d/%m").to_string()
    }
}

pub struct GaugeItem<'a> {
    pub label: &'a str,
    pub pct: f32,
    pub value_text: String,
    pub detail: String,
    pub color: Color32,
    pub tooltip: String,
}

/// Dibuja cuadricula 2x2 de medidores radiales con estilo tecnico limpio y ayuda al pasar el mouse.
pub fn draw_system_gauges(
    ui: &mut egui::Ui,
    rect: Rect,
    health_label: &str,
    health_color: Color32,
    gauges: &[GaugeItem<'_>; 4],
    pal: &TrodaiPalette,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg_table);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, pal.border_hairline));

    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.top() + 10.0),
            Vec2::splat(8.0),
        ),
        0.0,
        health_color,
    );
    painter.text(
        Pos2::new(rect.left() + 24.0, rect.top() + 14.0),
        Align2::LEFT_CENTER,
        "SALUD",
        FontId::proportional(11.0),
        pal.text_primary,
    );
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.top() + 14.0),
        Align2::RIGHT_CENTER,
        health_label,
        FontId::monospace(10.5),
        health_color,
    );

    let top = rect.top() + 28.0;
    let cell_w = (rect.width() - 12.0) / 2.0;
    let cell_h = (rect.height() - 34.0) / 2.0;
    let ring_r = ((cell_w.min(cell_h - 32.0)) * 0.42).clamp(18.0, 42.0);
    let track_col = pal.border_strong;
    let hover_pos = ui.ctx().pointer_hover_pos();

    for (idx, g) in gauges.iter().enumerate() {
        let r_i = (idx / 2) as f32;
        let c_i = (idx % 2) as f32;
        let cell_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 6.0 + cell_w * c_i, top + cell_h * r_i),
            Vec2::new(cell_w, cell_h),
        );
        let hovered = !g.tooltip.is_empty() && hover_pos.is_some_and(|p| cell_rect.contains(p));
        if hovered {
            painter.rect_filled(
                cell_rect,
                0.0,
                Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 14),
            );
            painter.rect_stroke(cell_rect, 0.0, Stroke::new(1.0_f32, pal.border_selected));
        }

        let cx = cell_rect.left() + cell_w * 0.5;
        let cy = cell_rect.top() + (cell_h - 26.0) * 0.5;
        let center = Pos2::new(cx, cy);

        draw_ring(
            &painter,
            center,
            ring_r,
            1.0,
            Stroke::new(5.0_f32, track_col),
        );
        if g.pct > 0.0 {
            draw_ring(
                &painter,
                center,
                ring_r,
                (g.pct / 100.0).clamp(0.0, 1.0),
                Stroke::new(5.0_f32, g.color),
            );
        }
        painter.text(
            center,
            Align2::CENTER_CENTER,
            &g.value_text,
            FontId::monospace(11.5),
            pal.text_primary,
        );
        painter.text(
            Pos2::new(cx, cy + ring_r + 11.0),
            Align2::CENTER_CENTER,
            g.label,
            FontId::proportional(10.0),
            pal.text_secondary,
        );
        painter.text(
            Pos2::new(cx, cy + ring_r + 23.0),
            Align2::CENTER_CENTER,
            &g.detail,
            FontId::proportional(9.5),
            pal.text_muted,
        );

        if hovered {
            egui::show_tooltip_at_pointer(
                ui.ctx(),
                ui.layer_id(),
                egui::Id::new(("gauge_hover_tip", idx)),
                |ui| {
                    ui.set_max_width(240.0);
                    ui.label(egui::RichText::new(g.label).strong().color(g.color));
                    ui.label(&g.tooltip);
                },
            );
        }
    }
}

fn draw_ring(painter: &egui::Painter, center: Pos2, radius: f32, frac: f32, stroke: Stroke) {
    let steps = 48;
    let max_step = ((steps as f32) * frac).round().max(1.0) as usize;
    let start_ang = -std::f32::consts::FRAC_PI_2;
    let mut prev = Pos2::new(
        center.x + radius * start_ang.cos(),
        center.y + radius * start_ang.sin(),
    );
    for i in 1..=max_step {
        let ang = start_ang + (i as f32 / steps as f32) * std::f32::consts::TAU;
        let pt = Pos2::new(center.x + radius * ang.cos(), center.y + radius * ang.sin());
        painter.line_segment([prev, pt], stroke);
        prev = pt;
    }
}

/// Grafica escalonada de espacio liberado acumulado desde `audit.jsonl`.
pub fn draw_freed_space_chart(
    ui: &mut egui::Ui,
    rect: Rect,
    events: &[AuditEvent],
    now_ts: i64,
    pal: &TrodaiPalette,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg_table);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, pal.border_hairline));

    let mut freed_events: Vec<&AuditEvent> = events.iter().filter(|e| e.freed_mb > 0.0).collect();
    freed_events.sort_by(|a, b| a.ts.total_cmp(&b.ts));

    let left = rect.left() + 62.0;
    let right = rect.right() - 14.0;
    let top = rect.top() + 12.0;
    let bottom = rect.bottom() - 24.0;
    let plot = Rect::from_min_max(
        Pos2::new(left, top),
        Pos2::new(right.max(left + 30.0), bottom.max(top + 30.0)),
    );

    let grid_col = Color32::from_rgba_unmultiplied(
        pal.text_muted.r(),
        pal.text_muted.g(),
        pal.text_muted.b(),
        55,
    );
    painter.rect_stroke(plot, 0.0, Stroke::new(1.0_f32, grid_col));

    if freed_events.is_empty() {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Sin eventos de liberación de espacio registrados en el período.",
            FontId::proportional(12.0),
            pal.text_muted,
        );
        return;
    }

    let total_mb: f64 = freed_events.iter().map(|e| e.freed_mb).sum();
    let max_mb = (total_mb * 1.15).max(10.0);

    for frac in [0.0_f32, 0.5, 1.0] {
        let y = plot.bottom() - frac * plot.height();
        if frac > 0.0 && frac < 1.0 {
            painter.line_segment(
                [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
                Stroke::new(1.0_f32, grid_col),
            );
        }
        let val = max_mb * frac as f64;
        let lbl = if val >= 1024.0 {
            format!("{:.1} GB", val / 1024.0)
        } else {
            format!("{val:.0} MB")
        };
        painter.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            lbl,
            FontId::monospace(9.5),
            pal.text_muted,
        );
    }

    let min_ts = freed_events
        .first()
        .map(|e| e.ts)
        .unwrap_or(now_ts as f64 - 86400.0);
    let span = ((now_ts as f64) - min_ts).max(3600.0);
    let x_for = |ts: f64| -> f32 {
        let f = ((ts - min_ts) / span).clamp(0.0, 1.0) as f32;
        plot.left() + f * plot.width()
    };

    let mut acc = 0.0_f64;
    let mut prev_x = plot.left();
    let mut prev_y = plot.bottom();
    let area_fill =
        Color32::from_rgba_unmultiplied(pal.tag_ok.r(), pal.tag_ok.g(), pal.tag_ok.b(), 45);
    let mut event_pts: Vec<(Pos2, &AuditEvent, f64)> = Vec::with_capacity(freed_events.len());
    for ev in &freed_events {
        let x = x_for(ev.ts);
        if x > prev_x {
            let fill_r = Rect::from_min_max(Pos2::new(prev_x, prev_y), Pos2::new(x, plot.bottom()));
            painter.rect_filled(fill_r, 0.0, area_fill);
            painter.line_segment(
                [Pos2::new(prev_x, prev_y), Pos2::new(x, prev_y)],
                Stroke::new(1.6_f32, pal.tag_ok),
            );
        }
        acc += ev.freed_mb;
        let ny = plot.bottom() - ((acc / max_mb).clamp(0.0, 1.0) as f32) * plot.height();
        painter.line_segment(
            [Pos2::new(x, prev_y), Pos2::new(x, ny)],
            Stroke::new(1.6_f32, pal.tag_ok),
        );
        event_pts.push((Pos2::new(x, ny), *ev, acc));
        prev_x = x;
        prev_y = ny;
    }
    if plot.right() > prev_x {
        let fill_r = Rect::from_min_max(
            Pos2::new(prev_x, prev_y),
            Pos2::new(plot.right(), plot.bottom()),
        );
        painter.rect_filled(fill_r, 0.0, area_fill);
        painter.line_segment(
            [Pos2::new(prev_x, prev_y), Pos2::new(plot.right(), prev_y)],
            Stroke::new(1.6_f32, pal.tag_ok),
        );
    }
    for (pt, _, _) in &event_pts {
        painter.circle_filled(*pt, 3.5, pal.tag_ok);
        painter.circle_stroke(*pt, 3.5, Stroke::new(1.0_f32, pal.bg_table));
    }

    if let Some(pos) = ui.ctx().pointer_hover_pos() {
        if plot.contains(pos) {
            if let Some((pt, ev, cum_mb)) = event_pts
                .iter()
                .min_by(|a, b| (a.0.x - pos.x).abs().total_cmp(&(b.0.x - pos.x).abs()))
            {
                painter.line_segment(
                    [Pos2::new(pt.x, plot.top()), Pos2::new(pt.x, plot.bottom())],
                    Stroke::new(1.0_f32, pal.border_selected),
                );
                painter.circle_stroke(*pt, 5.5, Stroke::new(1.5_f32, pal.text_primary));
                egui::show_tooltip_at_pointer(
                    ui.ctx(),
                    ui.layer_id(),
                    egui::Id::new("freed_space_tip"),
                    |ui| {
                        ui.set_max_width(270.0);
                        ui.label(
                            egui::RichText::new(format_full_ts(ev.ts as i64))
                                .strong()
                                .color(pal.text_primary),
                        );
                        if !ev.action.is_empty() {
                            ui.label(&ev.action);
                        }
                        if !ev.detail.is_empty() {
                            ui.label(
                                egui::RichText::new(&ev.detail)
                                    .size(11.5)
                                    .color(pal.text_secondary),
                            );
                        }
                        ui.label(
                            egui::RichText::new(format!(
                                "Liberado: {:.1} MB | Acumulado: {:.1} MB",
                                ev.freed_mb, cum_mb
                            ))
                            .color(pal.tag_ok),
                        );
                    },
                );
            }
        }
    }

    painter.text(
        Pos2::new(plot.left() + 8.0, plot.top() + 5.0),
        Align2::LEFT_TOP,
        format!(
            "Acumulado liberado: {:.1} MB ({} eventos)",
            total_mb,
            freed_events.len()
        ),
        FontId::monospace(10.5),
        pal.text_primary,
    );
    painter.text(
        Pos2::new(plot.left(), plot.bottom() + 9.0),
        Align2::LEFT_CENTER,
        format_axis_ts(min_ts as i64, span as i64),
        FontId::monospace(9.5),
        pal.text_muted,
    );
    painter.text(
        Pos2::new(plot.right(), plot.bottom() + 9.0),
        Align2::RIGHT_CENTER,
        "ahora",
        FontId::monospace(9.5),
        pal.text_muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_ram_used_pct_and_sre_threshold_pct() {
        let s = MetricSample {
            ts: 1_700_000_000,
            ram_free_gb: 8.0,
            ram_total_gb: 32.0,
            cpu_pct: 25.0,
            cpu_temp_c: None,
            disk_free_gb: None,
            app_ram_mb: None,
            disk_active_pct: None,
            commit_pct: None,
            gpu_vram_mb: None,
            net_kbps: None,
        };
        assert!((sample_ram_used_pct(&s, 16.0) - 75.0).abs() < 0.01);

        let fallback = MetricSample {
            ram_total_gb: 0.0,
            ram_free_gb: 4.0,
            ..s
        };
        assert!((sample_ram_used_pct(&fallback, 16.0) - 75.0).abs() < 0.01);

        let thr = sre_threshold_used_pct(3.2, 32.0).unwrap();
        assert!((thr - 90.0).abs() < 0.01);
        assert!(sre_threshold_used_pct(0.0, 32.0).is_none());
        assert!(sre_threshold_used_pct(32.0, 32.0).is_none());
    }
}
