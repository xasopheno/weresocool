//! Play, pause, loop, volume, the clock, and how the audio thread is doing.

use crate::widgets::fmt_time;
use crate::{theme, ReloadNote, ScrubState, UiAction};

/// What the host read this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub sample_rate: f64,
    pub latency_ms: f32,
    /// What the mic hears, when the host opened one.
    pub mic: Option<MicStats>,
    pub underruns: u64,
    /// Frames left to show the underrun count in red after it rose.
    pub underrun_flash: u8,
    pub playing: bool,
    pub volume: f32,
}

impl Default for Stats {
    fn default() -> Self {
        Self { sample_rate: 48_000.0, latency_ms: 0.0, mic: None, underruns: 0, underrun_flash: 0, playing: false, volume: 1.0 }
    }
}

/// The tracker's frame, as the panel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MicStats {
    /// The pitch heard, in Hz; 0 before anything was.
    pub hz: f64,
    /// How far above the room the gate sits. 1 is the default; below it
    /// hears more of the room, above it hears less.
    pub sensitivity: f32,
    /// What the level is multiplied by before it reaches `Mic.g`.
    pub level_gain: f32,
    /// The room the tracker has settled on, as a level.
    pub floor: f32,
    /// `Mic.g`: the level after the sensitivity, near 1 for a moderate instrument.
    pub level: f32,
    /// `Mic.on`.
    pub on: bool,
}

impl MicStats {
    /// The nearest note name and the cents from it: `A#3 +12`.
    pub fn note(&self) -> Option<(String, i32)> {
        if self.hz <= 0.0 {
            return None;
        }
        const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
        let midi = 69.0 + 12.0 * (self.hz / 440.0).log2();
        let nearest = midi.round();
        let cents = ((midi - nearest) * 100.0).round() as i32;
        let n = nearest as i64;
        let name = format!("{}{}", NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1);
        Some((name, cents))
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
        if let Some(mic) = &stats.mic {
            ui.separator();
            let (name, cents) = mic.note().unwrap_or_else(|| ("—".to_string(), 0));
            let col = if mic.on { theme::accent() } else { theme::dim() };
            ui.label(egui::RichText::new("●").color(col)).on_hover_text("Mic.on: a pitch is heard above the gate");
            ui.label(egui::RichText::new(format!("{name:>3} {cents:+3}¢")).monospace().color(col))
                .on_hover_text(format!("Mic.f: {:.1} Hz, held through a breath", mic.hz));
            crate::meter(ui, crate::Level::at(crate::meters::to_db(mic.level)), egui::vec2(70.0, 12.0))
                .on_hover_text(format!("Mic.g: {:.2}   room {:.1} dB", mic.level, crate::meters::to_db(mic.floor)));
            let mut lvl = mic.level_gain;
            if ui
                .add(egui::Slider::new(&mut lvl, 0.1..=10.0).logarithmic(true).show_value(false).text("mic"))
                .on_hover_text("how loud what the mic hears reads as `Mic.g`")
                .changed()
            {
                actions.push(UiAction::MicLevel(lvl));
            }
            let mut sens = mic.sensitivity;
            if ui
                .add(egui::Slider::new(&mut sens, 0.25..=8.0).logarithmic(true).show_value(false).text("gate"))
                .on_hover_text("how far over the room the gate sits: left hears more of the room, right hears less")
                .changed()
            {
                actions.push(UiAction::MicSensitivity(sens));
            }
        }
        ui.separator();
        let sr = stats.sample_rate.max(1.0);
        let cur = scrub.shown_samples() as f64 / sr;
        let total = scrub.total_samples.unwrap_or(0) as f64 / sr;
        ui.label(egui::RichText::new(format!("{} / {}", fmt_time(cur), fmt_time(total))).monospace());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let col = if stats.underrun_flash > 0 { theme::warn() } else { theme::dim() };
            ui.label(egui::RichText::new(format!("underruns {}", stats.underruns)).monospace().color(col));
            ui.label(egui::RichText::new(format!("latency {:.0} ms", stats.latency_ms)).monospace().weak())
                .on_hover_text(if stats.mic.is_some() {
                    "a block in, the tracker's half window, a block out: how long a note takes to come back"
                } else {
                    "block × lookahead ÷ sample rate: how long a knob takes to reach the ear"
                });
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

#[cfg(test)]
mod tests {
    use super::MicStats;

    #[test]
    fn the_mic_reads_as_a_note_and_cents() {
        let note = |hz: f64| MicStats { hz, level: 1.0, on: true, ..MicStats::default() }.note().unwrap();
        assert_eq!(note(440.0), ("A4".to_string(), 0));
        assert_eq!(note(233.08), ("A#3".to_string(), 0));
        assert_eq!(note(116.54 * 1.02), ("A#2".to_string(), 34));
        assert_eq!(note(261.63 / 1.01), ("C4".to_string(), -17));
        assert_eq!(MicStats::default().note(), None);
    }
}
