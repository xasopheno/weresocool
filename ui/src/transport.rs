//! Play, pause, loop, volume, the clock, and how the audio thread is doing.

use crate::widgets::fmt_time;
use crate::{theme, ReloadNote, ScrubState, UiAction};

/// What the host read this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub sample_rate: f64,
    pub latency_ms: f32,
    pub underruns: u64,
    /// Frames left to show the underrun count in red after it rose.
    pub underrun_flash: u8,
    pub playing: bool,
    pub volume: f32,
}

impl Default for Stats {
    fn default() -> Self {
        Self { sample_rate: 48_000.0, latency_ms: 0.0, underruns: 0, underrun_flash: 0, playing: false, volume: 1.0 }
    }
}

impl Stats {
    /// Note a new underrun count; flashes when it rose.
    pub fn set_underruns(&mut self, n: u64) {
        if n > self.underruns {
            self.underrun_flash = 60;
        }
        self.underruns = n;
        self.underrun_flash = self.underrun_flash.saturating_sub(1);
    }
}

pub fn transport(
    ui: &mut egui::Ui,
    stats: &Stats,
    scrub: &ScrubState,
    title: &str,
    reload: Option<&ReloadNote>,
    master: crate::Level,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        if ui.button("⏮").on_hover_text("to the start  [Home]").clicked() {
            actions.push(UiAction::StopToStart);
        }
        let play = if stats.playing { "⏸" } else { "▶" };
        if ui.button(play).on_hover_text("play / pause  [Space]").clicked() {
            actions.push(if stats.playing { UiAction::Pause } else { UiAction::Play });
        }
        let mut looping = scrub.loop_enabled;
        if ui.toggle_value(&mut looping, "⟲").on_hover_text("loop  [L]").changed() {
            actions.push(UiAction::SetLoop(if looping { Some(scrub.loop_region.unwrap_or((0, scrub.total_samples.unwrap_or(0)))) } else { None }));
        }
        let mut vol = stats.volume;
        let r = ui.add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false).text("vol"));
        if r.changed() {
            actions.push(UiAction::Volume(vol));
        }
        crate::meter(ui, master, egui::vec2(110.0, 12.0));
        ui.separator();
        let sr = stats.sample_rate.max(1.0);
        let cur = scrub.shown_samples() as f64 / sr;
        let total = scrub.total_samples.unwrap_or(0) as f64 / sr;
        ui.label(egui::RichText::new(format!("{} / {}", fmt_time(cur), fmt_time(total))).monospace());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let col = if stats.underrun_flash > 0 { theme::warn() } else { theme::dim() };
            ui.label(egui::RichText::new(format!("underruns {}", stats.underruns)).monospace().color(col));
            ui.label(egui::RichText::new(format!("latency {:.0} ms", stats.latency_ms)).monospace().weak())
                .on_hover_text("block × lookahead ÷ sample rate: how long a knob takes to reach the ear");
            match reload {
                Some(ReloadNote::Error(e)) => {
                    ui.label(egui::RichText::new("reload failed").color(theme::warn())).on_hover_text(e);
                }
                Some(ReloadNote::Ok { when }) => {
                    ui.label(egui::RichText::new(format!("reloaded {when}")).weak());
                }
                None => {}
            }
            ui.label(egui::RichText::new(title).strong());
        });
    });
}

/// Keys the eframe host binds. Kintaro has its own; it need not call this.
pub fn hotkeys(ctx: &egui::Context, stats: &Stats, scrub: &ScrubState, actions: &mut Vec<UiAction>) {
    if ctx.wants_keyboard_input() {
        return;
    }
    ctx.input(|i| {
        if i.key_pressed(egui::Key::Space) {
            actions.push(if stats.playing { UiAction::Pause } else { UiAction::Play });
        }
        if i.key_pressed(egui::Key::Home) {
            actions.push(UiAction::StopToStart);
        }
        if i.key_pressed(egui::Key::L) {
            actions.push(UiAction::SetLoop(if scrub.loop_enabled { None } else { Some(scrub.loop_region.unwrap_or((0, scrub.total_samples.unwrap_or(0)))) }));
        }
        if i.modifiers.command && i.key_pressed(egui::Key::S) {
            actions.push(UiAction::Save);
        }
    });
}
