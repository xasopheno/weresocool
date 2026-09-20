use super::{saturate, DriveShape, Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FilterMode {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
    Notch,
    Peak,
    Lowshelf,
    Highshelf,
    /// Four one-poles in a row with a `tanh` at every stage and the output
    /// fed back to the input: the transistor ladder. 24 dB/oct, lowpass
    /// only, and it sings past `res` 1.
    Ladder,
}

/// State-variable filter parameters, in render units.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilterDef {
    /// Cutoff in Hz (the language writes it as a ratio of `f`).
    pub cutoff_hz: Signal,
    /// Resonance 0..1; 1 is on the edge of ringing.
    pub res: Signal,
    /// Drive into a tanh before the filter and into the one that bounds
    /// its state. 1 is gentle, 8 is a wall; 0 bypasses both, and then the
    /// resonance stops at lossless.
    pub drive: Signal,
    pub mode: FilterMode,
    /// Amplitude ratio for `Peak` and the shelves; 1 elsewhere.
    #[serde(default = "unit_signal")]
    pub gain: Signal,
    /// What `drive` saturates with, in front and on the state.
    #[serde(default)]
    pub shape: DriveShape,
}

fn unit_signal() -> Signal {
    Signal::constant(1.0)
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
    /// The ladder's four stages.
    ld: [[f64; 4]; 2],
    fc: Slew,
    res: Slew,
    drive: Slew,
    gain: Slew,
}

impl Svf {
    pub fn new(def: FilterDef, sample_rate: f64) -> Self {
        Self {
            def,
            sample_rate,
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            ld: [[0.0; 4]; 2],
            fc: Slew::new(sample_rate),
            res: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
            gain: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    /// `amp` is the amplitude ratio for the bell and the shelves (Cytomic's
    /// forms, with A² = amp).
    fn tick(&mut self, ch: usize, x: f64, g: f64, k: f64, amp: f64, drive: f64) -> f64 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let ic1 = self.ic1[ch];
        let ic2 = self.ic2[ch];
        let v3 = x - ic2;
        let v1 = a1 * ic1 + a2 * v3;
        let v2 = ic2 + a2 * ic1 + a3 * v3;
        // The integrators saturate, as a ladder's do: with the damping
        // gone negative the filter oscillates on its own and the `tanh`
        // sets how loud.
        if drive > 0.0 {
            let shape = self.def.shape;
            self.ic1[ch] = saturate(shape, drive, 2.0 * v1 - ic1);
            self.ic2[ch] = saturate(shape, drive, 2.0 * v2 - ic2);
        } else {
            self.ic1[ch] = 2.0 * v1 - ic1;
            self.ic2[ch] = 2.0 * v2 - ic2;
        }
        let a = amp.sqrt();
        match self.def.mode {
            FilterMode::Lowpass => v2,
            FilterMode::Bandpass => v1,
            FilterMode::Highpass => x - k * v1 - v2,
            FilterMode::Notch => x - k * v1,
            FilterMode::Peak => x + k * (amp - 1.0) * v1,
            FilterMode::Lowshelf => x + k * (a - 1.0) * v1 + (amp - 1.0) * v2,
            FilterMode::Highshelf => amp * x + k * (1.0 - a) * a * v1 + (1.0 - amp) * v2,
            FilterMode::Ladder => v2,
        }
    }

    /// One sample of the ladder, run twice at half the step so the top of
    /// the range stays stable. `res` 0..1.25 becomes a feedback of 0..5:
    /// past 4 it oscillates.
    #[inline(always)]
    fn ladder(&mut self, ch: usize, x: f64, fc: f64, res: f64, drive: f64) -> f64 {
        let sr2 = self.sample_rate * 2.0;
        let g = 1.0 - (-std::f64::consts::TAU * fc / sr2).exp();
        let k = 4.0 * res;
        let shape = self.def.shape;
        let d = if drive > 0.0 { drive } else { 1.0 };
        let y = &mut self.ld[ch];
        for _ in 0..2 {
            let mut inp = saturate(shape, d, x - k * y[3]);
            for stage in y.iter_mut() {
                *stage += g * (inp - saturate(shape, d, *stage));
                inp = *stage;
            }
        }
        // Resonance eats the passband; give some of it back.
        self.ld[ch][3] * (1.0 + k * 0.25)
    }
}

impl Effect for Svf {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Filter(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        // Moved out for the block, not cloned: `tick` needs all of `self`,
        // and reads the mode, which stays.
        let def = std::mem::take(&mut self.def);
        self.def.mode = def.mode;
        self.def.shape = def.shape;
        let max_fc = sr * 0.45;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let fc = self.fc.next(def.cutoff_hz.at(s, n, sr).clamp(20.0, max_fc));
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            // Past 1 the damping goes to nothing and the filter sings: at
            // `res` = 2/1.9 the loop is lossless and an impulse rings forever.
            // Driven, the state is bounded, so past that the damping may go
            // negative and the filter is an oscillator.
            let top = if drive > 0.0 { 1.25 } else { 2.0 / 1.9 };
            let res = self.res.next(def.res.at(s, n, sr).clamp(0.0, top));
            let amp = self.gain.next(def.gain.at(s, n, sr).max(1e-4));
            let g = (PI * fc / sr).tan();
            // k = 2 is no resonance; 0.1 is a scream; 0 rings on its own.
            let k = 2.0 - 1.9 * res;
            let k = if drive > 0.0 { k } else { k.max(0.0) };
            if def.mode == FilterMode::Ladder {
                l[i] = self.ladder(0, l[i], fc, res, drive);
                r[i] = self.ladder(1, r[i], fc, res, drive);
                continue;
            }
            let (xl, xr) = if drive > 0.0 {
                (super::Drive::shape(def.shape, l[i] * drive), super::Drive::shape(def.shape, r[i] * drive))
            } else {
                (l[i], r[i])
            };
            l[i] = self.tick(0, xl, g, k, amp, drive);
            r[i] = self.tick(1, xr, g, k, amp, drive);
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
            gain: Signal::constant(1.0),
            shape: Default::default(),
        }
    }

    #[test]
    fn the_ladder_is_a_lowpass_and_sings_past_one() {
        let sr = 48_000.0;
        let n = 48_000;
        let run = |hz: f64, res: f64| {
            let mut l: Vec<f64> = (0..n).map(|i| 0.3 * (std::f64::consts::TAU * hz * i as f64 / sr).sin()).collect();
            let mut r = l.clone();
            Svf::new(def(FilterMode::Ladder, 1000.0, res), sr).process(&mut l, &mut r, 0, 0);
            let tail = &l[n / 2..];
            (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt()
        };
        let low = run(100.0, 0.0);
        let high = run(8000.0, 0.0);
        assert!(low > 0.15, "{low}");
        assert!(high < low * 0.05, "24 dB/oct: {high} vs {low}");
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 0.01;
        r[0] = 0.01;
        Svf::new(def(FilterMode::Ladder, 440.0, 1.2), sr).process(&mut l, &mut r, 0, 0);
        let late = l[n - 4800..].iter().fold(0.0f64, |a, x| a.max(x.abs()));
        assert!(late > 0.1 && late < 4.0, "an oscillator, bounded: {late}");
    }

    fn rms_through(mut d: FilterDef, hz: f64) -> f64 {
        let sr = 48_000.0;
        let n = 48_000;
        d.drive = Signal::constant(0.0);
        let mut l: Vec<f64> = (0..n).map(|i| (std::f64::consts::TAU * hz * i as f64 / sr).sin()).collect();
        let mut r = l.clone();
        Svf::new(d, sr).process(&mut l, &mut r, 0, 0);
        let tail = &l[n / 2..];
        (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt()
    }

    #[test]
    fn notch_peak_and_shelves_do_what_they_say() {
        let unit = 1.0 / 2f64.sqrt();
        let mut notch = def(FilterMode::Notch, 1000.0, 0.5);
        notch.gain = Signal::constant(1.0);
        assert!(rms_through(notch.clone(), 1000.0) < 0.05, "a notch kills its frequency");
        assert!(rms_through(notch, 100.0) > 0.6, "and leaves the rest");
        let mut peak = def(FilterMode::Peak, 1000.0, 0.5);
        peak.gain = Signal::constant(2.0);
        let at = rms_through(peak.clone(), 1000.0);
        assert!((at / unit - 2.0).abs() < 0.2, "a bell of 2 doubles its frequency: {at}");
        assert!((rms_through(peak, 60.0) / unit - 1.0).abs() < 0.1, "and leaves the rest");
        let mut low = def(FilterMode::Lowshelf, 1000.0, 0.5);
        low.gain = Signal::constant(2.0);
        assert!((rms_through(low.clone(), 60.0) / unit - 2.0).abs() < 0.15, "a low shelf of 2 doubles the lows");
        assert!((rms_through(low, 12_000.0) / unit - 1.0).abs() < 0.15, "and leaves the highs");
        let mut high = def(FilterMode::Highshelf, 1000.0, 0.5);
        high.gain = Signal::constant(1.0 / 2.0);
        assert!((rms_through(high.clone(), 12_000.0) / unit - 0.5).abs() < 0.15, "a high shelf of 1/2 halves the highs");
        assert!((rms_through(high, 60.0) / unit - 1.0).abs() < 0.15, "and leaves the lows");
    }

    #[test]
    fn driven_past_lossless_the_filter_is_an_oscillator_and_the_tanh_sets_its_level() {
        let sr = 48_000.0;
        let n = 96_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 0.01;
        r[0] = 0.01;
        let mut d = def(FilterMode::Bandpass, 440.0, 1.2);
        d.drive = Signal::constant(1.0);
        Svf::new(d, sr).process(&mut l, &mut r, 0, 0);
        let late = l[n - 4800..].iter().fold(0.0f64, |a, x| a.max(x.abs()));
        assert!(late > 0.1, "grew from a whisper into a tone: {late}");
        assert!(late < 2.0, "and held: {late}");
    }

    #[test]
    fn past_full_resonance_the_filter_sings() {
        let sr = 48_000.0;
        let n = 96_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        Svf::new(def(FilterMode::Bandpass, 440.0, 1.1), sr).process(&mut l, &mut r, 0, 0);
        let late = l[n - 4800..].iter().fold(0.0f64, |a, x| a.max(x.abs()));
        assert!(late > 0.05, "still ringing after two seconds from one impulse: {late}");
        assert!(late < 10.0, "and bounded");
    }

    fn rms_of_sine(mode: FilterMode, fc: f64, hz: f64) -> f64 {
        let sr = 48_000.0;
        let n = 48_000;
        let mut l: Vec<f64> = (0..n).map(|i| (std::f64::consts::TAU * hz * i as f64 / sr).sin()).collect();
        let mut r = l.clone();
        Svf::new(def(mode, fc, 0.0), sr).process(&mut l, &mut r, 0, 0);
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
            Svf::new(def(FilterMode::Lowpass, 1000.0, res), sr).process(&mut l, &mut r, 0, 0);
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
        d.cutoff_hz = Signal::lfo(d.cutoff_hz.base, super::super::LfoDef { rate_hz: 5.0, depth: 600.0, phase: 0.0, shape: Default::default() });
        let n = 4096;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut f = Svf::new(d.clone(), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                f.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
