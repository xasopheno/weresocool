use super::dsp::*;
use super::hihat::HIHAT_MODES;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin};
use crate::voice::SampleInfo;
use weresocool_ast::CrashParams;

// ═══════════════════════════════════════════════════════════════════════
// CRASH — the same plate physics as the ride, played to explode.
//
// The defining feature is the SWELL. A crash does not start at full level:
// energy spreads across the plate over 5-20 ms, so the level rises into a
// peak and only then decays. Skipping that is what makes synthetic crashes
// sound like someone turned up a hi-hat.
//
// The second feature is that the tail gets DARKER, fast. High modes shed
// energy several times quicker than low ones (already in `HIHAT_MODES`'s
// per-mode decay multipliers), and on top of that the whole cymbal runs
// through a lowpass whose cutoff falls from `lp_sweep.0` to `lp_sweep.1`.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CrashPreset {
    // Macro centers.
    pub attack: f64,
    pub metal: f64,
    pub length: f64,
    // Formula coefficients.
    /// decay_rate = k.0 + (1 − length) × k.1 — per second.
    pub decay_k: (f64, f64),
    pub shimmer_k: (f64, f64),    // on metal
    pub brightness_k: (f64, f64), // on metal
    /// Swell rise time (s) = k.0 + (1 − attack) × k.1 — more attack, less swell.
    pub swell_k: (f64, f64),
    pub wash_k: (f64, f64), // on metal
    // Direct param defaults.
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    pub base_pitch: f64,
    pub pitch_track: f64,
    pub mode_freq_scale: f64,
    pub mode_amp_tilt: f64,
    pub coupling: f64,
    /// Wash noise bands: (center Hz, Q, gain, decay multiplier) × 2.
    pub wash_lo: (f64, f64, f64, f64),
    pub wash_hi: (f64, f64, f64, f64),
    pub hp_cutoff: f64,
    /// (modes, wash) blend.
    pub mix: (f64, f64),
    /// Whole-cymbal lowpass sweep (onset Hz → tail Hz) — the tail darkening.
    pub lp_sweep: (f64, f64),
    pub gain_trim: f64,
}

pub(super) const CRASH_WSC: CrashPreset = CrashPreset {
    attack: 0.5,
    metal: 0.5,
    length: 0.5,
    decay_k: (0.90, 1.70),
    shimmer_k: (0.85, 0.30),
    brightness_k: (0.55, 0.65),
    swell_k: (0.0015, 0.0070),
    wash_k: (0.55, 0.30),
    velocity_tilt: 0.5,
    base_pitch: 300.0,
    pitch_track: 0.30,
    mode_freq_scale: 0.44,
    mode_amp_tilt: 1.25,
    coupling: 0.14,
    wash_lo: (4000.0, 2.2, 1.50, 0.75),
    wash_hi: (9500.0, 2.0, 1.20, 1.90),
    hp_cutoff: 700.0,
    mix: (0.42, 0.58),
    lp_sweep: (16000.0, 3200.0),
    gain_trim: 1.0,
};

/// 909: the bright machine crash — fast, sizzly, air-forward.
const CRASH_909: CrashPreset = CrashPreset {
    metal: 0.7,
    decay_k: (1.30, 2.00),
    brightness_k: (0.70, 0.60),
    swell_k: (0.002, 0.008),
    wash_k: (0.65, 0.30),
    mode_freq_scale: 0.52,
    mode_amp_tilt: 1.70,
    coupling: 0.10,
    wash_lo: (5000.0, 2.0, 1.65, 0.80),
    wash_hi: (11500.0, 1.9, 1.55, 1.70),
    mix: (0.34, 0.66),
    lp_sweep: (18000.0, 4200.0),
    gain_trim: 0.659,
    ..CRASH_WSC
};

/// acoustic: a big struck plate — slow bloom, dense beating, very long
/// dark-tilting tail. The cymbal in the room.
const CRASH_ACOUSTIC: CrashPreset = CrashPreset {
    attack: 0.35,
    length: 0.7,
    decay_k: (0.60, 1.20),
    shimmer_k: (0.82, 0.26),
    brightness_k: (0.48, 0.55),
    swell_k: (0.0035, 0.0130),
    wash_k: (0.48, 0.26),
    velocity_tilt: 0.7,
    base_pitch: 260.0,
    mode_freq_scale: 0.38,
    mode_amp_tilt: 1.05,
    coupling: 0.20,
    wash_lo: (3400.0, 2.4, 1.40, 0.66),
    wash_hi: (8000.0, 2.2, 0.95, 2.00),
    mix: (0.50, 0.50),
    lp_sweep: (15000.0, 2400.0),
    gain_trim: 1.262,
    ..CRASH_WSC
};

/// splash: small, fast, bright — a crash with the size taken out. Instant
/// hit, high plate, short tail.
const CRASH_SPLASH: CrashPreset = CrashPreset {
    attack: 0.85,
    metal: 0.7,
    length: 0.18,
    decay_k: (3.20, 3.60),
    brightness_k: (0.72, 0.60),
    swell_k: (0.001, 0.005),
    wash_k: (0.60, 0.28),
    base_pitch: 520.0,
    mode_freq_scale: 0.78,
    mode_amp_tilt: 1.55,
    coupling: 0.08,
    wash_lo: (6200.0, 2.4, 1.55, 0.85),
    wash_hi: (12500.0, 2.2, 1.35, 1.60),
    hp_cutoff: 1200.0,
    mix: (0.40, 0.60),
    lp_sweep: (18000.0, 5000.0),
    gain_trim: 1.135,
    ..CRASH_WSC
};

/// china: trashy and violently inharmonic — the mode bank stretched far off
/// the Bessel ratios, hard coupling, an abrupt attack and a rude tail.
const CRASH_CHINA: CrashPreset = CrashPreset {
    attack: 0.9,
    metal: 0.8,
    decay_k: (1.60, 2.20),
    shimmer_k: (1.15, 0.35),
    brightness_k: (0.85, 0.55),
    swell_k: (0.0005, 0.004),
    wash_k: (0.62, 0.28),
    base_pitch: 430.0,
    mode_freq_scale: 0.91,
    mode_amp_tilt: 2.10,
    coupling: 0.30,
    wash_lo: (5800.0, 1.8, 1.60, 0.90),
    wash_hi: (12000.0, 1.6, 1.55, 1.45),
    hp_cutoff: 1000.0,
    mix: (0.48, 0.52),
    lp_sweep: (18000.0, 5500.0),
    gain_trim: 0.758,
    ..CRASH_WSC
};

/// glass: a shimmering crystalline wash — tonal, high, very long, quiet noise.
const CRASH_GLASS: CrashPreset = CrashPreset {
    metal: 0.85,
    length: 0.9,
    decay_k: (0.35, 0.70),
    shimmer_k: (0.95, 0.30),
    brightness_k: (0.60, 0.55),
    swell_k: (0.0030, 0.0110),
    wash_k: (0.14, 0.12),
    base_pitch: 560.0,
    mode_freq_scale: 0.66,
    mode_amp_tilt: 1.30,
    coupling: 0.04,
    wash_lo: (7500.0, 4.5, 0.55, 0.85),
    wash_hi: (14000.0, 3.6, 0.40, 1.35),
    hp_cutoff: 1500.0,
    mix: (0.80, 0.20),
    lp_sweep: (18000.0, 7000.0),
    gain_trim: 0.942,
    ..CRASH_WSC
};

/// doom: a cavernous gong-crash — very low plate, enormous decay, dark.
const CRASH_DOOM: CrashPreset = CrashPreset {
    metal: 0.15,
    length: 0.95,
    decay_k: (0.28, 0.55),
    shimmer_k: (0.75, 0.20),
    brightness_k: (0.18, 0.30),
    swell_k: (0.0090, 0.0280),
    wash_k: (0.50, 0.26),
    base_pitch: 150.0,
    mode_freq_scale: 0.26,
    mode_amp_tilt: 0.40,
    coupling: 0.24,
    wash_lo: (1900.0, 2.6, 1.45, 0.58),
    wash_hi: (4400.0, 2.4, 0.55, 2.10),
    hp_cutoff: 320.0,
    mix: (0.52, 0.48),
    lp_sweep: (9000.0, 1200.0),
    gain_trim: 1.787,
    ..CRASH_WSC
};

/// crush: a distorted metallic blast — hard onset, saturated bands, chaotic.
const CRASH_CRUSH: CrashPreset = CrashPreset {
    attack: 0.95,
    metal: 0.8,
    decay_k: (1.50, 2.10),
    shimmer_k: (1.12, 0.35),
    brightness_k: (0.80, 0.60),
    swell_k: (0.0003, 0.003),
    wash_k: (0.75, 0.30),
    base_pitch: 380.0,
    mode_freq_scale: 0.72,
    mode_amp_tilt: 1.95,
    coupling: 0.38,
    wash_lo: (5400.0, 1.7, 1.80, 0.92),
    wash_hi: (11000.0, 1.6, 1.70, 1.40),
    mix: (0.38, 0.62),
    lp_sweep: (18000.0, 4800.0),
    gain_trim: 0.5,
    ..CRASH_WSC
};

/// air: a bowed swell — the longest possible rise, no impact whatsoever.
const CRASH_AIR: CrashPreset = CrashPreset {
    attack: 0.0,
    length: 0.85,
    decay_k: (0.45, 0.85),
    shimmer_k: (0.80, 0.24),
    brightness_k: (0.40, 0.45),
    swell_k: (0.060, 0.140),
    wash_k: (0.70, 0.28),
    velocity_tilt: 0.8,
    base_pitch: 290.0,
    mode_freq_scale: 0.42,
    mode_amp_tilt: 0.85,
    coupling: 0.11,
    wash_lo: (3800.0, 2.0, 1.60, 0.60),
    wash_hi: (8400.0, 1.9, 1.05, 1.45),
    mix: (0.28, 0.72),
    lp_sweep: (13000.0, 2600.0),
    gain_trim: 0.588,
    ..CRASH_WSC
};

/// snap: a gated crash — the explosion with the tail sliced off.
const CRASH_SNAP: CrashPreset = CrashPreset {
    attack: 1.0,
    length: 0.04,
    decay_k: (14.0, 12.0),
    brightness_k: (0.68, 0.55),
    swell_k: (0.0003, 0.002),
    wash_k: (0.62, 0.28),
    base_pitch: 400.0,
    mode_freq_scale: 0.62,
    mode_amp_tilt: 1.45,
    coupling: 0.06,
    wash_lo: (5200.0, 2.2, 1.55, 0.92),
    wash_hi: (11000.0, 2.0, 1.35, 1.30),
    mix: (0.40, 0.60),
    lp_sweep: (18000.0, 6000.0),
    gain_trim: 1.502,
    ..CRASH_WSC
};

pub fn crash_preset(name: Option<&str>) -> &'static CrashPreset {
    match name {
        Some("909") => &CRASH_909,
        Some("acoustic") => &CRASH_ACOUSTIC,
        Some("splash") => &CRASH_SPLASH,
        Some("china") => &CRASH_CHINA,
        Some("glass") => &CRASH_GLASS,
        Some("doom") => &CRASH_DOOM,
        Some("crush") => &CRASH_CRUSH,
        Some("air") => &CRASH_AIR,
        Some("snap") => &CRASH_SNAP,
        _ => &CRASH_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedCrash {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    pub base_freq: f64,
    pub decay_rate: f64,
    pub shimmer: f64,
    pub brightness: f64,
    pub swell: f64,
    pub wash: f64,
    pub velocity_tilt: f64,
    pub mode_amp: [f64; 22],
    pub internal: &'static CrashPreset,
}

pub fn resolve_crash(params: Option<&CrashParams>) -> ResolvedCrash {
    resolve_crash_at(params, &STILL)
}

/// As [`resolve_crash`], with this hit's moving macros.
pub fn resolve_crash_at(params: Option<&CrashParams>, off: &[f64; 8]) -> ResolvedCrash {
    let pre = crash_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let metal = m(off, args, live, "metal", params.and_then(|x| x.metal), pre.metal);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    let mut mode_amp = [0.0; 22];
    for (i, (_, base_amp, _)) in HIHAT_MODES.iter().enumerate() {
        mode_amp[i] = base_amp * pre.mode_amp_tilt.powf(i as f64 / 21.0);
    }
    ResolvedCrash {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        base_freq: 0.0, // filled in per note by the engine
        decay_rate: p(params.and_then(|x| x.decay_rate), reach(length, pre.length, pre.decay_k.0 + (1.0 - pre.length) * pre.decay_k.1, (30.0, 0.2), true)),
        shimmer: p(params.and_then(|x| x.shimmer), reach(metal, pre.metal, pre.shimmer_k.0 + pre.metal * pre.shimmer_k.1, (0.5, 1.8), false)),
        brightness: p(params.and_then(|x| x.brightness), reach(metal, pre.metal, pre.brightness_k.0 + pre.metal * pre.brightness_k.1, (0.05, 2.0), false)),
        swell: p(params.and_then(|x| x.swell), reach(attack, pre.attack, pre.swell_k.0 + (1.0 - pre.attack) * pre.swell_k.1, (0.3, 0.0001), true)),
        wash: p(params.and_then(|x| x.wash), reach(metal, pre.metal, pre.wash_k.0 + pre.metal * pre.wash_k.1, (0.0, 1.3), false)),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        mode_amp,
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// CRASH — the same plate, played to explode.
//
// The defining feature is the SWELL. A crash does not begin at full
// level: the strike injects energy at one point and it spreads
// across the plate over 5-20 ms, so the level RISES into a peak and
// only then decays. Skip that and the result reads as "someone
// turned up a hi-hat," no matter how long the tail is.
//
// The second feature is that the tail darkens fast. Per-mode decay
// multipliers already shed the high modes first; on top of that the
// whole cymbal runs through a lowpass whose cutoff falls from
// `lp_sweep.0` to `lp_sweep.1` as it rings out.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_crash(params: &Option<CrashParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    let t = info.sample_index as f64 / info.sample_rate;

    let note_freq = if info.frequency > 20.0 { info.frequency } else { DRUM_REF_FREQ };
    if state.resolved_crash.is_none() {
        let mut rc = resolve_crash_at(params.as_ref(), &state.macro_mod);
        let pre = rc.internal;
        rc.base_freq =
            drum_register(pre.base_pitch, rc.tune, note_freq, pre.pitch_track);
        let track = rc.base_freq / pre.base_pitch;
        state.crash_bp_low.bandpass(info.sample_rate, pre.wash_lo.0 * track, pre.wash_lo.1);
        state.crash_bp_high.bandpass(info.sample_rate, pre.wash_hi.0 * track, pre.wash_hi.1);
        state.crash_coupling_z = 0.0;
        state.onset = rc.onset;
        state.resolved_crash = Some(rc);
    }
    let rc = state.resolved_crash.unwrap();
    let pre = rc.internal;
    let f_base = rc.base_freq * rc.shimmer;
    let decay_rate = rc.decay_rate;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let brightness_vel = rc.brightness * (0.55 + 0.85 * aggression * rc.velocity_tilt);
    // Hitting a cymbal harder does not just raise its level — it
    // drives more energy into the high modes and shortens the swell.
    let swell = (rc.swell * (1.35 - 0.65 * aggression)).max(0.0002);

    // ─── Swell × decay ───────────────────────────────────────────
    let swell_env = 1.0 - fast_exp(-t / swell);
    let decay_env = fast_exp(-t * decay_rate);

    // ─── Plate modes ─────────────────────────────────────────────
    let coupling_drive = state.crash_coupling_z * pre.coupling;
    let nyquist = info.sample_rate * 0.5;
    state.sync_modes(MODE_KIND_CRASH, 0xC2A5_0000, pre.mode_freq_scale, decay_rate, info.sample_rate, info.sample_index, &rc.mode_amp);
    let w = TAU * f_base * t;
    let mut shimmer_low = 0.0;
    let mut shimmer_high = 0.0;
    for i in 0..state.mode_active {
        let k = state.mode_k[i];
        let mode_freq = f_base * k;
        let rolloff = ((nyquist * 0.92 - mode_freq) / (nyquist * 0.08)).clamp(0.0, 1.0);
        if rolloff <= 0.0 {
            continue;
        }
        let phase = w * k + coupling_drive + state.mode_j[i];
        let voice = fast_sin(phase) * rc.mode_amp[i] * state.mode_env[i] * rolloff;
        if i >= 8 { shimmer_high += voice } else { shimmer_low += voice }
    }
    let shimmer = shimmer_low + shimmer_high * brightness_vel;
    state.crash_coupling_z = shimmer;

    let plate =
        state.crash_hp.process_hp(shimmer, info.sample_rate, pre.hp_cutoff, 0.7);

    // ─── Wash ────────────────────────────────────────────────────
    let white = fast_noise(
        state.haas_index(info.sample_index),
        state.noise_seed(0xC2A5_A11),
    );
    let wash_lo = state.crash_bp_low.process(white)
        * fast_exp(-t * decay_rate * pre.wash_lo.3)
        * pre.wash_lo.2;
    let wash_hi = state.crash_bp_high.process(white)
        * fast_exp(-t * decay_rate * pre.wash_hi.3)
        * pre.wash_hi.2;
    let wash = (wash_lo + wash_hi) * rc.wash;

    let mixed = (plate * pre.mix.0 + wash * pre.mix.1) * swell_env * onset_ramp(t);

    // ─── Tail darkening ──────────────────────────────────────────
    // Cutoff falls with the decay envelope, so the cymbal loses its
    // top long before it loses its level — exactly how a real plate
    // sheds energy.
    let cutoff = pre.lp_sweep.1 + (pre.lp_sweep.0 - pre.lp_sweep.1) * decay_env;
    let shaped = state.crash_lp.process_lp(mixed, info.sample_rate, cutoff, 0.7);

    tape_sat(shaped) * info.gain * CRASH_GAIN * pre.gain_trim
}
