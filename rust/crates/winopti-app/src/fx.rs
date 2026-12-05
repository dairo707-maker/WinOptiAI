//! Animaciones sobrias TRODAI (145-650 ms, easing OutCubic/OutQuint/OutQuad), pulso y UndoToast.

use std::time::Instant;

use egui::{Align2, Area, Color32, Context, Order, Rounding, Stroke, Vec2};

use crate::help::WithHelp;
use crate::icons::{IconAtlas, IconId};
use crate::theme::TrodaiPalette;
use crate::widgets::{trodai_button, ActionRole};

pub fn ease_out_cubic(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x * x
}

pub fn ease_out_quint(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x * x * x * x
}

pub fn ease_out_quad(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x
}

/// Transicion horizontal sutil (145 ms OutCubic) al cambiar de vista sin perder nitidez.
#[derive(Default)]
pub struct ViewTransitionState {
    started: Option<Instant>,
    last_tab_idx: usize,
}

impl ViewTransitionState {
    const DURATION_SECS: f32 = 0.145;

    pub fn notify_tab(&mut self, tab_idx: usize, animate: bool) {
        if tab_idx != self.last_tab_idx {
            self.last_tab_idx = tab_idx;
            self.started = if animate { Some(Instant::now()) } else { None };
        }
    }

    /// Devuelve `(offset_x_px, opacity)` e impulsa repintado mientras corre.
    pub fn frame_params(&mut self, ctx: &Context, animate: bool) -> (f32, f32) {
        if !animate {
            self.started = None;
            return (0.0, 1.0);
        }
        let Some(t0) = self.started else {
            return (0.0, 1.0);
        };
        let progress = (t0.elapsed().as_secs_f32() / Self::DURATION_SECS).clamp(0.0, 1.0);
        if progress >= 1.0 {
            self.started = None;
            return (0.0, 1.0);
        }
        ctx.request_repaint();
        let e = ease_out_cubic(progress);
        (14.0 * (1.0 - e), 0.72 + 0.28 * e)
    }
}

/// Animacion de la pildora lateral deslizante (190 ms OutQuint, identica a SlidingNavPanel).
#[derive(Default)]
pub struct SidebarPillState {
    initialized: bool,
    from_y: f32,
    target_y: f32,
    current_y: f32,
    started: Option<Instant>,
}

impl SidebarPillState {
    const DURATION_SECS: f32 = 0.190;

    pub fn step(&mut self, ctx: &Context, target_y: f32, animate: bool) -> f32 {
        if !self.initialized {
            self.initialized = true;
            self.from_y = target_y;
            self.target_y = target_y;
            self.current_y = target_y;
            return target_y;
        }
        if (target_y - self.target_y).abs() > 0.5 {
            self.from_y = self.current_y;
            self.target_y = target_y;
            self.started = if animate { Some(Instant::now()) } else { None };
            if !animate {
                self.current_y = target_y;
            }
        }
        if let Some(t0) = self.started {
            if !animate {
                self.started = None;
                self.current_y = self.target_y;
                return self.current_y;
            }
            let p = (t0.elapsed().as_secs_f32() / Self::DURATION_SECS).clamp(0.0, 1.0);
            if p >= 1.0 {
                self.started = None;
                self.current_y = self.target_y;
            } else {
                ctx.request_repaint();
                let e = ease_out_quint(p);
                self.current_y = self.from_y + (self.target_y - self.from_y) * e;
            }
        } else {
            self.current_y = self.target_y;
        }
        self.current_y
    }
}

/// Pulso visual breve (650 ms OutQuad) sobre la pestana Cuarentena al recibir archivos.
#[derive(Default)]
pub struct TabPulseState {
    started: Option<Instant>,
}

impl TabPulseState {
    const DURATION_SECS: f32 = 0.650;

    pub fn trigger(&mut self) {
        self.started = Some(Instant::now());
    }

    pub fn strength(&mut self, ctx: &Context, animate: bool) -> f32 {
        if !animate {
            self.started = None;
            return 0.0;
        }
        let Some(t0) = self.started else {
            return 0.0;
        };
        let p = (t0.elapsed().as_secs_f32() / Self::DURATION_SECS).clamp(0.0, 1.0);
        if p >= 1.0 {
            self.started = None;
            return 0.0;
        }
        ctx.request_repaint();
        1.0 - ease_out_quad(p)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastPhase {
    Hidden,
    Showing,
    Dismissing,
}

/// Aviso flotante abajo a la derecha: desliza 220 ms al aparecer y permite Deshacer (7 s).
pub struct UndoToastState {
    phase: ToastPhase,
    started: Instant,
    message: String,
    undo_ids: Vec<String>,
    timeout_secs: f32,
}

impl Default for UndoToastState {
    fn default() -> Self {
        Self {
            phase: ToastPhase::Hidden,
            started: Instant::now(),
            message: String::new(),
            undo_ids: Vec::new(),
            timeout_secs: 7.0,
        }
    }
}

impl UndoToastState {
    const SLIDE_IN_SECS: f32 = 0.220;
    const FADE_OUT_SECS: f32 = 0.180;

    pub fn show(&mut self, message: impl Into<String>, undo_ids: Vec<String>) {
        self.message = message.into();
        self.undo_ids = undo_ids;
        self.phase = ToastPhase::Showing;
        self.started = Instant::now();
    }

    pub fn dismiss(&mut self, animate: bool) {
        if self.phase == ToastPhase::Hidden {
            return;
        }
        if !animate {
            self.phase = ToastPhase::Hidden;
        } else if self.phase == ToastPhase::Showing {
            self.phase = ToastPhase::Dismissing;
            self.started = Instant::now();
        }
    }

    /// Dibuja el toast; si el usuario pulsa "Deshacer", devuelve los `item_id` a restaurar.
    pub fn ui(
        &mut self,
        ctx: &Context,
        icons: &mut IconAtlas,
        pal: &TrodaiPalette,
        animate: bool,
    ) -> Option<Vec<String>> {
        let elapsed = self.started.elapsed().as_secs_f32();
        let (slide_y, opacity) = match self.phase {
            ToastPhase::Hidden => return None,
            ToastPhase::Showing => {
                if elapsed >= self.timeout_secs {
                    self.dismiss(animate);
                    if self.phase == ToastPhase::Hidden {
                        return None;
                    }
                    (0.0_f32, 1.0_f32)
                } else {
                    let sy = if animate && elapsed < Self::SLIDE_IN_SECS {
                        ctx.request_repaint();
                        18.0 * (1.0 - ease_out_cubic(elapsed / Self::SLIDE_IN_SECS))
                    } else {
                        0.0
                    };
                    (sy, 1.0_f32)
                }
            }
            ToastPhase::Dismissing => {
                if !animate || elapsed >= Self::FADE_OUT_SECS {
                    self.phase = ToastPhase::Hidden;
                    return None;
                }
                ctx.request_repaint();
                (0.0, 1.0 - (elapsed / Self::FADE_OUT_SECS).clamp(0.0, 1.0))
            }
        };

        let mut undo_clicked = false;
        let mut close_clicked = false;
        Area::new(egui::Id::new("winopti_undo_toast"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-22.0, -18.0 + slide_y))
            .show(ctx, |ui| {
                ui.set_opacity(opacity);
                egui::Frame::none()
                    .fill(pal.bg_glass_elevated)
                    .stroke(Stroke::new(1.0_f32, pal.border_strong))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .rounding(Rounding::ZERO)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&self.message)
                                    .size(12.0)
                                    .color(pal.text_primary),
                            );
                            if !self.undo_ids.is_empty()
                                && trodai_button(
                                    ui,
                                    icons,
                                    pal,
                                    "Deshacer",
                                    Some(IconId::Check),
                                    ActionRole::Restore,
                                    true,
                                )
                                .clicked()
                            {
                                undo_clicked = true;
                            }
                            if trodai_button(
                                ui,
                                icons,
                                pal,
                                "",
                                Some(IconId::Close),
                                ActionRole::Ghost,
                                true,
                            )
                            .help("Cerrar aviso")
                            .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    });
            });

        if undo_clicked {
            let ids = std::mem::take(&mut self.undo_ids);
            self.dismiss(animate);
            return Some(ids);
        }
        if close_clicked {
            self.dismiss(animate);
        }
        let _ = Color32::TRANSPARENT;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_hit_endpoints_and_monotonic_bounds() {
        for f in [ease_out_cubic, ease_out_quint, ease_out_quad] {
            assert!((f(0.0) - 0.0).abs() < 1e-6);
            assert!((f(1.0) - 1.0).abs() < 1e-6);
            assert!(f(0.5) > 0.5 && f(0.5) < 1.0);
        }
    }

    #[test]
    fn undo_toast_lifecycle_transitions_cleanly() {
        let mut toast = UndoToastState::default();
        assert_eq!(toast.phase, ToastPhase::Hidden);
        toast.show("Movido a Cuarentena: test.tmp", vec!["id-1".into()]);
        assert_eq!(toast.phase, ToastPhase::Showing);
        assert_eq!(toast.undo_ids, vec!["id-1".to_string()]);
        toast.dismiss(false);
        assert_eq!(toast.phase, ToastPhase::Hidden);
    }
}
