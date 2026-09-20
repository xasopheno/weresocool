//! A body inside the voice: a modal bank that follows the note.
//!
//! `Body { modes: 12, decay: 3/2, spread: 3/2 }` on a point is a bar the
//! note strikes: the modes sit at the NOTE's frequency times `fm`, retuned
//! on the control grid as portamento glides, and when the note changes the
//! old bank keeps ringing at the old pitch while a fresh bank takes the new
//! one. A voice is one line; its body holds a tail per pitch it has struck.

use crate::effects::{Drive, DriveShape};
use crate::modal::{strike_weight, ModeSet};
use crate::modulation::Poly;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceBodyDef {
    /// The first mode as a ratio of the note's frequency.
    pub fm: Poly,
    pub modes: Poly,
    /// 60 dB time of the first mode, in seconds.
    pub decay: Poly,
    pub bright: Poly,
    pub spread: Poly,
    pub mix: Poly,
    pub drive: Poly,
    pub shape: DriveShape,
    /// Where the modes sit — see [`ModeSet`].
    #[serde(default)]
    pub ratios: ModeSet,
    /// Where the note strikes it, 0..1 along the thing; 0 weights nothing.
    #[serde(default = "zero_poly")]
    pub strike: Poly,
}

fn zero_poly() -> Poly {
    Poly::constant(0.0)
}

pub const MAX_MODES: usize = 32;
/// Tails a body keeps at once; past this the oldest is dropped.
const MAX_BANKS: usize = 6;
const T60: f64 = 6.907_755_278_982_137;
/// A ringing bank this quiet for [`QUIET_SAMPLES`] is dropped.
const SILENCE: f64 = 1e-5;
const QUIET_SECONDS: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Mode {
    b1: f64,
    b2: f64,
    gain: f64,
    /// The mode is a bandpass: `y − y2`, zeros at DC and Nyquist, scaled
    /// back to unity at the mode. Its displacement alone would pass a
    /// slow push straight through, a thump forty decibels over the ring;
    /// its acceleration would pass a hard tap's edge, a click.
    bp: f64,
    y1: f64,
    y2: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Bank {
    /// The note it was struck at, in Hz, before `fm`.
    hz: f64,
    modes: Vec<Mode>,
    norm: f64,
    quiet: usize,
}

impl Bank {
    fn new(hz: f64) -> Self {
        Bank { hz, modes: vec![Mode::default(); MAX_MODES], norm: 1.0, quiet: 0 }
    }

    fn retune(&mut self, hz: f64, n: usize, decay: f64, bright: f64, spread: f64, ratios: ModeSet, strike: f64, sr: f64) {
        let nyq = sr * 0.45;
        let mut sum = 0.0;
        let mut amp = 1.0;
        for (k, m) in self.modes.iter_mut().enumerate() {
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
        self.norm = if sum > 0.0 { 1.0 / sum.sqrt() } else { 1.0 };
    }

    #[inline(always)]
    fn tick(&mut self, x: f64) -> f64 {
        let mut wet = 0.0;
        for m in &mut self.modes {
            if m.gain == 0.0 {
                continue;
            }
            let y = m.gain * x + m.b1 * m.y1 + m.b2 * m.y2;
            wet += (y - m.y2) * m.bp;
            m.y2 = m.y1;
            m.y1 = y;
        }
        wet * self.norm
    }
}

/// One `Body` on the voice: its definition, the bank the current note
/// rings, and the banks of notes before it still ringing.
#[derive(Debug, Clone, PartialEq)]
struct OneBody {
    def: VoiceBodyDef,
    current: Option<Bank>,
    ringing: Vec<Bank>,
    /// Parameters at the last control tick.
    modes: usize,
    decay: f64,
    bright: f64,
    spread: f64,
    mix: f64,
    drive: f64,
    fm: f64,
    strike: f64,
}

impl OneBody {
    fn new(def: VoiceBodyDef) -> Self {
        OneBody { def, current: None, ringing: Vec::new(), modes: 1, decay: 1.0, bright: 0.75, spread: 1.0, mix: 0.5, drive: 1.0, fm: 1.0, strike: 0.0 }
    }

    fn read(&mut self, piece_at: u64, note_at: u64, sr: f64) {
        let d = &self.def;
        self.modes = (d.modes.at(piece_at, note_at, sr).round() as i64).clamp(1, MAX_MODES as i64) as usize;
        self.decay = d.decay.at(piece_at, note_at, sr).max(0.001);
        self.bright = d.bright.at(piece_at, note_at, sr).clamp(0.0, 1.0);
        self.spread = d.spread.at(piece_at, note_at, sr).clamp(0.5, 3.0);
        self.mix = d.mix.at(piece_at, note_at, sr).clamp(0.0, 1.0);
        self.drive = d.drive.at(piece_at, note_at, sr).clamp(0.1, 64.0);
        self.fm = d.fm.at(piece_at, note_at, sr).max(1e-3);
        self.strike = d.strike.at(piece_at, note_at, sr).clamp(0.0, 1.0);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VoiceBody {
    bodies: Vec<OneBody>,
    sample_rate: f64,
    quiet_limit: usize,
}

impl VoiceBody {
    pub fn new(defs: &[VoiceBodyDef], sample_rate: f64) -> Self {
        VoiceBody {
            bodies: defs.iter().map(|d| OneBody::new(d.clone())).collect(),
            sample_rate,
            quiet_limit: (QUIET_SECONDS * sample_rate) as usize,
        }
    }

    pub fn defs(&self) -> Vec<VoiceBodyDef> {
        self.bodies.iter().map(|b| b.def.clone()).collect()
    }

    /// Adopt new definitions. Every tail keeps ringing; the current banks
    /// are released so the next note strikes fresh ones.
    pub fn set_defs(&mut self, defs: &[VoiceBodyDef]) {
        let mut old: Vec<OneBody> = std::mem::take(&mut self.bodies);
        for (i, d) in defs.iter().enumerate() {
            let mut b = if i < old.len() { std::mem::replace(&mut old[i], OneBody::new(d.clone())) } else { OneBody::new(d.clone()) };
            b.def = d.clone();
            if let Some(c) = b.current.take() {
                b.ringing.push(c);
            }
            self.bodies.push(b);
        }
        // Bodies dropped from the chain: their tails ring out on the last one.
        for mut b in old.into_iter().skip(defs.len()) {
            if let Some(c) = b.current.take() {
                b.ringing.push(c);
            }
            if let Some(last) = self.bodies.last_mut() {
                last.ringing.extend(b.ringing);
            }
        }
    }

    /// Let go of every struck bank: it joins the tails, and the next note
    /// strikes a fresh one. For a wrap or a seek — nothing is cut.
    pub fn release(&mut self) {
        for b in &mut self.bodies {
            if let Some(c) = b.current.take() {
                b.ringing.push(c);
                if b.ringing.len() > MAX_BANKS {
                    b.ringing.remove(0);
                }
            }
        }
    }

    /// A note begins at `hz`. The same pitch keeps its bank; a new pitch
    /// gets a fresh bank and the old one joins the tails.
    pub fn note_on(&mut self, hz: f64, piece_at: u64, note_at: u64) {
        if hz <= 0.0 {
            return;
        }
        let sr = self.sample_rate;
        for b in &mut self.bodies {
            b.read(piece_at, note_at, sr);
            let same = b.current.as_ref().is_some_and(|c| (c.hz - hz).abs() < 1e-6 * hz.max(1.0));
            if same {
                continue;
            }
            if let Some(c) = b.current.take() {
                b.ringing.push(c);
                if b.ringing.len() > MAX_BANKS {
                    b.ringing.remove(0);
                }
            }
            let mut bank = Bank::new(hz);
            bank.retune(hz * b.fm, b.modes, b.decay, b.bright, b.spread, b.def.ratios, b.strike, sr);
            b.current = Some(bank);
        }
    }

    /// True while any bank is still ringing.
    pub fn is_ringing(&self) -> bool {
        self.bodies.iter().any(|b| b.current.is_some() || !b.ringing.is_empty())
    }

    /// One sample through every body in series. `x` is the voice's sample;
    /// `hz` its frequency now (0 in a rest), which the current bank follows
    /// on the control grid. `fed` is false when this op carries no body:
    /// the tails ring on and `x` passes by them.
    #[inline(always)]
    pub fn tick(&mut self, mut x: f64, hz: f64, piece_at: u64, note_at: u64, fed: bool) -> f64 {
        let sr = self.sample_rate;
        let control = piece_at % crate::modulation::CONTROL_GRID == 0;
        let quiet_limit = self.quiet_limit;
        for b in &mut self.bodies {
            if control && fed {
                b.read(piece_at, note_at, sr);
                if hz > 0.0 {
                    match b.current.as_mut() {
                        Some(c) => {
                            c.hz = hz;
                            c.retune(hz * b.fm, b.modes, b.decay, b.bright, b.spread, b.def.ratios, b.strike, sr);
                        }
                        // A note that began at no pitch — a mic before
                        // anyone played — gets its bank when the pitch comes.
                        None => {
                            let mut bank = Bank::new(hz);
                            bank.retune(hz * b.fm, b.modes, b.decay, b.bright, b.spread, b.def.ratios, b.strike, sr);
                            b.current = Some(bank);
                        }
                    }
                }
            }
            let mut wet = 0.0;
            if let Some(c) = b.current.as_mut() {
                wet += c.tick(if fed { x } else { 0.0 });
            }
            for r in &mut b.ringing {
                let y = r.tick(0.0);
                r.quiet = if y.abs() < SILENCE { r.quiet + 1 } else { 0 };
                wet += y;
            }
            b.ringing.retain(|r| r.quiet < quiet_limit);
            let wet = Drive::shape(b.def.shape, wet * b.drive);
            x = if fed { x * (1.0 - b.mix) + wet * b.mix } else { x + wet * b.mix };
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(fm: f64, modes: f64, decay: f64, spread: f64) -> VoiceBodyDef {
        VoiceBodyDef {
            fm: Poly::constant(fm),
            modes: Poly::constant(modes),
            decay: Poly::constant(decay),
            bright: Poly::constant(0.8),
            spread: Poly::constant(spread),
            mix: Poly::constant(1.0),
            drive: Poly::constant(1.0),
            shape: DriveShape::Tanh,
            ratios: ModeSet::Free,
            strike: Poly::constant(0.0),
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

    /// `cargo test -p weresocool_synth --release bank_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bank_report() {
        let sr = 48_000.0;
        let mut bank = Bank::new(375.0);
        bank.retune(375.0, 6, 0.125, 0.75, 1.0, ModeSet::Bar, 0.0, sr);
        // A 16 ms Hann pulse of amplitude 4: `Strike { hard: 1/2 } | Gm 1/4`.
        let width = 0.016;
        let mut out = Vec::new();
        for i in 0..48_000usize {
            let t = i as f64 / sr;
            let x = if t < width { 4.0 * (0.5 - 0.5 * (std::f64::consts::TAU * t / width).cos()) } else { 0.0 };
            out.push(bank.tick(x));
        }
        let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let frames: Vec<String> = out.chunks(480).take(24).map(|c| format!("{:5.1}", 20.0 * (c.iter().map(|v| v * v).sum::<f64>() / 480.0).sqrt().max(1e-9).log10())).collect();
        println!("peak {:.1} dB   rms dB per 10 ms: {}", 20.0 * peak.log10(), frames.join(" "));
        // A unit impulse, a 4.6 ms pulse, and a 375 Hz burst of 20 ms.
        let shapes: Vec<(&str, Box<dyn Fn(f64) -> f64>)> = vec![
            ("impulse", Box::new(|t: f64| if t == 0.0 { 1.0 } else { 0.0 })),
            ("hann 4.6ms x4", Box::new(|t: f64| if t < 0.0046 { 4.0 * (0.5 - 0.5 * (std::f64::consts::TAU * t / 0.0046).cos()) } else { 0.0 })),
            ("375 Hz burst 20ms", Box::new(|t: f64| if t < 0.02 { (std::f64::consts::TAU * 375.0 * t).sin() } else { 0.0 })),
        ];
        for (name, f) in shapes {
            let mut bank = Bank::new(375.0);
            bank.retune(375.0, 6, 0.125, 0.75, 1.0, ModeSet::Bar, 0.0, sr);
            let out: Vec<f64> = (0..24_000usize).map(|i| bank.tick(f(i as f64 / sr))).collect();
            let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let ring = out[1440..1920].iter().map(|v| v * v).sum::<f64>() / 480.0;
            println!("{name:20} peak {:6.1} dB  ring at 30-40 ms {:6.1} dB", 20.0 * peak.max(1e-9).log10(), 10.0 * ring.max(1e-18).log10());
        }
        let gains: Vec<String> = bank.modes.iter().take(6).map(|m| format!("{:.4}", m.gain)).collect();
        println!("mode gains {} norm {:.3}", gains.join(" "), bank.norm);
    }

    #[test]
    fn a_click_rings_at_the_note_and_a_new_note_leaves_the_old_tail_ringing() {
        let sr = 48_000.0;
        let mut body = VoiceBody::new(&[def(1.0, 3.0, 2.0, 1.0)], sr);
        body.note_on(200.0, 0, 0);
        let mut out = Vec::new();
        for i in 0..24_000u64 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            out.push(body.tick(x, 200.0, i, i, true));
        }
        let late = &out[12_000..];
        assert!(goertzel(late, 200.0, sr) > 10.0 * goertzel(late, 260.0, sr), "rings at the note");
        assert!(goertzel(late, 400.0, sr) > 10.0 * goertzel(late, 470.0, sr), "and its second mode");

        // A new note: strike again at 300 Hz. Both pitches ring.
        body.note_on(300.0, 24_000, 0);
        let mut out2 = Vec::new();
        for i in 0..24_000u64 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            out2.push(body.tick(x, 300.0, 24_000 + i, i, true));
        }
        let late = &out2[12_000..];
        let at_300 = goertzel(late, 300.0, sr);
        let at_200 = goertzel(late, 200.0, sr);
        assert!(at_300 > 10.0 * goertzel(late, 350.0, sr), "the new note rings");
        assert!(at_200 > 4.0 * goertzel(late, 250.0, sr), "the old note still rings: {at_200}");
        assert!(body.is_ringing());
    }

    #[test]
    fn the_current_bank_follows_a_glide() {
        let sr = 48_000.0;
        let mut body = VoiceBody::new(&[def(1.0, 1.0, 4.0, 1.0)], sr);
        body.note_on(200.0, 0, 0);
        let mut out = Vec::new();
        for i in 0..48_000u64 {
            // struck once, then the pitch glides up to 300 over the first half
            let x = if i == 0 { 1.0 } else { 0.0 };
            let hz = 200.0 + 100.0 * (i as f64 / 24_000.0).min(1.0);
            out.push(body.tick(x, hz, i, i, true));
        }
        let late = &out[36_000..];
        assert!(goertzel(late, 300.0, sr) > 10.0 * goertzel(late, 200.0, sr), "the ring moved with the note");
    }

    #[test]
    fn an_op_without_a_body_passes_by_the_tails() {
        let sr = 48_000.0;
        let mut body = VoiceBody::new(&[def(1.0, 1.0, 1.0, 1.0)], sr);
        body.note_on(200.0, 0, 0);
        let _ = body.tick(1.0, 200.0, 0, 0, true);
        // silence op, no body: the tail is heard and the input is not touched
        let y = body.tick(0.5, 0.0, 1, 1, false);
        assert!((y - 0.5).abs() < 1.0, "dry passes, tail adds: {y}");
        assert!(y != 0.5, "the tail is there");
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;

    /// Noise in at some level comes out at about that level: the bank is
    /// unity power gain for noise, whatever the decay and the mode count.
    #[test]
    fn noise_through_a_body_keeps_its_level() {
        let sr = 48_000.0;
        let d = VoiceBodyDef {
            fm: Poly::constant(1.0),
            modes: Poly::constant(9.0),
            decay: Poly::constant(1.5),
            bright: Poly::constant(0.8),
            spread: Poly::constant(1.5),
            mix: Poly::constant(1.0),
            drive: Poly::constant(1.0),
            shape: DriveShape::Tanh,
            ratios: ModeSet::Free,
            strike: Poly::constant(0.0),
        };
        let mut body = VoiceBody::new(&[d], sr);
        body.note_on(440.0, 0, 0);
        let mut seed = 12345u64;
        let mut inp = 0.0;
        let mut out = 0.0;
        let n = 96_000u64;
        for i in 0..n {
            seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
            let x = 0.05 * ((seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0);
            let y = body.tick(x, 440.0, i, i, true);
            if i > n / 2 {
                inp += x * x;
                out += y * y;
            }
        }
        let db = 10.0 * (out / inp).log10();
        assert!(db.abs() < 6.0, "noise gain within 6 dB of unity: {db} dB");
    }
}
