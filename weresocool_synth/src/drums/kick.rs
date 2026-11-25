use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin};
use crate::voice::SampleInfo;
use weresocool_ast::KickParams;

/// Kick pitch-envelope shape.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum KickPitchEnv {
    /// Two exponentials: a fast "knee" carrying `fast_w` of the drop, and a
    /// slower settle. Time constants are fractions of `pitch_decay`.
    /// The classic 808 shape. (wsc/808: fast_w 0.65, fracs 0.10 / 0.333…)
    TwoStage { fast_w: f64, fast_frac: f64, slow_frac: f64 },
    /// One exponential at `pitch_decay` — the punchier 909 shape.
    SingleExp,
}

impl KickPitchEnv {
    /// Returns `(exp_pd, integral)` — the instantaneous envelope value and
    /// its time-integral, both needed for phase-continuous pitch sweeps.
    #[inline]
    pub fn eval(&self, t: f64, pitch_decay: f64) -> (f64, f64) {
        match *self {
            KickPitchEnv::TwoStage { fast_w, fast_frac, slow_frac } => {
                let tau_fast = pitch_decay * fast_frac;
                let tau_slow = pitch_decay * slow_frac;
                let exp_fast = (-t / tau_fast).exp();
                let exp_slow = (-t / tau_slow).exp();
                let slow_w = 1.0 - fast_w;
                let exp_pd = fast_w * exp_fast + slow_w * exp_slow;
                let integral = fast_w * tau_fast * (1.0 - exp_fast)
                    + slow_w * tau_slow * (1.0 - exp_slow);
                (exp_pd, integral)
            }
            KickPitchEnv::SingleExp => {
                let exp_pd = (-t / pitch_decay).exp();
                (exp_pd, pitch_decay * (1.0 - exp_pd))
            }
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════
// KICK
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct KickPreset {
    // Macro centers — what the knobs mean when the user omits them.
    pub attack: f64,
    pub body: f64,
    pub tone: f64,
    pub length: f64,
    // Formula coefficients: value = k.0 + k.1 × macro.
    pub amp_decay_k: (f64, f64),    // on length
    pub click_amount_k: (f64, f64), // on attack
    pub click_freq_k: (f64, f64),   // on tone
    pub saturation_k: (f64, f64),   // on body
    pub shell_k: (f64, f64),        // on body
    // Direct param defaults.
    pub pitch_decay: f64,
    pub pitch_range: f64,
    pub hump: f64,
    pub ks_mix: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs (no DSL exposure) ──
    pub pitch_env: KickPitchEnv,
    /// Additive-sine level under the KS body (today: 0.55).
    pub sine_level: f64,
    /// Self-FM warmth depth during the pitch sweep (today: 0.6).
    pub fm_depth: f64,
    /// Body lowpass sweep, multiples of f_base: (transient hi, settled lo).
    pub cutoff_mult: (f64, f64),
    pub body_q: f64,
    /// Click bandpass ring make-up gain (today: 4.5).
    pub click_gain: f64,
    pub comp: Comp,
    /// Extra drive into the output tape saturator — "knock" pushes this.
    pub drive_out: f64,
    /// Loudness calibration trim. Set from `measure_preset_loudness`.
    pub gain_trim: f64,
}

/// Today's engine constants, verbatim — the baseline every preset diverges
/// from, and the bit-identical behavior for params-only compositions.
pub(super) const KICK_WSC: KickPreset = KickPreset {
    attack: 0.5,
    body: 0.5,
    tone: 0.5,
    length: 0.5,
    amp_decay_k: (0.35, 0.55),
    click_amount_k: (0.10, 0.35),
    click_freq_k: (1700.0, 1300.0),
    saturation_k: (0.40, 0.30),
    shell_k: (0.45, 0.20),
    pitch_decay: 0.045,
    pitch_range: 4.5,
    hump: 0.5,
    ks_mix: 0.85,
    velocity_tilt: 0.5,
    pitch_env: KickPitchEnv::TwoStage { fast_w: 0.65, fast_frac: 0.10, slow_frac: 1.0 / 3.0 },
    sine_level: 0.55,
    fm_depth: 0.6,
    cutoff_mult: (6.0, 1.5),
    body_q: 1.2,
    click_gain: 4.5,
    comp: Comp { threshold: 0.25, ratio: 5.0, dry: 0.55, wet: 0.90, attack_s: 0.0008, release_s: 0.080 },
    drive_out: 1.0,
    gain_trim: 1.0,
};

/// 808: long sub boom. Sine-dominant body, slow settle, almost no click,
/// gentle saturation — the weight comes from the fundamental, not drive.
pub(super) const KICK_808: KickPreset = KickPreset {
    length: 0.7,
    amp_decay_k: (0.45, 0.65),
    click_amount_k: (0.02, 0.15),
    click_freq_k: (1400.0, 800.0),
    saturation_k: (0.25, 0.25),
    shell_k: (0.30, 0.15),
    pitch_decay: 0.060,
    pitch_range: 3.2,
    hump: 0.9,
    ks_mix: 0.45,
    sine_level: 0.85,
    fm_depth: 0.35,
    cutoff_mult: (4.0, 1.3),
    body_q: 1.1,
    comp: Comp { threshold: 0.30, ratio: 3.5, dry: 0.65, wet: 0.75, attack_s: 0.0010, release_s: 0.120 },
    gain_trim: 0.718,
    ..KICK_WSC
};

/// 909: the dance-floor kick. Single-exponential pitch drop, prominent
/// beater click, tighter decay, harder drive, less physical-model softness.
const KICK_909: KickPreset = KickPreset {
    attack: 0.7,
    length: 0.35,
    amp_decay_k: (0.22, 0.40),
    click_amount_k: (0.30, 0.45),
    click_freq_k: (2200.0, 1200.0),
    saturation_k: (0.55, 0.35),
    shell_k: (0.30, 0.15),
    pitch_decay: 0.045,
    pitch_range: 5.5,
    hump: 0.7,
    ks_mix: 0.35,
    pitch_env: KickPitchEnv::SingleExp,
    sine_level: 0.80,
    fm_depth: 0.8,
    cutoff_mult: (8.0, 1.8),
    body_q: 1.3,
    click_gain: 5.5,
    comp: Comp { threshold: 0.22, ratio: 6.0, dry: 0.50, wet: 1.00, attack_s: 0.0006, release_s: 0.060 },
    drive_out: 1.15,
    gain_trim: 0.902,
    ..KICK_WSC
};

/// knock: trap kick — 808 bones, but shorter, driven hard into the tape
/// stage and compressed heavily so it knocks on small speakers.
const KICK_KNOCK: KickPreset = KickPreset {
    body: 0.7,
    length: 0.45,
    amp_decay_k: (0.30, 0.45),
    click_amount_k: (0.06, 0.20),
    click_freq_k: (1500.0, 900.0),
    saturation_k: (0.60, 0.35),
    shell_k: (0.35, 0.15),
    pitch_decay: 0.050,
    pitch_range: 3.8,
    hump: 1.4,
    ks_mix: 0.55,
    sine_level: 0.80,
    fm_depth: 0.5,
    cutoff_mult: (4.5, 1.4),
    body_q: 1.25,
    comp: Comp { threshold: 0.18, ratio: 7.0, dry: 0.45, wet: 1.05, attack_s: 0.0008, release_s: 0.070 },
    drive_out: 1.5,
    gain_trim: 0.706,
    ..KICK_WSC
};

/// acoustic: KS waveguide dominant, audible wooden shell ring, soft wide
/// click, minimal saturation — a played drum, not a programmed one.
const KICK_ACOUSTIC: KickPreset = KickPreset {
    attack: 0.6,
    // A PLAYED drum: the felt beater slapping the head is most of what
    // you actually hear from a real kick — prominent wide click in the
    // 2.6-4 kHz register, wooden shell knock, shorter sub, minimal pitch
    // sweep (real heads barely glide), low saturation.
    amp_decay_k: (0.22, 0.28),
    click_amount_k: (0.28, 0.30),
    click_freq_k: (2600.0, 1400.0),
    saturation_k: (0.18, 0.15),
    shell_k: (0.85, 0.25),
    pitch_decay: 0.030,
    pitch_range: 2.2,
    hump: 0.5,
    ks_mix: 1.05,
    velocity_tilt: 0.7,
    sine_level: 0.35,
    fm_depth: 0.3,
    cutoff_mult: (7.0, 1.6),
    body_q: 1.0,
    click_gain: 5.0,
    comp: Comp { threshold: 0.30, ratio: 3.0, dry: 0.70, wet: 0.60, attack_s: 0.0012, release_s: 0.100 },
    gain_trim: 1.853,
    ..KICK_WSC
};

/// dust: lofi — dark, soft, short. The kick on a worn record.
const KICK_DUST: KickPreset = KickPreset {
    tone: 0.3,
    length: 0.4,
    amp_decay_k: (0.25, 0.35),
    click_amount_k: (0.04, 0.10),
    click_freq_k: (900.0, 500.0),
    saturation_k: (0.45, 0.25),
    shell_k: (0.35, 0.15),
    pitch_decay: 0.040,
    pitch_range: 2.4,
    hump: 0.6,
    ks_mix: 0.70,
    velocity_tilt: 0.3,
    sine_level: 0.70,
    fm_depth: 0.25,
    cutoff_mult: (2.8, 1.1),
    body_q: 0.9,
    click_gain: 3.0,
    comp: Comp { threshold: 0.28, ratio: 4.0, dry: 0.60, wet: 0.80, attack_s: 0.0010, release_s: 0.090 },
    drive_out: 1.2,
    gain_trim: 0.977,
    ..KICK_WSC
};

/// glass: a tuned bell-kick — almost pure sine (ks_mix near zero), a sparkly
/// high click, and barely any pitch glide so it reads as a pitched musical
/// tone rather than a thump. Clean: saturation ~0, wide-open body filter.
const KICK_GLASS: KickPreset = KickPreset {
    tone: 0.8,
    amp_decay_k: (0.30, 0.45),
    click_amount_k: (0.18, 0.25),
    click_freq_k: (3200.0, 1600.0),
    saturation_k: (0.05, 0.08),
    shell_k: (0.25, 0.12),
    pitch_decay: 0.030,
    pitch_range: 1.9,
    hump: 0.4,
    ks_mix: 0.15,
    sine_level: 0.95,
    fm_depth: 0.15,
    cutoff_mult: (10.0, 3.0),
    body_q: 1.6,
    click_gain: 6.0,
    comp: Comp { threshold: 0.32, ratio: 3.0, dry: 0.68, wet: 0.65, attack_s: 0.0012, release_s: 0.090 },
    gain_trim: 1.057,
    ..KICK_WSC
};

/// doom: a deep cavernous sub-kick — long slow pitch glide, pure low sine,
/// very dark body filter, huge hump. Massive and CLEAN (the distortion is
/// `crush`'s job) — this one is felt more than heard.
const KICK_DOOM: KickPreset = KickPreset {
    body: 0.7,
    tone: 0.2,
    length: 0.85,
    amp_decay_k: (0.55, 0.75),
    click_amount_k: (0.02, 0.08),
    click_freq_k: (700.0, 400.0),
    saturation_k: (0.35, 0.25),
    shell_k: (0.45, 0.20),
    pitch_decay: 0.085,
    pitch_range: 3.5,
    hump: 1.3,
    ks_mix: 0.30,
    sine_level: 0.92,
    fm_depth: 0.25,
    cutoff_mult: (2.4, 0.9),
    body_q: 1.0,
    click_gain: 2.5,
    comp: Comp { threshold: 0.26, ratio: 4.5, dry: 0.55, wet: 0.95, attack_s: 0.0012, release_s: 0.150 },
    gain_trim: 0.638,
    ..KICK_WSC
};

/// crush: a distorted industrial kick — saturation slammed, self-FM grit,
/// and `drive_out` pushed hard into the tape clipper so the body squares
/// off. Bright enough that the distortion harmonics scream.
const KICK_CRUSH: KickPreset = KickPreset {
    attack: 0.7,
    body: 0.9,
    tone: 0.6,
    length: 0.45,
    amp_decay_k: (0.30, 0.40),
    click_amount_k: (0.20, 0.35),
    click_freq_k: (1800.0, 1000.0),
    saturation_k: (0.95, 0.40),
    shell_k: (0.35, 0.15),
    pitch_decay: 0.050,
    pitch_range: 4.2,
    hump: 1.2,
    ks_mix: 0.55,
    sine_level: 0.70,
    fm_depth: 1.4,
    cutoff_mult: (6.0, 1.8),
    body_q: 1.4,
    click_gain: 4.5,
    comp: Comp { threshold: 0.14, ratio: 9.0, dry: 0.35, wet: 1.15, attack_s: 0.0007, release_s: 0.070 },
    drive_out: 2.8,
    gain_trim: 0.518,
    ..KICK_WSC
};

/// air: a soft felt-mallet thud — NO click (click_amount ~0), low hump,
/// gentle KS body, clean. All breath and round low end, no transient slap.
const KICK_AIR: KickPreset = KickPreset {
    attack: 0.2,
    body: 0.4,
    tone: 0.4,
    amp_decay_k: (0.40, 0.50),
    click_amount_k: (0.00, 0.04),
    click_freq_k: (900.0, 400.0),
    saturation_k: (0.08, 0.10),
    shell_k: (0.20, 0.10),
    pitch_decay: 0.060,
    pitch_range: 2.4,
    hump: 0.25,
    ks_mix: 0.60,
    sine_level: 0.80,
    fm_depth: 0.20,
    cutoff_mult: (3.0, 1.1),
    body_q: 0.9,
    click_gain: 2.0,
    comp: Comp { threshold: 0.32, ratio: 2.5, dry: 0.70, wet: 0.60, attack_s: 0.0015, release_s: 0.120 },
    drive_out: 0.9,
    gain_trim: 1.041,
    ..KICK_WSC
};

/// snap: an ultra-tight gated kick — click-forward with a tiny fast-decaying
/// thump and a snappy pitch sweep. Almost no body tail (amp_decay slammed
/// short). A "tick + boop" with zero sustain.
const KICK_SNAP: KickPreset = KickPreset {
    attack: 0.85,
    tone: 0.6,
    length: 0.15,
    amp_decay_k: (0.10, 0.18),
    click_amount_k: (0.40, 0.45),
    click_freq_k: (2200.0, 1200.0),
    saturation_k: (0.30, 0.25),
    shell_k: (0.20, 0.10),
    pitch_decay: 0.025,
    pitch_range: 5.5,
    hump: 1.0,
    ks_mix: 0.25,
    sine_level: 0.85,
    fm_depth: 0.50,
    cutoff_mult: (7.0, 1.6),
    body_q: 1.3,
    click_gain: 5.5,
    comp: Comp { threshold: 0.20, ratio: 6.0, dry: 0.55, wet: 0.90, attack_s: 0.0006, release_s: 0.040 },
    drive_out: 1.1,
    gain_trim: 1.069,
    ..KICK_WSC
};

pub fn kick_preset(name: Option<&str>) -> &'static KickPreset {
    match name {
        Some("808") => &KICK_808,
        Some("909") => &KICK_909,
        Some("knock") => &KICK_KNOCK,
        Some("acoustic") => &KICK_ACOUSTIC,
        Some("dust") => &KICK_DUST,
        Some("glass") => &KICK_GLASS,
        Some("doom") => &KICK_DOOM,
        Some("crush") => &KICK_CRUSH,
        Some("air") => &KICK_AIR,
        Some("snap") => &KICK_SNAP,
        // `wsc`, bare drums, and anything unexpected (parser validates, so
        // unexpected means version skew — fail soft, not loud).
        _ => &KICK_WSC,
    }
}

/// Flat per-note kick parameters. `Copy` so the per-sample read is free.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedKick {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    /// What `tone` does to the body's lowpass sweep, as a multiplier on
    /// both ends of it: 1 at the preset's own tone.
    pub tone_scale: f64,
    pub pitch_decay: f64,
    pub pitch_range: f64,
    pub amp_decay: f64,
    pub click_amount: f64,
    pub click_freq: f64,
    pub saturation: f64,
    pub hump: f64,
    pub shell: f64,
    pub ks_mix: f64,
    pub velocity_tilt: f64,
    pub internal: &'static KickPreset,
}

pub fn resolve_kick(params: Option<&KickParams>) -> ResolvedKick {
    resolve_kick_at(params, &STILL)
}

/// As [`resolve_kick`], with this hit's moving macros.
pub fn resolve_kick_at(params: Option<&KickParams>, off: &[f64; 8]) -> ResolvedKick {
    let pre = kick_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let body = m(off, args, live, "body", params.and_then(|x| x.body), pre.body);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedKick {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        tone_scale: reach(tone, pre.tone, 1.0, (0.25, 4.0), true),
        pitch_decay: p(params.and_then(|x| x.pitch_decay), pre.pitch_decay),
        // `attack` is also how far the pitch falls into the note: the
        // punch. The sweep's depth above the settled pitch is scaled, so at
        // the preset's own attack it is the preset's.
        pitch_range: p(params.and_then(|x| x.pitch_range), sweep_depth(pre.pitch_range, reach(attack, pre.attack, 1.0, (0.15, 2.5), true))),
        amp_decay: p(params.and_then(|x| x.amp_decay), reach(length, pre.length, pre.amp_decay_k.0 + pre.length * pre.amp_decay_k.1, (0.03, 3.0), true)),
        click_amount: p(params.and_then(|x| x.click_amount), reach(attack, pre.attack, pre.click_amount_k.0 + pre.attack * pre.click_amount_k.1, (0.0, 2.0), false)),
        click_freq: p(params.and_then(|x| x.click_freq), reach(tone, pre.tone, pre.click_freq_k.0 + pre.tone * pre.click_freq_k.1, (500.0, 8000.0), true)),
        saturation: p(params.and_then(|x| x.saturation), reach(body, pre.body, pre.saturation_k.0 + pre.body * pre.saturation_k.1, (0.0, 6.0), false)),
        hump: p(params.and_then(|x| x.hump), pre.hump),
        shell: p(params.and_then(|x| x.shell), reach(body, pre.body, pre.shell_k.0 + pre.body * pre.shell_k.1, (0.0, 3.0), false)),
        ks_mix: p(params.and_then(|x| x.ks_mix), pre.ks_mix),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// KICK — 808-flavoured drum synthesis
//
// Layers (in time order they peak):
//   1. Beater noise burst        (~0-3 ms)   — broadband transient
//   2. Click tone                (~0-5 ms)   — sine in 1.5-3 kHz
//   3. Pitch-swept sine body     (~0-50 ms sweep, 200ms-1s decay)
//   4. Self-FM warmth during sweep — adds harmonic edge so the
//      transient isn't just a pure sine doing a glide.
//   5. Tanh saturation on the whole thing — fattens the body,
//      adds odd harmonics, glues click to body.
//
// The "punch hump" is a brief level pump on the body during the
// first 8 ms — real 808 kicks have this from the way the envelope
// ramp interacts with the analog VCA, and it's the single biggest
// psychoacoustic cue for "this kick hits hard".
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_kick(params: &Option<KickParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    if let Some(y) = crate::produced::kick(params.as_ref(), &info, state) {
        return y;
    }
    let t = info.sample_index as f64 / info.sample_rate;

    // ─── Per-note resolution + filter setup ───────────────────────
    // Preset + user params flatten to f64 ONCE per note (cache
    // invalidated by `DrumState::reset()` on note-on; persists
    // through tails carried into silence ops, exactly like the
    // filter coefficients set here).
    let info_freq = if info.frequency > 20.0 { info.frequency } else { KICK_DEFAULT_FREQ };
    if state.resolved_kick.is_none() {
        let rk = resolve_kick_at(params.as_ref(), &state.macro_mod);
        state.kick_click_bp.bandpass(info.sample_rate, rk.click_freq, 6.0);
        let shell_hz = (info_freq * rk.tune * 1.78 + 18.0).clamp(60.0, 220.0);
        state.kick_shell_bp.bandpass(info.sample_rate, shell_hz, 5.0);
        state.onset = rk.onset;
        state.resolved_kick = Some(rk);
    }
    let rk = state.resolved_kick.unwrap();
    let pre = rk.internal;
    let f_base = info_freq * rk.tune;
    let (pitch_decay, pitch_range, amp_decay) = (rk.pitch_decay, rk.pitch_range, rk.amp_decay);
    let (click_amount, saturation_amount) = (rk.click_amount, rk.saturation);
    let (hump_amount, shell_amount, ks_mix) = (rk.hump, rk.shell, rk.ks_mix);

    let velocity = info.gain.clamp(0.0, 1.0);
    // EXPRESSIVE VELOCITY: aggressive curve scales click, saturation,
    // and the body-LFO depth. Soft hits = rounded, no click, lots of
    // breath. Hard hits = saturated, click-heavy, punchy with no LFO.
    let aggression = vel_curve(velocity);
    let click_amount_vel = click_amount * (0.25 + 1.05 * aggression * rk.velocity_tilt);
    let sat_vel = 0.45 + 0.7 * aggression;       // 0.45-1.15× saturation
    let lfo_vel = 1.0 - 0.85 * aggression;       // soft hits breathe, hard hits don't
    // KS excitation: noise burst into the waveguide loop.
    // CRITICAL: use a voice-independent seed so L and R produce
    // identical kick bodies — the kick is the LOW-FREQUENCY
    // anchor of the mix and decorrelating its body would kill
    // bass translation on mono speakers. The note_counter still
    // varies per hit so consecutive kicks are not identical;
    // we just want L = R within a single hit for the body.
    if t < 0.003 {
        let mono_seed = (state.note_counter as u64)
            .wrapping_mul(0xCAFE_BABE_DEAD_BEEF);
        let burst = fast_noise(info.sample_index, mono_seed);
        state.kick_ks.excite(burst * 0.6);
    }

    // ─── Pitch-envelope phase integration ─────────────────────────
    // The SHAPE is a preset-internal knob: 808/wsc use the
    // two-stage knee (fast drop + slow settle — a pure single
    // exponential sounds too smooth there), 909 uses a single
    // exponential for its punchier straight drop. Both come with
    // closed-form integrals so the phase stays continuous.
    let (exp_pd, pd_integral) = pre.pitch_env.eval(t, pitch_decay);
    let env_factor = (pitch_range - 1.0) * pd_integral;
    let jitter = state.phase_jitter(0x1CC0_F00D);
    let kick_phase = TAU * f_base * (t + env_factor) + jitter;

    // ─── KS body — physical-model waveguide ──────────────────────
    // The delay length sweeps with the pitch envelope: high
    // frequency (short delay) at the transient, settling to the
    // fundamental as the pitch envelope decays. The loop's feed-
    // back filter does the spectral darkening as it rings out —
    // no separate "lowpass on body" required.
    //
    // Loop gain derived so the waveguide energy reaches ~5% at
    // `amp_decay` seconds, independent of pitch. Subtle noise
    // injection keeps the loop alive past the initial burst.
    let freq_now = f_base * (1.0 + (pitch_range - 1.0) * exp_pd);
    let delay_samps = info.sample_rate / freq_now.max(20.0);
    let loop_gain = ks_loop_gain(delay_samps, amp_decay, info.sample_rate)
                      .clamp(0.80, 0.998);
    // LP coef: more damping as the body decays → settling sound.
    // Use the amp-decay envelope hoisted up from below.
    let body_decay_env = fast_exp(-t * 3.0 / amp_decay);
    let lp_coef = 0.30 + 0.25 * (1.0 - body_decay_env);

    // Additive sine still contributes — gives us a tunable,
    // predictable fundamental. KS layer adds physical-model
    // character on top. Blend is a preset knob: 808 is sine-
    // dominant (predictable sub), acoustic is KS-dominant.
    let fm_mod = fast_sin(kick_phase * 2.0) * pre.fm_depth * exp_pd;
    let sine_fundamental = fast_sin(kick_phase + fm_mod);
    let ks_voice = state.kick_ks.process(delay_samps, loop_gain, lp_coef);
    let fundamental = sine_fundamental * pre.sine_level + ks_voice * ks_mix;

    // ─── Amplitude envelope with initial punch hump + body LFO ────
    // body_decay_env was computed above for the KS lp_coef.
    let tau_h = 0.004;
    let hump = hump_amount * (t / tau_h) * fast_exp(-t / tau_h) * std::f64::consts::E;
    let lfo_phase = TAU * 7.0 * t + state.phase_jitter(0x1CC0_AAAA);
    let body_lfo = 1.0 + 0.04 * lfo_vel * fast_sin(lfo_phase) * (1.0 - body_decay_env);
    let body_env = body_decay_env * (1.0 + hump) * body_lfo;

    // ─── Click — bandpass-filtered impulse + brief noise burst ────
    // Instead of synthesizing a smooth sine envelope, we feed a
    // short impulse + chaotic noise into a high-Q bandpass and
    // let the filter ring out at click_freq. The result is a
    // tonal "thwack" with natural ring decay — much closer to a
    // real beater hit than a clean sine envelope.
    let click_excite = if info.sample_index < 4 {
        let ramp = 1.0 - info.sample_index as f64 * 0.25;
        let chaos = fast_noise(info.sample_index, state.noise_seed(0xC11C_BEEF));
        ramp + chaos * 0.5
    } else if t < 0.001 {
        // Tiny continued noise excitation for the first ms,
        // gives the click "beater chatter" character.
        fast_noise(info.sample_index, state.noise_seed(0xC11C_FACE)) * 0.3
    } else {
        0.0
    };
    let click_raw = state.kick_click_bp.process(click_excite);
    let click = click_raw * click_amount_vel * pre.click_gain;

    // ─── Body: asymmetric saturation → modulated lowpass ──────────
    // Two analog moves stacked here:
    //
    // 1) Asymmetric saturation instead of plain tanh. Real tubes
    //    and transformers bend the positive and negative half-
    //    cycles through different parts of the curve, producing
    //    even-order harmonics (2nd, 4th) on top of the odd ones.
    //    Perceived as "warmth" and "body" rather than the harsher
    //    "fuzz" of pure odd-harmonic distortion.
    //
    // 2) The body lowpass cutoff TRACKS the pitch envelope. At
    //    t=0 the cutoff is high (lets the transient click and
    //    upper harmonics through); as the body decays the cutoff
    //    drops, naturally darkening the tail. This is the
    //    signature analog drum-machine sound — a static filter
    //    sounds like a synth; a sweeping filter sounds like an
    //    actual kick drum.
    let body = fundamental * body_env;
    // Velocity scales saturation: soft hits stay clean, hard hits
    // get pushed into asymmetric distortion territory.
    let sat_eff = saturation_amount * sat_vel;
    let drive = 1.0 + sat_eff * 3.0 * body_decay_env;
    let asym = sat_eff * 0.4 * body_decay_env;
    let body_sat = asym_saturate(body, drive, asym) * (1.0 + sat_eff * 0.5);

    // Cutoff sweeps from the preset's hi multiple of the
    // fundamental during the transient down to its lo multiple
    // as the body decays — 909 opens wide for the click, dust
    // barely opens at all.
    let pitch_env = 1.0 + (pitch_range - 1.0) * exp_pd;        // (R..1)
    let cutoff_hi = f_base * pre.cutoff_mult.0 * rk.tone_scale * pitch_env;
    let cutoff_lo = f_base * pre.cutoff_mult.1 * rk.tone_scale;
    let cutoff = cutoff_lo + (cutoff_hi - cutoff_lo) * body_decay_env;
    let body_shaped = state.kick_body.process_lp(body_sat, info.sample_rate, cutoff, pre.body_q);

    // ─── Shell resonance ──────────────────────────────────────────
    // Excite the narrow shell BP with a short noise burst at note
    // start; the filter rings at the shell frequency, giving the
    // kick a subtle "wooden body" underneath. Decays naturally
    // from the bandpass's own resonance, modulated down so it's
    // felt more than heard.
    let shell_excite = if info.sample_index < 8 {
        fast_noise(info.sample_index, state.noise_seed(0x5BE11_F00D)) * 1.0
    } else {
        0.0
    };
    let shell_ring = state.kick_shell_bp.process(shell_excite);
    // Slow exponential decay on top of the BP's natural ring.
    let shell_env = fast_exp(-t * 3.0 / (amp_decay * 0.7));
    let shell = shell_ring * shell_env * shell_amount;

    // ─── Parallel compression — lifts body, keeps transient ───────
    // Fast attack so we catch the kick's initial spike; medium
    // release so the body holds its energy through the decay.
    // Then mix the compressed signal parallel with the dry: the
    // dry preserves the transient shape, the compressed lifts the
    // sustain. This is the classic "drum bus" compression sound.
    let dry = body_shaped + click + shell;
    let atk = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.attack_s));
    let rel = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.release_s));
    state.kick_comp_env = peak_follow(state.kick_comp_env, dry, atk, rel);
    let comp_gain = compress_gain(state.kick_comp_env, pre.comp.threshold, pre.comp.ratio);
    let punchy = dry * pre.comp.dry + (dry * comp_gain) * pre.comp.wet;

    // Output stage: tape-style asymmetric soft clip for "glue."
    // `drive_out` pushes harder into the clip — the trap-kick
    // speaker-knock move.
    tape_sat(punchy * pre.drive_out) * info.gain * KICK_GAIN * pre.gain_trim
}
