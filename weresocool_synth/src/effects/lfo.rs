use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    /// A new random level every cycle, held: the sample-and-hold of every
    /// modular. Deterministic — the level is a hash of the cycle index.
    SampleHold,
    /// The same random levels, glided between: a hand drifting on a knob.
    Walk,
}

#[inline(always)]
fn hash_to_unit(mut x: u64) -> f64 {
    // splitmix64 finaliser
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// A low-frequency oscillator on the piece clock.
///
/// Clocked from the ABSOLUTE sample position, not from anything a block
/// boundary or a note boundary touches — the same piece renders the same
/// modulation offline, live, and at any buffer size. Stateless: the phase
/// is a pure function of the clock, so a seek or a loop wrap needs no
/// bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LfoDef {
    /// Cycles per second.
    pub rate_hz: f64,
    /// Peak excursion, in the units of the parameter being modulated.
    pub depth: f64,
    /// Starting phase in CYCLES (0..1). `1/4` starts a sine at its peak.
    pub phase: f64,
    pub shape: LfoShape,
}

impl LfoDef {
    #[inline(always)]
    pub fn at(&self, sample: u64, sample_rate: f64) -> f64 {
        let t = sample as f64 / sample_rate;
        let cycles = self.rate_hz * t + self.phase;
        let wave = match self.shape {
            LfoShape::Sine => (TAU * cycles).sin(),
            LfoShape::Triangle => {
                // 0 at phase 0, +1 at 1/4, 0 at 1/2, -1 at 3/4 — sine-aligned
                let p = (cycles + 0.25).rem_euclid(1.0);
                1.0 - 4.0 * (p - 0.5).abs()
            }
            LfoShape::Saw => {
                // rising: -1 at phase 0 up to +1 just before the wrap
                2.0 * cycles.rem_euclid(1.0) - 1.0
            }
            LfoShape::Square => {
                if cycles.rem_euclid(1.0) < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::SampleHold => hash_to_unit(cycles.floor() as i64 as u64),
            LfoShape::Walk => {
                let k = cycles.floor();
                let a = hash_to_unit(k as i64 as u64);
                let b = hash_to_unit((k + 1.0) as i64 as u64);
                let t = cycles - k;
                let w = 0.5 - 0.5 * (PI * t).cos();
                a + (b - a) * w
            }
        };
        self.depth * wave
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lfo(shape: LfoShape, phase: f64) -> LfoDef {
        LfoDef {
            rate_hz: 1.0,
            depth: 1.0,
            phase,
            shape,
        }
    }

    #[test]
    fn quarter_phase_starts_a_sine_at_its_peak() {
        let l = LfoDef {
            depth: 2.0,
            ..lfo(LfoShape::Sine, 0.25)
        };
        assert!((l.at(0, 48_000.0) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn one_cycle_per_second_at_one_hz() {
        let l = lfo(LfoShape::Sine, 0.0);
        assert!(l.at(0, 48_000.0).abs() < 1e-12);
        assert!((l.at(12_000, 48_000.0) - 1.0).abs() < 1e-12);
        assert!(l.at(48_000, 48_000.0).abs() < 1e-9);
    }

    #[test]
    fn sample_hold_holds_within_a_cycle_and_changes_between() {
        let l = lfo(LfoShape::SampleHold, 0.0);
        let sr = 48_000.0;
        let a = l.at(0, sr);
        assert!((l.at(20_000, sr) - a).abs() < 1e-12, "held for the cycle");
        let b = l.at(48_000, sr);
        assert!((a - b).abs() > 1e-6, "new level next cycle");
        assert!(a.abs() <= 1.0 && b.abs() <= 1.0);
    }

    #[test]
    fn shapes_agree_with_the_sine_at_the_quarter_points() {
        let sr = 48_000.0;
        for shape in [LfoShape::Triangle, LfoShape::Square] {
            let l = lfo(shape, 0.0);
            assert!((l.at(12_000, sr) - 1.0).abs() < 1e-9, "{shape:?} peak");
            assert!((l.at(36_000, sr) + 1.0).abs() < 1e-9, "{shape:?} trough");
        }
        let tri = lfo(LfoShape::Triangle, 0.0);
        assert!(tri.at(0, sr).abs() < 1e-9);
        assert!(tri.at(24_000, sr).abs() < 1e-9);
        let saw = lfo(LfoShape::Saw, 0.0);
        assert!((saw.at(0, sr) + 1.0).abs() < 1e-9);
        assert!(saw.at(24_000, sr).abs() < 1e-9);
    }
}
