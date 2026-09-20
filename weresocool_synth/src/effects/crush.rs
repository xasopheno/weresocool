use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrushDef {
    /// Bit depth 1..16 (fractional depths interpolate the step).
    pub bits: Signal,
    /// Sample-and-hold rate in Hz (the language writes a ratio of `f`);
    /// 0 or anything above the sample rate leaves the rate alone.
    pub rate_hz: Signal,
    pub mix: Signal,
}

/// Bit-depth and sample-rate reduction, both modulatable: quantisation
/// grit, and the aliasing that folds a tone's harmonics back down as the
/// hold rate sweeps.
#[derive(Debug, Clone, PartialEq)]
pub struct Crush {
    def: CrushDef,
    sample_rate: f64,
    hold: [f64; 2],
    phase: f64,
    bits: Slew,
    rate: Slew,
    mix: Slew,
}

impl Crush {
    pub fn new(def: CrushDef, sample_rate: f64) -> Self {
        Self {
            def,
            sample_rate,
            hold: [0.0; 2],
            phase: 1.0,
            bits: Slew::new(sample_rate),
            rate: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    fn quantise(x: f64, bits: f64) -> f64 {
        let levels = 2f64.powf(bits.clamp(1.0, 16.0) - 1.0);
        (x * levels).round() / levels
    }
}

impl Effect for Crush {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Crush(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let bits = self.bits.next(def.bits.at(s, n, sr));
            let rate = self.rate.next(def.rate_hz.at(s, n, sr));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let reduce = rate > 0.0 && rate < sr;
            if reduce {
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                    self.hold = [Self::quantise(l[i], bits), Self::quantise(r[i], bits)];
                }
                self.phase += rate / sr;
            } else {
                self.hold = [Self::quantise(l[i], bits), Self::quantise(r[i], bits)];
            }
            l[i] = l[i] * (1.0 - mix) + self.hold[0] * mix;
            r[i] = r[i] * (1.0 - mix) + self.hold[1] * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bit_is_a_sign_and_a_held_sample_repeats() {
        let def = CrushDef { bits: Signal::constant(1.0), rate_hz: Signal::constant(12_000.0), mix: Signal::constant(1.0) };
        let mut c = Crush::new(def, 48_000.0);
        let mut l: Vec<f64> = (0..8).map(|i| 0.3 * (i as f64 - 3.5)).collect();
        let mut r = l.clone();
        c.process(&mut l, &mut r, 0, 0);
        for w in l.chunks(4) {
            assert!(w.iter().all(|x| *x == w[0]), "held for four samples: {l:?}");
        }
        assert!(l.iter().all(|x| x.abs() == 1.0 || *x == 0.0), "one bit: {l:?}");
    }
}
