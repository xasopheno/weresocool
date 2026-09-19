use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FilterMode {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
}

/// State-variable filter parameters, in render units.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilterDef {
    /// Cutoff in Hz (the language writes it as a ratio of `f`).
    pub cutoff_hz: Signal,
    /// Resonance 0..1; 1 is on the edge of ringing.
    pub res: Signal,
    /// Input drive into a tanh before the filter. 1 is gentle, 8 is a wall.
    pub drive: Signal,
    pub mode: FilterMode,
}

/// A 12 dB/oct state-variable filter (topology-preserving transform, so
/// the cutoff can move every sample without blowing up) with a tanh drive
/// on the way in. This is the module a modular patch lives or dies by: put
/// an LFO or a sample-and-hold on `cutoff` and it is the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Svf {
    def: FilterDef,
    sample_rate: f64,
    ic1: [f64; 2],
    ic2: [f64; 2],
    fc: Slew,
    res: Slew,
    drive: Slew,
}

impl Svf {
    pub fn new(def: FilterDef, sample_rate: f64) -> Self {
        Self {
            def,
            sample_rate,
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            fc: Slew::new(sample_rate),
            res: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    fn tick(&mut self, ch: usize, x: f64, g: f64, k: f64) -> f64 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let ic1 = self.ic1[ch];
        let ic2 = self.ic2[ch];
        let v3 = x - ic2;
        let v1 = a1 * ic1 + a2 * v3;
        let v2 = ic2 + a2 * ic1 + a3 * v3;
        self.ic1[ch] = 2.0 * v1 - ic1;
        self.ic2[ch] = 2.0 * v2 - ic2;
        match self.def.mode {
            FilterMode::Lowpass => v2,
            FilterMode::Bandpass => v1,
            FilterMode::Highpass => x - k * v1 - v2,
        }
    }
}

impl Effect for Svf {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Filter(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64) {
        let sr = self.sample_rate;
        // Moved out for the block, not cloned: `tick` needs all of `self`,
        // and reads the mode, which stays.
        let def = std::mem::take(&mut self.def);
        self.def.mode = def.mode;
        let max_fc = sr * 0.45;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let fc = self.fc.next(def.cutoff_hz.at(s, sr).clamp(20.0, max_fc));
            let res = self.res.next(def.res.at(s, sr).clamp(0.0, 1.0));
            let drive = self.drive.next(def.drive.at(s, sr).max(0.0));
            let g = (PI * fc / sr).tan();
            // k = 2 is no resonance; 0.1 is a scream that does not run away.
            let k = 2.0 - 1.9 * res;
            let (xl, xr) = if drive > 0.0 {
                ((l[i] * drive).tanh(), (r[i] * drive).tanh())
            } else {
                (l[i], r[i])
            };
            l[i] = self.tick(0, xl, g, k);
            r[i] = self.tick(1, xr, g, k);
        }
        self.def = def;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(mode: FilterMode, fc: f64, res: f64) -> FilterDef {
        FilterDef {
            cutoff_hz: Signal::constant(fc),
            res: Signal::constant(res),
            drive: Signal::constant(0.0),
            mode,
        }
    }

    fn rms_of_sine(mode: FilterMode, fc: f64, hz: f64) -> f64 {
        let sr = 48_000.0;
        let n = 48_000;
        let mut l: Vec<f64> = (0..n).map(|i| (std::f64::consts::TAU * hz * i as f64 / sr).sin()).collect();
        let mut r = l.clone();
        Svf::new(def(mode, fc, 0.0), sr).process(&mut l, &mut r, 0);
        let tail = &l[n / 2..];
        (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt()
    }

    #[test]
    fn lowpass_keeps_lows_and_drops_highs() {
        let low = rms_of_sine(FilterMode::Lowpass, 1000.0, 100.0);
        let high = rms_of_sine(FilterMode::Lowpass, 1000.0, 8000.0);
        assert!(low > 0.6, "{low}");
        assert!(high < 0.05, "{high}");
    }

    #[test]
    fn highpass_is_the_mirror() {
        let low = rms_of_sine(FilterMode::Highpass, 1000.0, 100.0);
        let high = rms_of_sine(FilterMode::Highpass, 1000.0, 8000.0);
        assert!(low < 0.05, "{low}");
        assert!(high > 0.6, "{high}");
    }

    #[test]
    fn resonance_boosts_the_cutoff_and_stays_bounded() {
        let sr = 48_000.0;
        let n = 48_000;
        let mk = |res: f64| {
            let mut l: Vec<f64> = (0..n).map(|i| (std::f64::consts::TAU * 1000.0 * i as f64 / sr).sin()).collect();
            let mut r = l.clone();
            Svf::new(def(FilterMode::Lowpass, 1000.0, res), sr).process(&mut l, &mut r, 0);
            l[n / 2..].iter().fold(0.0f64, |a, x| a.max(x.abs()))
        };
        let flat = mk(0.0);
        let hot = mk(1.0);
        assert!(hot > flat * 3.0, "flat {flat} hot {hot}");
        assert!(hot < 40.0, "bounded: {hot}");
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let mut d = def(FilterMode::Bandpass, 800.0, 0.8);
        d.cutoff_hz.lfo = Some(super::super::LfoDef { rate_hz: 5.0, depth: 600.0, phase: 0.0, shape: Default::default() });
        let n = 4096;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut f = Svf::new(d.clone(), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                f.process(&mut l[at..end], &mut r[at..end], at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
