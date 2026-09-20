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
/// Predelay at `size` 1 when none is written. Dattorro leaves it to taste;
/// ten samples was not it.
const PREDELAY_MAX: f64 = 0.080;
/// Longest predelay a written `predelay` may ask for.
const PREDELAY_CAP: f64 = 0.5;
/// The shimmer's grain, in seconds.
const SHIMMER_GRAIN: f64 = 0.06;

/// An octave up by two crossfading heads reading a short line at twice the
/// write speed. Grainy, and that is the sound.
#[derive(Debug, Clone, PartialEq)]
struct Shimmer {
    line: Line_,
    grain: f64,
    phase: f64,
}

impl Shimmer {
    fn new(sample_rate: f64) -> Self {
        let grain = SHIMMER_GRAIN * sample_rate;
        Self { line: Line_::new(grain + 8.0), grain, phase: 0.0 }
    }

    /// Write this sample of the tail; read the octave-up of what came before.
    fn tick(&mut self, x: f64) -> f64 {
        self.line.write(x);
        let g = self.grain;
        let head = |p: f64, line: &Line_| {
            // Delay falls from the grain to nothing over the phase: the read
            // head moves at twice the write speed.
            let d = 1.0 + g * (1.0 - p);
            let w = (std::f64::consts::PI * p).sin().powi(2);
            line.read(d) * w
        };
        let a = self.phase;
        let b = (self.phase + 0.5).rem_euclid(1.0);
        let out = head(a, &self.line) + head(b, &self.line);
        self.phase = (self.phase + 1.0 / g).rem_euclid(1.0);
        out
    }
}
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
    decay: Slew,
    predelay_s: Slew,
    low: Slew,
    high: Slew,
    width: Slew,
    shimmer: Slew,
    /// Tone on the wet: a one-pole each side for the low cut and the dulling.
    wet_low: [OnePole; 2],
    wet_high: [OnePole; 2],
    shim: Shimmer,
    /// The last wet sample, mono, for the shimmer to chew on.
    last_wet: f64,
}

impl ReverbFx {
    pub fn new(def: ReverbDef, sample_rate: f64) -> Self {
        let max = |s: f64| s * sample_rate * SIZE_MAX;
        Self {
            def,
            sample_rate,
            predelay: Line_::new(PREDELAY_CAP * sample_rate),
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
            decay: Slew::new(sample_rate),
            predelay_s: Slew::new(sample_rate),
            low: Slew::new(sample_rate),
            high: Slew::new(sample_rate),
            width: Slew::new(sample_rate),
            shimmer: Slew::new(sample_rate),
            wet_low: [OnePole::default(), OnePole::default()],
            wet_high: [OnePole::default(), OnePole::default()],
            shim: Shimmer::new(sample_rate),
            last_wet: 0.0,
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

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;

        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let size_p = self.size.next(def.size.at(s, n, sr).clamp(0.0, 1.0));
            let damp_p = self.damping.next(def.damp.at(s, n, sr).clamp(0.0, 1.0));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let freeze = def.freeze.at(s, n, sr) >= 0.5;
            let low_p = self.low.next(def.low.at(s, n, sr).clamp(0.0, 1.0));
            let high_p = self.high.next(def.high.at(s, n, sr).clamp(0.0, 1.0));
            let width = self.width.next(def.width.at(s, n, sr).clamp(0.0, 2.0));
            let shimmer = self.shimmer.next(def.shimmer.at(s, n, sr).clamp(0.0, 1.0));

            // The room. Everything in the tank is this many samples per second
            // of the paper's geometry.
            let room = sr * (SIZE_MIN + (SIZE_MAX - SIZE_MIN) * size_p);
            // A bigger room rings longer, or `size` would only change colour —
            // unless the decay was written, or the tank is frozen.
            let decay = if freeze {
                1.0
            } else {
                match &def.decay {
                    Some(d) => self.decay.next(d.at(s, n, sr).clamp(0.0, 1.0)),
                    None => 0.5 + 0.45 * size_p,
                }
            };
            // Damping: 0 leaves the tank open, 1 closes it to a dull thud. A
            // frozen tank is not damped, or it would fade anyway: the
            // one-pole passes everything at a coefficient of 1.
            let damp_a = if freeze { 1.0 } else { 1.0 - (-TAU * (400.0 + 15_000.0 * (1.0 - damp_p).powi(2)) / sr).exp() };
            let predelay = match &def.predelay {
                Some(p) => self.predelay_s.next(p.at(s, n, sr).clamp(0.0, PREDELAY_CAP)) * sr + 1.0,
                None => PREDELAY_MAX * sr * size_p + 1.0,
            };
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

            // Mono into the plate, as the design assumes. A frozen tank takes
            // nothing new; the shimmer feeds the tail back an octave up.
            let input = if freeze { 0.0 } else { (dry_l + dry_r) * 0.5 };
            self.predelay.write(input);
            let mut value = self.predelay.read(predelay);
            if shimmer > 0.0 {
                value += shimmer * 0.5 * self.shim.tick(self.last_wet).tanh();
            } else {
                self.shim.tick(self.last_wet);
            }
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
            self.last_wet = (wet_l + wet_r) * 0.5;

            // Tone on the wet: cut the lows, dull the highs.
            if low_p > 0.0 {
                let a = 1.0 - (-TAU * (20.0 + 780.0 * low_p * low_p) / sr).exp();
                wet_l -= self.wet_low[0].process(wet_l, a);
                wet_r -= self.wet_low[1].process(wet_r, a);
            }
            if high_p > 0.0 {
                let a = 1.0 - (-TAU * (800.0 + 19_200.0 * (1.0 - high_p).powi(2)) / sr).exp();
                wet_l = self.wet_high[0].process(wet_l, a);
                wet_r = self.wet_high[1].process(wet_r, a);
            }
            // Width: the side of the wet, scaled.
            if width != 1.0 {
                let mid = (wet_l + wet_r) * 0.5;
                let side = (wet_l - wet_r) * 0.5 * width;
                wet_l = mid + side;
                wet_r = mid - side;
            }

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
        ReverbDef::plain(Signal::constant(size), Signal::constant(damp), Signal::constant(mix))
    }

    fn tail_of(def: ReverbDef, seconds: usize) -> (Vec<f64>, Vec<f64>) {
        let sr = 48_000.0;
        let n = seconds * 48_000;
        let mut fx = ReverbFx::new(def, sr);
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l, &mut r, 0, 0);
        (l, r)
    }

    fn energy(x: &[f64]) -> f64 {
        x.iter().map(|v| v * v).sum()
    }

    #[test]
    fn a_written_decay_outlives_the_size_and_a_frozen_tank_holds() {
        let sr = 48_000;
        let mut short = def(0.3, 0.3, 1.0);
        short.decay = Some(Signal::constant(0.5));
        let mut long = def(0.3, 0.3, 1.0);
        long.decay = Some(Signal::constant(0.98));
        let (s, _) = tail_of(short, 3);
        let (l, _) = tail_of(long, 3);
        assert!(energy(&l[2 * sr..]) > energy(&s[2 * sr..]) * 10.0, "decay 0.98 rings, 0.5 does not");
        // Let the impulse in, then freeze: the tank holds what it has.
        let mut fx = ReverbFx::new(def(0.5, 0.5, 1.0), sr as f64);
        let mut l = vec![0.0; 4 * sr];
        let mut r = vec![0.0; 4 * sr];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l[..sr], &mut r[..sr], 0, 0);
        let mut frozen = def(0.5, 0.5, 1.0);
        frozen.freeze = Signal::constant(1.0);
        fx.set_kind(&FxKind::Reverb(frozen));
        fx.process(&mut l[sr..], &mut r[sr..], sr as u64, sr as u64);
        let (early, late) = (energy(&l[sr..2 * sr]), energy(&l[3 * sr..]));
        assert!(early > 0.0 && late > early * 0.5 && late < early * 2.0, "frozen: {early} then {late}");
    }

    #[test]
    fn predelay_moves_the_first_reflection_and_width_zero_is_mono() {
        let sr = 48_000.0;
        let mut pre = def(0.5, 0.5, 1.0);
        pre.predelay = Some(Signal::constant(0.25));
        let (l, _) = tail_of(pre, 1);
        let first = l.iter().position(|x| x.abs() > 1e-6).unwrap();
        assert!(first as f64 >= 0.25 * sr, "first reflection at {first}, not before the predelay");
        let mut mono = def(0.5, 0.5, 1.0);
        mono.width = Signal::constant(0.0);
        let (l, r) = tail_of(mono, 1);
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-9), "width 0 is mono");
        let (l, r) = tail_of(def(0.5, 0.5, 1.0), 1);
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 1e-3), "and the plate is not");
    }

    #[test]
    fn shimmer_puts_the_octave_into_the_tail() {
        let sr = 48_000.0;
        let n = 4 * 48_000;
        let goertzel = |x: &[f64], hz: f64| {
            let w = std::f64::consts::TAU * hz / sr;
            let c = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0, 0.0);
            for v in x {
                let s0 = v + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0)
        };
        let ratio = |shimmer: f64| {
            let mut d = def(0.7, 0.2, 1.0);
            d.shimmer = Signal::constant(shimmer);
            let mut fx = ReverbFx::new(d, sr);
            let burst: Vec<f64> = (0..n).map(|i| if i < 24_000 { (std::f64::consts::TAU * 440.0 * i as f64 / sr).sin() } else { 0.0 }).collect();
            let mut l = burst.clone();
            let mut r = burst;
            fx.process(&mut l, &mut r, 0, 0);
            let tail = &l[2 * 48_000..];
            goertzel(tail, 880.0) / goertzel(tail, 440.0).max(1e-12)
        };
        assert!(ratio(1.0) > ratio(0.0) * 3.0, "with shimmer the tail carries the octave: {} vs {}", ratio(1.0), ratio(0.0));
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
        fx.process(&mut l, &mut r, 0, 0);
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
            fx.process(&mut l, &mut r, 0, 0);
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
        fx.process(&mut l, &mut r, 0, 0);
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
            fx.process(&mut l, &mut r, 0, 0);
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
        d.size = Signal::lfo(d.size.base, super::super::LfoDef {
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
                fx.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
