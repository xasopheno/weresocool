use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin, fast_tanh};
use crate::voice::SampleInfo;
use weresocool_ast::CowbellParams;

// ═══════════════════════════════════════════════════════════════════════
// COWBELL — struck metal with two strong, deliberately unrelated partials.
//
// The 808 recipe is two detuned square oscillators (~540 Hz and ~800 Hz,
// a ratio of about 1.48 — near a fifth but not one) through a bandpass
// with a fast attack and a two-stage decay. Squares would alias badly at
// these frequencies, so each partial is a soft-clipped sine instead: the
// shaper adds the odd harmonics that make it read as "square" while the
// series still dies off fast enough to stay clean.
//
// `acoustic` swaps the pure pair for four struck-metal partials, which is
// the difference between a drum machine and a real cowbell on a stand.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CowbellPreset {
    // Macro centers.
    pub tone: f64,
    pub length: f64,
    // Formula coefficients.
    pub decay_k: (f64, f64),          // on length
    pub attack_amount_k: (f64, f64),  // on tone
    // Direct param defaults.
    pub ratio: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Register anchor at the canonical `f: 60` header, and note tracking.
    /// A cowbell IS pitched, but not chromatically played — `pitch_track`
    /// 0.5 lets `Fm` move it musically without it chasing a bass line.
    pub base_pitch: f64,
    pub pitch_track: f64,
    /// Partial ratios (index 1 is replaced by the `ratio` param),
    /// amplitudes, and decay multipliers.
    pub partial_ratios: [f64; 4],
    pub partial_amps: [f64; 4],
    pub partial_decays: [f64; 4],
    /// Soft-clip drive on each partial. 0 = pure sine, higher = squarer.
    pub shape_drive: f64,
    /// Body bandpass (Hz, Q) — the hollow "cup" of the bell.
    pub bp: (f64, f64),
    /// Mallet click bandpass (Hz, Q) and ring make-up gain.
    pub click_bp: (f64, f64),
    pub click_gain: f64,
    /// Fast initial decay segment layered over the main one: (level, tau s).
    pub snap: (f64, f64),
    pub drive_out: f64,
    pub gain_trim: f64,
}

pub(super) const COWBELL_WSC: CowbellPreset = CowbellPreset {
    tone: 0.5,
    length: 0.5,
    decay_k: (0.15, 0.44),
    attack_amount_k: (0.30, 0.40),
    ratio: 1.48,
    velocity_tilt: 0.5,
    base_pitch: 560.0,
    pitch_track: 0.50,
    partial_ratios: [1.0, 1.48, 2.31, 3.17],
    partial_amps: [1.0, 0.85, 0.14, 0.06],
    partial_decays: [1.0, 1.15, 2.0, 2.8],
    shape_drive: 1.8,
    bp: (1250.0, 1.6),
    click_bp: (3600.0, 5.0),
    click_gain: 20.0,
    snap: (0.55, 0.012),
    drive_out: 1.0,
    gain_trim: 1.0,
};

/// 808: the iconic pair — hard square shaping, narrow band, nothing else.
const COWBELL_808: CowbellPreset = CowbellPreset {
    tone: 0.45,
    decay_k: (0.14, 0.40),
    attack_amount_k: (0.22, 0.32),
    ratio: 1.4815, // 800 / 540 — the original oscillator pair
    base_pitch: 540.0,
    partial_ratios: [1.0, 1.4815, 2.30, 3.15],
    partial_amps: [1.0, 0.95, 0.06, 0.02],
    partial_decays: [1.0, 1.0, 2.4, 3.2],
    shape_drive: 3.0,
    bp: (1100.0, 2.2),
    click_bp: (3200.0, 5.5),
    click_gain: 18.0,
    snap: (0.45, 0.010),
    gain_trim: 0.988,
    ..COWBELL_WSC
};

/// acoustic: real struck metal — four inharmonic partials, clangier, longer,
/// with an audible mallet.
const COWBELL_ACOUSTIC: CowbellPreset = CowbellPreset {
    tone: 0.6,
    length: 0.65,
    decay_k: (0.14, 0.40),
    attack_amount_k: (0.42, 0.45),
    ratio: 1.53,
    velocity_tilt: 0.7,
    base_pitch: 610.0,
    partial_ratios: [1.0, 1.53, 2.41, 3.62],
    partial_amps: [1.0, 0.72, 0.38, 0.22],
    partial_decays: [1.0, 1.3, 1.9, 2.6],
    shape_drive: 0.9,
    bp: (1600.0, 1.1),
    click_bp: (4400.0, 4.0),
    click_gain: 25.0,
    snap: (0.70, 0.016),
    gain_trim: 0.93,
    ..COWBELL_WSC
};

/// glass: a pure high bell — near-tonal partials, long clean ring, no shaping.
const COWBELL_GLASS: CowbellPreset = CowbellPreset {
    tone: 0.85,
    length: 0.9,
    decay_k: (0.22, 0.60),
    attack_amount_k: (0.25, 0.30),
    ratio: 2.0,
    base_pitch: 880.0,
    partial_ratios: [1.0, 2.0, 3.01, 4.02],
    partial_amps: [1.0, 0.55, 0.30, 0.18],
    partial_decays: [1.0, 1.15, 1.4, 1.7],
    shape_drive: 0.0,
    bp: (2600.0, 0.8),
    click_bp: (6000.0, 7.0),
    click_gain: 18.0,
    snap: (0.35, 0.008),
    gain_trim: 0.737,
    ..COWBELL_WSC
};

/// doom: a low tolling bell — deep partials, very long, dark band.
const COWBELL_DOOM: CowbellPreset = CowbellPreset {
    tone: 0.2,
    length: 0.95,
    decay_k: (0.30, 0.85),
    attack_amount_k: (0.14, 0.24),
    ratio: 1.41,
    base_pitch: 190.0,
    partial_ratios: [1.0, 1.41, 2.12, 2.94],
    partial_amps: [1.0, 0.62, 0.30, 0.16],
    partial_decays: [1.0, 1.25, 1.8, 2.4],
    shape_drive: 1.2,
    bp: (520.0, 1.2),
    click_bp: (1600.0, 4.0),
    click_gain: 16.0,
    snap: (0.40, 0.018),
    gain_trim: 0.898,
    ..COWBELL_WSC
};

/// crush: an anvil — hard drive, violently inharmonic, clipped output.
const COWBELL_CRUSH: CowbellPreset = CowbellPreset {
    tone: 0.7,
    length: 0.4,
    decay_k: (0.07, 0.22),
    attack_amount_k: (0.50, 0.45),
    ratio: 1.71,
    base_pitch: 640.0,
    partial_ratios: [1.0, 1.71, 2.63, 3.94],
    partial_amps: [1.0, 0.88, 0.55, 0.34],
    partial_decays: [1.0, 1.2, 1.6, 2.1],
    shape_drive: 5.0,
    bp: (1900.0, 0.9),
    click_bp: (4800.0, 3.5),
    click_gain: 29.0,
    snap: (0.80, 0.010),
    drive_out: 1.6,
    gain_trim: 0.519,
    ..COWBELL_WSC
};

/// air: a soft struck bell — no mallet, gentle onset, breathy body.
const COWBELL_AIR: CowbellPreset = CowbellPreset {
    tone: 0.4,
    length: 0.7,
    decay_k: (0.18, 0.45),
    attack_amount_k: (0.00, 0.08),
    ratio: 1.45,
    velocity_tilt: 0.75,
    base_pitch: 500.0,
    partial_amps: [1.0, 0.60, 0.18, 0.08],
    partial_decays: [1.0, 1.3, 2.1, 3.0],
    shape_drive: 0.3,
    bp: (1150.0, 1.0),
    click_bp: (2600.0, 3.0),
    click_gain: 10.0,
    snap: (0.18, 0.020),
    gain_trim: 1.105,
    ..COWBELL_WSC
};

/// snap: a metallic tick — the strike with the bell removed.
const COWBELL_SNAP: CowbellPreset = CowbellPreset {
    tone: 0.75,
    length: 0.03,
    decay_k: (0.016, 0.040),
    attack_amount_k: (0.55, 0.45),
    ratio: 1.62,
    base_pitch: 700.0,
    partial_amps: [1.0, 0.70, 0.22, 0.10],
    partial_decays: [1.0, 1.4, 2.2, 3.0],
    shape_drive: 2.4,
    bp: (2100.0, 1.4),
    click_bp: (4600.0, 5.0),
    click_gain: 27.0,
    snap: (0.85, 0.005),
    gain_trim: 2.355,
    ..COWBELL_WSC
};

pub fn cowbell_preset(name: Option<&str>) -> &'static CowbellPreset {
    match name {
        Some("808") => &COWBELL_808,
        Some("acoustic") => &COWBELL_ACOUSTIC,
        Some("glass") => &COWBELL_GLASS,
        Some("doom") => &COWBELL_DOOM,
        Some("crush") => &COWBELL_CRUSH,
        Some("air") => &COWBELL_AIR,
        Some("snap") => &COWBELL_SNAP,
        _ => &COWBELL_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedCowbell {
    /// `tone`'s multiplier on the cup and click resonances.
    pub tone_scale: f64,
    pub tune: f64,
    pub base_freq: f64,
    pub decay: f64,
    pub ratio: f64,
    pub attack_amount: f64,
    pub velocity_tilt: f64,
    pub internal: &'static CowbellPreset,
}

pub fn resolve_cowbell(params: Option<&CowbellParams>) -> ResolvedCowbell {
    resolve_cowbell_at(params, &STILL)
}

/// As [`resolve_cowbell`], with this hit's moving macros.
pub fn resolve_cowbell_at(params: Option<&CowbellParams>, off: &[f64; 8]) -> ResolvedCowbell {
    let pre = cowbell_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedCowbell {
        tune: p(params.and_then(|x| x.tune), 1.0),
        base_freq: 0.0, // filled in per note by the engine
        decay: p(params.and_then(|x| x.decay), reach(length, pre.length, pre.decay_k.0 + pre.length * pre.decay_k.1, (0.01, 2.5), true)),
        ratio: p(params.and_then(|x| x.ratio), pre.ratio),
        attack_amount: p(params.and_then(|x| x.attack_amount), reach(tone, pre.tone, pre.attack_amount_k.0 + pre.tone * pre.attack_amount_k.1, (0.0, 1.5), false)),
        // `tone` also moves the cup's resonance and the click with it.
        tone_scale: reach(tone, pre.tone, 1.0, (0.35, 2.8), true),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// COWBELL — struck metal with two deliberately unrelated partials.
//
// The 808 recipe is a pair of detuned squares (~540 and ~800 Hz — a
// ratio near a fifth but pointedly not one) through a bandpass with a
// fast attack and a two-stage decay. Real squares would alias badly
// up here, so each partial is a soft-clipped sine instead: the shaper
// supplies the odd harmonics that make it read as "square" while the
// series still dies off fast enough to stay clean. The shaping drive
// is scaled down on the upper partials, which both keeps their
// harmonics under Nyquist and matches how struck metal actually
// distributes its energy.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_cowbell(params: &Option<CowbellParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    let t = info.sample_index as f64 / info.sample_rate;

    let note_freq = if info.frequency > 20.0 { info.frequency } else { DRUM_REF_FREQ };
    if state.resolved_cowbell.is_none() {
        let mut rc = resolve_cowbell_at(params.as_ref(), &state.macro_mod);
        let pre = rc.internal;
        rc.base_freq =
            drum_register(pre.base_pitch, rc.tune, note_freq, pre.pitch_track);
        let track = rc.base_freq / pre.base_pitch;
        let top = info.sample_rate * 0.45;
        state.cowbell_bp.bandpass(info.sample_rate, (pre.bp.0 * track * rc.tone_scale).min(top), pre.bp.1);
        state
            .cowbell_click_bp
            .bandpass(info.sample_rate, (pre.click_bp.0 * track * rc.tone_scale).min(top), pre.click_bp.1);
        state.resolved_cowbell = Some(rc);
    }
    let rc = state.resolved_cowbell.unwrap();
    let pre = rc.internal;
    let f_base = rc.base_freq;
    let decay = rc.decay;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let click_vel = 0.30 + 1.15 * aggression * rc.velocity_tilt;
    // Struck harder = driven further into the shaper = clangier.
    let shape_vel = 0.55 + 0.85 * aggression;

    let nyquist = info.sample_rate * 0.5;
    let mut partials = 0.0;
    for i in 0..4 {
        let ratio = if i == 1 { rc.ratio } else { pre.partial_ratios[i] };
        let id = 0xC0B0_0000 ^ (i as u64).wrapping_mul(0x9E37);
        let freq = f_base * ratio * state.freq_jitter(id);
        if freq >= nyquist * 0.9 {
            continue;
        }
        let phase = TAU * freq * t + state.phase_jitter(id);
        let s = fast_sin(phase);
        // Cap the drive so the shaper's harmonic series stays under
        // Nyquist: a partial at f driven to D generates content out
        // to roughly 3·D·f.
        let headroom = (nyquist * 0.85 / (freq * 3.0)).clamp(0.0, 1.0);
        let d = pre.shape_drive * shape_vel * headroom / (1.0 + ratio * 0.6);
        let shaped = if d > 0.01 { fast_tanh(s * (1.0 + d)) } else { s };
        let env = fast_exp(-t * 3.0 * pre.partial_decays[i] / decay);
        partials += shaped * pre.partial_amps[i] * env;
    }

    // The "cup": a resonant bump mixed against the dry partials
    // rather than replacing them — a straight bandpass at the body
    // frequency would gut the fundamental it is supposed to sit on.
    let cup = state.cowbell_bp.process(partials);
    let body = partials * 0.55 + cup * 0.90;

    // Two-stage amplitude: a fast initial snap over the main decay.
    let main_env = fast_exp(-t * 3.0 / decay);
    let snap_env = pre.snap.0 * fast_exp(-t / pre.snap.1);
    let voiced = body * (main_env + snap_env);

    // Mallet click.
    let click_excite = if info.sample_index < 4 {
        let ramp = 1.0 - info.sample_index as f64 * 0.25;
        ramp + fast_noise(info.sample_index, state.noise_seed(0xC0B0_1CC0)) * 0.45
    } else {
        0.0
    };
    let click = state.cowbell_click_bp.process(click_excite)
        * rc.attack_amount
        * click_vel
        * pre.click_gain;

    tape_sat((voiced + click) * pre.drive_out)
        * info.gain
        * COWBELL_GAIN
        * pre.gain_trim
}
