//! One look for every panel, in both hosts: glass over the picture. The
//! picture is what the window is for, so a panel is dark, a little
//! see-through, edged with a faint line, and its controls are quiet until
//! the pointer is on them. One accent, for what is on, changed or moving.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle};

fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
}

/// A panel's own background and edge.
pub fn panel_frame(_style: &egui::Style) -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(13, 14, 18, 218))
        .stroke(Stroke::new(1.0f32, white(26)))
        .corner_radius(CornerRadius::same(10))
        .shadow(Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(110) })
        .inner_margin(Margin::symmetric(12, 10))
}

/// A bar along a window edge: the panel's fill, a line on the picture's
/// side only, and no corners.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::new().fill(Color32::from_rgba_unmultiplied(13, 14, 18, 218)).inner_margin(Margin::symmetric(14, 8))
}

/// A panel docked to a side of the window, the height of the picture.
pub fn side_frame() -> egui::Frame {
    egui::Frame::new().fill(Color32::from_rgba_unmultiplied(13, 14, 18, 218)).inner_margin(Margin::symmetric(12, 10))
}

/// The faint line where a docked panel meets the picture.
pub fn edge() -> Stroke {
    Stroke::new(1.0f32, white(26))
}

pub fn panel_text_color() -> Color32 {
    Color32::from_gray(226)
}

pub fn apply_text(ui: &mut egui::Ui) {
    ui.style_mut().visuals.override_text_color = Some(panel_text_color());
}

pub fn accent() -> Color32 {
    Color32::from_rgb(95, 210, 210)
}

pub fn accent_dim() -> Color32 {
    Color32::from_rgba_unmultiplied(60, 170, 170, 55)
}

pub fn track() -> Color32 {
    Color32::from_gray(30)
}

pub fn dim() -> Color32 {
    Color32::from_gray(132)
}

pub fn warn() -> Color32 {
    Color32::from_rgb(235, 90, 90)
}

pub fn playhead() -> Color32 {
    Color32::from_rgb(232, 232, 232)
}

/// A small upper-case heading over a part of a panel.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(title.to_uppercase()).size(10.5).color(dim()).extra_letter_spacing(1.2));
    ui.add_space(1.0);
}

/// A button's picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    ToStart,
    /// A cross: close, put away, forget.
    Close,
    /// Three lines: the rack.
    Menu,
    /// An arrow turning back: undo.
    Undo,
    /// An arrow turning forward: redo.
    Redo,
}

/// The ink a control's text or picture is drawn in when it sits on the
/// accent.
fn on_accent() -> Color32 {
    Color32::from_rgb(8, 22, 24)
}

/// A control's background: a faint fill with a fainter edge, brighter
/// under the pointer, the accent when it is on.
fn plate(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, on: bool, radius: u8) {
    let (fill, edge) = if !ui.is_enabled() {
        (white(6), white(10))
    } else if on && response.is_pointer_button_down_on() {
        (accent().gamma_multiply(0.55), white(140))
    } else if on {
        (if response.hovered() { accent() } else { accent().gamma_multiply(0.88) }, Color32::TRANSPARENT)
    } else if response.is_pointer_button_down_on() {
        (accent().gamma_multiply(0.4), accent())
    } else if response.hovered() {
        (white(34), white(70))
    } else {
        (white(14), white(24))
    };
    ui.painter().rect(rect, CornerRadius::same(radius), fill, Stroke::new(1.0f32, edge), egui::StrokeKind::Inside);
}

/// The ink for what is drawn on a plate.
fn plate_ink(ui: &egui::Ui, response: &egui::Response, on: bool) -> Color32 {
    if !ui.is_enabled() {
        Color32::from_gray(92)
    } else if on {
        on_accent()
    } else if response.hovered() {
        Color32::WHITE
    } else {
        Color32::from_gray(214)
    }
}

/// A button that is a drawn picture, not a word: the triangle, the two
/// bars, the cross. Drawn, so it does not depend on what the font has.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, lit: bool) -> egui::Response {
    let small = matches!(icon, Icon::Close);
    let size = if small { egui::vec2(18.0, 18.0) } else { egui::vec2(28.0, 22.0) };
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if small {
        if response.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(5), white(30));
        }
    } else {
        plate(ui, rect, &response, lit, 6);
    }
    let ink = if small { if response.hovered() { Color32::WHITE } else { dim() } } else { plate_ink(ui, &response, lit) };
    let c = rect.center();
    let triangle = |tip_x: f32, back_x: f32| egui::Shape::convex_polygon(vec![egui::pos2(back_x, c.y - 5.0), egui::pos2(tip_x, c.y), egui::pos2(back_x, c.y + 5.0)], ink, Stroke::NONE);
    let bar = |x: f32, w: f32| egui::Rect::from_min_max(egui::pos2(x, c.y - 5.0), egui::pos2(x + w, c.y + 5.0));
    match icon {
        Icon::Play => {
            ui.painter().add(triangle(c.x + 5.0, c.x - 3.5));
        }
        Icon::Pause => {
            ui.painter().rect_filled(bar(c.x - 4.5, 3.0), 1.0, ink);
            ui.painter().rect_filled(bar(c.x + 1.5, 3.0), 1.0, ink);
        }
        Icon::ToStart => {
            ui.painter().rect_filled(bar(c.x - 5.5, 2.0), 1.0, ink);
            ui.painter().add(triangle(c.x - 2.5, c.x + 5.5));
        }
        Icon::Close => {
            let pen = Stroke::new(1.5f32, ink);
            ui.painter().line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], pen);
            ui.painter().line_segment([c + egui::vec2(-3.5, 3.5), c + egui::vec2(3.5, -3.5)], pen);
        }
        Icon::Menu => {
            for dy in [-4.0, 0.0, 4.0] {
                ui.painter().line_segment([c + egui::vec2(-5.5, dy), c + egui::vec2(5.5, dy)], Stroke::new(1.5f32, ink));
            }
        }
        Icon::Undo | Icon::Redo => {
            let way = if icon == Icon::Undo { 1.0 } else { -1.0 };
            let turn: Vec<egui::Pos2> = (0..=14)
                .map(|k| {
                    let a = (-150.0 + 240.0 * k as f32 / 14.0).to_radians();
                    c + egui::vec2(way * a.cos() * 5.0, a.sin() * 5.0 + 0.5)
                })
                .collect();
            let tip = turn[0];
            ui.painter().add(egui::Shape::line(turn, Stroke::new(1.5f32, ink)));
            ui.painter().add(egui::Shape::convex_polygon(vec![tip + egui::vec2(way * -3.5, -1.0), tip + egui::vec2(way * 1.5, -3.5), tip + egui::vec2(way * 1.0, 2.5)], ink, Stroke::NONE));
        }
    }
    response
}

/// The record button: a red dot, and while it is recording a square on
/// red, which stops it.
pub fn record_button(ui: &mut egui::Ui, recording: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(34.0, 24.0), egui::Sense::click());
    let c = rect.center();
    if recording {
        let pulse = 0.5 + 0.5 * (ui.input(|i| i.time) * 3.0).sin() as f32;
        ui.ctx().request_repaint();
        ui.painter().rect(rect, CornerRadius::same(6), warn().gamma_multiply(0.28 + 0.14 * pulse), Stroke::new(1.0f32, warn()), egui::StrokeKind::Inside);
        ui.painter().rect_filled(egui::Rect::from_center_size(c, egui::vec2(9.0, 9.0)), CornerRadius::same(2), Color32::WHITE);
    } else {
        plate(ui, rect, &response, false, 6);
        let dot = if !ui.is_enabled() { Color32::from_gray(92) } else { warn() };
        ui.painter().circle_filled(c, 5.0, dot);
    }
    response
}

/// A word that is a switch (a sound to play through, a mode): a rounded
/// plate, the accent when it is on.
pub fn pill(ui: &mut egui::Ui, word: &str, on: bool) -> egui::Response {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let width = ui.fonts_mut(|f| f.layout_no_wrap(word.to_string(), font.clone(), Color32::WHITE)).size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width + 18.0, 20.0), egui::Sense::click());
    plate(ui, rect, &response, on, 10);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, word, font, plate_ink(ui, &response, on));
    response
}

/// A yes or no, as a small sliding switch with its words beside it. The
/// words are part of it: a click on them throws it too.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, words: &str) -> egui::Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let width = if words.is_empty() { 0.0 } else { ui.fonts_mut(|f| f.layout_no_wrap(words.to_string(), font.clone(), Color32::WHITE)).size().x + 7.0 };
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(26.0 + width, 20.0), egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let able = ui.is_enabled();
    let how_far = ui.ctx().animate_bool_responsive(response.id, *on);
    let slot = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - 7.0), egui::vec2(26.0, 14.0));
    let lit = response.hovered() && able;
    let off_fill = white(if lit { 40 } else { 24 });
    let on_fill = accent().gamma_multiply(if !able { 0.35 } else if lit { 1.0 } else { 0.88 });
    let fill = Color32::from_rgba_premultiplied(
        (off_fill.r() as f32 + (on_fill.r() as f32 - off_fill.r() as f32) * how_far) as u8,
        (off_fill.g() as f32 + (on_fill.g() as f32 - off_fill.g() as f32) * how_far) as u8,
        (off_fill.b() as f32 + (on_fill.b() as f32 - off_fill.b() as f32) * how_far) as u8,
        (off_fill.a() as f32 + (on_fill.a() as f32 - off_fill.a() as f32) * how_far) as u8,
    );
    ui.painter().rect(slot, CornerRadius::same(7), fill, Stroke::new(1.0f32, white((36.0 * (1.0 - how_far)) as u8)), egui::StrokeKind::Inside);
    let knob = egui::pos2(slot.left() + 7.0 + 12.0 * how_far, slot.center().y);
    ui.painter().circle_filled(knob, 5.0, if able { Color32::WHITE } else { Color32::from_gray(120) });
    if !words.is_empty() {
        let ink = if !able { Color32::from_gray(92) } else if lit || *on { Color32::WHITE } else { Color32::from_gray(200) };
        ui.painter().text(egui::pos2(slot.right() + 7.0, rect.center().y), egui::Align2::LEFT_CENTER, words, font, ink);
    }
    response
}

/// A level that is only read (how far round the loop, how loud the mic):
/// its name, and a slim rail that fills.
pub fn gauge(ui: &mut egui::Ui, name: &str, share: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 16.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, name, FontId::new(11.0, FontFamily::Proportional), dim());
    let rail = egui::Rect::from_min_max(egui::pos2(rect.left() + 52.0, rect.center().y - 2.0), egui::pos2(rect.right(), rect.center().y + 2.0));
    painter.rect_filled(rail, CornerRadius::same(2), Color32::from_gray(44));
    let share = share.clamp(0.0, 1.0);
    if share > 0.0 {
        painter.rect_filled(egui::Rect::from_min_max(rail.min, egui::pos2(rail.left() + rail.width() * share, rail.bottom())), CornerRadius::same(2), accent());
    }
    response
}

/// The heading of a part of a panel that folds away: an arrow, its name, a
/// quiet note after it, and whatever `after` puts at the far end of the
/// row (a mute, a count). A click on the name folds it. Returns whether it
/// is open; the caller draws what is under it.
pub fn fold(ui: &mut egui::Ui, salt: impl std::hash::Hash, name: &str, note: &str, open_at_first: bool, after: impl FnOnce(&mut egui::Ui)) -> bool {
    let id = ui.make_persistent_id(("fold", salt));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(open_at_first);
    ui.horizontal(|ui| {
        let font = FontId::new(12.5, FontFamily::Proportional);
        let width = ui.fonts_mut(|f| f.layout_no_wrap(name.to_string(), font.clone(), Color32::WHITE)).size().x;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(15.0 + width, 22.0), egui::Sense::click());
        if response.clicked() {
            open = !open;
            ui.data_mut(|d| d.insert_temp(id, open));
        }
        let turned = ui.ctx().animate_bool_responsive(id.with("arrow"), open) * std::f32::consts::FRAC_PI_2;
        let ink = if response.hovered() { Color32::WHITE } else { Color32::from_gray(226) };
        let at = egui::pos2(rect.left() + 5.0, rect.center().y);
        let (sin, cos) = turned.sin_cos();
        let arrow: Vec<egui::Pos2> = [(-2.5f32, -4.0f32), (3.0, 0.0), (-2.5, 4.0)].iter().map(|(x, y)| at + egui::vec2(x * cos - y * sin, x * sin + y * cos)).collect();
        ui.painter().add(egui::Shape::convex_polygon(arrow, if response.hovered() { Color32::WHITE } else { dim() }, Stroke::NONE));
        ui.painter().text(egui::pos2(rect.left() + 15.0, rect.center().y), egui::Align2::LEFT_CENTER, name, font, ink);
        if !note.is_empty() {
            ui.label(egui::RichText::new(note).size(11.0).color(dim()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), after);
    });
    open
}

/// A line that says there is nothing here, and what would put something
/// here.
pub fn nothing_here(ui: &mut egui::Ui, what: &str, how: &str) {
    ui.add_space(8.0);
    ui.label(what);
    if !how.is_empty() {
        ui.add_space(2.0);
        ui.label(egui::RichText::new(how).size(11.5).color(dim()));
    }
}

/// The one button on a panel that does the thing the panel is for (save
/// what was changed): the accent, filled, when there is something to do,
/// and as quiet as any other when there is not.
pub fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let font = FontId::new(12.5, FontFamily::Proportional);
        let width = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE)).size().x;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width + 22.0, 24.0), egui::Sense::click());
        plate(ui, rect, &response, enabled, 6);
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, font, plate_ink(ui, &response, enabled));
        response
    })
    .inner
}

/// A square switch with one letter on it (mute, solo): the accent when it
/// is on.
pub fn chip(ui: &mut egui::Ui, letter: &str, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    plate(ui, rect, &response, on, 5);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, FontId::new(10.5, FontFamily::Proportional), plate_ink(ui, &response, on));
    response
}

/// A stage's on and off: the power mark on a small plate, the accent when
/// the stage is on.
pub fn power(ui: &mut egui::Ui, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
    plate(ui, rect, &response, on, 5);
    let ink = plate_ink(ui, &response, on);
    let c = rect.center() + egui::vec2(0.0, 0.5);
    let ring: Vec<egui::Pos2> = (0..=16)
        .map(|k| {
            let a = (-55.0 + 290.0 * k as f32 / 16.0).to_radians();
            c + egui::vec2(a.cos() * 4.5, a.sin() * 4.5)
        })
        .collect();
    ui.painter().add(egui::Shape::line(ring, Stroke::new(1.4f32, ink)));
    ui.painter().line_segment([c + egui::vec2(0.0, -6.0), c + egui::vec2(0.0, -1.0)], Stroke::new(1.4f32, ink));
    response
}

/// A tab: a word, with the accent under it when it is the one showing.
pub fn tab(ui: &mut egui::Ui, name: &str, on: bool) -> egui::Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let width = ui.fonts_mut(|f| f.layout_no_wrap(name.to_string(), font.clone(), Color32::WHITE)).size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width + 14.0, 24.0), egui::Sense::click());
    if response.hovered() && !on {
        ui.painter().rect_filled(rect.shrink2(egui::vec2(0.0, 2.0)), CornerRadius::same(5), white(16));
    }
    let ink = if on || response.hovered() { Color32::WHITE } else { dim() };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, name, font, ink);
    if on {
        let under = egui::Rect::from_min_max(egui::pos2(rect.left() + 7.0, rect.bottom() - 2.0), egui::pos2(rect.right() - 7.0, rect.bottom()));
        ui.painter().rect_filled(under, CornerRadius::same(1), accent());
    }
    response
}

/// The volume, on a bar: a small plate that fills with how loud it is.
/// Drag it up or to the right for more, down or left for less; the wheel
/// does the same; a double click puts it back at full. Returns whether it
/// was changed.
/// How far past full the volume goes: 100 is the piece as it is.
const LOUDEST: f32 = 3.0;

pub fn volume(ui: &mut egui::Ui, level: &mut f32) -> egui::Response {
    let was = *level;
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(58.0, 22.0), egui::Sense::click_and_drag());
    if response.double_clicked() {
        *level = 1.0;
    } else if response.dragged() {
        let by = response.drag_delta();
        *level = (*level + (by.x - by.y) / 140.0).clamp(0.0, LOUDEST);
    } else if response.hovered() {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 {
            *level = (*level + wheel / 600.0).clamp(0.0, LOUDEST);
        }
    }
    let lit = response.hovered() || response.dragged();
    let painter = ui.painter_at(rect);
    painter.rect(rect, CornerRadius::same(6), white(if lit { 26 } else { 14 }), Stroke::new(1.0f32, white(if lit { 70 } else { 24 })), egui::StrokeKind::Inside);
    let inside = rect.shrink(2.0);
    let filled = egui::Rect::from_min_max(inside.min, egui::pos2(inside.left() + inside.width() * (*level / LOUDEST).clamp(0.0, 1.0), inside.bottom()));
    painter.rect_filled(filled, CornerRadius::same(4), accent().gamma_multiply(if lit { 0.5 } else { 0.32 }));
    let full = inside.left() + inside.width() / LOUDEST;
    painter.line_segment([egui::pos2(full, inside.top()), egui::pos2(full, inside.bottom())], Stroke::new(1.0f32, white(60)));
    let ink = if lit { Color32::WHITE } else { Color32::from_gray(214) };
    let c = egui::pos2(rect.left() + 13.0, rect.center().y);
    painter.add(egui::Shape::convex_polygon(vec![egui::pos2(c.x - 5.0, c.y - 2.0), egui::pos2(c.x - 2.0, c.y - 2.0), egui::pos2(c.x + 2.0, c.y - 5.0), egui::pos2(c.x + 2.0, c.y + 5.0), egui::pos2(c.x - 2.0, c.y + 2.0), egui::pos2(c.x - 5.0, c.y + 2.0)], ink, Stroke::NONE));
    painter.text(egui::pos2(rect.right() - 7.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{:.0}", *level * 100.0), FontId::new(11.0, FontFamily::Monospace), ink);
    if *level != was {
        response.mark_changed();
    }
    response
}

/// The look of every control, set once on the context. Each host calls it
/// when its window opens; a panel then only chooses its frame.
pub fn apply(ctx: &egui::Context) {
    ctx.style_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(10.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(11.5, FontFamily::Monospace)),
        ]
        .into();

        let spacing = &mut style.spacing;
        spacing.item_spacing = egui::vec2(7.0, 4.0);
        spacing.button_padding = egui::vec2(10.0, 3.0);
        spacing.interact_size.y = 22.0;
        spacing.slider_width = 150.0;
        spacing.slider_rail_height = 3.0;
        spacing.window_margin = Margin::symmetric(12, 10);
        spacing.menu_margin = Margin::same(8);
        spacing.indent = 14.0;
        spacing.scroll.bar_width = 6.0;
        spacing.scroll.floating = true;

        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.override_text_color = Some(panel_text_color());
        visuals.window_fill = Color32::from_rgba_unmultiplied(13, 14, 18, 218);
        visuals.panel_fill = visuals.window_fill;
        visuals.window_stroke = Stroke::new(1.0f32, white(26));
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.menu_corner_radius = CornerRadius::same(8);
        visuals.window_shadow = Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
        visuals.popup_shadow = Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(120) };
        visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(0, 0, 0, 90);
        visuals.faint_bg_color = white(6);
        visuals.selection.bg_fill = accent().gamma_multiply(0.45);
        visuals.selection.stroke = Stroke::new(1.0f32, accent());
        visuals.hyperlink_color = accent();
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };
        visuals.collapsing_header_frame = false;
        visuals.indent_has_left_vline = false;
        visuals.striped = false;

        let round = CornerRadius::same(6);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
        widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, white(18));
        widgets.noninteractive.fg_stroke = Stroke::new(1.0f32, Color32::from_gray(226));
        widgets.noninteractive.corner_radius = round;

        widgets.inactive.bg_fill = white(22);
        widgets.inactive.weak_bg_fill = white(14);
        widgets.inactive.bg_stroke = Stroke::new(1.0f32, white(24));
        widgets.inactive.fg_stroke = Stroke::new(1.0f32, Color32::from_gray(214));
        widgets.inactive.corner_radius = round;
        widgets.inactive.expansion = 0.0;

        widgets.hovered.bg_fill = white(44);
        widgets.hovered.weak_bg_fill = white(34);
        widgets.hovered.bg_stroke = Stroke::new(1.0f32, white(70));
        widgets.hovered.fg_stroke = Stroke::new(1.0f32, Color32::WHITE);
        widgets.hovered.corner_radius = round;
        widgets.hovered.expansion = 0.0;

        widgets.active.bg_fill = accent().gamma_multiply(0.55);
        widgets.active.weak_bg_fill = accent().gamma_multiply(0.4);
        widgets.active.bg_stroke = Stroke::new(1.0f32, accent());
        widgets.active.fg_stroke = Stroke::new(1.0f32, Color32::WHITE);
        widgets.active.corner_radius = round;
        widgets.active.expansion = 0.0;

        widgets.open.bg_fill = white(30);
        widgets.open.weak_bg_fill = white(30);
        widgets.open.bg_stroke = Stroke::new(1.0f32, white(60));
        widgets.open.fg_stroke = Stroke::new(1.0f32, Color32::WHITE);
        widgets.open.corner_radius = round;
    });
}
