use super::bus::FxState;
use super::{saturate, DriveShape, Effect, FxDef, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopDef {
    /// The stages inside the loop, in order.
    pub chain: Vec<FxDef>,
    /// Loop delay in SAMPLES; one sample at the least.
    pub time: Option<Signal>,
    /// Or a pitch in Hz: the delay is one period. Wins over `time`.
    pub rate_hz: Option<Signal>,
    /// Loop gain. Past 1 the loop grows until the saturator holds it.
    pub gain: Signal,
    /// Darkening of the return, 0..1.
    pub damp: Signal,
    /// Drive into the saturator on the return; 0 bypasses it and caps
    /// the gain below 1.
    pub drive: Signal,
    pub shape: DriveShape,
    /// Wet/dry: 1 is the loop alone.
    pub mix: Signal,
}

/// Longest loop we will allocate, in seconds.
pub const MAX_SECONDS: f64 = 2.0;
const MAX_PLAIN_GAIN: f64 = 0.98;

/// A loop around a chain, run a sample at a time: what comes out of the
/// chain goes back into it, `time` later, times `gain`. With `rate_hz` the
/// delay is one period, and a click in is a plucked string with whatever
/// the chain does in the string — a filter, a fold, a ring modulator.
/// Past unity gain the loop takes off and the saturator holds it. The
/// stages are ordinary bus stages, fed one sample per call.
#[derive(Debug)]
pub struct LoopFx {
    def: LoopDef,
    sample_rate: f64,
    stages: Vec<FxState>,
    line: [Vec<f64>; 2],
    write: usize,
    damp_state: [f64; 2],
    time: Slew,
    gain: Slew,
    damp: Slew,
    drive: Slew,
    mix: Slew,
}

impl LoopFx {
    pub fn new(def: LoopDef, sample_rate: f64) -> Self {
        let stages = def.chain.iter().map(|f| FxState::new(&f.kind, sample_rate)).collect();
        let cap = Self::capacity_for(&def, sample_rate);
        Self {
            def,
            sample_rate,
            stages,
            line: [vec![0.0; cap], vec![0.0; cap]],
            write: 0,
            damp_state: [0.0; 2],
            time: Slew::new(sample_rate),
            gain: Slew::new(sample_rate),
            damp: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
        }
    }

    fn capacity_for(def: &LoopDef, sample_rate: f64) -> usize {
        let max = MAX_SECONDS * sample_rate;
        let by_time = def.time.as_ref().map_or(0.0, |t| t.max());
        // A pitch can go as low as 20 Hz: a period of sr/20.
        let by_rate = if def.rate_hz.is_some() { sample_rate / 20.0 } else { 0.0 };
        (by_time.max(by_rate).max(2.0).min(max) as usize) + 8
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

impl Effect for LoopFx {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Loop(def) = kind {
            let same_chain = def.chain.len() == self.def.chain.len() && def.chain.iter().zip(&self.def.chain).all(|(a, b)| a.id == b.id);
            if same_chain {
                for (s, f) in self.stages.iter_mut().zip(&def.chain) {
                    s.effect().set_kind(&f.kind);
                }
            } else {
                self.stages = def.chain.iter().map(|f| FxState::new(&f.kind, self.sample_rate)).collect();
            }
            let cap = Self::capacity_for(def, self.sample_rate);
            let old_len = self.line[0].len();
            if cap > old_len {
                // Oldest to newest, then silence: what is ringing keeps its time.
                for ch in 0..2 {
                    let old = &self.line[ch];
                    let mut v = Vec::with_capacity(cap);
                    for i in 0..old_len {
                        v.push(old[(self.write + i) % old_len]);
                    }
                    v.resize(cap, 0.0);
                    self.line[ch] = v;
                }
                self.write = old_len % cap;
            }
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let cap = self.line[0].len();
        let max_delay = (cap - 3) as f64;
        let def = self.def.clone();
        let mut one_l = [0.0];
        let mut one_r = [0.0];
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let target = match (&def.rate_hz, &def.time) {
                (Some(hz), _) => sr / hz.at(s, n, sr).max(20.0),
                (None, Some(t)) => t.at(s, n, sr),
                (None, None) => 1.0,
            };
            let t = self.time.next(target.clamp(1.0, max_delay));
            let drive = self.drive.next(def.drive.at(s, n, sr).max(0.0));
            let top = if drive > 0.0 { 4.0 } else { MAX_PLAIN_GAIN };
            let gain = self.gain.next(def.gain.at(s, n, sr).clamp(-top, top));
            let damp = self.damp.next(def.damp.at(s, n, sr).clamp(0.0, 1.0));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let coef = if damp <= 0.0 { 1.0 } else { 1.0 - (-TAU * (300.0 + (18_000.0 - 300.0) * (1.0 - damp) * (1.0 - damp)) / sr).exp() };
            let ins = [l[i], r[i]];
            for ch in 0..2 {
                let back = Self::read(&self.line[ch], self.write, t);
                self.damp_state[ch] += coef * (back - self.damp_state[ch]);
                let fb = saturate(def.shape, drive, self.damp_state[ch] * gain);
                if ch == 0 { one_l[0] = ins[0] + fb } else { one_r[0] = ins[1] + fb }
            }
            for stage in &mut self.stages {
                stage.effect().process(&mut one_l, &mut one_r, s, n);
            }
            self.line[0][self.write] = one_l[0];
            self.line[1][self.write] = one_r[0];
            self.write = (self.write + 1) % cap;
            l[i] = ins[0] * (1.0 - mix) + one_l[0] * mix;
            r[i] = ins[1] * (1.0 - mix) + one_r[0] * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DriveDef, FilterDef, FilterMode};
    use super::*;

    fn drive(id: u64, gain: f64) -> FxDef {
        FxDef { id, per_note: false, kind: FxKind::Drive(DriveDef { gain: Signal::constant(gain), out: Signal::constant(1.0), shape: DriveShape::Tanh }) }
    }

    fn def(chain: Vec<FxDef>, hz: f64, gain: f64, drive: f64) -> LoopDef {
        LoopDef {
            chain,
            time: None,
            rate_hz: Some(Signal::constant(hz)),
            gain: Signal::constant(gain),
            damp: Signal::constant(0.2),
            drive: Signal::constant(drive),
            shape: DriveShape::Tanh,
            mix: Signal::constant(1.0),
        }
    }

    fn goertzel(x: &[f64], hz: f64, sr: f64) -> f64 {
        let w = TAU * hz / sr;
        let c = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0, 0.0);
        for &v in x {
            let s0 = v + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() / x.len() as f64
    }

    #[test]
    fn a_click_into_a_loop_at_a_pitch_is_a_plucked_string() {
        let sr = 48_000.0;
        let n = 48_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 0.5;
        r[0] = 0.5;
        LoopFx::new(def(vec![], 240.0, 0.98, 0.0), sr).process(&mut l, &mut r, 0, 0);
        let mid = &l[12_000..36_000];
        assert!(goertzel(mid, 240.0, sr) > 10.0 * goertzel(mid, 300.0, sr), "rings at the pitch");
        assert!(goertzel(mid, 480.0, sr) > 5.0 * goertzel(mid, 400.0, sr), "and its harmonics");
        let late = l[n - 4800..].iter().fold(0.0f64, |a, x| a.max(x.abs()));
        assert!(late < 0.5, "and decays under unity: {late}");
    }

    #[test]
    fn past_unity_with_a_drive_in_the_loop_it_sustains_and_holds() {
        let sr = 48_000.0;
        let n = 48_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 0.2;
        r[0] = 0.2;
        LoopFx::new(def(vec![drive(1, 1.0)], 300.0, 1.2, 1.0), sr).process(&mut l, &mut r, 0, 0);
        let late = l[n - 4800..].iter().fold(0.0f64, |a, x| a.max(x.abs()));
        assert!(late > 0.3, "still going: {late}");
        assert!(late < 1.5, "and bounded: {late}");
    }

    #[test]
    fn a_stage_in_the_loop_is_in_the_string_and_block_size_does_not_matter() {
        let sr = 48_000.0;
        let lp = FxDef {
            id: 7,
            per_note: false,
            kind: FxKind::Filter(FilterDef { cutoff_hz: Signal::constant(1500.0), res: Signal::constant(0.2), drive: Signal::constant(0.0), mode: FilterMode::Lowpass, gain: Signal::constant(1.0), shape: DriveShape::Tanh }),
        };
        let d = def(vec![lp], 240.0, 0.98, 0.0);
        let n = 8192;
        let input: Vec<f64> = (0..n).map(|i| if i < 20 { ((i * 7919) % 101) as f64 / 50.0 - 1.0 } else { 0.0 }).collect();
        let render = |block: usize| {
            let mut f = LoopFx::new(d.clone(), sr);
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
        let a = render(64);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-9));
        let mid = &a[2000..8000];
        assert!(goertzel(mid, 240.0, sr) > 30.0 * goertzel(mid, 4800.0, sr), "the lowpass in the string darkens it");
    }
}
