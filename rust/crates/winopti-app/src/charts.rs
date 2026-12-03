//! Graficas de historial 24h/7d y medidores radiales 2x2 pintados nativamente con egui::Painter.

use chrono::{DateTime, Local};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use winopti_core::metrics_history::{AuditEvent, EventCategory, MetricSample, RANGE_24H};

use crate::theme::TrodaiPalette;

pub struct TimeSeriesChartArgs<'a> {
    pub samples: &'a [MetricSample],
    pub events: &'a [AuditEvent],
    pub now_ts: i64,
    pub range_s: i64,
    pub threshold_gb: f64,
    pub secondary_io: bool,
    pub pal: &'a TrodaiPalette,
}

pub fn draw_time_series_chart(ui: &mut egui::Ui, rect: Rect, args: TimeSeriesChartArgs<'_>) {
    let TimeSeriesChartArgs {
        samples,
        events,
        now_ts,
        range_s,
        threshold_gb,
        secondary_io,
        pal,
    } = args;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg_table);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, pal.border_hairline));

    let left = rect.left() + 48.0;
    let right = rect.right() - 12.0;
    let top = rect.top() + 8.0;
    let axis_h = 18.0;
    let strip_h = 16.0;
    let gap = 16.0;
    let plot_h = (rect.height() - 16.0 - axis_h - strip_h).max(40.0);
    let ram_h = (plot_h - gap) * 0.56;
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

    let grid_col = Color32::from_rgba_unmultiplied(
        pal.text_muted.r(),
        pal.text_muted.g(),
        pal.text_muted.b(),
        55,
    );
    painter.rect_stroke(ram_band, 0.0, Stroke::new(1.0_f32, grid_col));
    painter.rect_stroke(cpu_band, 0.0, Stroke::new(1.0_f32, grid_col));

    let ram_peak = samples
        .iter()
        .map(|s| s.ram_free_gb)
        .fold(0.0_f64, f64::max)
        .max(threshold_gb);
    let ram_max = (ram_peak * 1.18).max(4.0).ceil();

    for frac in [0.0_f32, 0.5, 1.0] {
        let y = ram_band.bottom() - frac * ram_band.height();
        if frac > 0.0 && frac < 1.0 {
            painter.line_segment(
                [
                    Pos2::new(ram_band.left(), y),
                    Pos2::new(ram_band.right(), y),
                ],
                Stroke::new(1.0_f32, grid_col),
            );
        }
        let val = (ram_max as f32) * frac;
        painter.text(
            Pos2::new(ram_band.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{val:.0} GB"),
            FontId::monospace(9.5),
            pal.text_muted,
        );
    }

    for pct in [0, 50, 100] {
        let frac = pct as f32 / 100.0;
        let y = cpu_band.bottom() - frac * cpu_band.height();
        if pct == 50 {
            painter.line_segment(
                [
                    Pos2::new(cpu_band.left(), y),
                    Pos2::new(cpu_band.right(), y),
                ],
                Stroke::new(1.0_f32, grid_col),
            );
        }
        painter.text(
            Pos2::new(cpu_band.left() - 6.0, y),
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
                Pos2::new(x, strip_band.bottom() + 9.0),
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
        "RAM libre (promedio por minuto)",
        FontId::proportional(10.5),
        pal.text_muted,
    );
    let sec_title = if secondary_io {
        "Disco activo % (ambar) / Commit % (azul)"
    } else {
        "CPU %"
    };
    painter.text(
        Pos2::new(cpu_band.left() + 6.0, cpu_band.top() + 3.0),
        Align2::LEFT_TOP,
        sec_title,
        FontId::proportional(10.5),
        pal.text_muted,
    );

    // Linea umbral SRE discontinua
    if threshold_gb > 0.0 && threshold_gb <= ram_max {
        let y = ram_band.bottom() - ((threshold_gb / ram_max) as f32) * ram_band.height();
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
            format!("umbral SRE {:.1} GB", threshold_gb),
            FontId::monospace(9.5),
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

    for seg in segs {
        let ram_pts: Vec<Pos2> = seg
            .iter()
            .map(|s| {
                let frac = (s.ram_free_gb / ram_max).clamp(0.0, 1.0) as f32;
                Pos2::new(
                    x_for(s.ts as f64),
                    ram_band.bottom() - frac * ram_band.height(),
                )
            })
            .collect();
        draw_series_pts(&painter, &ram_pts, pal.chart_ram);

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
            draw_series_pts(&painter, &commit_pts, pal.chart_cpu);
            draw_series_pts(&painter, &disk_pts, pal.tag_warn);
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
            draw_series_pts(&painter, &cpu_pts, pal.chart_cpu);
        }
    }

    // Marcadores de eventos B / L / D / E
    for ev in events {
        if ev.ts < start_ts as f64 {
            continue;
        }
        let Some(cat) = &ev.category else {
            continue;
        };
        let glyph = match cat {
            EventCategory::Boost => "B",
            EventCategory::Clean => "L",
            EventCategory::Purge => "D",
            EventCategory::Error => "E",
        };
        let col = if matches!(cat, EventCategory::Error) {
            pal.tag_risk
        } else {
            pal.text_secondary
        };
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
    }

    if samples.is_empty() {
        painter.text(
            ram_band.center(),
            Align2::CENTER_CENTER,
            "Sin muestras aun en este rango de tiempo.",
            FontId::proportional(11.5),
            pal.text_muted,
        );
    }
}

fn draw_series_pts(painter: &egui::Painter, pts: &[Pos2], col: Color32) {
    if pts.len() == 1 {
        painter.rect_filled(Rect::from_center_size(pts[0], Vec2::splat(3.0)), 0.0, col);
        return;
    }
    for win in pts.windows(2) {
        painter.line_segment([win[0], win[1]], Stroke::new(1.4_f32, col));
    }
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
}

/// Dibuja cuadricula 2x2 de medidores radiales con estilo tecnico limpio.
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

    for (idx, g) in gauges.iter().enumerate() {
        let r_i = (idx / 2) as f32;
        let c_i = (idx % 2) as f32;
        let cx = rect.left() + 6.0 + cell_w * c_i + cell_w * 0.5;
        let cy = top + cell_h * r_i + (cell_h - 26.0) * 0.5;
        let center = Pos2::new(cx, cy);

        draw_ring(
            &painter,
            center,
            ring_r,
            1.0,
            Stroke::new(4.5_f32, track_col),
        );
        if g.pct > 0.0 {
            draw_ring(
                &painter,
                center,
                ring_r,
                (g.pct / 100.0).clamp(0.0, 1.0),
                Stroke::new(4.5_f32, g.color),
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
    }
}

fn draw_ring(painter: &egui::Painter, center: Pos2, radius: f32, frac: f32, stroke: Stroke) {
    let steps = 36;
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
