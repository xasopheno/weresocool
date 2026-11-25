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
        spacing.button_padding = egui::vec2(7.0, 2.0);
        spacing.interact_size.y = 19.0;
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
        visuals.selection.bg_fill = accent().gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(1.0f32, accent());
        visuals.hyperlink_color = accent();
        visuals.slider_trailing_fill = true;
        visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.45 };
        visuals.collapsing_header_frame = false;
        visuals.indent_has_left_vline = false;
        visuals.striped = false;

        let round = CornerRadius::same(5);
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
        widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0f32, white(18));
        widgets.noninteractive.fg_stroke = Stroke::new(1.0f32, Color32::from_gray(226));
        widgets.noninteractive.corner_radius = round;

        widgets.inactive.bg_fill = white(22);
        widgets.inactive.weak_bg_fill = white(14);
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.inactive.fg_stroke = Stroke::new(1.0f32, Color32::from_gray(214));
        widgets.inactive.corner_radius = round;
        widgets.inactive.expansion = 0.0;

        widgets.hovered.bg_fill = white(44);
        widgets.hovered.weak_bg_fill = white(30);
        widgets.hovered.bg_stroke = Stroke::new(1.0f32, white(60));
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
