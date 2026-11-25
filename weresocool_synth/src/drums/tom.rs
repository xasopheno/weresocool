use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin};
use crate::voice::SampleInfo;
use weresocool_ast::TomParams;

// ═══════════════════════════════════════════════════════════════════════
// TOM — a struck membrane with no wires.
//
// The tom is the kick's tonal cousin: same waveguide + mode + shell
// architecture, but the pitch bend is a *musical* interval (~a whole tone,
// not two octaves), the decay is long, and there is no wire noise to hide
// behind. That leaves the mode tuning exposed, which is why the ratios
// here are the real circular-membrane values rather than anything rounder.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TomPreset {
    // Macro centers.
    pub attack: f64,
    pub body: f64,
    pub tone: f64,
    pub length: f64,
    // Formula coefficients: value = k.0 + k.1 × macro.
    pub amp_decay_k: (f64, f64),     // on length
    pub saturation_k: (f64, f64),    // on body
    pub shell_k: (f64, f64),         // on body
    pub attack_amount_k: (f64, f64), // on attack
    // Direct param defaults.
    pub pitch_decay: f64,
    pub pitch_range: f64,
    pub ks_mix: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Where this drum sits at the canonical `f: 60` drum header, in Hz.
    /// `f_base = base_pitch · tune · (note/60)^pitch_track`. Toms are
    /// genuinely pitched instruments, so `pitch_track` is 1.0 across the
    /// family — `Tom | Fm 2` is an honest octave, and a three-tom kit is
    /// `Tom | Fm 2/3`, `Tom`, `Tom | Fm 3/2`.
    pub base_pitch: f64,
    pub pitch_track: f64,
    /// Membrane mode ratios, amplitudes, and decay multipliers. Ratios are
    /// the first circular-membrane Bessel zeros, pulled slightly toward
    /// harmonic by the shell coupling of a real tuned drum.
    pub mode_ratios: [f64; 4],
    pub mode_amps: [f64; 4],
    pub mode_decays: [f64; 4],
    /// Additive-mode level under the KS waveguide body.
    pub sine_level: f64,
    /// Body lowpass sweep, multiples of f_base: (transient hi, settled lo).
    pub cutoff_mult: (f64, f64),
    pub body_q: f64,
    /// Stick/mallet click bandpass (Hz, Q) and ring make-up gain.
    pub click_bp: (f64, f64),
    pub click_gain: f64,
    /// Broadband stick-contact noise level, mixed alongside the resonator
    /// ring. A bandpass at a usable Q rings for well under a millisecond,
    /// which is too narrow to read as a stick on a drum this low — the real
    /// sound of wood on a head is broadband. This is also the only part of
    /// the tom that is stereo-decorrelated: body centred, contact wide.
    pub stick_gain: f64,
    /// Wooden shell resonance: ratio above f_base, and Q.
    pub shell_ratio: f64,
    pub shell_q: f64,
    pub comp: Comp,
    pub drive_out: f64,
    pub gain_trim: f64,
}

pub(super) const TOM_WSC: TomPreset = TomPreset {
    attack: 0.5,
    body: 0.5,
    tone: 0.5,
    length: 0.5,
    amp_decay_k: (0.30, 0.65),
    saturation_k: (0.22, 0.30),
    shell_k: (0.28, 0.20),
    attack_amount_k: (0.25, 0.45),
    pitch_decay: 0.100,
    pitch_range: 1.22,
    ks_mix: 0.60,
    velocity_tilt: 0.6,
    base_pitch: 110.0,
    pitch_track: 1.0,
    mode_ratios: [1.0, 1.58, 2.14, 2.65],
    mode_amps: [1.0, 0.42, 0.20, 0.10],
    mode_decays: [1.0, 1.7, 2.6, 3.6],
    sine_level: 0.75,
    cutoff_mult: (7.0, 2.0),
    body_q: 1.1,
    click_bp: (2200.0, 5.0),
    click_gain: 26.0,
    stick_gain: 0.34,
    shell_ratio: 2.55,
    shell_q: 6.0,
    comp: Comp { threshold: 0.30, ratio: 3.5, dry: 0.62, wet: 0.75, attack_s: 0.0012, release_s: 0.110 },
    drive_out: 1.0,
    gain_trim: 1.0,
};

/// 808: the long tuned sine boom — nearly pure fundamental, slow settle,
/// almost no stick. The synthetic tom, not a drum.
const TOM_808: TomPreset = TomPreset {
    amp_decay_k: (0.55, 1.10),
    saturation_k: (0.14, 0.20),
    shell_k: (0.06, 0.08),
    attack_amount_k: (0.04, 0.16),
    pitch_decay: 0.140,
    pitch_range: 1.35,
    ks_mix: 0.20,
    base_pitch: 100.0,
    mode_amps: [1.0, 0.16, 0.05, 0.02],
    sine_level: 1.0,
    cutoff_mult: (4.0, 1.4),
    click_bp: (1500.0, 4.0),
    click_gain: 10.0,
    stick_gain: 0.10,
    shell_ratio: 2.20,
    comp: Comp { threshold: 0.32, ratio: 3.0, dry: 0.70, wet: 0.60, attack_s: 0.0014, release_s: 0.140 },
    gain_trim: 0.742,
    ..TOM_WSC
};

/// 909: punchy synthetic tom — hard beater, deep fast bend, tight decay.
const TOM_909: TomPreset = TomPreset {
    attack: 0.65,
    amp_decay_k: (0.20, 0.42),
    saturation_k: (0.32, 0.36),
    shell_k: (0.18, 0.14),
    attack_amount_k: (0.30, 0.50),
    pitch_decay: 0.055,
    pitch_range: 1.55,
    ks_mix: 0.45,
    base_pitch: 125.0,
    mode_amps: [1.0, 0.30, 0.12, 0.05],
    cutoff_mult: (9.0, 2.4),
    click_bp: (2800.0, 5.0),
    click_gain: 31.0,
    stick_gain: 0.42,
    comp: Comp { threshold: 0.24, ratio: 5.0, dry: 0.52, wet: 0.95, attack_s: 0.0007, release_s: 0.070 },
    drive_out: 1.12,
    gain_trim: 1.018,
    ..TOM_WSC
};

/// acoustic: a real struck drum — full mode set, strong shell, waveguide
/// dominant, modest bend. The tom you'd mic in a room.
const TOM_ACOUSTIC: TomPreset = TomPreset {
    body: 0.6,
    amp_decay_k: (0.35, 0.75),
    saturation_k: (0.12, 0.18),
    shell_k: (0.40, 0.30),
    attack_amount_k: (0.18, 0.42),
    pitch_decay: 0.085,
    pitch_range: 1.15,
    ks_mix: 0.90,
    velocity_tilt: 0.75,
    base_pitch: 115.0,
    mode_ratios: [1.0, 1.594, 2.136, 2.296],
    mode_amps: [1.0, 0.52, 0.30, 0.20],
    mode_decays: [1.0, 1.5, 2.2, 2.5],
    sine_level: 0.55,
    cutoff_mult: (8.0, 2.2),
    body_q: 0.95,
    click_bp: (2600.0, 4.0),
    click_gain: 28.0,
    stick_gain: 0.38,
    shell_ratio: 2.80,
    shell_q: 7.5,
    comp: Comp { threshold: 0.34, ratio: 2.8, dry: 0.72, wet: 0.55, attack_s: 0.0016, release_s: 0.130 },
    gain_trim: 1.136,
    ..TOM_WSC
};

/// conga: a hand drum — high, dry, tight, almost no bend, sharp palm slap.
/// Same membrane physics an octave up with the sustain taken away.
const TOM_CONGA: TomPreset = TomPreset {
    attack: 0.7,
    body: 0.35,
    length: 0.3,
    amp_decay_k: (0.12, 0.30),
    saturation_k: (0.18, 0.22),
    shell_k: (0.20, 0.16),
    attack_amount_k: (0.35, 0.50),
    pitch_decay: 0.035,
    pitch_range: 1.08,
    ks_mix: 0.80,
    velocity_tilt: 0.8,
    base_pitch: 215.0,
    mode_ratios: [1.0, 1.62, 2.24, 2.90],
    mode_amps: [1.0, 0.48, 0.26, 0.14],
    mode_decays: [1.0, 1.9, 3.0, 4.0],
    sine_level: 0.50,
    cutoff_mult: (9.0, 2.6),
    click_bp: (3400.0, 4.5),
    click_gain: 30.0,
    stick_gain: 0.44,
    shell_ratio: 3.10,
    shell_q: 8.0,
    comp: Comp { threshold: 0.30, ratio: 3.2, dry: 0.66, wet: 0.70, attack_s: 0.0009, release_s: 0.060 },
    gain_trim: 1.344,
    ..TOM_WSC
};

/// dust: lofi — dark, damped, short. A tom off a worn record.
const TOM_DUST: TomPreset = TomPreset {
    tone: 0.22,
    amp_decay_k: (0.20, 0.40),
    saturation_k: (0.30, 0.30),
    shell_k: (0.18, 0.14),
    attack_amount_k: (0.06, 0.20),
    pitch_decay: 0.090,
    pitch_range: 1.18,
    ks_mix: 0.70,
    base_pitch: 98.0,
    mode_amps: [1.0, 0.30, 0.10, 0.04],
    cutoff_mult: (3.4, 1.3),
    body_q: 0.9,
    click_bp: (1300.0, 3.5),
    click_gain: 9.0,
    stick_gain: 0.09,
    comp: Comp { threshold: 0.30, ratio: 3.0, dry: 0.70, wet: 0.65, attack_s: 0.0016, release_s: 0.130 },
    gain_trim: 1.021,
    ..TOM_WSC
};

/// glass: a bright crystalline tonal drum — near-harmonic modes, very high
/// mode content, long clean ring, almost no saturation.
const TOM_GLASS: TomPreset = TomPreset {
    tone: 0.9,
    body: 0.25,
    amp_decay_k: (0.50, 1.00),
    saturation_k: (0.02, 0.06),
    shell_k: (0.10, 0.10),
    attack_amount_k: (0.10, 0.30),
    pitch_decay: 0.040,
    pitch_range: 1.05,
    ks_mix: 0.35,
    base_pitch: 190.0,
    mode_ratios: [1.0, 2.00, 3.01, 4.02],
    mode_amps: [1.0, 0.55, 0.34, 0.22],
    mode_decays: [1.0, 1.2, 1.5, 1.8],
    sine_level: 1.0,
    cutoff_mult: (14.0, 5.0),
    body_q: 0.8,
    click_bp: (4200.0, 8.0),
    click_gain: 13.0,
    stick_gain: 0.14,
    shell_ratio: 4.05,
    shell_q: 14.0,
    comp: Comp { threshold: 0.40, ratio: 2.0, dry: 0.82, wet: 0.35, attack_s: 0.0020, release_s: 0.150 },
    gain_trim: 0.839,
    ..TOM_WSC
};

/// doom: a cavernous floor tom — very low, very long, dark filters, huge bend.
const TOM_DOOM: TomPreset = TomPreset {
    tone: 0.15,
    body: 0.8,
    length: 0.85,
    amp_decay_k: (0.80, 1.60),
    saturation_k: (0.30, 0.34),
    shell_k: (0.42, 0.26),
    attack_amount_k: (0.05, 0.20),
    pitch_decay: 0.180,
    pitch_range: 1.45,
    ks_mix: 0.75,
    base_pitch: 55.0,
    mode_amps: [1.0, 0.26, 0.09, 0.03],
    cutoff_mult: (3.0, 1.2),
    body_q: 1.4,
    click_bp: (900.0, 3.0),
    click_gain: 9.0,
    stick_gain: 0.08,
    shell_ratio: 2.10,
    comp: Comp { threshold: 0.30, ratio: 3.0, dry: 0.68, wet: 0.70, attack_s: 0.0018, release_s: 0.180 },
    gain_trim: 0.518,
    ..TOM_WSC
};

/// crush: distorted industrial tom — driven hard into the output stage,
/// clangy inharmonic modes, aggressive stick.
const TOM_CRUSH: TomPreset = TomPreset {
    attack: 0.75,
    body: 0.9,
    amp_decay_k: (0.18, 0.40),
    saturation_k: (0.75, 0.55),
    shell_k: (0.30, 0.22),
    attack_amount_k: (0.40, 0.55),
    pitch_decay: 0.060,
    pitch_range: 1.40,
    ks_mix: 0.55,
    base_pitch: 118.0,
    mode_ratios: [1.0, 1.71, 2.47, 3.31],
    mode_amps: [1.0, 0.55, 0.34, 0.22],
    mode_decays: [1.0, 1.4, 1.9, 2.4],
    cutoff_mult: (11.0, 3.0),
    body_q: 1.6,
    click_bp: (3200.0, 4.0),
    click_gain: 33.0,
    stick_gain: 0.50,
    comp: Comp { threshold: 0.18, ratio: 7.0, dry: 0.45, wet: 1.05, attack_s: 0.0006, release_s: 0.060 },
    drive_out: 1.55,
    gain_trim: 0.704,
    ..TOM_WSC
};

/// air: a soft brushed tom — no stick at all, broad breathy body, long soft tail.
const TOM_AIR: TomPreset = TomPreset {
    attack: 0.1,
    body: 0.3,
    length: 0.7,
    amp_decay_k: (0.45, 0.90),
    saturation_k: (0.04, 0.10),
    shell_k: (0.34, 0.24),
    attack_amount_k: (0.00, 0.10),
    pitch_decay: 0.120,
    pitch_range: 1.10,
    ks_mix: 0.85,
    velocity_tilt: 0.8,
    base_pitch: 105.0,
    mode_amps: [1.0, 0.36, 0.16, 0.07],
    mode_decays: [1.0, 1.9, 3.0, 4.2],
    sine_level: 0.60,
    cutoff_mult: (4.5, 1.6),
    body_q: 0.85,
    click_bp: (1200.0, 3.0),
    click_gain: 6.0,
    stick_gain: 0.03,
    comp: Comp { threshold: 0.38, ratio: 2.2, dry: 0.78, wet: 0.40, attack_s: 0.0025, release_s: 0.160 },
    gain_trim: 1.162,
    ..TOM_WSC
};

/// snap: a gated tom — all transient, tail cut short. Very dry "tok".
const TOM_SNAP: TomPreset = TomPreset {
    attack: 0.85,
    length: 0.1,
    amp_decay_k: (0.055, 0.11),
    saturation_k: (0.28, 0.30),
    shell_k: (0.14, 0.12),
    attack_amount_k: (0.45, 0.55),
    pitch_decay: 0.028,
    pitch_range: 1.50,
    ks_mix: 0.40,
    base_pitch: 135.0,
    mode_amps: [1.0, 0.34, 0.14, 0.06],
    mode_decays: [1.0, 2.2, 3.4, 4.6],
    cutoff_mult: (10.0, 3.0),
    click_bp: (3000.0, 5.0),
    click_gain: 20.0,
    stick_gain: 0.46,
    comp: Comp { threshold: 0.22, ratio: 6.0, dry: 0.50, wet: 1.00, attack_s: 0.0005, release_s: 0.035 },
    drive_out: 1.1,
    gain_trim: 1.96,
    ..TOM_WSC
};

pub fn tom_preset(name: Option<&str>) -> &'static TomPreset {
    match name {
        Some("808") => &TOM_808,
        Some("909") => &TOM_909,
        Some("acoustic") => &TOM_ACOUSTIC,
        Some("conga") => &TOM_CONGA,
        Some("dust") => &TOM_DUST,
        Some("glass") => &TOM_GLASS,
        Some("doom") => &TOM_DOOM,
        Some("crush") => &TOM_CRUSH,
        Some("air") => &TOM_AIR,
        Some("snap") => &TOM_SNAP,
        _ => &TOM_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedTom {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    /// Fully resolved fundamental in Hz (register anchor + note tracking).
    pub base_freq: f64,
    pub pitch_decay: f64,
    pub pitch_range: f64,
    pub amp_decay: f64,
    pub saturation: f64,
    pub ks_mix: f64,
    pub attack_amount: f64,
    pub shell: f64,
    pub velocity_tilt: f64,
    /// Body cutoff scaling from `tone` — bends the preset's sweep range.
    pub tone_scale: f64,
    pub internal: &'static TomPreset,
}

pub fn resolve_tom(params: Option<&TomParams>) -> ResolvedTom {
    resolve_tom_at(params, &STILL)
}

/// As [`resolve_tom`], with this hit's moving macros.
pub fn resolve_tom_at(params: Option<&TomParams>, off: &[f64; 8]) -> ResolvedTom {
    let pre = tom_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let body = m(off, args, live, "body", params.and_then(|x| x.body), pre.body);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedTom {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        base_freq: 0.0, // filled in per note by the engine (needs `info.frequency`)
        pitch_decay: p(params.and_then(|x| x.pitch_decay), pre.pitch_decay),
        pitch_range: p(params.and_then(|x| x.pitch_range), pre.pitch_range),
        amp_decay: p(params.and_then(|x| x.amp_decay), reach(length, pre.length, pre.amp_decay_k.0 + pre.length * pre.amp_decay_k.1, (0.04, 4.0), true)),
        saturation: p(params.and_then(|x| x.saturation), reach(body, pre.body, pre.saturation_k.0 + pre.body * pre.saturation_k.1, (0.0, 2.5), false)),
        ks_mix: p(params.and_then(|x| x.ks_mix), pre.ks_mix),
        attack_amount: p(params.and_then(|x| x.attack_amount), reach(attack, pre.attack, pre.attack_amount_k.0 + pre.attack * pre.attack_amount_k.1, (0.0, 1.8), false)),
        shell: p(params.and_then(|x| x.shell), reach(body, pre.body, pre.shell_k.0 + pre.body * pre.shell_k.1, (0.0, 1.2), false)),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        // `tone` at the preset's own value leaves its sweep untouched; the
        // ends take the cutoff three octaves down or up.
        tone_scale: reach(tone, pre.tone, 0.5 + pre.tone, (0.125, 8.0), true),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// TOM — a struck membrane with nothing to hide behind.
//
// Architecturally the kick's sibling: Karplus-Strong waveguide body,
// sine modes on top, a lowpass that closes as the drum decays, a
// wooden shell ring, and a filter-excited stick click. Three things
// make it a tom rather than a high kick:
//
//   1. The pitch bend is MUSICAL (~a whole tone, `pitch_range` 1.22)
//      instead of the kick's two-octave drop. A tom that swoops is a
//      tom that sounds broken.
//   2. The modes are the real circular-membrane ratios and they are
//      LOUD — a kick buries them under the sub, a tom is mostly them.
//   3. Higher modes decay faster than the fundamental (`mode_decays`),
//      which is what makes the tail settle toward pure pitch the way
//      a real head does.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_tom(params: &Option<TomParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    let t = info.sample_index as f64 / info.sample_rate;

    let note_freq = if info.frequency > 20.0 { info.frequency } else { DRUM_REF_FREQ };
    if state.resolved_tom.is_none() {
        let mut rt = resolve_tom_at(params.as_ref(), &state.macro_mod);
        let pre = rt.internal;
        rt.base_freq =
            drum_register(pre.base_pitch, rt.tune, note_freq, pre.pitch_track);
        state.tom_click_bp.bandpass(info.sample_rate, pre.click_bp.0, pre.click_bp.1);
        let shell_hz = (rt.base_freq * pre.shell_ratio).clamp(80.0, 5000.0);
        state.tom_shell_bp.bandpass(info.sample_rate, shell_hz, pre.shell_q);
        state.onset = rt.onset;
        state.resolved_tom = Some(rt);
    }
    let rt = state.resolved_tom.unwrap();
    let pre = rt.internal;
    let f_base = rt.base_freq;
    let amp_decay = rt.amp_decay;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let click_vel = 0.25 + 1.05 * aggression * rt.velocity_tilt;
    let sat_vel = 0.45 + 0.75 * aggression;
    // Harder hits bend further — a real head stretches more under a
    // heavier stroke. This is most of why an accented tom reads as
    // "hit harder" rather than just "louder".
    let bend = 1.0 + (rt.pitch_range - 1.0) * (0.55 + 0.75 * aggression);

    // Waveguide excitation. Voice-independent seed: the tom body is
    // a low, centred sound, and decorrelating it across L/R would
    // smear the pitch rather than widen it.
    // `KarplusStrong::process` returns the buffer contents one full
    // delay period back, so the loop outputs literal silence until
    // the first circulation completes — 9 ms at 110 Hz. On a kick
    // that is hidden under a long envelope; on a tom it splits the
    // hit into an audible "tk … boom". Feeding the burst straight
    // through as well as into the loop closes the gap, and it is
    // physically right: the strike is heard at the head before the
    // wave has been anywhere.
    let mut ks_direct = 0.0;
    if t < 0.003 {
        let mono_seed =
            (state.note_counter as u64).wrapping_mul(0x70A2_5EED_1234_ABCD);
        let burst = fast_noise(info.sample_index, mono_seed) * 0.55;
        state.tom_ks.excite(burst);
        ks_direct = burst;
    }

    // ─── Pitch bend ──────────────────────────────────────────────
    // Single exponential with its closed-form integral, so the mode
    // phases stay continuous while the pitch moves.
    let exp_pd = fast_exp(-t / rt.pitch_decay);
    let pd_integral = rt.pitch_decay * (1.0 - exp_pd);
    let env_factor = (bend - 1.0) * pd_integral;
    let pitch_now = 1.0 + (bend - 1.0) * exp_pd;

    // ─── Membrane modes ──────────────────────────────────────────
    let mut modes = 0.0;
    for i in 0..4 {
        let id = 0x70_0000 ^ (i as u64).wrapping_mul(0x9E37);
        let mode_f = f_base * pre.mode_ratios[i] * state.freq_jitter(id);
        if mode_f >= info.sample_rate * 0.45 {
            continue;
        }
        let phase = TAU * mode_f * (t + env_factor) + state.phase_jitter(id);
        let amp = fast_exp(-t * 3.0 * pre.mode_decays[i] / amp_decay);
        modes += fast_sin(phase) * pre.mode_amps[i] * amp;
    }

    // ─── Waveguide body ──────────────────────────────────────────
    let freq_now = f_base * pitch_now;
    let delay_samps = info.sample_rate / freq_now.max(20.0);
    let loop_gain = ks_loop_gain(delay_samps, amp_decay, info.sample_rate)
        .clamp(0.80, 0.998);
    let body_decay_env = fast_exp(-t * 3.0 / amp_decay);
    let lp_coef = 0.30 + 0.28 * (1.0 - body_decay_env);
    let ks_voice =
        state.tom_ks.process(delay_samps, loop_gain, lp_coef) + ks_direct;
    let fundamental = modes * pre.sine_level + ks_voice * rt.ks_mix;
    let body = fundamental * body_decay_env;

    // ─── Stick click ─────────────────────────────────────────────
    let click_excite = if info.sample_index < 4 {
        let ramp = 1.0 - info.sample_index as f64 * 0.25;
        let chaos = fast_noise(info.sample_index, state.noise_seed(0x70C1_1CC0));
        ramp + chaos * 0.5
    } else if t < 0.001 {
        fast_noise(info.sample_index, state.noise_seed(0x70C1_FACE)) * 0.3
    } else {
        0.0
    };
    // Resonator ring for the pitch of the contact, plus a short
    // broadband burst for its texture. The ring alone lasts well
    // under a millisecond at any Q that isn't audibly tonal, which
    // is far too narrow to read as a stick against a 110 Hz body.
    // The noise half is the one part of the tom that is
    // stereo-decorrelated — body centred, contact wide.
    // Comb-shaped rather than `bright_noise`: differentiated noise
    // centres around 5-6 kHz, which is a rimshot, not wood on a
    // head. A tap of 8 puts the peak near 3 kHz.
    let stick = comb_noise(
        state.haas_index(info.sample_index),
        state.noise_seed(0x70_57_1C_C0),
        8,
    ) * fast_exp(-t / 0.0013)
        * pre.stick_gain
        * onset_ramp(t);
    let click = (state.tom_click_bp.process(click_excite) * pre.click_gain + stick)
        * rt.attack_amount
        * click_vel;

    // ─── Saturation into a closing lowpass ───────────────────────
    let sat_eff = rt.saturation * sat_vel;
    let drive = 1.0 + sat_eff * 3.0 * body_decay_env;
    let asym = sat_eff * 0.35 * body_decay_env;
    let body_sat = asym_saturate(body, drive, asym) * (1.0 + sat_eff * 0.5);
    let cutoff_hi = f_base * pre.cutoff_mult.0 * rt.tone_scale * pitch_now;
    let cutoff_lo = f_base * pre.cutoff_mult.1 * rt.tone_scale;
    let cutoff = cutoff_lo + (cutoff_hi - cutoff_lo) * body_decay_env;
    let body_shaped =
        state.tom_body.process_lp(body_sat, info.sample_rate, cutoff, pre.body_q);

    // ─── Wooden shell ────────────────────────────────────────────
    let shell_excite = if info.sample_index < 8 {
        fast_noise(info.sample_index, state.noise_seed(0x70_5BE1_1F00))
    } else {
        0.0
    };
    let shell = state.tom_shell_bp.process(shell_excite)
        * fast_exp(-t * 3.0 / (amp_decay * 0.5))
        * rt.shell;

    // ─── Parallel compression + output stage ─────────────────────
    let dry = body_shaped + click + shell;
    let atk = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.attack_s));
    let rel = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.release_s));
    state.tom_comp_env = peak_follow(state.tom_comp_env, dry, atk, rel);
    let comp_gain =
        compress_gain(state.tom_comp_env, pre.comp.threshold, pre.comp.ratio);
    let punchy = dry * pre.comp.dry + (dry * comp_gain) * pre.comp.wet;

    tape_sat(punchy * pre.drive_out) * info.gain * TOM_GAIN * pre.gain_trim
}
