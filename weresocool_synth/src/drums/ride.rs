use super::dsp::*;
use super::hihat::HIHAT_MODES;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin};
use crate::voice::SampleInfo;
use weresocool_ast::RideParams;

// ═══════════════════════════════════════════════════════════════════════
// RIDE — a large plate played with the tip of a stick.
//
// What identifies a ride is not the wash, it's the ARTICULATION: a clear,
// repeatable, pitched *ping* on every hit, sitting on a bed of wash that
// accumulates over a phrase. Get the ping wrong and it reads as an open
// hi-hat no matter how long the tail is.
//
// Three layers:
//   1. Ping   — a high-Q bandpass rung by a sub-ms noise burst (~2.5-3.5 kHz)
//   2. Bell   — four low inharmonic partials that ring far longer than the
//               plate modes; the sustained "gong" you hear under a ride
//   3. Modes + wash — the shared 22-mode Bessel plate bank run at a much
//               lower `mode_freq_scale` (bigger cymbal) and much slower
//               decay, plus two noise bands whose level BUILDS over the
//               first ~40 ms instead of starting full.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RidePreset {
    // Macro centers.
    pub attack: f64,
    pub metal: f64,
    pub length: f64,
    // Formula coefficients.
    /// decay_rate = k.0 + (1 − length) × k.1 — per second.
    pub decay_k: (f64, f64),
    pub shimmer_k: (f64, f64),       // on metal
    pub brightness_k: (f64, f64),    // on metal
    pub attack_amount_k: (f64, f64), // on attack — the ping
    pub wash_k: (f64, f64),          // on metal
    // Direct param defaults.
    pub bell_amount: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Register anchor: `f_base = base_pitch · tune · (note/60)^pitch_track`.
    /// Cymbals are unpitched, so `pitch_track` is small — `Fm` colours the
    /// plate rather than transposing it, and a bass-register header never
    /// drags the cymbal into the mud.
    pub base_pitch: f64,
    pub pitch_track: f64,
    /// Plate "size": multiplies all 22 mode ratios (<1 = bigger/lower).
    pub mode_freq_scale: f64,
    /// Spectral tilt across the mode bank: amp ×= tilt^(i/21).
    pub mode_amp_tilt: f64,
    /// Nonlinear modal coupling drive — large plates couple harder.
    pub coupling: f64,
    /// Bell partials: inharmonic ratios on f_base, amplitudes, and the
    /// decay multiplier applied to the whole group (<1 = rings longest).
    pub bell_ratios: [f64; 4],
    pub bell_amps: [f64; 4],
    pub bell_decay: f64,
    /// Stick ping: bandpass (Hz, Q), ring make-up gain, decay tau (s).
    pub ping_bp: (f64, f64),
    pub ping_gain: f64,
    pub ping_tau: f64,
    /// Wash noise bands: (center Hz, Q, gain, decay multiplier) × 2.
    pub wash_lo: (f64, f64, f64, f64),
    pub wash_hi: (f64, f64, f64, f64),
    /// Time constant (s) over which the wash builds to full level.
    pub wash_build: f64,
    /// Highpass keeping the plate out of the kick band (Hz).
    pub hp_cutoff: f64,
    /// (modes, wash) blend.
    pub mix: (f64, f64),
    pub gain_trim: f64,
}

pub(super) const RIDE_WSC: RidePreset = RidePreset {
    attack: 0.5,
    metal: 0.5,
    length: 0.5,
    decay_k: (0.85, 1.55),
    shimmer_k: (0.90, 0.30),
    brightness_k: (0.45, 0.60),
    attack_amount_k: (0.30, 0.55),
    wash_k: (0.30, 0.25),
    bell_amount: 0.35,
    velocity_tilt: 0.55,
    base_pitch: 340.0,
    pitch_track: 0.30,
    mode_freq_scale: 0.55,
    mode_amp_tilt: 1.0,
    coupling: 0.10,
    bell_ratios: [1.0, 1.47, 2.09, 2.83],
    bell_amps: [0.55, 0.34, 0.20, 0.12],
    bell_decay: 0.55,
    ping_bp: (2900.0, 9.0),
    ping_gain: 25.0,
    ping_tau: 0.012,
    wash_lo: (4200.0, 3.0, 1.30, 0.80),
    wash_hi: (9000.0, 2.6, 0.85, 1.70),
    wash_build: 0.030,
    hp_cutoff: 900.0,
    mix: (0.55, 0.45),
    gain_trim: 1.0,
};

/// 909: the bright machine ride — sizzly, air-forward, shorter.
const RIDE_909: RidePreset = RidePreset {
    metal: 0.7,
    decay_k: (1.30, 1.90),
    shimmer_k: (0.95, 0.35),
    brightness_k: (0.65, 0.60),
    attack_amount_k: (0.35, 0.55),
    wash_k: (0.42, 0.30),
    bell_amount: 0.22,
    mode_freq_scale: 0.62,
    mode_amp_tilt: 1.55,
    coupling: 0.08,
    ping_bp: (3400.0, 8.0),
    ping_gain: 27.0,
    ping_tau: 0.008,
    wash_lo: (5200.0, 2.8, 1.55, 0.85),
    wash_hi: (11000.0, 2.4, 1.30, 1.55),
    wash_build: 0.018,
    mix: (0.42, 0.58),
    gain_trim: 0.502,
    ..RIDE_WSC
};

/// acoustic: the jazz ride — a very defined ping over a complex, slowly
/// blooming wash. Strong coupling, dense beating, long bell.
const RIDE_ACOUSTIC: RidePreset = RidePreset {
    attack: 0.7,
    decay_k: (0.62, 1.20),
    shimmer_k: (0.88, 0.28),
    brightness_k: (0.42, 0.55),
    attack_amount_k: (0.45, 0.60),
    wash_k: (0.24, 0.22),
    bell_amount: 0.40,
    velocity_tilt: 0.75,
    base_pitch: 310.0,
    mode_freq_scale: 0.50,
    mode_amp_tilt: 0.90,
    coupling: 0.15,
    bell_ratios: [1.0, 1.51, 2.17, 2.94],
    bell_amps: [0.60, 0.38, 0.24, 0.15],
    bell_decay: 0.45,
    ping_bp: (2600.0, 12.0),
    ping_gain: 28.0,
    ping_tau: 0.016,
    wash_lo: (3600.0, 3.2, 1.20, 0.72),
    wash_hi: (8200.0, 2.8, 0.70, 1.80),
    wash_build: 0.045,
    mix: (0.62, 0.38),
    gain_trim: 1.015,
    ..RIDE_WSC
};

/// bell: played on the bell of the cymbal — the partials dominate, the
/// wash recedes, and the whole thing is unmistakably pitched.
const RIDE_BELL: RidePreset = RidePreset {
    attack: 0.8,
    decay_k: (0.60, 1.00),
    brightness_k: (0.35, 0.45),
    attack_amount_k: (0.50, 0.60),
    wash_k: (0.10, 0.12),
    bell_amount: 1.0,
    base_pitch: 420.0,
    mode_freq_scale: 0.60,
    mode_amp_tilt: 0.70,
    coupling: 0.07,
    bell_ratios: [1.0, 1.50, 2.24, 3.05],
    bell_amps: [0.85, 0.50, 0.30, 0.18],
    bell_decay: 0.30,
    ping_bp: (3100.0, 14.0),
    ping_gain: 26.0,
    ping_tau: 0.014,
    wash_lo: (4000.0, 3.5, 0.70, 0.85),
    wash_hi: (8500.0, 3.0, 0.35, 1.70),
    wash_build: 0.040,
    mix: (0.78, 0.22),
    gain_trim: 0.303,
    ..RIDE_WSC
};

/// dark: a low, dry, washy ride — soft ping, dark plate, no top sizzle.
const RIDE_DARK: RidePreset = RidePreset {
    metal: 0.25,
    decay_k: (0.75, 1.30),
    shimmer_k: (0.82, 0.24),
    brightness_k: (0.22, 0.35),
    attack_amount_k: (0.20, 0.40),
    wash_k: (0.34, 0.24),
    bell_amount: 0.28,
    base_pitch: 265.0,
    mode_freq_scale: 0.46,
    mode_amp_tilt: 0.45,
    coupling: 0.13,
    bell_decay: 0.50,
    ping_bp: (1900.0, 8.0),
    ping_gain: 21.0,
    ping_tau: 0.014,
    wash_lo: (2900.0, 3.2, 1.30, 0.75),
    wash_hi: (6200.0, 3.0, 0.55, 1.85),
    wash_build: 0.038,
    hp_cutoff: 700.0,
    mix: (0.58, 0.42),
    gain_trim: 1.435,
    ..RIDE_WSC
};

/// glass: a pure crystalline bell-ride — near-tonal partials, very high Q,
/// enormous ring, noise all but gone.
const RIDE_GLASS: RidePreset = RidePreset {
    metal: 0.85,
    length: 0.85,
    decay_k: (0.70, 1.10),
    shimmer_k: (0.98, 0.30),
    brightness_k: (0.55, 0.55),
    attack_amount_k: (0.30, 0.45),
    wash_k: (0.05, 0.08),
    bell_amount: 0.85,
    base_pitch: 520.0,
    mode_freq_scale: 0.72,
    mode_amp_tilt: 1.20,
    coupling: 0.03,
    bell_ratios: [1.0, 2.00, 2.99, 4.01],
    bell_amps: [0.80, 0.46, 0.28, 0.16],
    bell_decay: 0.22,
    ping_bp: (4200.0, 18.0),
    ping_gain: 23.0,
    ping_tau: 0.010,
    wash_lo: (7000.0, 5.0, 0.45, 0.90),
    wash_hi: (13000.0, 4.0, 0.30, 1.40),
    wash_build: 0.025,
    hp_cutoff: 1400.0,
    mix: (0.85, 0.15),
    gain_trim: 0.25,
    ..RIDE_WSC
};

/// doom: a vast dark plate — very low, very long, almost no articulation.
const RIDE_DOOM: RidePreset = RidePreset {
    metal: 0.15,
    length: 0.9,
    decay_k: (0.55, 0.90),
    shimmer_k: (0.78, 0.20),
    brightness_k: (0.15, 0.28),
    attack_amount_k: (0.12, 0.28),
    wash_k: (0.40, 0.26),
    bell_amount: 0.42,
    base_pitch: 180.0,
    mode_freq_scale: 0.34,
    mode_amp_tilt: 0.35,
    coupling: 0.18,
    bell_decay: 0.35,
    ping_bp: (1300.0, 7.0),
    ping_gain: 18.0,
    ping_tau: 0.018,
    wash_lo: (2000.0, 3.4, 1.35, 0.65),
    wash_hi: (4600.0, 3.2, 0.45, 1.90),
    wash_build: 0.055,
    hp_cutoff: 450.0,
    mix: (0.60, 0.40),
    gain_trim: 1.425,
    ..RIDE_WSC
};

/// crush: a trashy, distorted, heavily-coupled plate — chaotic and
/// dissonant, closer to sheet metal than a cymbal.
const RIDE_CRUSH: RidePreset = RidePreset {
    attack: 0.7,
    decay_k: (2.2, 2.8),
    shimmer_k: (1.10, 0.35),
    brightness_k: (0.70, 0.60),
    attack_amount_k: (0.45, 0.60),
    wash_k: (0.50, 0.30),
    bell_amount: 0.18,
    base_pitch: 395.0,
    mode_freq_scale: 0.67,
    mode_amp_tilt: 1.70,
    coupling: 0.34,
    bell_ratios: [1.0, 1.63, 2.41, 3.37],
    bell_amps: [0.40, 0.34, 0.26, 0.20],
    bell_decay: 0.75,
    ping_bp: (3800.0, 5.0),
    ping_gain: 29.0,
    ping_tau: 0.007,
    wash_lo: (5600.0, 2.2, 1.70, 0.90),
    wash_hi: (11500.0, 2.0, 1.45, 1.35),
    wash_build: 0.012,
    mix: (0.45, 0.55),
    gain_trim: 0.505,
    ..RIDE_WSC
};

/// air: a bowed/brushed cymbal — pure wash, no stick contact at all.
const RIDE_AIR: RidePreset = RidePreset {
    attack: 0.05,
    length: 0.8,
    decay_k: (0.90, 1.30),
    shimmer_k: (0.85, 0.25),
    brightness_k: (0.35, 0.45),
    attack_amount_k: (0.00, 0.08),
    wash_k: (0.55, 0.30),
    bell_amount: 0.30,
    velocity_tilt: 0.8,
    base_pitch: 300.0,
    mode_freq_scale: 0.50,
    mode_amp_tilt: 0.80,
    coupling: 0.09,
    bell_decay: 0.42,
    ping_bp: (2400.0, 6.0),
    ping_gain: 10.0,
    ping_tau: 0.030,
    wash_lo: (3800.0, 2.4, 1.60, 0.62),
    wash_hi: (8000.0, 2.2, 0.95, 1.35),
    wash_build: 0.110,
    mix: (0.35, 0.65),
    gain_trim: 0.39,
    ..RIDE_WSC
};

/// snap: a choked ride — all ping, tail gated off. The stab, not the ring.
const RIDE_SNAP: RidePreset = RidePreset {
    attack: 0.9,
    length: 0.05,
    decay_k: (16.0, 14.0),
    brightness_k: (0.55, 0.55),
    attack_amount_k: (0.60, 0.55),
    wash_k: (0.22, 0.18),
    bell_amount: 0.12,
    base_pitch: 380.0,
    mode_freq_scale: 0.62,
    mode_amp_tilt: 1.20,
    coupling: 0.05,
    bell_decay: 1.6,
    ping_bp: (3200.0, 10.0),
    ping_gain: 28.0,
    ping_tau: 0.005,
    wash_lo: (5000.0, 3.0, 1.30, 0.90),
    wash_hi: (10500.0, 2.6, 1.00, 1.30),
    wash_build: 0.004,
    mix: (0.50, 0.50),
    gain_trim: 0.794,
    ..RIDE_WSC
};

pub fn ride_preset(name: Option<&str>) -> &'static RidePreset {
    match name {
        Some("909") => &RIDE_909,
        Some("acoustic") => &RIDE_ACOUSTIC,
        Some("bell") => &RIDE_BELL,
        Some("dark") => &RIDE_DARK,
        Some("glass") => &RIDE_GLASS,
        Some("doom") => &RIDE_DOOM,
        Some("crush") => &RIDE_CRUSH,
        Some("air") => &RIDE_AIR,
        Some("snap") => &RIDE_SNAP,
        _ => &RIDE_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedRide {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    pub base_freq: f64,
    pub decay_rate: f64,
    pub shimmer: f64,
    pub brightness: f64,
    pub attack_amount: f64,
    pub bell_amount: f64,
    pub wash: f64,
    pub velocity_tilt: f64,
    /// Per-mode amplitudes with the preset's spectral tilt baked in.
    pub mode_amp: [f64; 22],
    pub internal: &'static RidePreset,
}

pub fn resolve_ride(params: Option<&RideParams>) -> ResolvedRide {
    resolve_ride_at(params, &STILL)
}

/// As [`resolve_ride`], with this hit's moving macros.
pub fn resolve_ride_at(params: Option<&RideParams>, off: &[f64; 8]) -> ResolvedRide {
    let pre = ride_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let metal = m(off, args, live, "metal", params.and_then(|x| x.metal), pre.metal);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    let mut mode_amp = [0.0; 22];
    for (i, (_, base_amp, _)) in HIHAT_MODES.iter().enumerate() {
        mode_amp[i] = base_amp * pre.mode_amp_tilt.powf(i as f64 / 21.0);
    }
    ResolvedRide {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        base_freq: 0.0, // filled in per note by the engine
        decay_rate: p(params.and_then(|x| x.decay_rate), reach(length, pre.length, pre.decay_k.0 + (1.0 - pre.length) * pre.decay_k.1, (40.0, 0.3), true)),
        shimmer: p(params.and_then(|x| x.shimmer), reach(metal, pre.metal, pre.shimmer_k.0 + pre.metal * pre.shimmer_k.1, (0.5, 1.8), false)),
        brightness: p(params.and_then(|x| x.brightness), reach(metal, pre.metal, pre.brightness_k.0 + pre.metal * pre.brightness_k.1, (0.05, 2.0), false)),
        attack_amount: p(params.and_then(|x| x.attack_amount), reach(attack, pre.attack, pre.attack_amount_k.0 + pre.attack * pre.attack_amount_k.1, (0.0, 2.0), false)),
        bell_amount: p(params.and_then(|x| x.bell_amount), pre.bell_amount),
        wash: p(params.and_then(|x| x.wash), reach(metal, pre.metal, pre.wash_k.0 + pre.metal * pre.wash_k.1, (0.0, 1.3), false)),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        mode_amp,
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// RIDE — articulation first, wash second.
//
// A ride is identified by its PING: a clear, repeatable, pitched
// stroke that survives inside a dense mix. The wash is what the
// pattern accumulates into over a phrase, not what a single hit
// sounds like. So the ping is synthesized explicitly (a decaying
// sine at the strike frequency, plus a bandpass rung by a sub-
// millisecond noise burst for the chaotic stick contact), the bell
// partials sustain underneath it, and the noise wash BUILDS from
// nothing over `wash_build` rather than starting at full level.
//
// The 22-mode Bessel plate bank is shared with the hi-hat, run at a
// much lower `mode_freq_scale` (a bigger cymbal) and a far slower
// decay, with heavier nonlinear coupling — large plates are more
// nonlinear, which is where the shimmer and beating come from.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_ride(params: &Option<RideParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    let t = info.sample_index as f64 / info.sample_rate;

    let note_freq = if info.frequency > 20.0 { info.frequency } else { DRUM_REF_FREQ };
    if state.resolved_ride.is_none() {
        let mut rr = resolve_ride_at(params.as_ref(), &state.macro_mod);
        let pre = rr.internal;
        rr.base_freq =
            drum_register(pre.base_pitch, rr.tune, note_freq, pre.pitch_track);
        let track = rr.base_freq / pre.base_pitch;
        state.ride_bp_low.bandpass(info.sample_rate, pre.wash_lo.0 * track, pre.wash_lo.1);
        state.ride_bp_high.bandpass(info.sample_rate, pre.wash_hi.0 * track, pre.wash_hi.1);
        state.ride_ping_bp.bandpass(info.sample_rate, pre.ping_bp.0 * track, pre.ping_bp.1);
        state.ride_coupling_z = 0.0;
        state.onset = rr.onset;
        state.resolved_ride = Some(rr);
    }
    let rr = state.resolved_ride.unwrap();
    let pre = rr.internal;
    let f_base = rr.base_freq * rr.shimmer;
    let decay_rate = rr.decay_rate;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let brightness_vel = rr.brightness * (0.55 + 0.85 * aggression * rr.velocity_tilt);
    // A ride's dynamic range lives almost entirely in the ping. Soft
    // strokes are nearly pure wash; hard strokes are all articulation.
    let ping_vel = 0.20 + 1.35 * aggression;
    let bell_vel = 0.45 + 0.90 * aggression;

    // ─── Plate modes ─────────────────────────────────────────────
    let coupling_drive = state.ride_coupling_z * pre.coupling;
    let nyquist = info.sample_rate * 0.5;
    state.sync_modes(MODE_KIND_RIDE, 0x21DE_0000, pre.mode_freq_scale, decay_rate, info.sample_rate, info.sample_index, &rr.mode_amp);
    let w = TAU * f_base * t;
    let mut shimmer_low = 0.0;
    let mut shimmer_high = 0.0;
    for i in 0..state.mode_active {
        let k = state.mode_k[i];
        let mode_freq = f_base * k;
        // Fade modes out as they approach Nyquist instead of cutting
        // them: `mode_freq` moves with `tune`/`Fm`, and a hard cull
        // makes a mode appear or vanish on a step.
        let rolloff = ((nyquist * 0.92 - mode_freq) / (nyquist * 0.08)).clamp(0.0, 1.0);
        if rolloff <= 0.0 {
            continue;
        }
        let phase = w * k + coupling_drive + state.mode_j[i];
        let voice = fast_sin(phase) * rr.mode_amp[i] * state.mode_env[i] * rolloff;
        if i >= 8 { shimmer_high += voice } else { shimmer_low += voice }
    }
    let shimmer = shimmer_low + shimmer_high * brightness_vel;
    state.ride_coupling_z = shimmer;

    // ─── Bell partials ───────────────────────────────────────────
    // Low, inharmonic, and much longer-lived than the plate modes.
    // This is the sustained tone you hear under a ride pattern — the
    // thing that makes repeated hits sound like one instrument
    // ringing rather than a series of separate noises.
    let mut bell = 0.0;
    for i in 0..4 {
        let id = 0xBE11_0000 ^ (i as u64).wrapping_mul(0x9E37);
        let bf = f_base * pre.bell_ratios[i] * state.freq_jitter(id);
        if bf >= nyquist * 0.9 {
            continue;
        }
        let env = fast_exp(-t * decay_rate * pre.bell_decay * (1.0 + i as f64 * 0.35));
        bell += fast_sin(TAU * bf * t + state.phase_jitter(id)) * pre.bell_amps[i] * env;
    }
    bell *= rr.bell_amount * bell_vel;

    let plate = state.ride_hp.process_hp(
        shimmer + bell,
        info.sample_rate,
        pre.hp_cutoff,
        0.7,
    );

    // ─── Wash — two bands, building, then decaying ────────────────
    let white = fast_noise(
        state.haas_index(info.sample_index),
        state.noise_seed(0x21DE_A11),
    );
    let build = 1.0 - fast_exp(-t / pre.wash_build);
    let wash_lo = state.ride_bp_low.process(white)
        * fast_exp(-t * decay_rate * pre.wash_lo.3)
        * pre.wash_lo.2;
    let wash_hi = state.ride_bp_high.process(white)
        * fast_exp(-t * decay_rate * pre.wash_hi.3)
        * pre.wash_hi.2;
    let wash = (wash_lo + wash_hi) * build * rr.wash * onset_ramp(t);

    // ─── Stick ping ──────────────────────────────────────────────
    // Two parts. The sine carries the PITCH of the stroke (a filter
    // ring at a usable Q dies in about a millisecond — far too fast
    // to read as pitched), and the bandpass rung by a short noise
    // burst carries the chaotic contact grit on top of it.
    let ping_freq = (pre.ping_bp.0 * (rr.base_freq / pre.base_pitch))
        .clamp(300.0, nyquist * 0.8);
    let ping_env = fast_exp(-t / pre.ping_tau);
    let ping_tone =
        fast_sin(TAU * ping_freq * t + state.phase_jitter(0x21DE_9146)) * ping_env;
    let ping_excite = if info.sample_index < 6 {
        fast_noise(
            state.haas_index(info.sample_index),
            (state.note_counter as u64).wrapping_mul(0x21DE_F00D_0001),
        ) * 1.2
    } else {
        0.0
    };
    let ping_grit = state.ride_ping_bp.process(ping_excite) * pre.ping_gain;
    let ping = (ping_tone * 0.75 + ping_grit * 0.55)
        * rr.attack_amount
        * ping_vel
        * onset_ramp(t);

    let tone = plate * pre.mix.0 + wash * pre.mix.1 + ping;

    tape_sat(tone) * info.gain * RIDE_GAIN * pre.gain_trim
}
