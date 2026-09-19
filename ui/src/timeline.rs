//! The timeline: a scrub track with a playhead and two loop handles.
//!
//! Ported from kintaro's scrub bar, whose choices stand: the playhead
//! previews while dragged and seeks on release (continuous scrubbing is
//! its own engineering problem); the loop handles apply live, because the
//! engine's `set_loop_region` is cheap and does not drain the queue; the
//! handles are clamped a few pixels inside the track so the extremes stay
//! grabbable; and a wide hit radius makes thin handles easy to catch.

use crate::theme;
use crate::UiAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrubDrag {
    Playhead,
    LoopIn,
    LoopOut,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrubState {
    pub sample_rate: f64,
    pub total_samples: Option<usize>,
    /// The playhead, folded into the piece by the host (the engine's
    /// counter grows without bound in loop play).
    pub current_samples: usize,
    /// While the playhead is being dragged, where it is shown.
    pub drag_preview: Option<usize>,
    pub drag_target: Option<ScrubDrag>,
    /// In samples. Shown at its place whether or not it is on.
    pub loop_region: Option<(usize, usize)>,
    pub loop_enabled: bool,
}

impl Default for ScrubState {
    fn default() -> Self {
        Self { sample_rate: 48_000.0, total_samples: None, current_samples: 0, drag_preview: None, drag_target: None, loop_region: None, loop_enabled: false }
    }
}

impl ScrubState {
    pub fn shown_samples(&self) -> usize {
        self.drag_preview.unwrap_or(self.current_samples)
    }

    /// The loop as the engine should see it.
    pub fn loop_action(&self) -> UiAction {
        UiAction::SetLoop(if self.loop_enabled { self.loop_region } else { None })
    }
}

/// The track's coordinate system: seconds to x and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub left: f32,
    pub width: f32,
    pub total_secs: f32,
}

impl Geometry {
    pub fn x_of(&self, secs: f32) -> f32 {
        self.left + (secs / self.total_secs).clamp(0.0, 1.0) * self.width
    }

    pub fn secs_of(&self, x: f32) -> f32 {
        ((x - self.left) / self.width).clamp(0.0, 1.0) * self.total_secs
    }

    /// A handle's x, kept inside the track so it can be grabbed at the ends.
    pub fn handle_x(&self, secs: f32) -> f32 {
        self.x_of(secs).clamp(self.left + 3.0, self.left + self.width - 3.0)
    }
}

const TRACK_H: f32 = 28.0;
const HIT: f32 = 18.0;

/// Draw the timeline and collect what it asks for.
pub fn timeline(ui: &mut egui::Ui, scrub: &mut ScrubState, actions: &mut Vec<UiAction>) {
    let Some(total) = scrub.total_samples.filter(|t| *t > 0) else {
        ui.label(egui::RichText::new("no render").weak());
        return;
    };
    let sr = scrub.sample_rate.max(1.0) as f32;
    let total_secs = (total as f32 / sr).max(0.001);
    let height = TRACK_H;

    ui.horizontal(|ui| {
        let cur = scrub.shown_samples() as f32 / sr;
        ui.label(egui::RichText::new(crate::widgets::fmt_time(cur as f64)).monospace());
        let w = (ui.available_width() - 72.0).max(40.0);
        let (rect, response) = ui.allocate_exact_size(egui::vec2(w, height), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        let track_rect = rect;
        let strip = egui::Rect::from_min_max(
            egui::pos2(rect.left(), track_rect.center().y - 6.0),
            egui::pos2(rect.right(), track_rect.center().y + 6.0),
        );
        let geo = Geometry { left: strip.left(), width: strip.width().max(1.0), total_secs };
        let to_samples = |secs: f32| ((secs * sr) as usize).min(total);

        // ── track ────────────────────────────────────────────────────
        painter.rect_filled(strip, egui::CornerRadius::same(3), theme::track());
        let (in_secs, out_secs) = match scrub.loop_region {
            Some((a, b)) if b > a => (a as f32 / sr, b as f32 / sr),
            _ => (0.0, total_secs),
        };
        let in_hx = geo.handle_x(in_secs);
        let out_hx = geo.handle_x(out_secs);
        if scrub.loop_enabled {
            let shade = egui::Rect::from_min_max(egui::pos2(in_hx, strip.top()), egui::pos2(out_hx, strip.bottom()));
            painter.rect_filled(shade, egui::CornerRadius::ZERO, theme::accent_dim());
        }
        let hcol = if scrub.loop_enabled { theme::accent() } else { theme::dim() };
        for hx in [in_hx, out_hx] {
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(hx - 2.0, track_rect.top()), egui::pos2(hx + 2.0, track_rect.bottom())),
                egui::CornerRadius::same(2),
                hcol,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(hx - 6.0, track_rect.top()), egui::pos2(hx + 6.0, track_rect.top() + 10.0)),
                egui::CornerRadius::same(3),
                hcol,
            );
        }
        if let Some(hp) = response.hover_pos() {
            if hp.y >= track_rect.top() && ((hp.x - in_hx).abs() <= HIT || (hp.x - out_hx).abs() <= HIT) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
        }
        let ph_x = geo.x_of(scrub.shown_samples() as f32 / sr).clamp(rect.left(), rect.right());
        painter.line_segment(
            [egui::pos2(ph_x, track_rect.top()), egui::pos2(ph_x, track_rect.bottom())],
            egui::Stroke::new(2.0f32, theme::playhead()),
        );

        // ── interaction ──────────────────────────────────────────────
        let on_track = |_p: egui::Pos2| true;
        if response.drag_started() {
            if let Some(p) = response.interact_pointer_pos() {
                if on_track(p) {
                    let din = (p.x - in_hx).abs();
                    let dout = (p.x - out_hx).abs();
                    let target = if din <= HIT && din <= dout {
                        ScrubDrag::LoopIn
                    } else if dout <= HIT {
                        ScrubDrag::LoopOut
                    } else {
                        ScrubDrag::Playhead
                    };
                    if target != ScrubDrag::Playhead && scrub.loop_region.is_none_or(|(a, b)| b <= a) {
                        scrub.loop_region = Some((0, total));
                    }
                    scrub.drag_target = Some(target);
                }
            }
        }
        if response.dragged() {
            if let Some(p) = response.interact_pointer_pos() {
                match scrub.drag_target {
                    Some(ScrubDrag::LoopIn) | Some(ScrubDrag::LoopOut) => {
                        let (a, b) = scrub.loop_region.unwrap_or((0, total));
                        let s = to_samples(geo.secs_of(p.x));
                        let min_gap = (0.1 * sr) as usize;
                        let region = if scrub.drag_target == Some(ScrubDrag::LoopIn) {
                            (s.min(b.saturating_sub(min_gap)), b)
                        } else {
                            (a, s.max((a + min_gap).min(total)).min(total))
                        };
                        scrub.loop_region = Some(region);
                        let eps = (0.05 * sr) as usize;
                        scrub.loop_enabled = region.0 > eps || region.1 + eps < total;
                        actions.push(scrub.loop_action());
                    }
                    Some(ScrubDrag::Playhead) => scrub.drag_preview = Some(to_samples(geo.secs_of(p.x))),
                    None => {}
                }
            }
        }
        if response.drag_stopped() {
            if matches!(scrub.drag_target, Some(ScrubDrag::Playhead)) {
                if let Some(t) = scrub.drag_preview.take() {
                    actions.push(UiAction::Seek(t));
                }
            }
            scrub.drag_target = None;
        }
        if response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                let on_handle = (p.x - in_hx).abs() <= HIT || (p.x - out_hx).abs() <= HIT;
                if on_track(p) && !on_handle {
                    actions.push(UiAction::Seek(to_samples(geo.secs_of(p.x))));
                }
            }
        }

        ui.label(egui::RichText::new(format!("/ {}", crate::widgets::fmt_time(total_secs as f64))).monospace().weak());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_round_trips_and_clamps() {
        let g = Geometry { left: 100.0, width: 400.0, total_secs: 10.0 };
        assert_eq!(g.x_of(0.0), 100.0);
        assert_eq!(g.x_of(10.0), 500.0);
        assert_eq!(g.x_of(25.0), 500.0, "clamped");
        assert!((g.secs_of(300.0) - 5.0).abs() < 1e-6);
        assert_eq!(g.secs_of(0.0), 0.0);
        assert_eq!(g.handle_x(0.0), 103.0);
        assert_eq!(g.handle_x(10.0), 497.0);
    }

    #[test]
    fn clicking_the_track_seeks_there() {
        let ctx = egui::Context::default();
        let mut scrub = ScrubState { total_samples: Some(96_000), ..Default::default() };
        let mut actions = Vec::new();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 200.0));
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let _ = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| timeline(ui, &mut scrub, &mut actions));
        });
        let pos = egui::pos2(400.0, 22.0);
        input.events.push(egui::Event::PointerMoved(pos));
        input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        let _ = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| timeline(ui, &mut scrub, &mut actions));
        });
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| timeline(ui, &mut scrub, &mut actions));
        });
        let seek = actions.iter().find_map(|a| if let UiAction::Seek(t) = a { Some(*t) } else { None });
        let t = seek.expect("a click on the track seeks");
        assert!(t > 20_000 && t < 76_000, "roughly the middle: {t}");
    }
}
