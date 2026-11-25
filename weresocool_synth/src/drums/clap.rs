use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::fast_exp;
use crate::voice::SampleInfo;
use weresocool_ast::ClapParams;

// ═══════════════════════════════════════════════════════════════════════
// CLAP — noise burst train + resonant tail (the analog clap architecture)
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ClapPreset {
    // Macro centers.
    pub attack: f64,
    pub spread: f64,
    pub tone: f64,
    pub length: f64,
    // Formula coefficients.
    /// Burst envelope time constant (s) = k.0 − attack × k.1 (sharper when hot).
    pub burst_tau_k: (f64, f64),
    /// Spacing between bursts (s) = k.0 + spread × k.1.
    pub spacing_k: (f64, f64),
    /// Main bandpass center (Hz) = k.0 + tone × k.1.
    pub bp1_freq_k: (f64, f64),
    /// Upper band gain = k.0 + tone × k.1.
    pub bp2_gain_k: (f64, f64),
    /// Tail time constant (s) = k.0 + length × k.1.
    pub tail_k: (f64, f64),
    // Direct param defaults.
    pub saturation: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Number of bursts before the tail (3-4 typical).
    pub n_bursts: usize,
    /// Per-note random spacing jitter, fraction of spacing.
    pub spacing_jitter: f64,
    /// Each successive burst slightly louder — the last hit carries.
    pub burst_growth: f64,
    pub bp1_q: f64,
    /// Upper band: frequency ratio on bp1 and Q.
    pub bp2_ratio: f64,
    pub bp2_q: f64,
    /// Tail level relative to burst peak.
    pub tail_level: f64,
    pub drive_out: f64,
    pub gain_trim: f64,
}

pub(super) const CLAP_WSC: ClapPreset = ClapPreset {
    attack: 0.5,
    spread: 0.5,
    tone: 0.5,
    length: 0.5,
    burst_tau_k: (0.0050, 0.0025),
    spacing_k: (0.007, 0.007),
    bp1_freq_k: (950.0, 700.0),
    bp2_gain_k: (0.25, 0.55),
    tail_k: (0.055, 0.150),
    saturation: 0.35,
    velocity_tilt: 0.5,
    n_bursts: 4,
    spacing_jitter: 0.18,
    burst_growth: 1.12,
    bp1_q: 1.3,
    bp2_ratio: 2.3,
    bp2_q: 2.0,
    tail_level: 0.55,
    drive_out: 0.8,
    gain_trim: 1.0,
};

/// 808: the iconic spread clap — slower bursts, resonant ~1 kHz band,
/// generous reverb-ish tail.
const CLAP_808: ClapPreset = ClapPreset {
    spread: 0.6,
    length: 0.6,
    burst_tau_k: (0.0060, 0.0020),
    spacing_k: (0.009, 0.006),
    bp1_freq_k: (900.0, 500.0),
    bp2_gain_k: (0.15, 0.40),
    tail_k: (0.080, 0.160),
    spacing_jitter: 0.10,
    bp1_q: 1.8,
    tail_level: 0.65,
    gain_trim: 0.919,
    ..CLAP_WSC
};

/// 909: tighter and noisier — three fast bursts, brighter, shorter tail.
const CLAP_909: ClapPreset = ClapPreset {
    attack: 0.65,
    burst_tau_k: (0.0040, 0.0020),
    spacing_k: (0.006, 0.005),
    bp1_freq_k: (1100.0, 700.0),
    bp2_gain_k: (0.35, 0.55),
    tail_k: (0.045, 0.110),
    n_bursts: 3,
    spacing_jitter: 0.22,
    bp1_q: 1.1,
    tail_level: 0.50,
    drive_out: 0.9,
    gain_trim: 1.009,
    ..CLAP_WSC
};

/// trap: bright layered snap — wide top band, sharp bursts, medium tail.
const CLAP_TRAP: ClapPreset = ClapPreset {
    attack: 0.7,
    tone: 0.7,
    burst_tau_k: (0.0040, 0.0020),
    spacing_k: (0.006, 0.006),
    bp1_freq_k: (1200.0, 800.0),
    bp2_gain_k: (0.45, 0.60),
    tail_k: (0.060, 0.140),
    bp1_q: 1.2,
    bp2_ratio: 2.6,
    tail_level: 0.60,
    drive_out: 0.95,
    gain_trim: 0.606,
    ..CLAP_WSC
};

/// dust: lofi — dark, papery, short.
const CLAP_DUST: ClapPreset = ClapPreset {
    tone: 0.3,
    burst_tau_k: (0.0060, 0.0020),
    spacing_k: (0.008, 0.006),
    bp1_freq_k: (700.0, 400.0),
    bp2_gain_k: (0.10, 0.25),
    tail_k: (0.045, 0.100),
    spacing_jitter: 0.25,
    bp1_q: 1.6,
    tail_level: 0.45,
    saturation: 0.5,
    velocity_tilt: 0.3,
    gain_trim: 1.742,
    ..CLAP_WSC
};

/// glass: a bright sparkly clap — high resonant band, crisp bursts,
/// shimmering top, short-medium tail.
const CLAP_GLASS: ClapPreset = ClapPreset {
    tone: 0.75,
    burst_tau_k: (0.0045, 0.0020),
    spacing_k: (0.007, 0.006),
    bp1_freq_k: (1300.0, 800.0),
    bp2_gain_k: (0.45, 0.55),
    tail_k: (0.050, 0.110),
    bp1_q: 1.4,
    bp2_ratio: 2.6,
    tail_level: 0.45,
    saturation: 0.15,
    gain_trim: 1.045,
    ..CLAP_WSC
};

/// doom: a big dark slow clap — low resonant band, wide bursts, long
/// reverby tail. The cavernous hand-clap in a stairwell.
const CLAP_DOOM: ClapPreset = ClapPreset {
    attack: 0.4,
    spread: 0.6,
    tone: 0.2,
    length: 0.8,
    burst_tau_k: (0.0060, 0.0020),
    spacing_k: (0.010, 0.006),
    bp1_freq_k: (650.0, 350.0),
    bp2_gain_k: (0.10, 0.30),
    tail_k: (0.100, 0.180),
    bp1_q: 1.8,
    tail_level: 0.70,
    saturation: 0.40,
    drive_out: 0.85,
    gain_trim: 0.954,
    ..CLAP_WSC
};

/// crush: a distorted aggressive clap — saturation slammed, output driven
/// into the clipper. Buzzy and harsh.
const CLAP_CRUSH: ClapPreset = ClapPreset {
    attack: 0.6,
    tone: 0.6,
    burst_tau_k: (0.0045, 0.0020),
    spacing_k: (0.006, 0.005),
    bp1_freq_k: (1100.0, 700.0),
    bp2_gain_k: (0.45, 0.55),
    tail_k: (0.055, 0.120),
    bp1_q: 1.2,
    tail_level: 0.55,
    saturation: 0.85,
    drive_out: 1.4,
    gain_trim: 0.304,
    ..CLAP_WSC
};

/// air: a soft washy spread clap — wide scattered low-Q bursts, broad band,
/// long breathy tail. The room-clap reverb with barely any transient.
const CLAP_AIR: ClapPreset = ClapPreset {
    attack: 0.3,
    spread: 0.75,
    tone: 0.45,
    length: 0.75,
    burst_tau_k: (0.0070, 0.0015),
    spacing_k: (0.012, 0.007),
    bp1_freq_k: (800.0, 500.0),
    bp2_gain_k: (0.15, 0.30),
    tail_k: (0.110, 0.180),
    spacing_jitter: 0.10,
    bp1_q: 1.0,
    tail_level: 0.75,
    saturation: 0.15,
    velocity_tilt: 0.4,
    gain_trim: 0.8,
    ..CLAP_WSC
};

/// snap: a tight dry clap — only two fast bursts, bright band, very short
/// tail. A single sharp "pak", no spread.
const CLAP_SNAP: ClapPreset = ClapPreset {
    attack: 0.8,
    tone: 0.6,
    burst_tau_k: (0.0035, 0.0020),
    spacing_k: (0.005, 0.004),
    bp1_freq_k: (1250.0, 750.0),
    bp2_gain_k: (0.45, 0.55),
    tail_k: (0.030, 0.070),
    n_bursts: 2,
    bp1_q: 1.3,
    bp2_ratio: 2.6,
    tail_level: 0.35,
    saturation: 0.20,
    drive_out: 0.9,
    gain_trim: 1.782,
    ..CLAP_WSC
};

pub fn clap_preset(name: Option<&str>) -> &'static ClapPreset {
    match name {
        Some("808") => &CLAP_808,
        Some("909") => &CLAP_909,
        Some("trap") => &CLAP_TRAP,
        Some("dust") => &CLAP_DUST,
        Some("glass") => &CLAP_GLASS,
        Some("doom") => &CLAP_DOOM,
        Some("crush") => &CLAP_CRUSH,
        Some("air") => &CLAP_AIR,
        Some("snap") => &CLAP_SNAP,
        _ => &CLAP_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedClap {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    pub burst_tau: f64,
    pub spacing: f64,
    pub bp1_freq: f64,
    pub bp2_gain: f64,
    pub tail_tau: f64,
    pub saturation: f64,
    pub velocity_tilt: f64,
    pub internal: &'static ClapPreset,
}

pub fn resolve_clap(params: Option<&ClapParams>) -> ResolvedClap {
    resolve_clap_at(params, &STILL)
}

/// As [`resolve_clap`], with this hit's moving macros.
pub fn resolve_clap_at(params: Option<&ClapParams>, off: &[f64; 8]) -> ResolvedClap {
    let pre = clap_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let spread = m(off, args, live, "spread", params.and_then(|x| x.spread), pre.spread);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedClap {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        burst_tau: reach(attack, pre.attack, (pre.burst_tau_k.0 - pre.attack * pre.burst_tau_k.1).max(0.0008), (0.025, 0.0004), true),
        spacing: reach(spread, pre.spread, pre.spacing_k.0 + pre.spread * pre.spacing_k.1, (0.0015, 0.09), true),
        bp1_freq: reach(tone, pre.tone, pre.bp1_freq_k.0 + pre.tone * pre.bp1_freq_k.1, (400.0, 4000.0), true),
        bp2_gain: reach(tone, pre.tone, pre.bp2_gain_k.0 + pre.tone * pre.bp2_gain_k.1, (0.0, 1.5), false),
        tail_tau: reach(length, pre.length, pre.tail_k.0 + pre.length * pre.tail_k.1, (0.015, 0.8), true),
        saturation: p(params.and_then(|x| x.saturation), pre.saturation),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// CLAP — burst train + resonant tail (the analog clap recipe)
//
// A real clap is several hands striking within ~30 ms. Analog
// machines fake it with a retriggered fast noise envelope (the
// burst train) into a resonant ~1 kHz bandpass, then hold a
// longer noise tail ("the room"). The per-note spacing jitter
// means no two claps are the same — the burst rhythm itself is
// randomized, which is most of what makes a clap sound human.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_clap(params: &Option<ClapParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    if let Some(y) = crate::produced::clap(params.as_ref(), &info, state) {
        return y;
    }
    let t = info.sample_index as f64 / info.sample_rate;

    if state.resolved_clap.is_none() {
        let rc = resolve_clap_at(params.as_ref(), &state.macro_mod);
        let pre = rc.internal;
        let info_freq = if info.frequency > 20.0 { info.frequency } else { CLAP_DEFAULT_FREQ };
        let pitch = info_freq / CLAP_DEFAULT_FREQ;
        state.clap_bp1.bandpass(info.sample_rate, rc.bp1_freq * rc.tune * pitch, pre.bp1_q);
        state.clap_bp2.bandpass(info.sample_rate, rc.bp1_freq * rc.tune * pitch * pre.bp2_ratio, pre.bp2_q);
        state.onset = rc.onset;
        state.resolved_clap = Some(rc);
    }
    let rc = state.resolved_clap.unwrap();
    let pre = rc.internal;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    // Velocity: hot claps spit (sharper bursts, brighter top).
    let burst_tau = rc.burst_tau * (1.15 - 0.45 * aggression * rc.velocity_tilt);
    let bp2_vel = rc.bp2_gain * (0.5 + 0.9 * aggression);

    // ─── Burst-train envelope ─────────────────────────────────────
    // n_bursts retriggered exponentials with per-note jittered
    // spacing, each successive burst a touch louder, then a
    // longer tail from the last burst.
    let n = pre.n_bursts.max(1);
    let mut env = 0.0;
    let mut burst_start = 0.0;
    let mut last_start = 0.0;
    let mut last_level = 1.0;
    for k in 0..n {
        let jit = state.phase_jitter(0xC1A9_0000 ^ (k as u64))
            / (std::f64::consts::PI / 15.0); // [-1, 1]
        let spacing = rc.spacing * (1.0 + jit * pre.spacing_jitter);
        let level = pre.burst_growth.powi(k as i32);
        if t >= burst_start {
            let local = t - burst_start;
            // Each burst replaces the envelope (retrigger), the
            // hallmark sawtooth-envelope shape of analog claps.
            // Micro-ramped so the retrigger is not a step.
            env = level * fast_exp(-local / burst_tau) * onset_ramp(local);
            last_start = burst_start;
            last_level = level;
        }
        burst_start += spacing;
    }
    // Tail takes over after the final burst's fast decay.
    let since_last = (t - last_start).max(0.0);
    let tail = last_level * pre.tail_level * fast_exp(-since_last / rc.tail_tau);
    let env = env.max(tail);

    // ─── Noise through the clap bands ────────────────────────────
    // Per-voice seeds + Haas: claps are naturally WIDE (many
    // hands, different positions) so we keep full decorrelation.
    let idx = state.haas_index(info.sample_index);
    // One machine voice — mono noise; Haas alone gives stable width
    // (the original 808 clap is a mono circuit).
    let white = fast_noise(idx, (state.note_counter as u64).wrapping_mul(0xC1A9_F00D));
    let body = state.clap_bp1.process(white);
    let top = state.clap_bp2.process(white);
    let tone = (body + top * bp2_vel) * env;

    // Saturation rounds the burst peaks into each other —
    // glues the train into one perceived "clap".
    let sat = soft_saturate(tone * (1.0 + rc.saturation * 2.0), 1.0)
        * (1.0 + rc.saturation * 0.4);

    tape_sat(sat * pre.drive_out) * info.gain * CLAP_GAIN * pre.gain_trim
}
