use super::{DriveShape, Effect, FxKind, Signal, Slew};
use crate::modal::{strike_weight, ModeSet};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResonatorDef {
    /// The first mode, in Hz (the language writes a ratio of `f`).
    pub rate_hz: Signal,
    /// How many modes ring, 1..=MAX_MODES.
    pub modes: Signal,
    /// Time for the first mode to fall 60 dB, in SECONDS.
    pub decay: Signal,
    /// Each mode's level relative to the one below it, 0..1. 1 is flat.
    pub bright: Signal,
    /// The mode ratios: mode `k` sits at `k^spread`. 1 is harmonic, a
    /// little more is a stiff string, 2 is a bar.
    pub spread: Signal,
    /// Wet/dry.
    pub mix: Signal,
    /// Drive into the saturator on the wet sum. 1 is the plain bound; more
    /// and a hard hit distorts like a gong.
    #[serde(default = "super::one_signal")]
    pub drive: Signal,
    #[serde(default)]
    pub shape: DriveShape,
    /// Where the modes sit — see [`ModeSet`].
    #[serde(default)]
    pub ratios: ModeSet,
    /// Where it is struck, 0..1 along the thing; 0 weights nothing.
    #[serde(default = "super::zero_signal")]
    pub strike: Signal,
}

pub const MAX_MODES: usize = 32;
/// Coefficients are refreshed on this grid of the piece clock, so a knob or
/// an Lfo on the body moves without the cost of a cosine per mode per sample.
const CONTROL: u64 = 32;
/// `ln(1000)`: the decay written is a 60 dB time.
const T60: f64 = 6.907_755_278_982_137;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Mode {
    b1: f64,
    b2: f64,
    gain: f64,
    /// The mode is a bandpass, zeros at DC and Nyquist, scaled back to
    /// unity at the mode — see `voice_body::Mode`.
    bp: f64,
    y1: [f64; 2],
    y2: [f64; 2],
}

/// A modal body on the bus: a bank of two-pole resonators at the modes of a
/// string, a bar or a bell, each with its own decay. A click in and it
/// rings like something struck; noise in and it is bowed. Any voice, drum
/// or effect can be the exciter, which is the whole idea. The wet sum
/// passes through a `tanh`, so a sustained tone at a mode swells and
/// saturates instead of running away.
#[derive(Debug, Clone, PartialEq)]
pub struct Resonator {
    def: ResonatorDef,
    sample_rate: f64,
    modes: [Mode; MAX_MODES],
    active: usize,
    norm: f64,
    started: bool,
    rate: Slew,
    decay: Slew,
    bright: Slew,
    spread: Slew,
    mix: Slew,
    drive: Slew,
    strike: Slew,
}

impl Resonator {
    pub fn new(def: ResonatorDef, sample_rate: f64) -> Self {
        Self {
            def,
            sample_rate,
            modes: [Mode::default(); MAX_MODES],
            active: 0,
            norm: 1.0,
            started: false,
            rate: Slew::new(sample_rate),
            decay: Slew::new(sample_rate),
            bright: Slew::new(sample_rate),
            spread: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
            drive: Slew::new(sample_rate),
            strike: Slew::new(sample_rate),
        }
    }

    fn retune(&mut self, hz: f64, n: usize, decay: f64, bright: f64, spread: f64, ratios: ModeSet, strike: f64) {
        let sr = self.sample_rate;
        let nyq = sr * 0.45;
        let mut sum = 0.0;
        let mut amp = 1.0;
        for k in 0..MAX_MODES {
            let m = &mut self.modes[k];
            if k >= n {
                m.gain = 0.0;
                continue;
            }
            let ratio = ratios.ratio(k, spread);
            let f = hz * ratio;
            if f >= nyq || f < 1.0 {
                m.gain = 0.0;
                amp *= bright;
                continue;
            }
            // Higher modes die sooner, as they do in anything real.
            let t = (decay / ratio.abs().sqrt().max(0.1)).max(0.001);
            let r = (-T60 / (t * sr)).exp();
            let w = TAU * f / sr;
            m.b1 = 2.0 * r * w.cos();
            m.b2 = -r * r;
            // Unity power gain for noise at the mode, whatever its decay:
            // a burst of noise comes out about as loud as it went in, and
            // a click rings on quietly, as a click on a real bar does.
            let a = amp * strike_weight(k, strike);
            m.gain = a * w.sin() * (2.0 * (1.0 - r * r)).sqrt();
            m.bp = 1.0 / (2.0 * w.sin());
            sum += a * a;
            amp *= bright;
        }
        self.active = n.min(MAX_MODES);
        self.norm = if sum > 0.0 { 1.0 / sum.sqrt() } else { 1.0 };
    }
}

impl Effect for Resonator {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Resonator(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = self.def.clone();
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let hz = self.rate.next(def.rate_hz.at(s, n, sr).clamp(20.0, sr * 0.45));
            let decay = self.decay.next(def.decay.at(s, n, sr).max(0.001));
            let bright = self.bright.next(def.bright.at(s, n, sr).clamp(0.0, 1.0));
            let spread = self.spread.next(def.spread.at(s, n, sr).clamp(0.5, 3.0));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let drive = self.drive.next(def.drive.at(s, n, sr).clamp(0.1, 64.0));
            let strike = self.strike.next(def.strike.at(s, n, sr).clamp(0.0, 1.0));
            if !self.started || s % CONTROL == 0 {
                self.started = true;
                let n = (def.modes.at(s, n, sr).round() as i64).clamp(1, MAX_MODES as i64) as usize;
                self.retune(hz, n, decay, bright, spread, def.ratios, strike);
            }
            let ins = [l[i], r[i]];
            let mut wet = [0.0; 2];
            for m in &mut self.modes[..self.active] {
                if m.gain == 0.0 {
                    continue;
                }
                for ch in 0..2 {
                    let y = m.gain * ins[ch] + m.b1 * m.y1[ch] + m.b2 * m.y2[ch];
                    wet[ch] += (y - m.y2[ch]) * m.bp;
                    m.y2[ch] = m.y1[ch];
                    m.y1[ch] = y;
                }
            }
            // Into the saturator, not divided back out: more drive is more
            // distortion at the same level, the way a struck thing works.
            l[i] = ins[0] * (1.0 - mix) + super::Drive::shape(def.shape, wet[0] * self.norm * drive) * mix;
            r[i] = ins[1] * (1.0 - mix) + super::Drive::shape(def.shape, wet[1] * self.norm * drive) * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(hz: f64, modes: f64, decay: f64, bright: f64, spread: f64) -> ResonatorDef {
        ResonatorDef {
            rate_hz: Signal::constant(hz),
            modes: Signal::constant(modes),
            decay: Signal::constant(decay),
            bright: Signal::constant(bright),
            spread: Signal::constant(spread),
            mix: Signal::constant(1.0),
            drive: Signal::constant(1.0),
            shape: Default::default(),
            ratios: Default::default(),
            strike: Signal::constant(0.0),
        }
    }

    #[test]
    fn a_bell_rings_its_tierce_and_a_strike_at_the_middle_mutes_the_second_mode() {
        let sr = 48_000.0;
        let mut bell = def(500.0, 4.0, 2.0, 1.0, 1.0);
        bell.ratios = ModeSet::Bell;
        let x = ring(bell, 48_000);
        let at = |x: &[f64], hz| goertzel(&x[24_000..], hz, sr);
        assert!(at(&x, 600.0) > 10.0 * at(&x, 700.0), "the tierce at 1.2×");
        assert!(at(&x, 250.0) > 10.0 * at(&x, 300.0), "the hum at 1/2");
        let mut bar = def(200.0, 3.0, 2.0, 1.0, 1.0);
        bar.strike = Signal::constant(0.5);
        let x = ring(bar, 48_000);
        assert!(at(&x, 400.0) < 0.1 * at(&x, 200.0), "struck at the middle, the second mode is a node");
        assert!(at(&x, 600.0) > 3.0 * at(&x, 400.0));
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

    fn ring(d: ResonatorDef, n: usize) -> Vec<f64> {
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        Resonator::new(d, 48_000.0).process(&mut l, &mut r, 0, 0);
        l
    }

    #[test]
    fn a_click_rings_at_the_modes_and_a_bar_is_not_harmonic() {
        let sr = 48_000.0;
        let harmonic = ring(def(200.0, 4.0, 2.0, 0.8, 1.0), 48_000);
        let at = |x: &[f64], hz| goertzel(&x[24_000..], hz, sr);
        assert!(at(&harmonic, 400.0) > 10.0 * at(&harmonic, 470.0), "the second harmonic rings, 470 Hz does not");
        assert!(at(&harmonic, 600.0) > 10.0 * at(&harmonic, 700.0));
        let bar = ring(def(200.0, 4.0, 2.0, 0.8, 2.0), 48_000);
        assert!(at(&bar, 800.0) > 10.0 * at(&bar, 400.0), "spread 2 puts the second mode at 4×, not 2×");
    }

    #[test]
    fn decay_is_a_sixty_db_time_and_the_wet_is_bounded() {
        let sr = 48_000.0;
        let x = ring(def(300.0, 1.0, 0.5, 1.0, 1.0), 48_000);
        let peak = |a: usize, b: usize| x[a..b].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let early = peak(0, 480);
        let late = peak((0.5 * sr) as usize, (0.5 * sr) as usize + 480);
        let db = 20.0 * (late / early).log10();
        assert!(db < -50.0 && db > -70.0, "about 60 dB down after the decay time: {db}");
        assert!(x.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let mut d = def(220.0, 8.0, 1.0, 0.7, 1.02);
        d.rate_hz = Signal::lfo(d.rate_hz.base, super::super::LfoDef { rate_hz: 3.0, depth: 40.0, phase: 0.0, shape: Default::default() });
        let n = 4096;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut b = Resonator::new(d.clone(), 48_000.0);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                b.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(96);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-9));
    }
}
