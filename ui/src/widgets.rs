//! The widgets a knob renders as, and the readouts.

use std::ops::RangeInclusive;

use weresocool_shared::CtlScale;

use crate::theme;

/// A slider over the knob's range. The range is the knob's own (the
/// parser widens it to hold the init), so it never moves under the thumb:
/// a visible range that grew to twice the value on release put the thumb
/// back at the middle every time a `mix` was dragged past a half — which
/// looked exactly like the value snapping back.
///
/// The thumb moves along the knob's travel, not its value: a `Log` knob's
/// throw is ratios, so the middle of a cutoff from 1 to 100 is 10.
pub fn slider(ui: &mut egui::Ui, value: &mut f64, range: RangeInclusive<f64>, scale: CtlScale) -> egui::Response {
    let (lo, hi) = (*range.start(), *range.end());
    let mut u = scale.to_travel(*value, lo, hi);
    let r = ui.add(egui::Slider::new(&mut u, 0.0..=1.0).show_value(false));
    if r.changed() {
        *value = scale.from_travel(u, lo, hi);
    }
    r
}

/// A knob: drag up to raise, shift for fine, double-click for the init.
/// Painted as a three-quarter arc with the value's share in the accent.
pub fn knob(ui: &mut egui::Ui, value: &mut f64, range: RangeInclusive<f64>, init: f64, scale: CtlScale) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let px_per_throw = if fine { 1500.0 } else { 150.0 };
        let before = *value;
        let u = scale.to_travel(*value, lo, hi) - resp.drag_delta().y as f64 / px_per_throw;
        *value = scale.from_travel(u, lo, hi);
        if *value != before {
            resp.mark_changed();
        }
    }
    if resp.double_clicked() && *value != init {
        *value = init;
        resp.mark_changed();
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let c = rect.center();
    let r = rect.width() * 0.42;
    let t = scale.to_travel(*value, lo, hi) as f32;
    let a0 = 135f32.to_radians();
    let a1 = 405f32.to_radians();
    let arc = |from: f32, to: f32, col: egui::Color32| {
        let n = 24;
        let pts: Vec<egui::Pos2> = (0..=n)
            .map(|k| {
                let a = from + (to - from) * k as f32 / n as f32;
                c + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        egui::Shape::line(pts, egui::Stroke::new(3.0f32, col))
    };
    let painter = ui.painter_at(rect);
    painter.add(arc(a0, a1, egui::Color32::from_gray(50)));
    if t > 0.0 {
        painter.add(arc(a0, a0 + (a1 - a0) * t, theme::accent()));
    }
    let a = a0 + (a1 - a0) * t;
    painter.line_segment(
        [c + egui::vec2(a.cos(), a.sin()) * (r * 0.45), c + egui::vec2(a.cos(), a.sin()) * r],
        egui::Stroke::new(2.0f32, theme::playhead()),
    );
    resp
}

/// A value as the language writes it: `2`, `3/2`, `0.35`.
pub fn fmt_value(v: f64, step: Option<f64>) -> String {
    weresocool_shared::rational_text(v, step)
}

/// `m:ss.s`
pub fn fmt_time(secs: f64) -> String {
    let secs = secs.max(0.0);
    let m = (secs / 60.0).floor() as u64;
    let s = secs - m as f64 * 60.0;
    format!("{m}:{s:04.1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_a_clock() {
        assert_eq!(fmt_time(0.0), "0:00.0");
        assert_eq!(fmt_time(75.25), "1:15.2");
        assert_eq!(fmt_time(625.0), "10:25.0");
    }

    #[test]
    fn values_read_like_the_language() {
        assert_eq!(fmt_value(1.5, None), "3/2");
        assert_eq!(fmt_value(2.0, None), "2");
        assert_eq!(fmt_value(0.35, None), "7/20");
    }
}
