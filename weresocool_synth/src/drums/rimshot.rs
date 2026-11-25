use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::fast_exp;
use crate::voice::SampleInfo;
use weresocool_ast::RimshotParams;

// ═══════════════════════════════════════════════════════════════════════
// RIMSHOT — two inharmonic resonator rings + click. Short and dry.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RimshotPreset {
    // Macro centers.
    pub tone: f64,
    pub length: f64,
    // Formula coefficients.
    /// Primary ring frequency (Hz) = k.0 + tone × k.1.
    pub ring_freq_k: (f64, f64),
    /// Ring decay time constant (s) = k.0 + length × k.1.
    pub ring_tau_k: (f64, f64),
    /// Upper ring gain = k.0 + tone × k.1.
    pub ring2_gain_k: (f64, f64),
    // Direct param defaults.
    pub attack_amount: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Upper ring frequency ratio (inharmonic — NOT an integer multiple).
    pub ring2_ratio: f64,
    pub ring_q: (f64, f64),
    /// Ring level balance (primary, upper) before ring2_gain.
    pub ring_mix: (f64, f64),
    pub gain_trim: f64,
}

pub(super) const RIMSHOT_WSC: RimshotPreset = RimshotPreset {
    tone: 0.5,
    length: 0.5,
    ring_freq_k: (500.0, 900.0),
    ring_tau_k: (0.018, 0.045),
    ring2_gain_k: (0.35, 0.55),
    attack_amount: 0.55,
    velocity_tilt: 0.5,
    ring2_ratio: 2.47,
    ring_q: (9.0, 7.0),
    ring_mix: (1.0, 0.7),
    gain_trim: 1.0,
};

/// 808: the tonal ping — higher, purer, slightly longer.
const RIMSHOT_808: RimshotPreset = RimshotPreset {
    tone: 0.7,
    ring_freq_k: (800.0, 1100.0),
    ring_tau_k: (0.022, 0.050),
    ring2_gain_k: (0.20, 0.35),
    attack_amount: 0.40,
    ring2_ratio: 2.10,
    ring_q: (14.0, 9.0),
    gain_trim: 0.967,
    ..RIMSHOT_WSC
};

/// 909: brighter click-forward rim — more stick, less ring.
const RIMSHOT_909: RimshotPreset = RimshotPreset {
    ring_freq_k: (650.0, 1000.0),
    ring_tau_k: (0.012, 0.030),
    ring2_gain_k: (0.45, 0.55),
    attack_amount: 0.62,
    ring2_ratio: 2.85,
    ring_q: (7.0, 5.5),
    gain_trim: 0.841,
    ..RIMSHOT_WSC
};

/// acoustic: the woody side-stick — low "tock", fast, soft click.
const RIMSHOT_ACOUSTIC: RimshotPreset = RimshotPreset {
    tone: 0.3,
    ring_freq_k: (380.0, 500.0),
    ring_tau_k: (0.020, 0.040),
    ring2_gain_k: (0.30, 0.40),
    attack_amount: 0.35,
    velocity_tilt: 0.7,
    ring2_ratio: 3.20,
    ring_q: (8.0, 6.0),
    ring_mix: (1.0, 0.5),
    gain_trim: 1.472,
    ..RIMSHOT_WSC
};

/// glass: a high pure bell-ping — near-octave tonal rings, very high Q,
/// long clean ring. The most musical, pitched rim.
const RIMSHOT_GLASS: RimshotPreset = RimshotPreset {
    tone: 0.85,
    ring_freq_k: (1100.0, 1300.0),
    ring_tau_k: (0.025, 0.055),
    ring2_gain_k: (0.20, 0.30),
    attack_amount: 0.35,
    ring2_ratio: 2.01,
    ring_q: (18.0, 13.0),
    ring_mix: (1.0, 0.55),
    gain_trim: 0.983,
    ..RIMSHOT_WSC
};

/// doom: a deep low tock — very low rings, long, woody. The floor-tom rim.
const RIMSHOT_DOOM: RimshotPreset = RimshotPreset {
    tone: 0.2,
    ring_freq_k: (280.0, 380.0),
    ring_tau_k: (0.022, 0.050),
    ring2_gain_k: (0.35, 0.40),
    attack_amount: 0.45,
    ring2_ratio: 2.95,
    ring_q: (9.0, 7.0),
    ring_mix: (1.0, 0.7),
    gain_trim: 1.857,
    ..RIMSHOT_WSC
};

/// crush: a gnarly clangy rim — strong, very inharmonic upper ring (ratio
/// 3.4) and a hard click. Metallic and dissonant.
const RIMSHOT_CRUSH: RimshotPreset = RimshotPreset {
    tone: 0.55,
    ring_freq_k: (550.0, 850.0),
    ring_tau_k: (0.014, 0.032),
    ring2_gain_k: (0.55, 0.55),
    attack_amount: 0.70,
    ring2_ratio: 3.40,
    ring_q: (6.0, 4.5),
    ring_mix: (1.0, 0.9),
    gain_trim: 0.585,
    ..RIMSHOT_WSC
};

/// air: a soft woody low click — gentle attack, mid-low ring, recessed upper.
/// The brushed side-stick.
const RIMSHOT_AIR: RimshotPreset = RimshotPreset {
    tone: 0.35,
    ring_freq_k: (400.0, 550.0),
    ring_tau_k: (0.018, 0.038),
    ring2_gain_k: (0.20, 0.30),
    attack_amount: 0.25,
    velocity_tilt: 0.6,
    ring2_ratio: 2.80,
    ring_q: (7.0, 5.0),
    ring_mix: (1.0, 0.5),
    gain_trim: 1.4,
    ..RIMSHOT_WSC
};

/// snap: a tight bright click-rim — very short rings, click-forward. A dry
/// "tk" with almost no sustain.
const RIMSHOT_SNAP: RimshotPreset = RimshotPreset {
    tone: 0.7,
    ring_freq_k: (750.0, 1100.0),
    ring_tau_k: (0.008, 0.018),
    ring2_gain_k: (0.45, 0.50),
    attack_amount: 0.72,
    ring2_ratio: 2.75,
    ring_q: (8.0, 6.0),
    ring_mix: (1.0, 0.6),
    gain_trim: 0.73,
    ..RIMSHOT_WSC
};

pub fn rimshot_preset(name: Option<&str>) -> &'static RimshotPreset {
    match name {
        Some("808") => &RIMSHOT_808,
        Some("909") => &RIMSHOT_909,
        Some("acoustic") => &RIMSHOT_ACOUSTIC,
        Some("glass") => &RIMSHOT_GLASS,
        Some("doom") => &RIMSHOT_DOOM,
        Some("crush") => &RIMSHOT_CRUSH,
        Some("air") => &RIMSHOT_AIR,
        Some("snap") => &RIMSHOT_SNAP,
        _ => &RIMSHOT_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedRimshot {
    pub tune: f64,
    pub ring_freq: f64,
    pub ring_tau: f64,
    pub ring2_gain: f64,
    pub attack_amount: f64,
    pub velocity_tilt: f64,
    pub internal: &'static RimshotPreset,
}

pub fn resolve_rimshot(params: Option<&RimshotParams>) -> ResolvedRimshot {
    resolve_rimshot_at(params, &STILL)
}

/// As [`resolve_rimshot`], with this hit's moving macros.
pub fn resolve_rimshot_at(params: Option<&RimshotParams>, off: &[f64; 8]) -> ResolvedRimshot {
    let pre = rimshot_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedRimshot {
        tune: p(params.and_then(|x| x.tune), 1.0),
        ring_freq: reach(tone, pre.tone, pre.ring_freq_k.0 + pre.tone * pre.ring_freq_k.1, (200.0, 4000.0), true),
        ring_tau: reach(length, pre.length, pre.ring_tau_k.0 + pre.length * pre.ring_tau_k.1, (0.002, 0.6), true),
        ring2_gain: reach(tone, pre.tone, pre.ring2_gain_k.0 + pre.tone * pre.ring2_gain_k.1, (0.0, 1.5), false),
        attack_amount: p(params.and_then(|x| x.attack_amount), pre.attack_amount),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// RIMSHOT — stick on rim+head: two inharmonic resonator rings
// (the woody/metallic "tock") + a sharp click. Very short, dry.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_rimshot(params: &Option<RimshotParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    if let Some(y) = crate::produced::rimshot(params.as_ref(), &info, state) {
        return y;
    }
    let t = info.sample_index as f64 / info.sample_rate;

    if state.resolved_rimshot.is_none() {
        let rr = resolve_rimshot_at(params.as_ref(), &state.macro_mod);
        let pre = rr.internal;
        let info_freq = if info.frequency > 20.0 { info.frequency } else { RIMSHOT_DEFAULT_FREQ };
        let pitch = info_freq / RIMSHOT_DEFAULT_FREQ;
        state.rim_bp1.bandpass(info.sample_rate, rr.ring_freq * rr.tune * pitch, pre.ring_q.0);
        state.rim_bp2.bandpass(info.sample_rate, rr.ring_freq * rr.tune * pitch * pre.ring2_ratio, pre.ring_q.1);
        state.resolved_rimshot = Some(rr);
    }
    let rr = state.resolved_rimshot.unwrap();
    let pre = rr.internal;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let click_vel = 0.35 + 1.2 * aggression * rr.velocity_tilt;

    // Impulse + brief noise chatter excites both resonators;
    // their Q does the ringing, an outer exponential bounds the
    // length (`length` macro).
    let excite = if info.sample_index < 3 {
        1.0 - info.sample_index as f64 * 0.3
            + fast_noise(info.sample_index, state.noise_seed(0x4131_BEEF)) * 0.4
    } else {
        0.0
    };
    let ring_env = fast_exp(-t / rr.ring_tau);
    let ring1 = state.rim_bp1.process(excite) * pre.ring_mix.0;
    let ring2 = state.rim_bp2.process(excite) * pre.ring_mix.1 * rr.ring2_gain;
    // The TOCK must clearly carry — a click 10× the ring reads
    // as a bare pop, especially hard-panned.
    let rings = (ring1 + ring2) * ring_env * 34.0;

    // Stick click — 1 ms of bright noise.
    let click_env = fast_exp(-t / 0.0010);
    let click = bright_noise(state.haas_index(info.sample_index),
                              (state.note_counter as u64).wrapping_mul(0x4131_F00D))
        * click_env * rr.attack_amount * click_vel * 0.65
        * onset_ramp(t);

    tape_sat(rings + click) * info.gain * RIMSHOT_GAIN * pre.gain_trim
}
