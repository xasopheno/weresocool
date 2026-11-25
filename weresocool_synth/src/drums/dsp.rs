use crate::tables::{fast_exp, fast_tanh, svf_tan};
use std::f64::consts::PI;

pub(crate) const TAU: f64 = PI * 2.0;

// Per-drum loudness compensation, calibrated so the default Kick, Snare,
// and HiHat land within 1 dB LUFS of each other at Gm 1 (enforced by
// `verify_drum_balance` in src/testing/loudness_balance_test.rs — rerun
// `measure_drum_loudness -- --nocapture` for fresh correction factors after
// any synthesis change). The kick is the anchor; the others match it.
// These scale only the output stage, so rebalancing never changes timbre.
pub(super) const KICK_GAIN: f64 = 0.4;
pub(super) const SNARE_GAIN: f64 = 0.60;
pub(super) const HIHAT_GAIN: f64 = 1.18;
pub(super) const CLAP_GAIN: f64 = 1.07;
pub(super) const RIMSHOT_GAIN: f64 = 1.39;
pub(super) const TOM_GAIN: f64 = 0.403;
pub(super) const RIDE_GAIN: f64 = 1.377;
pub(super) const CRASH_GAIN: f64 = 0.667;
pub(super) const SHAKER_GAIN: f64 = 1.238;
pub(super) const COWBELL_GAIN: f64 = 0.407;

// Default tuning when info.frequency falls outside the musical range we trust
// (e.g. silence ops setting freq to 0). Lets `Kick` still sound like a kick
// even when no header frequency is set.
pub(super) const KICK_DEFAULT_FREQ: f64 = 60.0;
pub(super) const SNARE_DEFAULT_FREQ: f64 = 185.0;
pub(super) const HIHAT_DEFAULT_FREQ: f64 = 320.0;
// Clap/Rimshot are "unpitched" but still track Fm relative to this
// neutral frequency, so `rs | Fm 1/2` darkens the rings and `| Fm 9/8`
// section warps move them with the rest of the kit.
pub(super) const CLAP_DEFAULT_FREQ: f64 = 165.0;
pub(super) const RIMSHOT_DEFAULT_FREQ: f64 = 165.0;

/// The canonical drum-header frequency (`{ f: 60, ... }` — what every kit
/// in `kits/` uses). Tom, Ride, Crash, Shaker, and Cowbell are anchored to
/// their own register rather than reading `info.frequency` raw:
///
///   `f_base = base_pitch · tune · (note / 60)^pitch_track`
///
/// so `base_pitch` reads directly as "what Hz this drum is at a standard
/// header," and `pitch_track` decides how much the note moves it. Toms
/// track fully (1.0 — they are pitched instruments, and `Tom | Fm 2` is an
/// honest octave); cymbals and shakers track weakly (0.25-0.3), so `Fm`
/// colours the metal without transposing an unpitched sound off the map.
pub(super) const DRUM_REF_FREQ: f64 = 60.0;

/// Number of plate modes in `presets::HIHAT_MODES` — shared by the hi-hat,
/// ride, and crash, and the width of the per-note mode cache in `DrumState`.
/// Waveguide loop gain: the feedback that leaves ~5% of the energy after
/// `decay_seconds`, for a loop `delay_samps` long. `0.05^x` written as
/// `exp(x·ln 0.05)` — the delay moves with the pitch envelope, so this is a
/// per-sample call on every kick, snare, and tom, and `exp` is several times
/// cheaper than the general `powf`.
#[inline]
pub(super) fn ks_loop_gain(delay_samps: f64, decay_seconds: f64, sample_rate: f64) -> f64 {
    const LN_005: f64 = -2.995_732_273_553_991;
    fast_exp(LN_005 * delay_samps / (decay_seconds * sample_rate))
}

pub(super) const HIHAT_MODE_COUNT: usize = 22;
/// Owners of the `DrumState` mode cache. 0 means "empty".
pub(super) const MODE_KIND_HIHAT: u8 = 1;
pub(super) const MODE_KIND_RIDE: u8 = 2;
pub(super) const MODE_KIND_CRASH: u8 = 3;

/// Resolve a drum's register: anchor Hz, tuned, tracking the played note.
#[inline]
pub(super) fn drum_register(base_pitch: f64, tune: f64, note_freq: f64, pitch_track: f64) -> f64 {
    base_pitch * tune * (note_freq / DRUM_REF_FREQ).powf(pitch_track)
}

/// Fast deterministic noise from sample index using a simple hash function.
/// Replaces per-sample RNG calls for better performance and reproducibility.
#[inline]
pub(crate) fn fast_noise(index: usize, seed: u64) -> f64 {
    let x = (index as u64).wrapping_mul(seed);
    let x = x ^ (x >> 33);
    let x = x.wrapping_mul(0xff51afd7ed558ccd);
    let x = x ^ (x >> 33);
    // Convert to range [-1, 1]
    ((x as i64) as f64) / (i64::MAX as f64)
}

/// Soft clipper that adds odd harmonics - mimics membrane nonlinearity during decay.
/// drive > 1.0 increases saturation, drive = 1.0 is nearly linear.
#[inline]
pub(super) fn soft_saturate(x: f64, drive: f64) -> f64 {
    let driven = x * drive;
    driven / (1.0 + driven.abs())
}

/// White noise with first-order differentiation: `y[i] = x[i] - x[i-1]`.
/// Frequency response is `|H(f)| = 2*sin(π*f/fs)` — about +18 dB/decade tilt.
/// This is what gives snare wires their "tssss" character instead of dull "shhh".
/// Stateless because `fast_noise` is a pure function of the index.
#[inline]
pub(super) fn bright_noise(index: usize, seed: u64) -> f64 {
    let n0 = fast_noise(index, seed);
    let n1 = fast_noise(index.saturating_sub(1), seed);
    n0 - n1
}

/// Comb-style "band emphasis" noise: `y[i] = x[i] - x[i - tap]`. First spectral
/// peak sits at `fs / (2 * tap)` Hz. Cheap way to push noise into a register
/// without running an actual biquad — perfect for snare crack (~3-5 kHz) and
/// hihat air (~8-12 kHz).
#[inline]
pub(super) fn comb_noise(index: usize, seed: u64, tap: usize) -> f64 {
    let n0 = fast_noise(index, seed);
    let n1 = fast_noise(index.saturating_sub(tap), seed);
    n0 - n1
}

/// Pseudo-bandpass noise: sum two comb stages with different taps to create
/// a broader peak with notches above and below. Used for the dense modal noise

// ═══════════════════════════════════════════════════════════════════════
// BIQUAD FILTERS — RBJ Audio EQ Cookbook coefficients, TDF2 state
//
// Two state values per filter (`z1`, `z2`). Coefficients computed once at
// note start from cutoff + Q. Stable, cheap, and gives real resonant filter
// behaviour — the difference between "synth that sounds like a synth" and
// "synth that sounds like a drum."
// ═══════════════════════════════════════════════════════════════════════

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Biquad {
    b0: f64, b1: f64, b2: f64,
    a1: f64, a2: f64,
    z1: f64, z2: f64,
}

impl Biquad {
    /// Resonant lowpass — natural for body/shell shaping.
    pub fn lowpass(&mut self, sr: f64, cutoff: f64, q: f64) {
        let cutoff = cutoff.clamp(20.0, sr * 0.45);
        let omega = TAU * cutoff / sr;
        let (so, co) = omega.sin_cos();
        let alpha = so / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - co) * 0.5) / a0;
        self.b1 = (1.0 - co) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * co) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    /// Constant-skirt-gain resonant bandpass — peaks at cutoff with bandwidth ~ cutoff/Q.
    /// This is what turns "white noise" into "metallic noise."
    pub fn bandpass(&mut self, sr: f64, cutoff: f64, q: f64) {
        let cutoff = cutoff.clamp(20.0, sr * 0.45);
        let omega = TAU * cutoff / sr;
        let (so, co) = omega.sin_cos();
        let alpha = so / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        self.b0 = alpha / a0;
        self.b1 = 0.0;
        self.b2 = -alpha / a0;
        self.a1 = (-2.0 * co) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    /// Highpass — used to keep the snare wires above the body.
    pub fn highpass(&mut self, sr: f64, cutoff: f64, q: f64) {
        let cutoff = cutoff.clamp(20.0, sr * 0.45);
        let omega = TAU * cutoff / sr;
        let (so, co) = omega.sin_cos();
        let alpha = so / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 + co) * 0.5) / a0;
        self.b1 = -(1.0 + co) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * co) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    /// Reset filter state (history) without changing coefficients. Call at note start.
    #[inline]
    pub fn reset_state(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Direct Form II Transposed processing — numerically stable, single-sample.
    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

// ═══════════════════════════════════════════════════════════════════════
// TPT STATE-VARIABLE FILTER — topology-preserving zero-delay design
//
// Unlike a fixed biquad, this filter's cutoff can be modulated per-sample
// without aliasing or instability. That matters because the *signature*
// sound of an analog drum machine is a filter whose cutoff sweeps with the
// envelope (kick body darkens as it decays, snare shell loses brightness).
// Static filters can't do that — they sound like a synth, not an instrument.
// Reference: Vadim Zavalishin, "The Art of VA Filter Design," chapter 5.
// ═══════════════════════════════════════════════════════════════════════
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TptSvf {
    ic1eq: f64,
    ic2eq: f64,
}

impl TptSvf {
    #[inline]
    pub fn reset_state(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
    }

    /// Process one sample as a resonant lowpass.
    /// `cutoff` and `q` may change every call without artifacts.
    #[inline]
    pub fn process_lp(&mut self, x: f64, sr: f64, cutoff: f64, q: f64) -> f64 {
        let g = svf_tan(cutoff.clamp(15.0, sr * 0.49) / sr);
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let v3 = x - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + g * v1;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        v2
    }

    /// Process one sample as a resonant bandpass.
    #[inline]
    pub fn process_bp(&mut self, x: f64, sr: f64, cutoff: f64, q: f64) -> f64 {
        let g = svf_tan(cutoff.clamp(15.0, sr * 0.49) / sr);
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let v3 = x - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + g * v1;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        v1
    }

    /// Process one sample as a resonant highpass.
    #[inline]
    pub fn process_hp(&mut self, x: f64, sr: f64, cutoff: f64, q: f64) -> f64 {
        let g = svf_tan(cutoff.clamp(15.0, sr * 0.49) / sr);
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let v3 = x - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + g * v1;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        x - k * v1 - v2
    }
}

/// Asymmetric soft saturation — different bend on the positive and negative
/// half-cycles, like an analog tube or transformer. Adds even-order harmonics
/// (2nd, 4th) which read as "warmth" / "body" instead of the harsh-edged
/// odd-only harmonics of symmetric tanh.
#[inline]
pub(super) fn asym_saturate(x: f64, drive: f64, asymmetry: f64) -> f64 {
    let d = x * drive;
    // Bias the input — `asymmetry` shifts the operating point so the
    // positive and negative halves bend through different parts of the
    // tanh curve. The DC removal afterwards keeps the output centred.
    let biased = d + asymmetry;
    let shaped = fast_tanh(biased);
    let dc = fast_tanh(asymmetry);
    shaped - dc
}

/// One-pole envelope follower with asymmetric attack/release for compression.
/// Stateless interface — call with previous env state, get back the new one.
#[inline]
pub(super) fn peak_follow(prev_env: f64, x: f64, atk_coef: f64, rel_coef: f64) -> f64 {
    let abs_x = x.abs();
    let coef = if abs_x > prev_env { atk_coef } else { rel_coef };
    prev_env + coef * (abs_x - prev_env)
}

// ═══════════════════════════════════════════════════════════════════════
// KARPLUS-STRONG WAVEGUIDE
//
// A delay line + feedback lowpass + soft saturation in the loop. Excited
// at note start with a brief noise burst; the delay length determines the
// frequency, the loop gain controls decay. This is *physical modeling* —
// the audio comes from a self-oscillating energy loop, not an additive sum
// of sines. The result has the natural shape of a vibrating membrane:
// chaotic onset that settles into a tonal body, with characteristic
// harmonic content emerging from the feedback nonlinearity.
//
// We support fractional delay length so the pitch can sweep continuously
// (matches the existing pitch envelope). Delay length is `sr / freq_hz`.
// ═══════════════════════════════════════════════════════════════════════
#[derive(Clone, Debug, PartialEq)]
pub struct KarplusStrong {
    buffer: Vec<f64>,
    write_pos: usize,
    lp_z: f64,           // one-pole lowpass state for the feedback filter
    pending_excite: f64, // excitation accumulated since the last process()
}

impl Default for KarplusStrong {
    fn default() -> Self {
        // Sized for fundamentals as low as 20 Hz at 96 kHz (4800 samples).
        // Cheap memory; means we never have to resize at runtime.
        Self { buffer: vec![0.0; 5000], write_pos: 0, lp_z: 0.0, pending_excite: 0.0 }
    }
}

impl KarplusStrong {
    pub fn reset_state(&mut self) {
        for s in self.buffer.iter_mut() { *s = 0.0; }
        self.write_pos = 0;
        self.lp_z = 0.0;
        self.pending_excite = 0.0;
    }

    /// Inject an excitation sample. Accumulated into the NEXT `process()`
    /// write — excitation adds energy to the loop without touching the
    /// circulating content.
    #[inline]
    pub fn excite(&mut self, x: f64) {
        self.pending_excite += x;
    }

    /// Process one sample. `delay_samples` is the fractional delay length;
    /// `loop_gain` controls decay (0.85-0.99 typical for drums); `lp_coef`
    /// is the feedback lowpass mix (0.0 = bypass, 0.5 = standard KS).
    #[inline]
    pub fn process(&mut self, delay_samples: f64, loop_gain: f64, lp_coef: f64) -> f64 {
        let len = self.buffer.len();
        let len_f = len as f64;

        // Fractional read position via linear interp between two taps.
        let target = (self.write_pos as f64 + len_f - delay_samples.clamp(2.0, len_f - 2.0)) % len_f;
        let idx0 = target.floor() as usize % len;
        let idx1 = (idx0 + 1) % len;
        let frac = target - target.floor();
        let delayed = self.buffer[idx0] * (1.0 - frac) + self.buffer[idx1] * frac;

        // One-pole lowpass in the feedback path. Damps high-frequency content
        // each pass — what gives real strings/drums their "settling" toward
        // pure tone.
        self.lp_z = lp_coef * self.lp_z + (1.0 - lp_coef) * delayed;

        // Soft saturation in the loop adds harmonic richness and stabilises
        // the energy (prevents blowup if loop_gain is briefly > 1).
        let feedback = fast_tanh(self.lp_z * loop_gain) * 0.95;

        // REPLACE the slot content (feedback + any new excitation). This
        // write must not accumulate onto the stale value from one buffer
        // revolution ago: `+=` here turned the loop into a self-sustaining
        // oscillator — energy accumulated until tanh saturation balanced
        // it, producing a tonal drone that SWELLED back ~200 ms after the
        // hit and sustained until the outer gain fade. (The kick masked
        // this because its KS output is shaped by the body envelope; the
        // snare's isn't, which is why snares sounded haunted.)
        self.buffer[self.write_pos % len] = feedback + self.pending_excite;
        self.pending_excite = 0.0;
        self.write_pos = (self.write_pos + 1) % len;

        delayed
    }
}

/// Soft-knee compressor curve. Approximates a real compressor's gain
/// reduction without per-sample log/exp. Returns the gain multiplier.
/// `env`: detector level. `threshold`: where compression starts (linear).
/// `ratio`: 1.0 = none, 4.0 = 4:1, etc.
#[inline]
pub(super) fn compress_gain(env: f64, threshold: f64, ratio: f64) -> f64 {
    let over = env - threshold;
    if over <= 0.0 {
        1.0
    } else {
        // Smooth gain reduction that approaches 1/ratio asymptotically.
        1.0 / (1.0 + over * (ratio - 1.0))
    }
}

/// Micro onset ramp — direct-noise components (snare crack, hat attack
/// noise, clap bursts, rim click) used to start at FULL amplitude on
/// sample zero: a one-sample step of up to ~0.2, i.e. a literal click
/// stapled onto every hit — and since drum noise is deliberately L/R
/// decorrelated, the click differed per channel ("pops on either side").
/// 0.35 ms is far below transient-perception time, so the snap survives;
/// only the step disappears.
#[inline]
pub(super) fn onset_ramp(t: f64) -> f64 {
    (t / 0.00035).min(1.0)
}

/// Velocity → "aggression" mapping. Smoothstep curve: ghosts stay
/// clearly below normal, normal hits sit near the middle, loud hits ramp
/// up dramatically. This is the curve that makes a real drummer's
/// dynamics translate — soft hits feel round and contained, hard hits
/// feel attacked and crushed, normal hits in between.
///   v=0.25 → 0.16   (ghost)
///   v=0.50 → 0.50   (normal)
///   v=0.75 → 0.84   (accent)
///   v=1.00 → 1.00   (rim shot)
#[inline]
pub(super) fn vel_curve(v: f64) -> f64 {
    let n = v.clamp(0.0, 1.0);
    n * n * (3.0 - 2.0 * n)
}

/// Asymmetric tape-style soft clipper. Bends positive and negative half-
/// cycles through different parts of the curve — adds even-order harmonics
/// (warmth) on top of odd ones (drive). Applied at each drum's final
/// output stage; gives the kit the "channel-strip glue" of analog tape
/// without any state. Very gentle — meant to colour, not crush.
#[inline]
pub(super) fn tape_sat(x: f64) -> f64 {
    let asym = 0.04;
    let driven = (x + asym) * 0.85;
    let shaped = driven / (1.0 + driven.abs() * 0.6);
    let dc = (asym * 0.85) / (1.0 + (asym * 0.85).abs() * 0.6);
    (shaped - dc) * 1.15
}
