use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RingDef {
    /// Modulator frequency in Hz (the language writes a ratio of `f`).
    pub rate_hz: Signal,
    /// 0 = dry, 1 = full ring modulation (sum and difference tones only).
    pub depth: Signal,
}

/// Amplitude/ring modulation by a sine. Below ~20 Hz it is a tremolo; at
/// audio rate it turns a tone into the metallic sum-and-difference pair
/// that only a ring mod makes. The modulator is a phase accumulator, so a
/// modulated `rate` glides instead of jumping.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    def: RingDef,
    sample_rate: f64,
    phase: f64,
    depth: Slew,
}

impl Ring {
    pub fn new(def: RingDef, sample_rate: f64) -> Self {
        Self { def, sample_rate, phase: 0.0, depth: Slew::new(sample_rate) }
    }
}

impl Effect for Ring {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Ring(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let rate = def.rate_hz.at(s, n, sr).max(0.0);
            let depth = self.depth.next(def.depth.at(s, n, sr).clamp(0.0, 1.0));
            let m = (TAU * self.phase).sin();
            let g = (1.0 - depth) + depth * m;
            l[i] *= g;
            r[i] *= g;
            self.phase = (self.phase + rate / sr).rem_euclid(1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_depth_is_a_wire() {
        let def = RingDef { rate_hz: Signal::constant(440.0), depth: Signal::constant(0.0) };
        let mut l: Vec<f64> = (0..100).map(|i| i as f64 / 100.0).collect();
        let orig = l.clone();
        let mut r = l.clone();
        Ring::new(def, 48_000.0).process(&mut l, &mut r, 0, 0);
        assert_eq!(l, orig);
    }

    #[test]
    fn full_depth_multiplies_by_the_modulator() {
        let def = RingDef { rate_hz: Signal::constant(12_000.0), depth: Signal::constant(1.0) };
        let mut l = vec![1.0; 8];
        let mut r = vec![1.0; 8];
        Ring::new(def, 48_000.0).process(&mut l, &mut r, 0, 0);
        // a quarter cycle per sample: 0, 1, 0, -1, ...
        let expect = [0.0, 1.0, 0.0, -1.0, 0.0, 1.0, 0.0, -1.0];
        for (a, e) in l.iter().zip(expect) {
            assert!((a - e).abs() < 1e-9, "{l:?}");
        }
    }
}
