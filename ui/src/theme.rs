//! One look for every panel: near-black, a hairline border, light text.
//! The same values kintaro's panels use, so the two hosts read alike.

pub fn panel_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::window(style)
        .fill(egui::Color32::from_rgba_unmultiplied(12, 12, 16, 245))
        .stroke(egui::Stroke::new(1.0f32, egui::Color32::from_gray(140)))
        .inner_margin(egui::Margin::same(10))
}

pub fn panel_text_color() -> egui::Color32 {
    egui::Color32::from_gray(230)
}

pub fn apply_text(ui: &mut egui::Ui) {
    ui.style_mut().visuals.override_text_color = Some(panel_text_color());
}

pub fn accent() -> egui::Color32 {
    egui::Color32::from_rgb(95, 210, 210)
}

pub fn accent_dim() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(60, 170, 170, 55)
}

pub fn track() -> egui::Color32 {
    egui::Color32::from_gray(30)
}

pub fn dim() -> egui::Color32 {
    egui::Color32::from_gray(140)
}

pub fn warn() -> egui::Color32 {
    egui::Color32::from_rgb(235, 90, 90)
}

pub fn playhead() -> egui::Color32 {
    egui::Color32::from_rgb(232, 232, 232)
}
