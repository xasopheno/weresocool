use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrainDef {
    /// Grain length in samples.
    pub size: Signal,
    /// Grains per second.
    pub density: Signal,
    /// Playback rate: 1 as recorded, 2 an octave up, -1 backwards.
    pub pitch: Signal,
    /// How far behind the record head a grain may start, in samples;
    /// each grain picks a random point in that range.
    pub spray: Signal,
    /// Above 1/2 the buffer stops recording and the grains keep playing
    /// what is there.
    pub freeze: Signal,
    pub mix: Signal,
}

/// Seconds of audio the buffer holds.
pub const BUFFER_SECONDS: f64 = 4.0;
/// Most grains sounding at once.
const MAX_GRAINS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Grain {
    /// Absolute buffer position (in samples written) where the grain reads from.
    start: f64,
    rate: f64,
    len: usize,
    age: usize,
}

/// A granular buffer on the bus. It records what passes through and plays
/// it back as a cloud of short windowed grains: stuttered, pitched up or
/// down, backwards, smeared across the last few seconds, or frozen. Every
/// random choice is a hash of the grain's index, so a piece renders the
/// same cloud every time.
#[derive(Debug, Clone, PartialEq)]
pub struct Granular {
    def: GrainDef,
    sample_rate: f64,
    buf: [Vec<f64>; 2],
    /// Total samples ever written; the write index is this mod capacity.
    written: u64,
    grains: Vec<Grain>,
    spawn_acc: f64,
    spawned: u64,
    size: Slew,
    density: Slew,
    pitch: Slew,
    spray: Slew,
    mix: Slew,
}

#[inline(always)]
fn hash_unit(mut x: u64) -> f64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

impl Granular {
    pub fn new(def: GrainDef, sample_rate: f64) -> Self {
        let cap = (BUFFER_SECONDS * sample_rate) as usize;
        Self {
            def,
            sample_rate,
            buf: [vec![0.0; cap], vec![0.0; cap]],
            written: 0,
            grains: Vec::with_capacity(MAX_GRAINS),
            spawn_acc: 0.0,
            spawned: 0,
            size: Slew::new(sample_rate),
            density: Slew::new(sample_rate),
            pitch: Slew::new(sample_rate),
            spray: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
        }
    }

    #[inline(always)]
    fn read(&self, ch: usize, pos: f64) -> f64 {
        let cap = self.buf[ch].len();
        // only the last `cap` samples exist
        let oldest = self.written as f64 - cap as f64;
        if pos < oldest.max(0.0) || pos >= self.written as f64 - 1.0 {
            return 0.0;
        }
        let p0 = pos.floor();
        let frac = pos - p0;
        let i0 = (p0 as u64 % cap as u64) as usize;
        let i1 = (i0 + 1) % cap;
        self.buf[ch][i0] + (self.buf[ch][i1] - self.buf[ch][i0]) * frac
    }
}

impl Effect for Granular {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Grain(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        let cap = self.buf[0].len();
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let size = self.size.next(def.size.at(s, n, sr).clamp(64.0, (cap / 2) as f64));
            let density = self.density.next(def.density.at(s, n, sr).max(0.0));
            let pitch = self.pitch.next(def.pitch.at(s, n, sr));
            let spray = self.spray.next(def.spray.at(s, n, sr).clamp(0.0, (cap / 2) as f64));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let frozen = def.freeze.at(s, n, sr) > 0.5;

            if !frozen {
                let w = (self.written % cap as u64) as usize;
                self.buf[0][w] = l[i];
                self.buf[1][w] = r[i];
                self.written += 1;
            }

            // spawn
            self.spawn_acc += density / sr;
            while self.spawn_acc >= 1.0 {
                self.spawn_acc -= 1.0;
                if self.grains.len() < MAX_GRAINS {
                    let k = self.spawned;
                    self.spawned += 1;
                    let len = size as usize;
                    let head = self.written as f64;
                    let offset = spray * hash_unit(k);
                    // A forward grain covers `size × rate` samples of the buffer
                    // and must end no later than the head; a backward one starts
                    // just behind the head and walks into the past.
                    let start = if pitch >= 0.0 {
                        head - offset - size * pitch.max(1.0)
                    } else {
                        head - offset - 1.0
                    };
                    self.grains.push(Grain { start, rate: pitch, len, age: 0 });
                }
            }

            // sum grains
            let mut gl = 0.0;
            let mut gr = 0.0;
            for g in self.grains.iter() {
                let t = g.age as f64 / g.len as f64;
                let w = 0.5 - 0.5 * (2.0 * PI * t).cos();
                let pos = g.start + g.age as f64 * g.rate;
                gl += w * self.read(0, pos);
                gr += w * self.read(1, pos);
            }
            for g in self.grains.iter_mut() {
                g.age += 1;
            }
            self.grains.retain(|g| g.age < g.len);

            // constant-power-ish normalisation for the overlap
            let overlap = (density * size / sr).max(1.0);
            let norm = 1.0 / overlap.sqrt();
            l[i] = l[i] * (1.0 - mix) + gl * norm * mix;
            r[i] = r[i] * (1.0 - mix) + gr * norm * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(size: f64, density: f64, pitch: f64) -> GrainDef {
        GrainDef {
            size: Signal::constant(size),
            density: Signal::constant(density),
            pitch: Signal::constant(pitch),
            spray: Signal::constant(0.0),
            freeze: Signal::constant(0.0),
            mix: Signal::constant(1.0),
        }
    }

    fn sine(n: usize, hz: f64) -> Vec<f64> {
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / 48_000.0).sin()).collect()
    }

    fn zero_crossings(x: &[f64]) -> usize {
        x.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count()
    }

    #[test]
    fn pitch_two_plays_an_octave_up() {
        let sr = 48_000.0;
        let n = 96_000;
        // long grains, dense enough to always have one sounding
        let mut g = Granular::new(def(9600.0, 20.0, 2.0), sr);
        let mut l = sine(n, 100.0);
        let mut r = l.clone();
        g.process(&mut l, &mut r, 0, 0);
        let tail = &l[48_000..];
        let zc = zero_crossings(tail) as f64 / (tail.len() as f64 / sr);
        // 200 Hz has ~400 crossings per second; allow window smearing
        assert!(zc > 300.0 && zc < 500.0, "crossings/s {zc}");
    }

    #[test]
    fn a_fast_grain_does_not_run_past_the_head() {
        // at pitch 2 a grain reads twice its length of buffer; if it started
        // only one length back it would read silence for its second half
        let sr = 48_000.0;
        let n = 96_000;
        let mut g = Granular::new(def(4800.0, 20.0, 2.0), sr);
        let mut l = sine(n, 100.0);
        let mut r = l.clone();
        let e_in: f64 = l[48_000..].iter().map(|x| x * x).sum();
        g.process(&mut l, &mut r, 0, 0);
        let e_out: f64 = l[48_000..].iter().map(|x| x * x).sum();
        assert!(e_out > 0.5 * e_in, "in {e_in} out {e_out}");
    }

    #[test]
    fn frozen_buffer_keeps_playing_after_input_stops() {
        let sr = 48_000.0;
        let mut d = def(4800.0, 20.0, 1.0);
        let mut g = Granular::new(d.clone(), sr);
        let mut l = sine(48_000, 220.0);
        let mut r = l.clone();
        g.process(&mut l, &mut r, 0, 0);
        d.freeze = Signal::constant(1.0);
        g.set_kind(&FxKind::Grain(d));
        let mut l2 = vec![0.0; 48_000];
        let mut r2 = vec![0.0; 48_000];
        g.process(&mut l2, &mut r2, 48_000, 48_000);
        let energy: f64 = l2[24_000..].iter().map(|x| x * x).sum();
        assert!(energy > 1.0, "still sounding while frozen: {energy}");
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let sr = 48_000.0;
        let mut d = def(2400.0, 30.0, -1.0);
        d.spray = Signal::constant(9600.0);
        let n = 24_000;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut g = Granular::new(d.clone(), sr);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                g.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
