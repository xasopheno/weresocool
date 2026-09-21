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
//! Level is an RMS envelope, fast up and slow down. The gate is that
//! envelope against the room rather than against a number: the running
//! minimum of the envelope over a few seconds IS the room, and the gate
//! opens a margin above it, so it follows a quiet room and a loud one
//! without being told which it is. `sensitivity` moves that margin. The
//! release is slow on purpose — a voice that follows the mic wants no
//! holes in it, so the gate holds through the gaps between tongued notes
//! rather than chattering. That also means the gate is not an onset:
//! telling one note from the next needs real onset detection, which this
//! does not do.
//!
//! What the NSDF gives per frame is one candidate, and a single bad frame
//! is an octave jump you hear. Four rules keep the track honest, all of
//! them the cheap approximation of what pYIN does with a hidden Markov
//! model over several candidates:
//!
//! - a **median** of the last few frames, in cents, so one wrong frame is
//!   outvoted rather than averaged in;
//! - a **slew limit**, so a move larger than a step needs two frames to
//!   agree before it is taken — vibrato passes, a jump does not;
//! - an **octave guard**, so a candidate near twice or half the held pitch
//!   keeps the held octave unless it is clearly better for several frames;
//! - **clarity hysteresis**, a higher bar to start a note than to hold one.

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
/// The NSDF clarity to start a note, and the lower one to hold it.
const CLARITY_OPEN: f32 = 0.88;
const CLARITY_HOLD: f32 = 0.65;
/// Frames the tracker holds a pitch through an unpitched frame.
const HOLD_FRAMES: u32 = 3;
/// How far above the room the gate opens, and closes, in dB. The room is
/// the running minimum of the level envelope — see `noise_floor`.
const OPEN_OVER_FLOOR_DB: f32 = 12.0;
const CLOSE_OVER_FLOOR_DB: f32 = 6.0;
/// A level this quiet is silence whatever the room is doing: the floor
/// cannot chase itself down forever.
const ABSOLUTE_FLOOR: f32 = 0.0005;
/// How fast the floor climbs toward a louder room, in dB a second. It
/// climbs only while nothing pitched is heard, and never above the level
/// it is hearing, so a held note cannot drag it up behind itself.
const FLOOR_RISE_DB: f32 = 24.0;
/// Frames in the pitch median. Odd, and short enough to stay live.
const MEDIAN_FRAMES: usize = 5;
/// The largest move taken on one frame's word alone, in cents. Vibrato is
/// ±50 at 5 Hz, so it passes; an octave does not.
const SLEW_CENTS: f32 = 120.0;
/// A candidate this close to twice or half the held pitch is read as an
/// octave error, in cents.
const OCTAVE_CENTS: f32 = 60.0;
/// Frames a jump — a slew or an octave — must agree before it is taken.
const CONFIRM_FRAMES: u32 = 2;
/// What the level over the room is multiplied by so a moderate
/// instrument reads near 1. A horn into a decent interface sits around
/// 0.1 RMS; the mic slider moves it from there.
const LEVEL_SCALE: f32 = 10.0;

/// One frame of what the mic hears.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// The pitch, in Hz. Held from the last pitched frame while unvoiced;
    /// 0 before anything was heard.
    pub hz: f32,
    /// The NSDF peak that gave it, 0..1.
    pub clarity: f32,
    /// Level: how far the envelope stands *over the room*, scaled so a
    /// moderate instrument reads near 1. Zero in the room, and zero while
    /// the gate is shut, so a piece on it goes properly silent.
    pub level: f32,
    /// Pitched and above the gate.
    pub voiced: bool,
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
    gate: bool,
    /// How far above the room the gate sits, as a factor on the margin. 1
    /// is the written default; smaller hears more, larger hears less.
    sensitivity: f32,
    /// The room: the quietest the envelope has been. It falls to meet a
    /// quiet moment at once and climbs toward a louder room slowly, and
    /// only while the gate is shut, so a held note cannot drag it up.
    floor: f32,
    /// The last few accepted pitches, in cents, for the median.
    recent: [f32; MEDIAN_FRAMES],
    recent_n: usize,
    /// A candidate the track has not taken yet, and how many frames it has
    /// held it: a jump is taken only once it agrees with itself.
    pending: f32,
    pending_n: u32,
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
            gate: false,
            sensitivity: 1.0,
            floor: ABSOLUTE_FLOOR,
            recent: [0.0; MEDIAN_FRAMES],
            recent_n: 0,
            pending: 0.0,
            pending_n: 0,
        }
    }

    /// How far above the room the gate sits. 1 is the written default;
    /// below 1 hears more of the room, above 1 hears less. Live.
    pub fn set_sensitivity(&mut self, s: f32) {
        self.sensitivity = s.clamp(0.05, 20.0);
    }

    /// The room, as the tracker currently estimates it: the quietest the
    /// envelope has been in the last few seconds.
    pub fn noise_floor(&self) -> f32 {
        self.floor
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

        // The room. It drops to a quiet moment at once, and climbs toward
        // a louder one while nothing pitched is being heard — never past
        // the level it is hearing, so it settles on the room rather than
        // chasing it. A held note is pitched, so it cannot drag the floor
        // up behind itself; a rest lifts the floor a little and the next
        // quiet moment puts it back.
        let db = |x: f32| 10f32.powf(x / 20.0);
        if self.env < self.floor {
            self.floor = self.env;
        } else if !self.voiced {
            self.floor = (self.floor * db(FLOOR_RISE_DB * dt)).min(self.env);
        }
        self.floor = self.floor.max(ABSOLUTE_FLOOR);
        let floor = self.floor;
        let open = floor * db(OPEN_OVER_FLOOR_DB) * self.sensitivity;
        let close = floor * db(CLOSE_OVER_FLOOR_DB) * self.sensitivity;
        self.gate = if self.gate { self.env > close } else { self.env > open };

        let (hz_now, clarity) = self.estimate();
        // A higher bar to start a note than to hold one.
        let bar = if self.voiced { CLARITY_HOLD } else { CLARITY_OPEN };
        let pitched = clarity >= bar && hz_now > 0.0;

        if pitched {
            self.take(hz_now);
            self.unpitched = 0;
        } else {
            self.unpitched = self.unpitched.saturating_add(1);
            self.pending_n = 0;
        }
        self.voiced = self.gate && (pitched || (self.voiced && self.unpitched <= HOLD_FRAMES));
        if !self.gate {
            // Between phrases the track starts clean rather than dragging
            // the last note's median into the next one.
            self.recent_n = 0;
            self.pending_n = 0;
        }

        // Over the room, not absolute: the room reads 0 rather than a
        // constant hum a voice on `Mic.g` would drone forever.
        let level = if self.gate { (self.env - floor).max(0.0) * LEVEL_SCALE } else { 0.0 };

        Track { hz: self.hz, clarity, level, voiced: self.voiced }
    }

    /// Take a frame's candidate, or don't. A move inside a step is taken
    /// at once; a larger one, and anything an octave away, has to say the
    /// same thing `CONFIRM_FRAMES` times running. What is taken goes into
    /// the median, and the median is the pitch.
    fn take(&mut self, hz: f32) {
        if self.hz <= 0.0 || self.recent_n == 0 {
            self.set_track(hz);
            return;
        }
        let d = cents(hz, self.hz).abs();
        let octave = (cents(hz, self.hz * 2.0).abs() < OCTAVE_CENTS)
            || (cents(hz, self.hz / 2.0).abs() < OCTAVE_CENTS);
        if d <= SLEW_CENTS && !octave {
            self.pending_n = 0;
            self.set_track(hz);
            return;
        }
        // A jump: believe it only once it repeats.
        if self.pending_n > 0 && cents(hz, self.pending).abs() < SLEW_CENTS / 2.0 {
            self.pending_n += 1;
        } else {
            self.pending = hz;
            self.pending_n = 1;
        }
        if self.pending_n >= CONFIRM_FRAMES {
            self.pending_n = 0;
            self.recent_n = 0;
            self.set_track(hz);
        }
    }

    /// Push an accepted candidate through the median. Cents, so the
    /// middle of three pitches is the middle musically.
    fn set_track(&mut self, hz: f32) {
        let c = 1200.0 * (hz / 440.0).log2();
        if self.recent_n == 0 {
            self.recent = [c; MEDIAN_FRAMES];
            self.recent_n = 1;
        } else {
            self.recent.rotate_right(1);
            self.recent[0] = c;
            self.recent_n = (self.recent_n + 1).min(MEDIAN_FRAMES);
        }
        let n = self.recent_n;
        let mut w = self.recent[..n].to_vec();
        w.sort_by(f32::total_cmp);
        self.hz = 440.0 * (w[n / 2] / 1200.0).exp2();
    }

    /// The short window's key maximum if it is clear, else the long
    /// window's: (Hz, clarity). Nothing until a window has filled.
    fn estimate(&mut self) -> (f32, f32) {
        let sr = self.sr;
        if self.filled < self.short.w {
            return (0.0, 0.0);
        }
        let s = self.short.run(&self.ring, self.ring_pos, sr);
        if s.1 >= CLARITY_OPEN || self.filled < self.long.w {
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

    /// The floor is the room, not a number: quiet room noise never opens
    /// the gate however long it runs, and a note over it does at once.
    #[test]
    fn the_gate_learns_the_room_and_opens_over_it() {
        let sr = 48_000.0;
        for room in [0.002f32, 0.02] {
            let mut t = PitchTracker::new(sr);
            let mut seed = 1u32;
            let mut noise = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / 8_388_608.0 - 1.0
            };
            let hiss: Vec<f32> = (0..96_000).map(|_| noise() * room).collect();
            let mut open = 0;
            for b in hiss.chunks(256) {
                if t.push(b).voiced {
                    open += 1;
                }
            }
            assert_eq!(open, 0, "room at {room} never opens the gate");
            assert!(t.noise_floor() > room / 8.0, "the floor found the room: {} vs {room}", t.noise_floor());
            // A note twenty decibels over it speaks.
            let note = tone(233.1, sr, 24_000, SAX, room * 10.0);
            let last = note.chunks(256).map(|b| t.push(b)).last().unwrap();
            assert!(last.voiced, "a note over the room is heard: {last:?}");
            assert!(cents(last.hz, 233.1).abs() < 10.0, "{last:?}");
        }
    }

    /// One frame that reads an octave off is outvoted, and a real move is
    /// taken once it says the same thing twice.
    #[test]
    fn a_stray_frame_is_outvoted_and_a_real_move_is_taken() {
        let mut t = PitchTracker::new(48_000.0);
        for _ in 0..8 {
            t.take(233.1);
        }
        assert!(cents(t.hz, 233.1).abs() < 1.0);
        // An octave error, once.
        t.take(466.2);
        assert!(cents(t.hz, 233.1).abs() < 1.0, "the octave is not taken: {}", t.hz);
        t.take(233.1);
        assert!(cents(t.hz, 233.1).abs() < 1.0);
        // Vibrato, ±50 cents, is taken as it comes.
        for k in 0..8 {
            let d = if k % 2 == 0 { 50.0 } else { -50.0 };
            t.take(233.1 * (d / 1200.0f32).exp2());
        }
        assert!(cents(t.hz, 233.1).abs() < 60.0, "vibrato passes: {}", t.hz);
        // A slur to a fourth up: held, then taken.
        t.take(311.1);
        assert!(cents(t.hz, 311.1).abs() > 100.0, "not on one frame's word");
        t.take(311.1);
        for _ in 0..4 {
            t.take(311.1);
        }
        assert!(cents(t.hz, 311.1).abs() < 5.0, "taken once it repeats: {}", t.hz);
    }

    #[test]
    fn a_missing_fundamental_still_reads_as_the_fundamental() {
        let tr = track(233.1, &[0.05, 0.8, 0.6, 0.4, 0.2]);
        assert!(cents(tr.hz, 233.1).abs() < 6.0, "{tr:?}");
    }

    #[test]
    fn silence_is_unvoiced_and_a_note_speaks_within_the_window() {
        let sr = 48_000.0;
        let mut t = PitchTracker::new(sr);
        let quiet = vec![0.0f32; 4096];
        let mut last = Track { hz: 0.0, clarity: 0.0, level: 0.0, voiced: true };
        for b in quiet.chunks(256) {
            last = t.push(b);
        }
        assert!(!last.voiced && last.hz == 0.0);
        let sig = tone(233.1, sr, 9600, SAX, 0.1);
        let mut voiced_at = None;
        for (i, b) in sig.chunks(256).enumerate() {
            if t.push(b).voiced && voiced_at.is_none() {
                voiced_at = Some(i);
            }
        }
        assert!(voiced_at.unwrap() <= 4, "voiced within the short window: {voiced_at:?}");
    }

    /// The gate holds through a slur and through a swell: a follower wants
    /// one unbroken voice, not a hole wherever the player moves.
    #[test]
    fn the_gate_holds_through_a_slur_and_a_swell() {
        let sr = 48_000.0;
        let mut t = PitchTracker::new(sr);
        let mut sig = tone(233.1, sr, 9600, SAX, 0.1);
        sig.extend(tone(349.2, sr, 9600, SAX, 0.1));
        let mut drops = 0;
        let mut was = false;
        for (i, b) in sig.chunks(256).enumerate() {
            let on = t.push(b).voiced;
            if was && !on && i > 4 {
                drops += 1;
            }
            was = on;
        }
        assert_eq!(drops, 0, "the slur does not break the gate");

        let mut t = PitchTracker::new(sr);
        let n = 19200;
        let swell: Vec<f32> = tone(233.1, sr, n, SAX, 0.1).iter().enumerate().map(|(i, x)| x * (0.3 + 0.7 * i as f32 / n as f32)).collect();
        let mut drops = 0;
        let mut was = false;
        for (i, b) in swell.chunks(256).enumerate() {
            let on = t.push(b).voiced;
            if was && !on && i > 4 {
                drops += 1;
            }
            was = on;
        }
        assert_eq!(drops, 0, "a swell does not break the gate");
    }
}
