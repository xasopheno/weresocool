use super::{saturate, DelayDef, Effect, FxKind, Signal, Slew};
use std::f64::consts::TAU;

/// Stereo feedback delay with a fractional (linearly interpolated) read
/// head and one-pole damping in the feedback path.
///
/// The read position follows the `time` signal per sample, slewed with a
/// ~5 ms time constant, so a modulated or edited delay time bends pitch the
/// way a tape delay does instead of clicking — and an LFO on `time` is a
/// chorus/flanger for free.
#[derive(Debug, Clone, PartialEq)]
pub struct Delay {
    def: DelayDef,
    sample_rate: f64,
    buf_l: Vec<f64>,
    buf_r: Vec<f64>,
    write: usize,
    /// Current (slewed) delay in samples.
    time: f64,
    time_slew: f64,
    /// Feedback-path damping filter state.
    damp_l: f64,
    damp_r: f64,
    started: bool,
    feedback: Slew,
    mix: Slew,
    cross: Slew,
    damp: Slew,
    drive: Slew,
}

/// Hard ceiling on a delay line: 60 s at any sample rate.
const MAX_SECONDS: f64 = 60.0;
/// Feedback is clamped here so a runaway `feedback: 1` decays instead of
/// growing without bound.
const MAX_FEEDBACK: f64 = 0.98;
/// With a saturator in the loop the feedback may pass unity: the repeats
/// grow into the `tanh` and hold there.
const MAX_DRIVEN_FEEDBACK: f64 = 1.2;

impl Delay {
    pub fn new(def: DelayDef, sample_rate: f64) -> Self {
        let mut d = Self {
            def,
            sample_rate,
            buf_l: Vec::new(),
            buf_r: Vec::new(),
            write: 0,
            time: 0.0,
            // 5 ms time constant
            time_slew: 1.0 - (-1.0 / (0.005 * sample_rate)).exp(),
            damp_l: 0.0,
            damp_r: 0.0,
            started: false,
            feedback: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
            cross: Slew::new(sample_rate),
            damp: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
        };
        let needed = Self::needed_capacity(&d.def.time, sample_rate);
        d.ensure_capacity(needed);
        d
    }

    fn needed_capacity(time: &Signal, sample_rate: f64) -> usize {
        let max = time.max().max(1.0).min(MAX_SECONDS * sample_rate);
        // headroom for the interpolated read one sample past the max
        (max * 1.25).ceil() as usize + 4
    }

    fn capacity(&self) -> usize {
        self.buf_l.len()
    }

    /// Grow the line if a new definition needs more room. Growing appends
    /// silence after the newest sample so what is already ringing keeps its
    /// timing.
    fn ensure_capacity(&mut self, needed: usize) {
        let cap = self.capacity();
        if needed <= cap {
            return;
        }
        let mut l = Vec::with_capacity(needed);
        let mut r = Vec::with_capacity(needed);
        // Oldest → newest, then zero padding.
        for i in 0..cap {
            let idx = (self.write + i) % cap;
            l.push(self.buf_l[idx]);
            r.push(self.buf_r[idx]);
        }
        l.resize(needed, 0.0);
        r.resize(needed, 0.0);
        self.buf_l = l;
        self.buf_r = r;
        self.write = cap % needed;
    }

    #[inline(always)]
    fn read(buf: &[f64], write: usize, delay: f64) -> f64 {
        let cap = buf.len();
        let d0 = delay.floor();
        let frac = delay - d0;
        let d0 = d0 as usize;
        let i0 = (write + cap - d0 % cap) % cap;
        let i1 = (i0 + cap - 1) % cap;
        buf[i0] + (buf[i1] - buf[i0]) * frac
    }

    #[inline(always)]
    fn damp_coef(damp: f64, sample_rate: f64) -> f64 {
        // damp 0 → the filter is bypassed, damp 1 → ~300 Hz (dark)
        let d = damp.clamp(0.0, 1.0);
        if d <= 0.0 {
            return 1.0;
        }
        let fc = 300.0 + (18_000.0 - 300.0) * (1.0 - d) * (1.0 - d);
        1.0 - (-TAU * fc / sample_rate).exp()
    }
}

impl Effect for Delay {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Delay(def) = kind {
            if *def != self.def {
                self.def = def.clone();
                self.ensure_capacity(Self::needed_capacity(&def.time, self.sample_rate));
            }
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let cap = self.capacity();
        let sr = self.sample_rate;
        let max_delay = (cap - 3) as f64;
        let def = &self.def;

        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let target = def.time.at(s, n, sr).clamp(1.0, max_delay);
            if !self.started {
                self.time = target;
                self.started = true;
            } else {
                self.time += (target - self.time) * self.time_slew;
            }
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            let top = if drive > 0.0 { MAX_DRIVEN_FEEDBACK } else { MAX_FEEDBACK };
            let feedback = self.feedback.next(def.feedback.at(s, n, sr).clamp(0.0, top));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let damp = Self::damp_coef(self.damp.next(def.damp.at(s, n, sr)), sr);
            let cross = self.cross.next(def.cross.at(s, n, sr).clamp(0.0, 1.0));

            let wet_l = Self::read(&self.buf_l, self.write, self.time);
            let wet_r = Self::read(&self.buf_r, self.write, self.time);

            self.damp_l += damp * (wet_l - self.damp_l);
            self.damp_r += damp * (wet_r - self.damp_r);

            let fb_l = self.damp_l * (1.0 - cross) + self.damp_r * cross;
            let fb_r = self.damp_r * (1.0 - cross) + self.damp_l * cross;
            let fb_l = saturate(def.shape, drive, fb_l * feedback);
            let fb_r = saturate(def.shape, drive, fb_r * feedback);
            self.buf_l[self.write] = l[i] + fb_l;
            self.buf_r[self.write] = r[i] + fb_r;
            self.write = (self.write + 1) % cap;

            l[i] = l[i] * (1.0 - mix) + wet_l * mix;
            r[i] = r[i] * (1.0 - mix) + wet_r * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(time: f64, feedback: f64, mix: f64) -> DelayDef {
        DelayDef {
            time: Signal::constant(time),
            feedback: Signal::constant(feedback),
            mix: Signal::constant(mix),
            damp: Signal::constant(0.0),
            cross: Signal::constant(0.0),
            drive: Signal::constant(0.0),
            shape: Default::default(),
        }
    }

    #[test]
    fn driven_past_unity_the_repeats_hold_instead_of_running_away() {
        let mut d = def(100.0, 1.15, 1.0);
        d.drive = Signal::constant(2.0);
        let mut d = Delay::new(d, 48_000.0);
        let n = 48_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 0.5;
        r[0] = 0.5;
        d.process(&mut l, &mut r, 0, 0);
        let late = l[40_000..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(late > 0.2, "still going after 400 repeats: {late}");
        assert!(late < 1.0, "and held: {late}");
    }

    #[test]
    fn ping_pong_bounces_between_channels() {
        let mut d = def(4.0, 0.5, 1.0);
        d.cross = Signal::constant(1.0);
        let mut d = Delay::new(d, 48_000.0);
        let mut l = vec![0.0; 16];
        let mut r = vec![0.0; 16];
        l[0] = 1.0; // left only
        d.process(&mut l, &mut r, 0, 0);
        assert!(
            (l[4] - 1.0).abs() < 1e-9 && r[4].abs() < 1e-12,
            "first repeat stays left"
        );
        assert!(
            l[8].abs() < 1e-12 && (r[8] - 0.5).abs() < 1e-9,
            "second repeat crosses to right"
        );
        assert!(
            (l[12] - 0.25).abs() < 1e-9 && r[12].abs() < 1e-12,
            "and back"
        );
    }

    #[test]
    fn impulse_comes_back_after_time_samples() {
        let mut d = Delay::new(def(10.0, 0.0, 1.0), 48_000.0);
        let mut l = vec![0.0; 32];
        let mut r = vec![0.0; 32];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, 0, 0);
        assert!(l[0].abs() < 1e-12, "fully wet: dry is gone");
        assert!(
            (l[10] - 1.0).abs() < 1e-9,
            "echo lands at sample 10: {:?}",
            &l[..16]
        );
        assert!(l[11].abs() < 1e-12);
    }

    #[test]
    fn feedback_produces_decaying_repeats() {
        let mut d = Delay::new(def(4.0, 0.5, 1.0), 48_000.0);
        let mut l = vec![0.0; 20];
        let mut r = vec![0.0; 20];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, 0, 0);
        assert!((l[4] - 1.0).abs() < 1e-9);
        assert!((l[8] - 0.5).abs() < 1e-9);
        assert!((l[12] - 0.25).abs() < 1e-9);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let mut modulated = def(200.0, 0.6, 0.5);
        modulated.time = Signal::lfo(modulated.time.base, super::super::LfoDef {
            rate_hz: 3.0,
            depth: 40.0,
            phase: 0.0,
            shape: Default::default(),
        });
        let n = 4096;
        let input: Vec<f64> = (0..n)
            .map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0)
            .collect();

        let render = |block: usize| {
            let mut d = Delay::new(modulated.clone(), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                d.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(1024);
        let c = render(n);
        for i in 0..n {
            assert!(
                (a[i] - b[i]).abs() < 1e-12 && (a[i] - c[i]).abs() < 1e-12,
                "sample {i}"
            );
        }
    }

    #[test]
    fn growing_the_line_keeps_the_echo_timing() {
        let mut d = Delay::new(def(10.0, 0.0, 1.0), 48_000.0);
        let mut l = vec![0.0; 5];
        let mut r = vec![0.0; 5];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, 0, 0);
        // A longer time demands a bigger buffer; the impulse written at
        // sample 0 must still read out at sample 10 with the OLD time
        // (slew keeps it there for the first samples), so grow, then ask
        // for the original time again.
        d.set_kind(&FxKind::Delay(def(1000.0, 0.0, 1.0)));
        d.set_kind(&FxKind::Delay(def(10.0, 0.0, 1.0)));
        let mut l = vec![0.0; 20];
        let mut r = vec![0.0; 20];
        d.process(&mut l, &mut r, 5, 5);
        assert!(
            (l[5] - 1.0).abs() < 1e-6,
            "echo at absolute sample 10: {:?}",
            &l[..8]
        );
    }
}
