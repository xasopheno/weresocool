//! A true-peak-ish brick wall limiter with lookahead.
//!
//! The guarantee is the point: nothing leaves here above `ceiling`, ever, and
//! it gets there without the clipping that a bare `clamp` would make. The
//! signal is delayed by the lookahead while the gain is computed from the
//! peaks that have not arrived yet, so the gain is already down when the
//! transient lands. No transient is caught late and none is squashed early.
//!
//! How the guarantee holds. A monotonic deque keeps the MINIMUM required gain
//! across the lookahead window, so `target` is always the worst thing coming.
//! The gain then walks toward that target by at most `1/lookahead` per sample,
//! which reaches any target in at most `lookahead` samples — exactly the head
//! start the delay bought. The clamp at the end is belt and braces for the
//! arithmetic, not the mechanism.
//!
//! Channels are linked: one gain, computed from whichever side is louder, so
//! limiting never pulls the stereo image sideways.

use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitDef {
    /// Input gain, applied before the wall. Push here to make it work.
    pub gain: Signal,
    /// Nothing leaves above this.
    pub ceiling: Signal,
    /// Recovery time constant, in samples.
    pub release: Signal,
    /// Lookahead in samples. Read once, at construction: it is the length of a
    /// delay line, not a knob to sweep.
    pub lookahead: f64,
}

/// Longest lookahead we will allocate, in seconds.
pub const MAX_LOOKAHEAD_SECONDS: f64 = 0.05;

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    def: LimitDef,
    sample_rate: f64,
    /// The delayed signal, one ring per channel.
    buf: [Vec<f64>; 2],
    write: usize,
    look: usize,
    /// Monotonic deque of (sample index, required gain), minimum at the front.
    window: VecDeque<(u64, f64)>,
    gain: f64,
    /// Largest gain step per sample on the way down.
    attack_step: f64,
    gain_in: Slew,
    ceiling: Slew,
}

impl Limit {
    pub fn new(def: LimitDef, sample_rate: f64) -> Self {
        let look = (def.lookahead.max(1.0)).min(MAX_LOOKAHEAD_SECONDS * sample_rate) as usize;
        let look = look.max(1);
        Self {
            def,
            sample_rate,
            buf: [vec![0.0; look + 1], vec![0.0; look + 1]],
            write: 0,
            look,
            window: VecDeque::with_capacity(look + 1),
            gain: 1.0,
            attack_step: 1.0 / look as f64,
            gain_in: Slew::new(sample_rate),
            ceiling: Slew::new(sample_rate),
        }
    }

    /// Gain reduction currently applied, 0 (none) to 1 (silence). For a meter.
    pub fn reduction(&self) -> f64 {
        1.0 - self.gain
    }
}

impl Effect for Limit {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Limit(def) = kind {
            // `lookahead` is the delay line's length; changing it would throw
            // away everything in flight. Everything else is live.
            self.def = LimitDef { lookahead: self.def.lookahead.clone(), ..def.clone() };
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        let cap = self.buf[0].len();

        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let gain_in = self.gain_in.next(def.gain.at(s, n, sr).max(0.0));
            let ceiling = self.ceiling.next(def.ceiling.at(s, n, sr).clamp(1e-4, 1.0));
            let release = def.release.at(s, n, sr).max(1.0);
            let release_coef = 1.0 - (-1.0 / release).exp();

            let xl = l[i] * gain_in;
            let xr = r[i] * gain_in;

            // Write into the delay, then read the sample that is `look` old.
            self.buf[0][self.write] = xl;
            self.buf[1][self.write] = xr;
            let read = (self.write + cap - self.look) % cap;
            let dl = self.buf[0][read];
            let dr = self.buf[1][read];
            self.write = (self.write + 1) % cap;

            // What this incoming sample will demand when it arrives.
            let peak = xl.abs().max(xr.abs());
            let required = if peak > ceiling { ceiling / peak } else { 1.0 };

            // Keep the deque increasing, so the front is the window's minimum.
            while self.window.back().is_some_and(|&(_, g)| g >= required) {
                self.window.pop_back();
            }
            self.window.push_back((s, required));
            while self.window.front().is_some_and(|&(idx, _)| idx + self.look as u64 <= s) {
                self.window.pop_front();
            }
            let target = self.window.front().map_or(1.0, |&(_, g)| g);

            if target < self.gain {
                // Down: linear, and never slower than the head start allows.
                self.gain = (self.gain - self.attack_step).max(target);
            } else {
                // Up: exponential, the part you hear as the limiter breathing.
                self.gain += (target - self.gain) * release_coef;
            }

            l[i] = (dl * self.gain).clamp(-ceiling, ceiling);
            r[i] = (dr * self.gain).clamp(-ceiling, ceiling);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(gain: f64, ceiling: f64, look: f64) -> LimitDef {
        LimitDef {
            gain: Signal::constant(gain),
            ceiling: Signal::constant(ceiling),
            release: Signal::constant(2400.0),
            lookahead: look,
        }
    }

    fn run(d: LimitDef, input: &[f64]) -> Vec<f64> {
        let mut lim = Limit::new(d, 48_000.0);
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        lim.process(&mut l, &mut r, 0, 0);
        l
    }

    #[test]
    fn nothing_leaves_above_the_ceiling() {
        // A nasty signal: quiet, then a lone spike, then loud.
        let mut input = vec![0.05; 2000];
        input[500] = 4.0;
        input.extend(std::iter::repeat(0.9).take(2000));
        for ceiling in [0.5, 0.9, 0.98] {
            let out = run(def(3.0, ceiling, 240.0), &input);
            let peak = out.iter().fold(0.0f64, |a, x| a.max(x.abs()));
            assert!(peak <= ceiling + 1e-12, "ceiling {ceiling}, peak {peak}");
        }
    }

    /// The reason for the lookahead: the gain is already down when the spike
    /// lands, so the spike is turned down rather than flattened. A limiter
    /// without lookahead clips the leading edge and leaves a square corner.
    #[test]
    fn the_transient_is_turned_down_not_clipped() {
        let look = 240.0;
        let mut input = vec![0.0; 2000];
        // A short burst of a sine, well over the ceiling.
        for (i, v) in input.iter_mut().enumerate().take(1100).skip(1000) {
            *v = 3.0 * ((i - 1000) as f64 / 100.0 * std::f64::consts::PI).sin();
        }
        let out = run(def(1.0, 0.9, look), &input);

        // The burst arrives `look` samples later, and its shape survives: a
        // clipped burst would sit pinned at the ceiling for most of its length.
        let burst = &out[1000 + look as usize..1100 + look as usize];
        let at_ceiling = burst.iter().filter(|x| x.abs() > 0.89).count();
        assert!(at_ceiling < 30, "shape preserved, not flattened: {at_ceiling}/100");
        assert!(burst.iter().any(|x| x.abs() > 0.5), "and it is still loud");
    }

    #[test]
    fn quiet_signal_passes_untouched() {
        let input: Vec<f64> = (0..4000)
            .map(|i| 0.2 * (i as f64 / 50.0 * std::f64::consts::PI).sin())
            .collect();
        let out = run(def(1.0, 0.95, 240.0), &input);
        // Delayed by the lookahead, otherwise identical.
        for i in 0..3000 {
            assert!(
                (out[i + 240] - input[i]).abs() < 1e-12,
                "sample {i}: {} vs {}",
                out[i + 240],
                input[i]
            );
        }
    }

    #[test]
    fn it_recovers_after_the_loud_part() {
        let mut input = vec![3.0; 2000];
        input.extend(std::iter::repeat(0.1).take(20_000));
        let out = run(def(1.0, 0.9, 240.0), &input);
        // Long after the loud section the gain is back, so 0.1 is 0.1 again.
        let late = &out[15_000..];
        let mean = late.iter().map(|x| x.abs()).sum::<f64>() / late.len() as f64;
        assert!((mean - 0.1).abs() < 0.005, "recovered to {mean}");
    }

    #[test]
    fn input_gain_pushes_into_the_wall() {
        let input: Vec<f64> = (0..8000)
            .map(|i| 0.5 * (i as f64 / 60.0 * std::f64::consts::PI).sin())
            .collect();
        let soft = run(def(1.0, 0.9, 240.0), &input);
        let hard = run(def(4.0, 0.9, 240.0), &input);
        let rms = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
        assert!(rms(&hard[4000..]) > rms(&soft[4000..]) * 1.5, "louder, still capped");
        assert!(hard.iter().fold(0.0f64, |a, x| a.max(x.abs())) <= 0.9 + 1e-12);
    }

    #[test]
    fn channels_are_linked() {
        // Loud on the left only: both sides must duck by the same amount, or
        // the image walks right whenever the limiter works.
        let n = 4000;
        let left: Vec<f64> = (0..n).map(|i| if i > 1000 { 3.0 } else { 0.4 }).collect();
        let right: Vec<f64> = vec![0.4; n];
        let mut lim = Limit::new(def(1.0, 0.9, 240.0), 48_000.0);
        let mut l = left.clone();
        let mut r = right.clone();
        lim.process(&mut l, &mut r, 0, 0);
        // After the loud part starts, the quiet right channel is pulled down too.
        assert!(r[2000].abs() < 0.39, "right ducked with left: {}", r[2000]);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let n = 8192;
        let input: Vec<f64> = (0..n).map(|i| 2.0 * (((i * 7919) % 101) as f64 / 50.0 - 1.0)).collect();
        let render = |block: usize| {
            let mut lim = Limit::new(def(1.5, 0.9, 240.0), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                lim.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
