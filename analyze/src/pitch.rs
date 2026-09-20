//! Live pitch: what one instrument is playing into the mic, now.
//!
//! McLeod's normalized square difference (NSDF) off an FFT autocorrelation,
//! with his key-maximum pick: the first peak within `PEAK_KEEP` of the
//! highest, so a strong second harmonic does not read as the octave, and a
//! missing fundamental still reads as the fundamental. Parabolic
//! interpolation on the peak gives a fraction of a cent. Two windows: a
//! short one, two and a half periods of a tenor saxophone's low Bb, read
//! first, so a note is found a few blocks after it starts; and a long one,
//! two and a half periods of the lowest pitch tracked, read only when the
//! short one finds nothing clear.
//!
//! Level is an RMS envelope, fast up and slow down. A note starts when
//! the level gate opens, when the level jumps well above where it had
//! settled (a tongued repeat), or when the pitch moves more than a
//! semitone (a slur).

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// The lowest and highest pitch the tracker looks for. A tenor saxophone
/// writes Bb2 (117 Hz) to F5 (700 Hz) and screams above it.
pub const MIN_HZ: f32 = 70.0;
pub const MAX_HZ: f32 = 1600.0;
/// The lowest pitch the short window can hold two and a half periods of.
const SHORT_MIN_HZ: f32 = 117.0;
/// A peak this close to the highest peak, and earlier, is the pitch.
const PEAK_KEEP: f32 = 0.93;
/// The NSDF clarity a frame needs to count as pitched.
const CLARITY: f32 = 0.80;
/// RMS that opens the level gate, and the lower one that closes it.
const GATE_OPEN: f32 = 0.012;
const GATE_CLOSE: f32 = 0.005;
/// A level this many times the settled level, inside a note, is a new note.
const REARTICULATE: f32 = 2.2;
/// A pitch move past this, inside a note, is a new note. In cents.
const SLUR_CENTS: f32 = 80.0;
/// Frames the tracker holds a pitch through an unpitched frame.
const HOLD_FRAMES: u32 = 3;

/// One frame of what the mic hears.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// The pitch, in Hz. Held from the last pitched frame while unvoiced;
    /// 0 before anything was heard.
    pub hz: f32,
    /// The NSDF peak that gave it, 0..1.
    pub clarity: f32,
    /// Level: an RMS envelope scaled so a moderate instrument reads near 1.
    pub level: f32,
    /// Pitched and above the gate.
    pub voiced: bool,
    /// A note started in this frame.
    pub onset: bool,
}

pub struct PitchTracker {
    sr: f32,
    win: usize,
    ring: Vec<f32>,
    ring_pos: usize,
    filled: usize,
    short: Analyzer,
    long: Analyzer,
    // State between frames.
    hz: f32,
    voiced: bool,
    unpitched: u32,
    env: f32,
    settled: f32,
    gate: bool,
    onset_pending: bool,
}

/// The NSDF over one window length and the periods it looks for.
struct Analyzer {
    w: usize,
    n: usize,
    tau_min: usize,
    tau_max: usize,
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    time: Vec<f32>,
    spec: Vec<Complex<f32>>,
    acf: Vec<f32>,
    nsdf: Vec<f32>,
    sq: Vec<f32>,
}

impl Analyzer {
    fn new(sr: f32, min_hz: f32, planner: &mut RealFftPlanner<f32>) -> Self {
        let w = (2.5 * sr / min_hz).ceil() as usize;
        let n = (2 * w).next_power_of_two();
        let fft = planner.plan_fft_forward(n);
        let ifft = planner.plan_fft_inverse(n);
        let time = fft.make_input_vec();
        let spec = fft.make_output_vec();
        Self {
            w,
            n,
            tau_min: (sr / MAX_HZ).floor().max(2.0) as usize,
            tau_max: ((sr / min_hz).ceil() as usize).min(w - 2),
            fft,
            ifft,
            time,
            spec,
            acf: vec![0.0; n],
            nsdf: vec![0.0; w],
            sq: vec![0.0; w + 1],
        }
    }
}

impl PitchTracker {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate;
        let mut planner = RealFftPlanner::<f32>::new();
        let short = Analyzer::new(sr, SHORT_MIN_HZ, &mut planner);
        let long = Analyzer::new(sr, MIN_HZ, &mut planner);
        let win = long.w;
        Self {
            sr,
            win,
            ring: vec![0.0; win],
            ring_pos: 0,
            filled: 0,
            short,
            long,
            hz: 0.0,
            voiced: false,
            unpitched: 0,
            env: 0.0,
            settled: 0.0,
            gate: false,
            onset_pending: false,
        }
    }

    /// The short and the long analysis window, in samples.
    pub fn windows(&self) -> (usize, usize) {
        (self.short.w, self.long.w)
    }

    /// Hear a block; the frame it makes. Call once per audio block.
    pub fn push(&mut self, block: &[f32]) -> Track {
        for &x in block {
            self.ring[self.ring_pos] = x;
            self.ring_pos = (self.ring_pos + 1) % self.win;
        }
        self.filled = (self.filled + block.len()).min(self.win);

        // Level: RMS of this block into an envelope, 2 ms up, 80 ms down.
        let rms = if block.is_empty() {
            0.0
        } else {
            (block.iter().map(|x| x * x).sum::<f32>() / block.len() as f32).sqrt()
        };
        let dt = block.len().max(1) as f32 / self.sr;
        let (up, down) = (1.0 - (-dt / 0.002).exp(), 1.0 - (-dt / 0.08).exp());
        self.env += (rms - self.env) * if rms > self.env { up } else { down };

        let (hz_now, clarity) = self.estimate();
        let pitched = clarity >= CLARITY && hz_now > 0.0;

        let mut onset = false;
        let was_gate = self.gate;
        self.gate = if self.gate { self.env > GATE_CLOSE } else { self.env > GATE_OPEN };
        if self.gate && !was_gate {
            onset = true;
            self.settled = self.env;
        }
        if self.gate {
            // Where the level has settled: it follows the envelope down
            // freely and up slowly, so a swell is not a new note but an
            // accent on top of a held one is.
            self.settled = if self.env < self.settled { self.env } else { self.settled + (self.env - self.settled) * down };
            if self.env > self.settled * REARTICULATE && self.settled > GATE_CLOSE {
                onset = true;
                self.settled = self.env;
            }
        }

        if pitched {
            if self.gate && self.hz > 0.0 && cents(hz_now, self.hz).abs() > SLUR_CENTS && self.voiced {
                onset = true;
            }
            self.hz = hz_now;
            self.unpitched = 0;
        } else {
            self.unpitched = self.unpitched.saturating_add(1);
        }
        self.voiced = self.gate && (pitched || (self.voiced && self.unpitched <= HOLD_FRAMES));

        // A note inside a note: the gate drops for one frame so a rise can
        // be seen, and comes back on the next.
        let on = if onset && was_gate && self.onset_pending == false && self.voiced {
            self.onset_pending = true;
            false
        } else {
            self.onset_pending = false;
            self.voiced
        };

        Track { hz: self.hz, clarity, level: self.env * 4.5, voiced: on, onset }
    }

    /// The short window's key maximum if it is clear, else the long
    /// window's: (Hz, clarity). Nothing until a window has filled.
    fn estimate(&mut self) -> (f32, f32) {
        let sr = self.sr;
        if self.filled < self.short.w {
            return (0.0, 0.0);
        }
        let s = self.short.run(&self.ring, self.ring_pos, sr);
        if s.1 >= CLARITY || self.filled < self.long.w {
            return s;
        }
        let l = self.long.run(&self.ring, self.ring_pos, sr);
        if l.1 > s.1 { l } else { s }
    }
}

impl Analyzer {
    /// The NSDF of the newest `w` samples of the ring and its key maximum.
    fn run(&mut self, ring: &[f32], ring_pos: usize, sr: f32) -> (f32, f32) {
        let w = self.w;
        let len = ring.len();
        // The newest w samples, oldest first, zero padded to n.
        let start = (ring_pos + len - w) % len;
        for i in 0..w {
            self.time[i] = ring[(start + i) % len];
        }
        for x in &mut self.time[w..] {
            *x = 0.0;
        }
        self.sq[0] = 0.0;
        for i in 0..w {
            self.sq[i + 1] = self.sq[i] + self.time[i] * self.time[i];
        }
        if self.sq[w] <= 1e-12 {
            return (0.0, 0.0);
        }
        if self.fft.process(&mut self.time, &mut self.spec).is_err() {
            return (0.0, 0.0);
        }
        for c in &mut self.spec {
            *c = Complex::new(c.norm_sqr(), 0.0);
        }
        if self.ifft.process(&mut self.spec, &mut self.acf).is_err() {
            return (0.0, 0.0);
        }
        let scale = 1.0 / self.n as f32;
        // n'(τ) = 2 r(τ) / (Σ x[i]² + x[i+τ]²) over the overlap.
        for tau in 0..w {
            let m = self.sq[w - tau] + (self.sq[w] - self.sq[tau]);
            self.nsdf[tau] = if m > 0.0 { 2.0 * self.acf[tau] * scale / m } else { 0.0 };
        }

        // Key maxima: the top of every positive run after the first fall
        // below zero, between the shortest and longest period looked for.
        let mut tau = 1;
        while tau < self.tau_max && self.nsdf[tau] > 0.0 {
            tau += 1;
        }
        let mut peaks: Vec<(usize, f32)> = Vec::new();
        let mut best_in_run: Option<(usize, f32)> = None;
        while tau < self.tau_max {
            let v = self.nsdf[tau];
            if v > 0.0 {
                if tau >= self.tau_min && best_in_run.is_none_or(|(_, b)| v > b) {
                    best_in_run = Some((tau, v));
                }
            } else if let Some(p) = best_in_run.take() {
                peaks.push(p);
            }
            tau += 1;
        }
        if let Some(p) = best_in_run {
            peaks.push(p);
        }
        let Some(&(_, top)) = peaks.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            return (0.0, 0.0);
        };
        let Some(&(t, v)) = peaks.iter().find(|p| p.1 >= top * PEAK_KEEP) else {
            return (0.0, 0.0);
        };
        // Parabolic interpolation through the three around the peak.
        let (s0, s1, s2) = (self.nsdf[t - 1], v, self.nsdf[(t + 1).min(w - 1)]);
        let denom = 2.0 * (2.0 * s1 - s0 - s2);
        let (period, clarity) = if denom.abs() > 1e-9 {
            let d = (s2 - s0) / denom;
            (t as f32 + d, s1 - (s2 - s0) * d / 4.0)
        } else {
            (t as f32, s1)
        };
        (sr / period, clarity.clamp(0.0, 1.0))
    }
}

/// The distance from `b` to `a` in cents.
pub fn cents(a: f32, b: f32) -> f32 {
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    1200.0 * (a / b).log2()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, sr: f32, n: usize, amps: &[f32], gain: f32) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                amps.iter().enumerate().map(|(k, a)| a * (2.0 * std::f32::consts::PI * hz * (k + 1) as f32 * t).sin()).sum::<f32>() * gain
            })
            .collect()
    }

    /// A reed: the second harmonic louder than the first.
    const SAX: &[f32] = &[0.5, 0.7, 0.35, 0.25, 0.18, 0.12, 0.08, 0.05];

    fn track(hz: f32, amps: &[f32]) -> Track {
        let sr = 48_000.0;
        let mut t = PitchTracker::new(sr);
        let sig = tone(hz, sr, 9600, amps, 0.1);
        let mut last = None;
        for b in sig.chunks(256) {
            last = Some(t.push(b));
        }
        last.unwrap()
    }

    #[test]
    fn a_tenor_saxophone_range_reads_true_and_never_the_octave() {
        for hz in [82.4, 116.5, 155.6, 233.1, 349.2, 466.2, 698.5, 932.3, 1244.5] {
            let tr = track(hz, SAX);
            assert!(tr.voiced, "{hz} Hz voiced: {tr:?}");
            assert!(cents(tr.hz, hz).abs() < 6.0, "{hz} Hz read as {} ({} cents)", tr.hz, cents(tr.hz, hz));
        }
    }

    /// `cargo test -p weresocool_analyze --release -- --ignored --nocapture`:
    /// cents of error per pitch, frames to first voiced, and the cost.
    #[test]
    #[ignore]
    fn report() {
        let sr = 48_000.0;
        let t = PitchTracker::new(sr);
        let (a, b) = t.windows();
        println!("windows {a} and {b} samples = {:.1} and {:.1} ms", a as f32 / sr * 1000.0, b as f32 / sr * 1000.0);
        let mut cost = std::time::Duration::ZERO;
        let mut blocks = 0;
        for hz in [82.4, 116.5, 155.6, 233.1, 349.2, 466.2, 698.5, 932.3, 1244.5] {
            let mut t = PitchTracker::new(sr);
            let sig = tone(hz, sr, 9600, SAX, 0.1);
            let mut first = None;
            let mut last = None;
            for (i, b) in sig.chunks(256).enumerate() {
                let t0 = std::time::Instant::now();
                let tr = t.push(b);
                cost += t0.elapsed();
                blocks += 1;
                if tr.voiced && first.is_none() {
                    first = Some(i);
                }
                last = Some(tr);
            }
            let tr = last.unwrap();
            println!("{hz:7.1} Hz -> {:7.2} Hz  {:+5.1} cents  clarity {:.3}  voiced after {:?} blocks of 256", tr.hz, cents(tr.hz, hz), tr.clarity, first);
        }
        println!("{:.1} us per 256-sample block", cost.as_secs_f64() * 1e6 / blocks as f64);
    }

    #[test]
    fn a_missing_fundamental_still_reads_as_the_fundamental() {
        let tr = track(233.1, &[0.05, 0.8, 0.6, 0.4, 0.2]);
        assert!(cents(tr.hz, 233.1).abs() < 6.0, "{tr:?}");
    }

    #[test]
    fn silence_is_unvoiced_and_a_note_is_an_onset_once() {
        let sr = 48_000.0;
        let mut t = PitchTracker::new(sr);
        let quiet = vec![0.0f32; 4096];
        let mut last = Track { hz: 0.0, clarity: 0.0, level: 0.0, voiced: true, onset: false };
        for b in quiet.chunks(256) {
            last = t.push(b);
        }
        assert!(!last.voiced && last.hz == 0.0);
        let sig = tone(233.1, sr, 9600, SAX, 0.1);
        let mut onsets = 0;
        let mut voiced_at = None;
        for (i, b) in sig.chunks(256).enumerate() {
            let tr = t.push(b);
            if tr.onset {
                onsets += 1;
            }
            if tr.voiced && voiced_at.is_none() {
                voiced_at = Some(i);
            }
        }
        assert_eq!(onsets, 1, "one note, one onset");
        assert!(voiced_at.unwrap() <= 4, "voiced within the short window: {voiced_at:?}");
    }

    #[test]
    fn a_slur_is_a_new_note_and_a_swell_is_not() {
        let sr = 48_000.0;
        let mut t = PitchTracker::new(sr);
        let mut sig = tone(233.1, sr, 9600, SAX, 0.1);
        sig.extend(tone(349.2, sr, 9600, SAX, 0.1));
        let mut onsets = Vec::new();
        for (i, b) in sig.chunks(256).enumerate() {
            if t.push(b).onset {
                onsets.push(i);
            }
        }
        assert_eq!(onsets.len(), 2, "the start and the slur: {onsets:?}");
        assert!(onsets[1] >= 9600 / 256 && onsets[1] <= 9600 / 256 + 8, "{onsets:?}");

        let mut t = PitchTracker::new(sr);
        let n = 19200;
        let swell: Vec<f32> = tone(233.1, sr, n, SAX, 0.1).iter().enumerate().map(|(i, x)| x * (0.3 + 0.7 * i as f32 / n as f32)).collect();
        let onsets = swell.chunks(256).filter(|b| t.push(b).onset).count();
        assert_eq!(onsets, 1, "a swell is one note");
    }
}
