//! A grading panel's controls, drawn: a slider that fills from the value
//! that changes nothing, tone curves with points to drag, and colour wheels
//! with a puck. Each works on plain numbers, so a host maps them onto
//! whatever it keeps (kintaro: the slots of a `ColorGrade`).

use crate::theme;
use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke};

/// What a slider's rail shows from one end to the other, when the control
/// is a balance between two colours.
pub type Between = (Color32, Color32);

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

/// One control on a row: its name, a rail, its number. The rail fills from
/// where the control changes nothing to where it is now, so a glance says
/// what was moved and which way. Drag anywhere on the rail; a double click
/// puts it back. Returns whether it was changed.
pub fn row(ui: &mut egui::Ui, name: &str, value: &mut f32, bounds: (f32, f32), unchanged: f32, between: Option<Between>) -> bool {
    let (lo, hi) = bounds;
    let was = *value;
    let moved = (*value - unchanged).abs() > 1e-6;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), egui::Sense::click_and_drag());
    let name_w = 92.0_f32.min(width * 0.36);
    let number_w = 46.0;
    let rail = egui::Rect::from_min_max(egui::pos2(rect.left() + name_w, rect.center().y - 1.5), egui::pos2(rect.right() - number_w, rect.center().y + 1.5));
    let x_of = |v: f32| rail.left() + ((v - lo) / (hi - lo)).clamp(0.0, 1.0) * rail.width();

    if response.double_clicked() {
        *value = unchanged;
    } else if response.dragged() || response.is_pointer_button_down_on() {
        if let Some(at) = response.interact_pointer_pos() {
            let under_the_pointer = lo + ((at.x - rail.left()) / rail.width()).clamp(0.0, 1.0) * (hi - lo);
            *value = settled(under_the_pointer, unchanged, bounds);
        }
    }

    let painter = ui.painter_at(rect);
    let lit = response.hovered() || response.dragged();
    let ink = if moved || lit { Color32::WHITE } else { theme::dim() };
    painter.text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, name, FontId::new(12.0, FontFamily::Proportional), ink);
    match between {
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
                painter.rect_filled(egui::Rect::from_min_max(egui::pos2(a, rail.top()), egui::pos2(b, rail.bottom())), CornerRadius::same(1), theme::accent());
            }
        }
    }
    let home = x_of(unchanged);
    painter.line_segment([egui::pos2(home, rail.center().y - 4.0), egui::pos2(home, rail.center().y + 4.0)], Stroke::new(1.0f32, Color32::from_gray(96)));
    let handle = egui::Rect::from_center_size(egui::pos2(x_of(*value), rail.center().y), egui::vec2(4.0, 13.0));
    painter.rect_filled(handle, CornerRadius::same(2), if lit { Color32::WHITE } else { Color32::from_gray(214) });
    painter.text(egui::pos2(rect.right(), rect.center().y), egui::Align2::RIGHT_CENTER, format!("{:.2}", *value), FontId::new(11.0, FontFamily::Monospace), if moved { theme::accent() } else { theme::dim() });
    *value != was
}

/// One tone curve: the name on its tab, the colour it is drawn in (none:
/// the accent), and what brightness 0, 1/4, 1/2, 3/4 and 1 come out at.
pub struct Curve<'a> {
    pub name: &'a str,
    pub ink: Option<[u8; 3]>,
    pub points: [f32; 5],
}

/// The brightness a curve through five evenly spaced points gives at `x`.
pub fn curve_at(points: [f32; 5], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) * 4.0;
    let i = (x.floor() as usize).min(3);
    let t = x - i as f32;
    let k = [2.0 * points[0] - points[1], points[0], points[1], points[2], points[3], points[4], 2.0 * points[4] - points[3]];
    let (a, b, c, d) = (k[i], k[i + 1], k[i + 2], k[i + 3]);
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// The curves on one plot. With more than one, tabs choose which is in
/// hand; the others stay drawn, fainter, behind it. Drag a point up and
/// down; a double click puts it back on the straight line.
pub fn curves(ui: &mut egui::Ui, salt: impl std::hash::Hash, curves: &mut [Curve]) {
    if curves.is_empty() {
        return;
    }
    let remembered = ui.id().with(("curve in hand", salt));
    let mut in_hand: usize = ui.data(|d| d.get_temp(remembered)).unwrap_or(0).min(curves.len() - 1);
    if curves.len() > 1 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (n, curve) in curves.iter().enumerate() {
                if theme::tab(ui, curve.name, n == in_hand).clicked() {
                    in_hand = n;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(remembered, in_hand));
    }
    let size = egui::vec2(ui.available_width(), (ui.available_width() * 0.46).clamp(110.0, 170.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect.expand(6.0));
    let faint = theme::dim();
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgba_unmultiplied(0, 0, 0, 110));
    painter.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22)), egui::StrokeKind::Inside);
    for q in 1..4 {
        let f = q as f32 / 4.0;
        painter.vline(rect.left() + f * rect.width(), rect.y_range(), Stroke::new(1.0f32, faint.gamma_multiply(0.2)));
        painter.hline(rect.x_range(), rect.bottom() - f * rect.height(), Stroke::new(1.0f32, faint.gamma_multiply(0.2)));
    }
    painter.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0f32, faint.gamma_multiply(0.35)));
    let place = |x: f32, y: f32| egui::pos2(rect.left() + x * rect.width(), rect.bottom() - y.clamp(0.0, 1.0) * rect.height());
    let ink = |curve: &Curve| match curve.ink {
        Some([r, g, b]) => Color32::from_rgb(r, g, b),
        None => theme::accent(),
    };

    let mut grabbed = None;
    for n in 0..5 {
        let x = n as f32 / 4.0;
        let grab = egui::Rect::from_center_size(place(x, curves[in_hand].points[n]), egui::vec2(22.0, 22.0));
        let response = ui.interact(grab, ui.id().with(("curve point", remembered, n)), egui::Sense::click_and_drag());
        if response.dragged() {
            curves[in_hand].points[n] = (curves[in_hand].points[n] - response.drag_delta().y / rect.height()).clamp(0.0, 1.0);
        }
        if response.double_clicked() {
            curves[in_hand].points[n] = x;
        }
        if response.hovered() || response.dragged() {
            grabbed = Some(n);
        }
    }

    let order = (0..curves.len()).filter(|n| *n != in_hand).chain(std::iter::once(in_hand));
    for n in order {
        let held = n == in_hand;
        let points = curves[n].points;
        let line: Vec<egui::Pos2> = (0..=96).map(|i| { let x = i as f32 / 96.0; place(x, curve_at(points, x)) }).collect();
        let colour = if held { ink(&curves[n]) } else { ink(&curves[n]).gamma_multiply(0.3) };
        painter.add(egui::Shape::line(line, Stroke::new(if held { 1.75f32 } else { 1.0f32 }, colour)));
        if held {
            for (p, y) in points.iter().enumerate() {
                let at = place(p as f32 / 4.0, *y);
                let big = grabbed == Some(p);
                painter.circle_filled(at, if big { 6.0 } else { 4.5 }, Color32::from_rgb(13, 14, 18));
                painter.circle_stroke(at, if big { 6.0 } else { 4.5 }, Stroke::new(1.5f32, if big { Color32::WHITE } else { colour }));
            }
        }
    }
    ui.add_space(4.0);
}

/// One colour wheel: its name, and where its puck is (which colour, in
/// turns, and how much of it).
pub struct Wheel<'a> {
    pub name: &'a str,
    pub hue: f32,
    pub amount: f32,
}

/// Where on a wheel a hue (in turns) and an amount put the puck, as a
/// step from the centre in wheel radii: red to the right, and round
/// anticlockwise as the hue grows.
pub fn puck_at(hue: f32, amount: f32) -> (f32, f32) {
    let turn = hue * std::f32::consts::TAU;
    (amount * turn.cos(), -amount * turn.sin())
}

/// The hue and amount a puck at this step from the centre stands for.
pub fn puck_means(dx: f32, dy: f32) -> (f32, f32) {
    let amount = (dx * dx + dy * dy).sqrt().min(1.0);
    let hue = ((-dy).atan2(dx) / std::f32::consts::TAU).rem_euclid(1.0);
    (hue, amount)
}

/// The colour a hue (in turns) is at the wheel's rim.
pub fn rim_colour(hue: f32) -> Color32 {
    let part = |shift: f32| (((hue + shift).rem_euclid(1.0) * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0);
    Color32::from_rgb((part(0.0) * 255.0) as u8, (part(2.0 / 3.0) * 255.0) as u8, (part(1.0 / 3.0) * 255.0) as u8)
}

/// The wheels side by side, each a disc of every colour with a puck to drag
/// toward one. A double click puts the puck back in the middle.
pub fn wheels(ui: &mut egui::Ui, wheels: &mut [Wheel]) {
    if wheels.is_empty() {
        return;
    }
    let each = ui.available_width() / wheels.len() as f32;
    let radius = (each * 0.5 - 8.0).clamp(24.0, 46.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), radius * 2.0 + 26.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    for (n, wheel) in wheels.iter_mut().enumerate() {
        let centre = egui::pos2(rect.left() + each * (n as f32 + 0.5), rect.top() + radius + 2.0);
        let disc = egui::Rect::from_center_size(centre, egui::vec2(radius * 2.0, radius * 2.0));
        let response = ui.interact(disc, ui.id().with(("colour wheel", n)), egui::Sense::click_and_drag());
        if response.double_clicked() {
            wheel.amount = 0.0;
        } else if response.dragged() || response.is_pointer_button_down_on() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let step = (pointer - centre) / radius;
                let (hue, amount) = puck_means(step.x, step.y);
                wheel.hue = hue;
                wheel.amount = settled(amount, 0.0, (0.0, 3.4));
            }
        }

        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(centre, Color32::from_gray(46));
        let around = 64;
        for k in 0..=around {
            let hue = k as f32 / around as f32;
            let (dx, dy) = puck_at(hue, 1.0);
            mesh.colored_vertex(centre + egui::vec2(dx, dy) * radius, rim_colour(hue).gamma_multiply(0.62));
        }
        for k in 0..around {
            mesh.add_triangle(0, k + 1, k + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
        let lit = response.hovered() || response.dragged();
        painter.circle_stroke(centre, radius, Stroke::new(1.0f32, Color32::from_rgba_unmultiplied(255, 255, 255, if lit { 90 } else { 36 })));
        painter.line_segment([centre - egui::vec2(3.0, 0.0), centre + egui::vec2(3.0, 0.0)], Stroke::new(1.0f32, Color32::from_black_alpha(120)));
        painter.line_segment([centre - egui::vec2(0.0, 3.0), centre + egui::vec2(0.0, 3.0)], Stroke::new(1.0f32, Color32::from_black_alpha(120)));

        let (px, py) = puck_at(wheel.hue, wheel.amount.clamp(0.0, 1.0));
        let puck = centre + egui::vec2(px, py) * radius;
        painter.circle_filled(puck, 5.5, Color32::from_black_alpha(160));
        painter.circle_filled(puck, 4.0, Color32::WHITE);
        let moved = wheel.amount > 0.0;
        let said = if moved { format!("{}  {:.0}%", wheel.name, wheel.amount * 100.0) } else { wheel.name.to_string() };
        painter.text(egui::pos2(centre.x, rect.bottom() - 9.0), egui::Align2::CENTER_CENTER, said, FontId::new(11.0, FontFamily::Proportional), if moved { Color32::WHITE } else { theme::dim() });
    }
    ui.add_space(2.0);
}

/// One of a grade's numbers, as the panel is handed it: the key the piece
/// writes it by, where it is, how far it goes, and where it changes nothing.
pub struct Control<'a> {
    pub key: &'a str,
    pub value: f32,
    pub bounds: (f32, f32),
    pub unchanged: f32,
}

const COOL_TO_WARM: Between = (Color32::from_rgb(70, 120, 230), Color32::from_rgb(240, 150, 60));
const GREEN_TO_MAGENTA: Between = (Color32::from_rgb(90, 200, 110), Color32::from_rgb(220, 90, 200));

/// The rows of a grade, by part: the key, the name on its row, and the two
/// colours its rail runs between if it is a balance.
const LIGHT: [(&str, &str, Option<Between>); 4] = [("exposure", "Exposure", None), ("contrast", "Contrast", None), ("highlights", "Highlights", None), ("shadows", "Shadows", None)];
const COLOUR: [(&str, &str, Option<Between>); 5] = [
    ("temperature", "Temperature", Some(COOL_TO_WARM)),
    ("tint", "Tint", Some(GREEN_TO_MAGENTA)),
    ("saturation", "Saturation", None),
    ("vibrance", "Vibrance", None),
    ("hue", "Hue", None),
];
const THREE_WAY: [(&str, &str, Option<Between>); 3] = [("lift", "Lift", None), ("gamma", "Gamma", None), ("gain", "Gain", None)];
const FINISH: [(&str, &str, Option<Between>); 1] = [("vignette", "Vignette", None)];

/// The curves a grade can carry: the name on the tab, the keys of its five
/// points, and its own colour.
const CURVE_KEYS: [(&str, [&str; 5], Option<[u8; 3]>); 4] = [
    ("All", ["c0", "c25", "c50", "c75", "c100"], None),
    ("Red", ["r0", "r25", "r50", "r75", "r100"], Some([235, 90, 80])),
    ("Green", ["g0", "g25", "g50", "g75", "g100"], Some([110, 200, 110])),
    ("Blue", ["b0", "b25", "b50", "b75", "b100"], Some([100, 150, 245])),
];

/// The wheels: the name under each, and its two keys.
const WHEEL_KEYS: [(&str, &str, &str); 3] = [("Shadows", "shadows_hue", "shadows_color"), ("Mids", "mids_hue", "mids_color"), ("Highlights", "highlights_hue", "highlights_color")];

fn rows(ui: &mut egui::Ui, title: &str, part: &[(&str, &str, Option<Between>)], controls: &mut [Control]) {
    if !part.iter().any(|(key, _, _)| controls.iter().any(|c| c.key == *key)) {
        return;
    }
    if !title.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, title);
    }
    for (key, name, between) in part {
        if let Some(c) = controls.iter_mut().find(|c| c.key == *key) {
            row(ui, name, &mut c.value, c.bounds, c.unchanged, *between);
        }
    }
}

/// A whole grade, laid out the way a grading panel is: light, colour, the
/// curves, the wheels with the three-way under them, the finish. A part
/// with none of its controls handed in is left out. Every control is
/// changed in place.
pub fn panel(ui: &mut egui::Ui, salt: impl std::hash::Hash + Copy, controls: &mut [Control]) {
    rows(ui, "Light", &LIGHT, controls);
    rows(ui, "Colour", &COLOUR, controls);

    let at = |controls: &[Control], key: &str| controls.iter().position(|c| c.key == key);
    let mut drawn: Vec<(usize, [usize; 5])> = Vec::new();
    for (which, (_, keys, _)) in CURVE_KEYS.iter().enumerate() {
        let places: Vec<usize> = keys.iter().filter_map(|key| at(controls, key)).collect();
        if let Ok(places) = <[usize; 5]>::try_from(places) {
            drawn.push((which, places));
        }
    }
    if !drawn.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, "Curves");
        let mut set: Vec<Curve> = drawn.iter().map(|(which, places)| Curve { name: CURVE_KEYS[*which].0, ink: CURVE_KEYS[*which].2, points: places.map(|p| controls[p].value) }).collect();
        curves(ui, salt, &mut set);
        for (curve, (_, places)) in set.iter().zip(&drawn) {
            for (point, place) in curve.points.iter().zip(places) {
                controls[*place].value = *point;
            }
        }
    }

    let turned: Vec<(&str, usize, usize)> = WHEEL_KEYS.iter().filter_map(|(name, hue, amount)| Some((*name, at(controls, hue)?, at(controls, amount)?))).collect();
    if !turned.is_empty() {
        ui.add_space(6.0);
        theme::section(ui, "Wheels");
        let mut set: Vec<Wheel> = turned.iter().map(|(name, hue, amount)| Wheel { name, hue: controls[*hue].value, amount: controls[*amount].value }).collect();
        wheels(ui, &mut set);
        for (wheel, (_, hue, amount)) in set.iter().zip(&turned) {
            controls[*hue].value = wheel.hue;
            controls[*amount].value = wheel.amount;
        }
    }
    rows(ui, if turned.is_empty() { "Three-way" } else { "" }, &THREE_WAY, controls);
    rows(ui, "Finish", &FINISH, controls);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_points_on_the_straight_line_are_the_straight_line() {
        let straight = [0.0, 0.25, 0.5, 0.75, 1.0];
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            assert!((curve_at(straight, x) - x).abs() < 1e-5, "{x}");
        }
        let bent = [0.0, 0.15, 0.5, 0.9, 1.0];
        assert!((curve_at(bent, 0.25) - 0.15).abs() < 1e-5);
        assert!((curve_at(bent, 0.75) - 0.9).abs() < 1e-5);
    }

    #[test]
    fn a_puck_comes_back_as_the_hue_and_amount_it_was_put_at() {
        for (hue, amount) in [(0.0, 0.5), (0.25, 1.0), (1.0 / 3.0, 0.3), (0.9, 0.7)] {
            let (dx, dy) = puck_at(hue, amount);
            let (h, a) = puck_means(dx, dy);
            assert!((h - hue).abs() < 1e-4 && (a - amount).abs() < 1e-4, "{hue} {amount} came back {h} {a}");
        }
        let (dx, dy) = puck_at(0.25, 1.0);
        assert!(dx.abs() < 1e-5 && dy < 0.0, "a quarter turn is straight up");
    }

    #[test]
    fn a_value_a_hair_from_unchanged_is_unchanged_and_one_farther_is_kept() {
        assert_eq!(settled(0.01, 0.0, (-1.0, 1.0)), 0.0);
        assert_eq!(settled(0.2, 0.0, (-1.0, 1.0)), 0.2);
        assert_eq!(settled(1.01, 1.0, (0.0, 2.0)), 1.0);
    }
}
