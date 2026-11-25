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

/// A value dragged to within a hair of the one that changes nothing is
/// that one: the hand cannot find it exactly, and "almost unchanged" is
/// never what was meant.
pub fn settled(value: f32, unchanged: f32, bounds: (f32, f32)) -> f32 {
    if (value - unchanged).abs() < (bounds.1 - bounds.0) * 0.012 {
        unchanged
    } else {
        value
    }
}

/// How a `value_row` is drawn and moved, beyond its name and its number.
#[derive(Clone, Copy)]
pub struct RowHow {
    /// The rail shows a balance between two colours, end to end.
    pub between: Option<(egui::Color32, egui::Color32)>,
    /// The rail's travel is ratios, not differences (a time, a rate). The
    /// low bound must be above zero.
    pub log: bool,
    /// The number can be clicked and typed, to any value, the bounds or
    /// not.
    pub typed: bool,
    /// How much of the row's ink is kept: under 1 for a row that is not in
    /// play now.
    pub strength: f32,
    /// The room the name is given.
    pub name_width: f32,
}

impl Default for RowHow {
    fn default() -> Self {
        Self { between: None, log: false, typed: false, strength: 1.0, name_width: 92.0 }
    }
}

/// What came of a `value_row` this frame.
pub struct Moved {
    pub changed: bool,
    /// A drag or a typed number is under way: do not move the bounds now.
    pub busy: bool,
    pub response: egui::Response,
}

/// Where along a rail (0 to 1) a value sits.
pub fn rail_share(value: f32, bounds: (f32, f32), log: bool) -> f32 {
    let (lo, hi) = bounds;
    let share = if log && lo > 0.0 && hi > lo { (value.max(lo) / lo).ln() / (hi / lo).ln() } else { (value - lo) / (hi - lo) };
    share.clamp(0.0, 1.0)
}

/// The value at a place along a rail.
pub fn rail_value(share: f32, bounds: (f32, f32), log: bool) -> f32 {
    let (lo, hi) = bounds;
    let share = share.clamp(0.0, 1.0);
    if log && lo > 0.0 && hi > lo { lo * (hi / lo).powf(share) } else { lo + share * (hi - lo) }
}

/// One number on a row: its name, a rail, the number. The rail fills from
/// the value that changes nothing to where it is now, so a glance says
/// what was moved and which way. Drag anywhere on the rail (shift: no
/// catching on the unchanged value); a double click puts it back.
pub fn value_row(ui: &mut egui::Ui, name: &str, value: &mut f32, bounds: (f32, f32), unchanged: f32, how: RowHow) -> Moved {
    use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke};
    let was = *value;
    let moved = (*value - unchanged).abs() > 1e-6;
    let width = ui.available_width();
    let (rect, hover) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::hover());
    let name_w = how.name_width.min(width * 0.42);
    let number_w = 50.0;
    let grab = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - number_w, rect.bottom()));
    let response = ui.interact(grab, hover.id.with("rail"), egui::Sense::click_and_drag());
    let rail = egui::Rect::from_min_max(egui::pos2(rect.left() + name_w, rect.center().y - 1.5), egui::pos2(rect.right() - number_w - 4.0, rect.center().y + 1.5));
    let x_of = |v: f32| rail.left() + rail_share(v, bounds, how.log) * rail.width();

    if response.double_clicked() {
        *value = unchanged;
    } else if response.dragged() || response.is_pointer_button_down_on() {
        if let Some(at) = response.interact_pointer_pos() {
            let under_the_pointer = rail_value((at.x - rail.left()) / rail.width(), bounds, how.log);
            let free = how.log || ui.input(|i| i.modifiers.shift);
            *value = if free { under_the_pointer } else { settled(under_the_pointer, unchanged, bounds) };
        }
    }

    let faded = |c: Color32| if how.strength < 1.0 { c.gamma_multiply(how.strength) } else { c };
    let painter = ui.painter_at(rect);
    let lit = response.hovered() || response.dragged();
    let ink = if moved || lit { Color32::WHITE } else { Color32::from_gray(176) };
    let name_room = egui::Rect::from_min_max(rect.min, egui::pos2(rect.left() + name_w - 6.0, rect.bottom()));
    painter.with_clip_rect(name_room).text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, name, FontId::new(12.0, FontFamily::Proportional), faded(ink));
    match how.between {
        Some((from, to)) => {
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(rail.left_top(), from);
            mesh.colored_vertex(rail.right_top(), to);
            mesh.colored_vertex(rail.right_bottom(), to);
            mesh.colored_vertex(rail.left_bottom(), from);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(egui::Shape::mesh(mesh));
        }
        None => {
            painter.rect_filled(rail, CornerRadius::same(1), Color32::from_gray(if lit { 62 } else { 48 }));
            let (a, b) = (x_of(unchanged).min(x_of(*value)), x_of(unchanged).max(x_of(*value)));
            if b - a > 0.5 {
                painter.rect_filled(egui::Rect::from_min_max(egui::pos2(a, rail.top()), egui::pos2(b, rail.bottom())), CornerRadius::same(1), faded(theme::accent()));
            }
        }
    }
    let home = x_of(unchanged);
    painter.line_segment([egui::pos2(home, rail.center().y - 4.0), egui::pos2(home, rail.center().y + 4.0)], Stroke::new(1.0f32, Color32::from_gray(96)));
    let handle = egui::Rect::from_center_size(egui::pos2(x_of(*value), rail.center().y), egui::vec2(4.0, 13.0));
    painter.rect_filled(handle, CornerRadius::same(2), faded(if lit { Color32::WHITE } else { Color32::from_gray(214) }));

    let number_ink = faded(if moved { theme::accent() } else { theme::dim() });
    let mut busy = response.dragged();
    if how.typed {
        let room = egui::Rect::from_min_max(egui::pos2(rect.right() - number_w, rect.top() + 1.0), egui::pos2(rect.right(), rect.bottom() - 1.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let style = ui.style_mut();
        style.drag_value_text_style = egui::TextStyle::Monospace;
        style.spacing.button_padding = egui::vec2(0.0, 1.0);
        style.spacing.interact_size.x = 0.0;
        style.visuals.override_text_color = Some(number_ink);
        style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        let span = (bounds.1 - bounds.0).abs().max(1e-6) as f64;
        let number = ui.add(egui::DragValue::new(value).speed(span / 300.0).min_decimals(2).max_decimals(3).update_while_editing(false)).on_hover_text("click to type a number; drag for fine steps");
        busy = busy || number.dragged() || number.has_focus();
    } else {
        painter.text(egui::pos2(rect.right(), rect.center().y), egui::Align2::RIGHT_CENTER, format!("{:.2}", *value), FontId::new(11.0, FontFamily::Monospace), number_ink);
    }
    Moved { changed: *value != was, busy, response }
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
    fn a_rail_gives_back_the_value_it_was_given_straight_or_by_ratio() {
        for v in [0.1f32, 0.5, 1.0, 4.0, 10.0] {
            let by_ratio = rail_value(rail_share(v, (0.1, 10.0), true), (0.1, 10.0), true);
            assert!((by_ratio - v).abs() < 1e-4, "{v} came back {by_ratio}");
        }
        assert!((rail_share(1.0, (0.1, 10.0), true) - 0.5).abs() < 1e-5, "by ratio, 1 is midway from 0.1 to 10");
        assert!((rail_value(0.25, (-2.0, 2.0), false) + 1.0).abs() < 1e-6);
        assert_eq!(rail_share(99.0, (0.0, 5.0), false), 1.0);
    }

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
