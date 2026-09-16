//! Modulation that belongs to a voice rather than to the bus.
//!
//! A bus effect's parameter can already wobble, because a bus effect is a
//! running machine with somewhere to keep state. A note's own pitch, loudness
//! and place could not: those are resolved from a `PointOp` once per op and
//! held flat until the next one, so the smallest wobble you could write was
//! one note long.
//!
//! These ride the op instead. The voice evaluates them per sample from the
//! ABSOLUTE piece position, so a piece renders the same modulation offline,
//! live, at any block size, and across a seek — the same rule the bus LFOs
//! follow. Two voices carrying the same `Mod` therefore agree exactly, and
//! `phase` is how you pull them apart.

use crate::effects::LfoDef;
use serde::{Deserialize, Serialize};

/// What a modulation moves. Depth is always in the target's own units, which
/// the language converts on the way in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModTarget {
    /// Hz, added to the note's frequency. Both `Fm` and `Fa` land here — the
    /// only difference is that `Fm`'s depth was a ratio of `f` and has already
    /// been multiplied out.
    Frequency,
    /// A factor on the note's gain: 1 + depth × shape.
    Gain,
    /// A tilt between the channels, ON TOP of whatever pan the point already
    /// carries. Positive leans the way `Pa` leans.
    Pan,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModDef {
    pub target: ModTarget,
    pub lfo: LfoDef,
}

/// Apply a voice's modulations to one sample's frequency and gain.
///
/// `channel` is the voice's index: 0 is left, 1 is right. `at` is the absolute
/// sample position in the piece.
#[inline]
pub fn apply(
    mods: &[ModDef],
    channel: usize,
    at: u64,
    sample_rate: f64,
    frequency: &mut f64,
    gain: &mut f64,
) {
    for m in mods {
        let v = m.lfo.at(at, sample_rate);
        match m.target {
            ModTarget::Frequency => *frequency += v,
            ModTarget::Gain => *gain *= (1.0 + v).max(0.0),
            ModTarget::Pan => {
                let tilt = if channel == 0 { 1.0 + v } else { 1.0 - v };
                *gain *= tilt.max(0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::LfoShape;

    fn m(target: ModTarget, depth: f64, phase: f64) -> ModDef {
        ModDef {
            target,
            lfo: LfoDef { rate_hz: 1.0, depth, phase, shape: LfoShape::Sine },
        }
    }

    #[test]
    fn frequency_modulation_is_added_in_hz() {
        let mods = [m(ModTarget::Frequency, 10.0, 0.25)]; // sine at peak
        let (mut f, mut g) = (440.0, 1.0);
        apply(&mods, 0, 0, 48_000.0, &mut f, &mut g);
        assert!((f - 450.0).abs() < 1e-9, "{f}");
        assert_eq!(g, 1.0, "gain untouched");
    }

    #[test]
    fn gain_modulation_scales_and_never_goes_negative() {
        let (mut f, mut g) = (440.0, 0.8);
        apply(&[m(ModTarget::Gain, 0.25, 0.25)], 0, 0, 48_000.0, &mut f, &mut g);
        assert!((g - 1.0).abs() < 1e-9, "0.8 × 1.25 = {g}");

        // A depth past 1 would swing the factor negative and flip the phase.
        let (mut f, mut g) = (440.0, 0.8);
        apply(&[m(ModTarget::Gain, 4.0, 0.75)], 0, 0, 48_000.0, &mut f, &mut g);
        assert_eq!(g, 0.0, "clamped at silence, not inverted");
    }

    #[test]
    fn pan_modulation_tilts_the_two_channels_apart() {
        let peak = 0.25;
        let (mut f, mut gl) = (440.0, 1.0);
        apply(&[m(ModTarget::Pan, 0.5, peak)], 0, 0, 48_000.0, &mut f, &mut gl);
        let (mut f, mut gr) = (440.0, 1.0);
        apply(&[m(ModTarget::Pan, 0.5, peak)], 1, 0, 48_000.0, &mut f, &mut gr);
        assert!((gl - 1.5).abs() < 1e-9, "left up: {gl}");
        assert!((gr - 0.5).abs() < 1e-9, "right down: {gr}");
    }

    #[test]
    fn modulations_stack() {
        let (mut f, mut g) = (440.0, 1.0);
        apply(
            &[m(ModTarget::Frequency, 10.0, 0.25), m(ModTarget::Frequency, 5.0, 0.25)],
            0,
            0,
            48_000.0,
            &mut f,
            &mut g,
        );
        assert!((f - 455.0).abs() < 1e-9, "both add: {f}");
    }

    #[test]
    fn an_empty_list_changes_nothing() {
        let (mut f, mut g) = (440.0, 0.7);
        apply(&[], 0, 12_345, 48_000.0, &mut f, &mut g);
        assert_eq!((f, g), (440.0, 0.7));
    }
}
