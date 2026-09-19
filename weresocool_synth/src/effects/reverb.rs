//! A Dattorro plate, rebuilt.
//!
//! The previous reverb was the vendored `lanceverb` crate: the same topology,
//! but with its delay lines declared as fixed-size arrays holding Dattorro's
//! original figures — 142, 107, 379, 277, 672, 1800, 4453, 3720, 908, 2656,
//! 4217, 3163. Those are SAMPLES AT 29761 Hz, the rate of the 1997 paper. Run
//! at 48 kHz every one of them is 1.6× too short, so the tank was a smaller,
//! brighter box than the design, its predelay was ten samples (0.2 ms), and
//! because the lengths were compile-time constants `size` could never move the
//! room — it could only turn the decay up.
//!
//! Here every length is stated in SECONDS and multiplied by the real sample
//! rate, the buffers are allocated for the largest room and read at a
//! fractional offset, and `size` scales those offsets. So `size` is the room,
//! it moves continuously, and an LFO on it sweeps the walls.
//!
//! Dattorro, J. (1997), "Effect Design Part 1: Reverberator and Other Filters",
//! JAES 45(9):660-684.

use super::{Effect, FxKind, ReverbDef, Slew};
use std::f64::consts::TAU;

/// The rate Dattorro's sample counts were quoted at.
const PAPER_RATE: f64 = 29761.0;

/// One tap length from the paper, carried as seconds.
const fn secs(paper_samples: f64) -> f64 {
    paper_samples / PAPER_RATE
}

// Input diffusion. These stay fixed: they are the texture of the plate, not
// the size of the room.
const AP_IN: [f64; 4] = [secs(142.0), secs(107.0), secs(379.0), secs(277.0)];
// The tank. These scale with `size`.
const AP_DECAY_1: [f64; 2] = [secs(672.0), secs(908.0)];
const AP_DECAY_2: [f64; 2] = [secs(1800.0), secs(2656.0)];
const DELAY_1: [f64; 2] = [secs(4453.0), secs(4217.0)];
const DELAY_2: [f64; 2] = [secs(3720.0), secs(3163.0)];

/// Output taps, as (which line, seconds, sign). Dattorro's figures again.
const TAPS_L: [(Line, f64, f64); 7] = [
    (Line::Delay1B, secs(266.0), 1.0),
    (Line::Delay1B, secs(2974.0), 1.0),
    (Line::ApDecay2B, secs(1913.0), -1.0),
    (Line::Delay2B, secs(1996.0), 1.0),
    (Line::Delay1A, secs(1990.0), -1.0),
    (Line::ApDecay2A, secs(187.0), -1.0),
    (Line::Delay2A, secs(1066.0), -1.0),
];
const TAPS_R: [(Line, f64, f64); 7] = [
    (Line::Delay1A, secs(353.0), 1.0),
    (Line::Delay1A, secs(3627.0), 1.0),
    (Line::ApDecay2A, secs(1228.0), -1.0),
    (Line::Delay2A, secs(2673.0), 1.0),
    (Line::Delay1B, secs(2111.0), -1.0),
    (Line::ApDecay2B, secs(335.0), -1.0),
    (Line::Delay2B, secs(121.0), -1.0),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Delay1A,
    Delay1B,
    Delay2A,
    Delay2B,
    ApDecay2A,
    ApDecay2B,
}

/// `size` 0..1 maps the room across this range of the paper's geometry. At 1
/// the tank is twice the paper's plate; at 0 it is a bright little box.
const SIZE_MIN: f64 = 0.25;
const SIZE_MAX: f64 = 2.0;
/// Predelay at `size` 1. Dattorro leaves it to taste; ten samples was not it.
const PREDELAY_MAX: f64 = 0.080;
/// The tank delays wander by this much to keep the plate from ringing metallic.
const WANDER_SECONDS: f64 = 0.0004;
const WANDER_HZ: f64 = 0.7;

#[derive(Debug, Clone, PartialEq)]
struct Line_ {
    buf: Vec<f64>,
    write: usize,
}

impl Line_ {
    fn new(max_samples: f64) -> Self {
        Self {
            buf: vec![0.0; max_samples.ceil() as usize + 4],
            write: 0,
        }
    }

    #[inline(always)]
    fn write(&mut self, x: f64) {
        self.buf[self.write] = x;
        self.write = (self.write + 1) % self.buf.len();
    }

    /// Read `delay` samples back, interpolated.
    #[inline(always)]
    fn read(&self, delay: f64) -> f64 {
        let cap = self.buf.len();
        let d = delay.clamp(1.0, (cap - 2) as f64);
        let i = d.floor();
        let frac = d - i;
        let a = (self.write + cap - i as usize) % cap;
        let b = (a + cap - 1) % cap;
        self.buf[a] + (self.buf[b] - self.buf[a]) * frac
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct OnePole {
    y: f64,
}

impl OnePole {
    #[inline(always)]
    fn process(&mut self, x: f64, a: f64) -> f64 {
        self.y += a * (x - self.y);
        self.y
    }
}

/// A Dattorro plate whose room is a number rather than an array length.
#[derive(Debug, Clone, PartialEq)]
pub struct ReverbFx {
    def: ReverbDef,
    sample_rate: f64,

    predelay: Line_,
    bandwidth: OnePole,
    ap_in: [Line_; 4],

    ap_decay_1: [Line_; 2],
    ap_decay_2: [Line_; 2],
    delay_1: [Line_; 2],
    delay_2: [Line_; 2],
    damp: [OnePole; 2],
    size: Slew,
    damping: Slew,
    mix: Slew,
}

impl ReverbFx {
    pub fn new(def: ReverbDef, sample_rate: f64) -> Self {
        let max = |s: f64| s * sample_rate * SIZE_MAX;
        Self {
            def,
            sample_rate,
            predelay: Line_::new(PREDELAY_MAX * sample_rate),
            bandwidth: OnePole::default(),
            ap_in: [
                Line_::new(AP_IN[0] * sample_rate),
                Line_::new(AP_IN[1] * sample_rate),
                Line_::new(AP_IN[2] * sample_rate),
                Line_::new(AP_IN[3] * sample_rate),
            ],
            ap_decay_1: [Line_::new(max(AP_DECAY_1[0])), Line_::new(max(AP_DECAY_1[1]))],
            ap_decay_2: [Line_::new(max(AP_DECAY_2[0])), Line_::new(max(AP_DECAY_2[1]))],
            delay_1: [Line_::new(max(DELAY_1[0])), Line_::new(max(DELAY_1[1]))],
            delay_2: [Line_::new(max(DELAY_2[0])), Line_::new(max(DELAY_2[1]))],
            damp: [OnePole::default(), OnePole::default()],
            size: Slew::new(sample_rate),
            damping: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    fn tap(&self, line: Line, delay: f64) -> f64 {
        match line {
            Line::Delay1A => self.delay_1[0].read(delay),
            Line::Delay1B => self.delay_1[1].read(delay),
            Line::Delay2A => self.delay_2[0].read(delay),
            Line::Delay2B => self.delay_2[1].read(delay),
            Line::ApDecay2A => self.ap_decay_2[0].read(delay),
            Line::ApDecay2B => self.ap_decay_2[1].read(delay),
        }
    }
}

/// A Schroeder allpass over one line: read the tail, mix it against the input,
/// store, and hand back the combination.
#[inline(always)]
fn allpass(line: &mut Line_, x: f64, delay: f64, g: f64) -> f64 {
    let tail = line.read(delay);
    let v = x - g * tail;
    line.write(v);
    tail + g * v
}

impl Effect for ReverbFx {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Reverb(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64) {
        let sr = self.sample_rate;
        let def = &self.def;

        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let size_p = self.size.next(def.size.at(s, sr).clamp(0.0, 1.0));
            let damp_p = self.damping.next(def.damp.at(s, sr).clamp(0.0, 1.0));
            let mix = self.mix.next(def.mix.at(s, sr).clamp(0.0, 1.0));

            // The room. Everything in the tank is this many samples per second
            // of the paper's geometry.
            let room = sr * (SIZE_MIN + (SIZE_MAX - SIZE_MIN) * size_p);
            // A bigger room rings longer, or `size` would only change colour.
            let decay = 0.5 + 0.45 * size_p;
            // Damping: 0 leaves the tank open, 1 closes it to a dull thud.
            let damp_a = 1.0 - (-TAU * (400.0 + 15_000.0 * (1.0 - damp_p).powi(2)) / sr).exp();
            // Input bandwidth, gently open.
            let bw_a = 1.0 - (-TAU * 9_000.0 / sr).exp();

            // Slow wander on the tank reads: without it a plate rings metallic.
            //
            // Clocked off the ABSOLUTE sample position, like every other LFO in
            // the language, rather than off an internal counter. That is what
            // makes two tanks with the same written parameters the same SYSTEM
            // and not merely similar ones — and a reverb is linear, so
            // `Rev(a) + Rev(b) = Rev(a + b)` then holds exactly. Sharing an
            // instance between two writers is therefore free of consequence,
            // which is the promise `FxDef`'s id already makes. As an internal
            // counter it also wandered differently after a seek.
            let phase = (WANDER_HZ * s as f64 / sr).rem_euclid(1.0);
            let wander = (TAU * phase).sin() * WANDER_SECONDS * sr;

            let dry_l = l[i];
            let dry_r = r[i];

            // Mono into the plate, as the design assumes.
            let input = (dry_l + dry_r) * 0.5;
            self.predelay.write(input);
            let mut value = self.predelay.read(PREDELAY_MAX * sr * size_p + 1.0);
            value = self.bandwidth.process(value, bw_a);

            // Input diffusion — fixed geometry, the plate's own texture.
            value = allpass(&mut self.ap_in[0], value, AP_IN[0] * sr, 0.75);
            value = allpass(&mut self.ap_in[1], value, AP_IN[1] * sr, 0.75);
            value = allpass(&mut self.ap_in[2], value, AP_IN[2] * sr, 0.625);
            value = allpass(&mut self.ap_in[3], value, AP_IN[3] * sr, 0.625);

            // The tank: two halves, each feeding the other's head.
            let mut a = value + self.delay_2[1].read(DELAY_2[1] * room) * decay;
            let mut b = value + self.delay_2[0].read(DELAY_2[0] * room) * decay;

            a = allpass(&mut self.ap_decay_1[0], a, AP_DECAY_1[0] * room + wander, -0.7);
            self.delay_1[0].write(a);
            a = self.delay_1[0].read(DELAY_1[0] * room);
            a = self.damp[0].process(a, damp_a) * decay;
            a = allpass(&mut self.ap_decay_2[0], a, AP_DECAY_2[0] * room, 0.5);
            self.delay_2[0].write(a);

            b = allpass(&mut self.ap_decay_1[1], b, AP_DECAY_1[1] * room - wander, -0.7);
            self.delay_1[1].write(b);
            b = self.delay_1[1].read(DELAY_1[1] * room);
            b = self.damp[1].process(b, damp_a) * decay;
            b = allpass(&mut self.ap_decay_2[1], b, AP_DECAY_2[1] * room, 0.5);
            self.delay_2[1].write(b);

            let mut wet_l = 0.0;
            for (line, t, sign) in TAPS_L {
                wet_l += sign * self.tap(line, t * room);
            }
            let mut wet_r = 0.0;
            for (line, t, sign) in TAPS_R {
                wet_r += sign * self.tap(line, t * room);
            }
            // Seven taps summed; bring it back to unity-ish.
            wet_l *= 0.35;
            wet_r *= 0.35;

            l[i] = dry_l * (1.0 - mix) + wet_l * mix;
            r[i] = dry_r * (1.0 - mix) + wet_r * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Signal;
    use super::*;

    fn def(size: f64, damp: f64, mix: f64) -> ReverbDef {
        ReverbDef {
            size: Signal::constant(size),
            damp: Signal::constant(damp),
            mix: Signal::constant(mix),
        }
    }

    /// Render an impulse and return the per-100ms energy of the left tail.
    fn tail(size: f64, damp: f64, seconds: usize) -> Vec<f64> {
        let sr = 48_000.0;
        let n = seconds * 48_000;
        let mut fx = ReverbFx::new(def(size, damp, 1.0), sr);
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l, &mut r, 0);
        l.chunks(4_800).map(|c| c.iter().map(|x| x * x).sum()).collect()
    }

    #[test]
    fn an_impulse_grows_a_tail_that_decays_and_stays_finite() {
        let e = tail(0.8, 0.3, 4);
        assert!(e[1] > 0.0, "the plate fills");
        assert!(e[20] > 0.0, "and is still ringing after two seconds");
        assert!(e[20] < e[2], "while decaying");
        assert!(e.iter().all(|x| x.is_finite()), "and never blows up");
    }

    #[test]
    fn a_bigger_room_rings_longer() {
        let small: f64 = tail(0.15, 0.3, 4).iter().skip(10).sum();
        let big: f64 = tail(0.95, 0.3, 4).iter().skip(10).sum();
        assert!(big > small * 2.0, "small {small:.6} big {big:.6}");
    }

    /// The bug this file exists to fix: the old plate's geometry was frozen at
    /// compile time, so `size` could only change the decay, never the room.
    /// A room that really changed size changes WHEN the first reflections
    /// arrive, not just how long they last.
    #[test]
    fn a_bigger_room_takes_longer_to_answer() {
        let sr = 48_000.0;
        let onset = |size: f64| {
            let mut fx = ReverbFx::new(def(size, 0.0, 1.0), sr);
            let mut l = vec![0.0; 24_000];
            let mut r = vec![0.0; 24_000];
            l[0] = 1.0;
            r[0] = 1.0;
            fx.process(&mut l, &mut r, 0);
            l.iter().position(|x| x.abs() > 1e-3).unwrap_or(usize::MAX)
        };
        let small = onset(0.1);
        let big = onset(1.0);
        assert!(big > small, "first reflection: small {small} big {big}");
    }

    #[test]
    fn the_output_is_stereo() {
        let sr = 48_000.0;
        let mut fx = ReverbFx::new(def(0.8, 0.3, 1.0), sr);
        let mut l = vec![0.0; 48_000];
        let mut r = vec![0.0; 48_000];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l, &mut r, 0);
        let diff: f64 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "the two taps decorrelate: {diff}");
    }

    #[test]
    fn damping_closes_the_top() {
        // Brightness proxy: mean |Δ| over the tail, normalised by mean |x|.
        let bright = |damp: f64| {
            let sr = 48_000.0;
            let mut fx = ReverbFx::new(def(0.8, damp, 1.0), sr);
            let mut l = vec![0.0; 48_000];
            let mut r = vec![0.0; 48_000];
            l[0] = 1.0;
            r[0] = 1.0;
            fx.process(&mut l, &mut r, 0);
            let t = &l[4_800..];
            let d: f64 = t.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            let m: f64 = t.iter().map(|x| x.abs()).sum();
            d / m.max(1e-12)
        };
        assert!(bright(0.95) < bright(0.05), "damped is duller");
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let mut d = def(0.7, 0.4, 0.5);
        d.size.lfo = Some(super::super::LfoDef {
            rate_hz: 0.5,
            depth: 0.2,
            phase: 0.0,
            shape: Default::default(),
        });
        let n = 8192;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut fx = ReverbFx::new(d.clone(), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                fx.process(&mut l[at..end], &mut r[at..end], at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
