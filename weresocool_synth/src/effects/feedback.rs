use super::{saturate, DriveShape, Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedbackDef {
    /// Loop gain. Past 1 the loop grows until the saturator holds it.
    pub gain: Signal,
    /// Loop delay in SAMPLES. Floors at one render block plus a sample.
    pub time: Signal,
    /// Darkening of the returned signal 0..1.
    pub damp: Signal,
    /// Drive into the `tanh` that bounds the loop; 0 bypasses it and caps
    /// the gain below 1.
    pub drive: Signal,
    #[serde(default)]
    pub shape: DriveShape,
    /// Return a named line — a `Send` — instead of this chain's own tail.
    #[serde(default)]
    pub from: Option<String>,
}

/// The closing of a loop. Wherever this stands on a chain, what reaches it
/// is sent back, after `time`, to the start of every chain that ends here:
/// `x | Filter { .. } | Reverb { .. } | Feedback { gain: 6/5 }` feeds the
/// reverb's tail back into the filter, and past unity gain the loop takes
/// off and the `tanh` holds it — no-input mixing, on a bus.
///
/// The signal itself passes through untouched; the loop is a second path.
/// The bus runs a block at a time, so the return is read from what was
/// written in earlier blocks: a `time` shorter than the block floors at it.
#[derive(Debug, Clone, PartialEq)]
pub struct Feedback {
    def: FeedbackDef,
    sample_rate: f64,
    line: [Vec<f64>; 2],
    write: usize,
    /// Absolute sample of the next write.
    head: u64,
    damp_state: [f64; 2],
    gain: Slew,
    time: Slew,
    damp: Slew,
    drive: Slew,
}

/// Longest loop we will allocate, in seconds.
pub const MAX_SECONDS: f64 = 10.0;
const MAX_PLAIN_GAIN: f64 = 0.98;

impl Feedback {
    pub fn new(def: FeedbackDef, sample_rate: f64) -> Self {
        let mut f = Self {
            def,
            sample_rate,
            line: [Vec::new(), Vec::new()],
            write: 0,
            head: 0,
            damp_state: [0.0; 2],
            gain: Slew::new(sample_rate),
            time: Slew::new(sample_rate),
            damp: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
        };
        let need = f.needed(0);
        f.ensure_capacity(need);
        f
    }

    fn capacity(&self) -> usize {
        self.line[0].len()
    }

    /// Room for the longest time written, or a block and a sample, whichever
    /// is more, plus the interpolated read.
    fn needed(&self, block: usize) -> usize {
        let time = self.def.time.max().max(1.0).min(MAX_SECONDS * self.sample_rate) as usize;
        time.max(block + 1) + 8
    }

    /// Grow the line, oldest to newest, then silence.
    fn ensure_capacity(&mut self, needed: usize) {
        let cap = self.capacity();
        if needed <= cap {
            return;
        }
        for ch in 0..2 {
            let mut v = Vec::with_capacity(needed);
            for i in 0..cap {
                v.push(self.line[ch][(self.write + i) % cap]);
            }
            v.resize(needed, 0.0);
            self.line[ch] = v;
        }
        self.write = cap % needed;
    }

    /// The line at absolute sample `p`, or silence before the start.
    #[inline(always)]
    fn at(&self, ch: usize, p: f64) -> f64 {
        let cap = self.capacity();
        let p0 = p.floor();
        let frac = p - p0;
        let read = |q: f64| -> f64 {
            if q < 0.0 {
                return 0.0;
            }
            let q = q as u64;
            if q >= self.head || self.head - q > cap as u64 {
                return 0.0;
            }
            let back = (self.head - q) as usize;
            self.line[ch][(self.write + cap - back) % cap]
        };
        let a = read(p0);
        let b = read(p0 + 1.0);
        a + (b - a) * frac
    }

    /// Add the loop's return into a head's input for this block. Reads only
    /// what earlier blocks wrote, so the block size cannot leak in. The line
    /// is indexed by its own count of samples written, not the piece clock:
    /// a looping player wraps the clock and the loop must not notice.
    pub fn read_into(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let floor = l.len() as f64 + 1.0;
        let max = MAX_SECONDS * sr;
        self.ensure_capacity(self.needed(l.len()));
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let t = self.time.next(self.def.time.at(s, n, sr).max(floor).min(max));
            let p = (self.head + i as u64) as f64 - t;
            l[i] += self.at(0, p);
            r[i] += self.at(1, p);
        }
    }
}

impl Feedback {
    /// The named line this returns, if it returns one.
    pub fn from(&self) -> Option<&str> {
        self.def.from.as_deref()
    }

    /// As `read_into`, from a named line instead of this chain's tail: the
    /// line `time` back, damped, through the gain and the saturator.
    pub fn read_from(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64, line: &super::bus::Line) {
        let sr = self.sample_rate;
        let floor = l.len() as f64 + 1.0;
        let max = (MAX_SECONDS * sr).min(line.reach(l.len()) as f64);
        let def = self.def.clone();
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let t = self.time.next(def.time.at(s, n, sr).max(floor).min(max));
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            let top = if drive > 0.0 { 4.0 } else { MAX_PLAIN_GAIN };
            let gain = self.gain.next(def.gain.at(s, n, sr).clamp(0.0, top));
            let damp = self.damp.next(def.damp.at(s, n, sr).clamp(0.0, 1.0));
            let coef = if damp <= 0.0 { 1.0 } else { 1.0 - (-TAU * (300.0 + (18_000.0 - 300.0) * (1.0 - damp) * (1.0 - damp)) / sr).exp() };
            let back = t - i as f64;
            for ch in 0..2 {
                let v = line.at(ch, back);
                self.damp_state[ch] += coef * (v - self.damp_state[ch]);
                let y = saturate(def.shape, drive, self.damp_state[ch] * gain);
                if ch == 0 { l[i] += y } else { r[i] += y }
            }
        }
    }
}

impl Effect for Feedback {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Feedback(def) = kind {
            if *def != self.def {
                self.def = def.clone();
                let need = self.needed(0);
                self.ensure_capacity(need);
            }
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        // Returning a named line, this chain's own tail is not kept.
        if self.def.from.is_some() {
            return;
        }
        let sr = self.sample_rate;
        self.ensure_capacity(self.needed(l.len()));
        let cap = self.capacity();
        let def = self.def.clone();
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            let top = if drive > 0.0 { 4.0 } else { MAX_PLAIN_GAIN };
            let gain = self.gain.next(def.gain.at(s, n, sr).clamp(0.0, top));
            let damp = self.damp.next(def.damp.at(s, n, sr).clamp(0.0, 1.0));
            let coef = if damp <= 0.0 { 1.0 } else { 1.0 - (-TAU * (300.0 + (18_000.0 - 300.0) * (1.0 - damp) * (1.0 - damp)) / sr).exp() };
            let ins = [l[i], r[i]];
            for ch in 0..2 {
                self.damp_state[ch] += coef * (ins[ch] - self.damp_state[ch]);
                let v = self.damp_state[ch] * gain;
                self.line[ch][self.write] = saturate(def.shape, drive, v);
            }
            self.write = (self.write + 1) % cap;
            self.head += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(gain: f64, time: f64, drive: f64) -> FeedbackDef {
        FeedbackDef {
            gain: Signal::constant(gain),
            time: Signal::constant(time),
            damp: Signal::constant(0.0),
            drive: Signal::constant(drive),
            shape: Default::default(),
            from: None,
        }
    }

    /// Run a loop of nothing: the return is added to the same block that
    /// then feeds the line. Blocks of `block` samples, `n` in all.
    fn run(d: FeedbackDef, n: usize, block: usize, impulse: bool) -> Vec<f64> {
        let mut fb = Feedback::new(d, 48_000.0);
        let mut out = Vec::new();
        let mut at = 0;
        while at < n {
            let len = block.min(n - at);
            let mut l = vec![0.0; len];
            let mut r = vec![0.0; len];
            if impulse && at == 0 {
                l[0] = 1.0;
                r[0] = 1.0;
            }
            fb.read_into(&mut l, &mut r, at as u64, at as u64);
            fb.process(&mut l, &mut r, at as u64, at as u64);
            out.extend_from_slice(&l);
            at += len;
        }
        out
    }

    #[test]
    fn the_return_comes_back_after_time_and_decays_by_gain() {
        let x = run(def(0.5, 100.0, 0.0), 1000, 32, true);
        assert!((x[100] - 0.5).abs() < 1e-9, "{:?}", &x[98..103]);
        assert!((x[200] - 0.25).abs() < 1e-9);
        assert!(x[150].abs() < 1e-12);
    }

    #[test]
    fn a_time_shorter_than_the_block_floors_at_the_block() {
        let x = run(def(0.5, 10.0, 0.0), 400, 64, true);
        assert!(x[10].abs() < 1e-12, "not before the block");
        assert!((x[65] - 0.5).abs() < 1e-9, "{:?}", &x[60..70]);
    }

    #[test]
    fn past_unity_the_loop_grows_and_the_tanh_holds_it() {
        let x = run(def(1.5, 100.0, 1.0), 48_000, 64, true);
        let late = x[40_000..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(late > 0.5, "still loud after 400 laps: {late}");
        assert!(late <= 1.0, "bounded: {late}");
    }

    /// A looping player wraps the piece clock. The line counts its own
    /// samples, so the return neither drops out nor doubles at the wrap.
    #[test]
    fn a_clock_wrap_does_not_break_the_loop() {
        let d = def(0.5, 100.0, 0.0);
        let straight = run(d.clone(), 1000, 32, true);
        let mut fb = Feedback::new(d, 48_000.0);
        let mut out = Vec::new();
        let mut at = 0u64;
        for b in 0..(1000 / 32) {
            let mut l = vec![0.0; 32];
            let mut r = vec![0.0; 32];
            if b == 0 {
                l[0] = 1.0;
                r[0] = 1.0;
            }
            // the clock wraps every 300 samples
            let clock = at % 300;
            fb.read_into(&mut l, &mut r, clock, clock);
            fb.process(&mut l, &mut r, clock, clock);
            out.extend_from_slice(&l);
            at += 32;
        }
        assert!(straight.iter().zip(&out).all(|(x, y)| (x - y).abs() < 1e-12));
    }

    #[test]
    fn block_size_does_not_change_the_output_once_time_clears_the_block() {
        let mut d = def(0.7, 300.0, 1.0);
        d.time = Signal::lfo(d.time.base, super::super::LfoDef { rate_hz: 2.0, depth: 20.0, phase: 0.0, shape: Default::default() });
        let a = run(d.clone(), 8192, 64, true);
        let b = run(d, 8192, 256, true);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-9));
    }
}
