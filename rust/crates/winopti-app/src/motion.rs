//! Motor de minianimaciones sutiles reactivas al puntero (TRODAI Motion para egui).

use std::time::Instant;

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};
use winopti_win32::{is_battery_saver_active, windows_animations_enabled};

use crate::theme::TrodaiPalette;

pub struct MotionPerformanceGuard {
    last_check: Instant,
    os_animations: bool,
    battery_saver: bool,
}

impl Default for MotionPerformanceGuard {
    fn default() -> Self {
        Self {
            last_check: Instant::now(),
            os_animations: windows_animations_enabled(),
            battery_saver: is_battery_saver_active(),
        }
    }
}

impl MotionPerformanceGuard {
    pub fn should_animate(&mut self, heavy_task_active: bool, idle: bool) -> bool {
        // Apagadas en Configuracion, sin interaccion reciente o con una tarea pesada en marcha.
        if heavy_task_active || idle || !crate::widgets::app_animations() {
            return false;
        }
        if self.last_check.elapsed().as_secs_f32() >= 2.0 {
            self.last_check = Instant::now();
            self.os_animations = windows_animations_enabled();
            self.battery_saver = is_battery_saver_active();
        }
        self.os_animations && !self.battery_saver
    }
}

/// Dibuja una malla poligonal 0px sutil reactiva al puntero dentro de `rect`.
pub fn draw_polygonal_mesh(
    painter: &Painter,
    rect: Rect,
    phase: f32,
    pointer_pos: Option<Pos2>,
    pal: &TrodaiPalette,
    opacity_scale: f32,
) {
    let w = rect.width();
    let h = rect.height();
    if w < 12.0 || h < 12.0 {
        return;
    }

    let clipped = painter.with_clip_rect(rect);
    let cols = ((w / 90.0).round() as usize).clamp(2, 12);
    let rows = ((h / 72.0).round() as usize).clamp(2, 8);
    let mut pts = vec![vec![Pos2::ZERO; cols + 1]; rows + 1];

    for (r, row_vec) in pts.iter_mut().enumerate() {
        for (c, cell) in row_vec.iter_mut().enumerate() {
            let mut bx = rect.left() + (c as f32 / cols as f32) * w;
            let mut by = rect.top() + (r as f32 / rows as f32) * h;
            if c > 0 && c < cols && r > 0 && r < rows {
                bx += (phase * 1.1 + c as f32 * 1.3 + r as f32).sin() * (w * 0.030);
                by += (phase * 0.9 + r as f32 * 1.5 + c as f32).cos() * (h * 0.042);
                if let Some(ptr) = pointer_pos {
                    let dx = ptr.x - bx;
                    let dy = ptr.y - by;
                    let dist = dx.hypot(dy);
                    if dist > 1.0 && dist < 240.0 {
                        let pull = (1.0 - dist / 240.0) * 16.0;
                        bx += (dx / dist) * pull;
                        by += (dy / dist) * pull;
                    }
                }
            }
            *cell = Pos2::new(bx, by);
        }
    }

    for r in 0..rows {
        for c in 0..cols {
            let p00 = pts[r][c];
            let p10 = pts[r][c + 1];
            let p01 = pts[r + 1][c];
            let p11 = pts[r + 1][c + 1];
            let pulse = 0.5 + 0.5 * (phase + c as f32 * 0.7 + r as f32 * 0.9).sin();
            let base = if (r + c) % 2 == 0 {
                pal.motion_cyan
            } else {
                pal.motion_blue
            };
            let fill_alpha = ((12.0 + pulse * 26.0) * opacity_scale).clamp(0.0, 255.0) as u8;
            let line_alpha = ((32.0 + pulse * 44.0) * opacity_scale).clamp(0.0, 255.0) as u8;
            let fill = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), fill_alpha);
            let stroke = Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    pal.motion_cyan.r(),
                    pal.motion_cyan.g(),
                    pal.motion_cyan.b(),
                    line_alpha,
                ),
            );
            clipped.add(Shape::convex_polygon(vec![p00, p10, p11], fill, stroke));
            clipped.add(Shape::convex_polygon(vec![p00, p11, p01], fill, stroke));
        }
    }
}
