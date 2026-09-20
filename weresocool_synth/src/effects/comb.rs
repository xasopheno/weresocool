use super::{saturate, DriveShape, Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombDef {
    /// Resonant frequency in Hz (the language writes a ratio of `f`).
    pub rate_hz: Signal,
    /// Feedback 0..0.995. Near 1 the comb sings for seconds.
    pub feedback: Signal,
    /// Darkening of the feedback path 0..1.
    pub damp: Signal,
    /// Wet/dry.
    pub mix: Signal,
    /// Drive into a `tanh` in the loop; 0 bypasses it. Driven, the
    /// feedback may pass 1 and the string sustains.
    #[serde(default = "super::zero_signal")]
    pub drive: Signal,
    #[serde(default)]
    pub shape: DriveShape,
}

/// A feedback comb tuned to a pitch: a delay one period long with high
/// feedback. Noise in, a tone out; a click in, a plucked string. The
/// Karplus–Strong idea as a bus module, tuned in ratios of `f` like
/// everything else.
#[derive(Debug, Clone, PartialEq)]
pub struct Comb {
    def: CombDef,
    sample_rate: f64,
    buf: [Vec<f64>; 2],
    write: usize,
    damp_state: [f64; 2],
    period: Slew,
    feedback: Slew,
    damp: Slew,
    mix: Slew,
    drive: Slew,
}

/// Lowest resonance: 20 Hz.
const MIN_HZ: f64 = 20.0;
const MAX_FEEDBACK: f64 = 0.995;
const MAX_DRIVEN_FEEDBACK: f64 = 1.2;

impl Comb {
    pub fn new(def: CombDef, sample_rate: f64) -> Self {
        let cap = (sample_rate / MIN_HZ).ceil() as usize + 4;
        Self {
            def,
            sample_rate,
            buf: [vec![0.0; cap], vec![0.0; cap]],
            write: 0,
            damp_state: [0.0; 2],
            period: Slew::new(sample_rate),
            feedback: Slew::new(sample_rate),
            damp: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    fn read(buf: &[f64], write: usize, delay: f64) -> f64 {
        let cap = buf.len();
        let d0 = delay.floor();
        let frac = delay - d0;
        let i0 = (write + cap - (d0 as usize) % cap) % cap;
        let i1 = (i0 + cap - 1) % cap;
        buf[i0] + (buf[i1] - buf[i0]) * frac
    }
}

impl Effect for Comb {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Comb(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        let cap = self.buf[0].len();
        let max_delay = (cap - 3) as f64;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let hz = def.rate_hz.at(s, n, sr).max(MIN_HZ);
            let period = self.period.next((sr / hz).clamp(2.0, max_delay));
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            let top = if drive > 0.0 { MAX_DRIVEN_FEEDBACK } else { MAX_FEEDBACK };
            let fb = self.feedback.next(def.feedback.at(s, n, sr).clamp(0.0, top));
            let damp = self.damp.next(def.damp.at(s, n, sr).clamp(0.0, 1.0));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            // one-pole in the loop: damp 0 is bypass, 1 is ~600 Hz
            let coef = if damp <= 0.0 { 1.0 } else { 1.0 - (-TAU * (600.0 + (18_000.0 - 600.0) * (1.0 - damp) * (1.0 - damp)) / sr).exp() };
            let ins = [l[i], r[i]];
            let mut outs = [0.0; 2];
            for ch in 0..2 {
                let d = Self::read(&self.buf[ch], self.write, period);
                self.damp_state[ch] += coef * (d - self.damp_state[ch]);
                let back = self.damp_state[ch] * fb;
                let back = saturate(def.shape, drive, back);
                let y = ins[ch] + back;
                self.buf[ch][self.write] = y;
                outs[ch] = ins[ch] * (1.0 - mix) + y * mix;
            }
            self.write = (self.write + 1) % cap;
            l[i] = outs[0];
            r[i] = outs[1];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_rings_at_the_tuned_pitch() {
        let sr = 48_000.0;
        let def = CombDef {
            rate_hz: Signal::constant(480.0),
            feedback: Signal::constant(0.99),
            damp: Signal::constant(0.0),
            mix: Signal::constant(1.0),
            drive: Signal::constant(0.0),
            shape: Default::default(),
        };
        let mut c = Comb::new(def, sr);
        let mut l = vec![0.0; 4800];
        let mut r = vec![0.0; 4800];
        l[0] = 1.0;
        r[0] = 1.0;
        c.process(&mut l, &mut r, 0, 0);
        // the impulse comes back every 100 samples, decaying by 0.99
        assert!((l[100] - 0.99).abs() < 1e-6, "{}", l[100]);
        assert!((l[200] - 0.99f64.powi(2)).abs() < 1e-6);
        assert!((l[1000] - 0.99f64.powi(10)).abs() < 1e-6);
        assert!(l[150].abs() < 1e-9, "silent between periods");
    }
}
