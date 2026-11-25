use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::fast_exp;
use crate::voice::SampleInfo;
use weresocool_ast::ShakerParams;

// ═══════════════════════════════════════════════════════════════════════
// SHAKER — many small particles striking a shell.
//
// A shaker is not "noise with an envelope." It is a *cloud of impacts*,
// and the ear hears the granularity directly: the density of the cloud is
// what separates a maraca (few big seeds) from a cabasa (hundreds of tiny
// beads). Two mechanisms model that here, both cheap:
//
//   1. GRAIN — the band noise is amplitude-modulated by a sample-and-hold
//      random signal at `grain_period` samples. That is the micro-texture.
//   2. BURSTS — a handful of jittered exponential sub-hits inside the one
//      stroke. That is the macro-texture (particles do not land together).
//
// `tambourine` layers two high-Q ringing bands on top: the jingles.
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShakerPreset {
    // Macro centers.
    pub attack: f64,
    pub tone: f64,
    pub length: f64,
    // Formula coefficients.
    pub decay_k: (f64, f64),       // on length
    pub brightness_k: (f64, f64),  // on tone
    /// Multiplier on both band centers = k.0 + tone × k.1.
    pub band_shift_k: (f64, f64),
    // Direct param defaults.
    pub density: f64,
    pub jingle: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// How much the band centers follow the played note. Shakers are
    /// unpitched — `Fm` colours them, it does not transpose them.
    pub pitch_track: f64,
    /// Particle noise bands: (center Hz, Q, gain, decay multiplier) × 2.
    pub band_lo: (f64, f64, f64, f64),
    pub band_hi: (f64, f64, f64, f64),
    /// Shell resonance under the particles: (Hz, Q, gain).
    pub shell: (f64, f64, f64),
    /// Sample-and-hold grain period in samples (at 48 kHz) and its depth.
    /// Short period = fine sand; long period = big rattling seeds.
    pub grain_period: usize,
    pub grain_depth: f64,
    /// Macro sub-hits inside one stroke: count, spacing (s), spacing
    /// jitter (fraction), and per-burst level falloff.
    pub bursts: usize,
    pub burst_spacing: f64,
    pub burst_jitter: f64,
    pub burst_falloff: f64,
    /// Onset time constant (s) = k.0 + (1 − attack) × k.1.
    pub attack_tau_k: (f64, f64),
    /// Jingle rings: two (Hz, Q) bands and the decay multiplier for both.
    pub jingle_bp: ((f64, f64), (f64, f64)),
    pub jingle_decay: f64,
    pub gain_trim: f64,
}

pub(super) const SHAKER_WSC: ShakerPreset = ShakerPreset {
    attack: 0.5,
    tone: 0.5,
    length: 0.5,
    decay_k: (0.045, 0.115),
    brightness_k: (0.35, 0.60),
    band_shift_k: (0.75, 0.50),
    density: 0.55,
    jingle: 0.0,
    velocity_tilt: 0.45,
    pitch_track: 0.25,
    band_lo: (5200.0, 1.6, 1.00, 1.00),
    band_hi: (9800.0, 1.4, 0.85, 1.55),
    shell: (1500.0, 2.5, 0.22),
    grain_period: 9,
    grain_depth: 0.70,
    bursts: 3,
    burst_spacing: 0.0026,
    burst_jitter: 0.45,
    burst_falloff: 0.45,
    attack_tau_k: (0.0004, 0.0022),
    jingle_bp: ((7400.0, 26.0), (10600.0, 22.0)),
    jingle_decay: 0.30,
    gain_trim: 1.0,
};

/// tambourine: the jingles are the instrument. Two high-Q rings that carry
/// far longer than the particle cloud that excites them.
const SHAKER_TAMBOURINE: ShakerPreset = ShakerPreset {
    tone: 0.65,
    length: 0.6,
    decay_k: (0.030, 0.075),
    brightness_k: (0.50, 0.60),
    band_shift_k: (0.85, 0.50),
    density: 0.80,
    jingle: 1.0,
    band_lo: (5800.0, 1.5, 0.80, 1.10),
    band_hi: (10500.0, 1.3, 0.75, 1.60),
    shell: (2400.0, 3.0, 0.16),
    grain_period: 6,
    grain_depth: 0.85,
    bursts: 4,
    burst_spacing: 0.0022,
    burst_jitter: 0.60,
    burst_falloff: 0.50,
    attack_tau_k: (0.0002, 0.0012),
    jingle_bp: ((7100.0, 30.0), (10200.0, 26.0)),
    jingle_decay: 0.22,
    gain_trim: 0.932,
    ..SHAKER_WSC
};

/// maraca: few big seeds — coarse grain, dry, woody, short.
const SHAKER_MARACA: ShakerPreset = ShakerPreset {
    tone: 0.3,
    length: 0.35,
    decay_k: (0.030, 0.070),
    brightness_k: (0.22, 0.45),
    band_shift_k: (0.60, 0.45),
    density: 0.25,
    band_lo: (3600.0, 2.2, 1.10, 1.00),
    band_hi: (7200.0, 2.0, 0.55, 1.70),
    shell: (900.0, 2.2, 0.40),
    grain_period: 22,
    grain_depth: 0.95,
    bursts: 2,
    burst_spacing: 0.0042,
    burst_jitter: 0.50,
    burst_falloff: 0.45,
    attack_tau_k: (0.0006, 0.0030),
    gain_trim: 2.337,
    ..SHAKER_WSC
};

/// cabasa: hundreds of steel beads on a ribbed shell — the finest grain in
/// the family, bright, gritty, and slightly longer than a shaker.
const SHAKER_CABASA: ShakerPreset = ShakerPreset {
    attack: 0.75,
    tone: 0.7,
    decay_k: (0.055, 0.130),
    brightness_k: (0.55, 0.60),
    band_shift_k: (0.90, 0.50),
    density: 0.95,
    band_lo: (6400.0, 1.4, 0.95, 1.05),
    band_hi: (11500.0, 1.2, 1.00, 1.45),
    shell: (2000.0, 2.0, 0.14),
    grain_period: 4,
    grain_depth: 0.60,
    bursts: 4,
    burst_spacing: 0.0019,
    burst_jitter: 0.55,
    burst_falloff: 0.55,
    attack_tau_k: (0.0002, 0.0014),
    gain_trim: 0.669,
    ..SHAKER_WSC
};

/// 808: the machine's tick — narrowly band-limited, smooth (barely any
/// grain), very short. Closer to a filtered noise blip than a real shaker,
/// which is exactly what it was.
const SHAKER_808: ShakerPreset = ShakerPreset {
    tone: 0.55,
    length: 0.2,
    decay_k: (0.022, 0.048),
    brightness_k: (0.40, 0.50),
    band_shift_k: (0.80, 0.45),
    density: 0.05,
    band_lo: (5600.0, 3.2, 1.05, 1.05),
    band_hi: (9200.0, 3.0, 0.70, 1.50),
    shell: (1800.0, 3.5, 0.10),
    grain_period: 3,
    grain_depth: 0.10,
    bursts: 1,
    burst_spacing: 0.0040,
    burst_jitter: 0.10,
    burst_falloff: 1.0,
    attack_tau_k: (0.0002, 0.0010),
    gain_trim: 2.415,
    ..SHAKER_WSC
};

/// glass: a crystalline sprinkle — high tonal rings over a fine cloud.
const SHAKER_GLASS: ShakerPreset = ShakerPreset {
    tone: 0.9,
    length: 0.7,
    decay_k: (0.050, 0.120),
    brightness_k: (0.65, 0.55),
    band_shift_k: (1.05, 0.50),
    density: 0.7,
    jingle: 0.75,
    band_lo: (8000.0, 3.0, 0.70, 1.05),
    band_hi: (13500.0, 2.6, 0.85, 1.35),
    shell: (3600.0, 5.0, 0.18),
    grain_period: 5,
    grain_depth: 0.55,
    bursts: 3,
    burst_spacing: 0.0024,
    burst_jitter: 0.5,
    burst_falloff: 0.50,
    attack_tau_k: (0.0002, 0.0012),
    jingle_bp: ((9600.0, 34.0), (14200.0, 30.0)),
    jingle_decay: 0.18,
    gain_trim: 1.065,
    ..SHAKER_WSC
};

/// doom: a low dark rattle — bones in a box, not beads in a tube.
const SHAKER_DOOM: ShakerPreset = ShakerPreset {
    tone: 0.1,
    length: 0.75,
    decay_k: (0.070, 0.180),
    brightness_k: (0.10, 0.28),
    band_shift_k: (0.40, 0.35),
    density: 0.2,
    band_lo: (1600.0, 2.4, 1.20, 0.90),
    band_hi: (3400.0, 2.2, 0.45, 1.80),
    shell: (450.0, 2.4, 0.55),
    grain_period: 30,
    grain_depth: 1.0,
    bursts: 3,
    burst_spacing: 0.0060,
    burst_jitter: 0.55,
    burst_falloff: 0.45,
    attack_tau_k: (0.0010, 0.0040),
    gain_trim: 2.327,
    ..SHAKER_WSC
};

/// crush: a distorted industrial hiss — dense, saturated, harsh.
const SHAKER_CRUSH: ShakerPreset = ShakerPreset {
    attack: 0.9,
    tone: 0.75,
    decay_k: (0.040, 0.100),
    brightness_k: (0.70, 0.55),
    band_shift_k: (0.95, 0.50),
    density: 0.85,
    band_lo: (6000.0, 1.1, 1.35, 1.05),
    band_hi: (10800.0, 1.0, 1.30, 1.35),
    shell: (2200.0, 1.6, 0.30),
    grain_period: 7,
    grain_depth: 1.0,
    bursts: 4,
    burst_spacing: 0.0018,
    burst_jitter: 0.7,
    burst_falloff: 0.58,
    attack_tau_k: (0.0001, 0.0008),
    gain_trim: 0.457,
    ..SHAKER_WSC
};

/// air: a brushed wash — no grain, no impact, just breath.
const SHAKER_AIR: ShakerPreset = ShakerPreset {
    attack: 0.0,
    tone: 0.45,
    length: 0.8,
    decay_k: (0.090, 0.220),
    brightness_k: (0.30, 0.45),
    band_shift_k: (0.70, 0.45),
    density: 0.0,
    velocity_tilt: 0.7,
    band_lo: (4400.0, 1.2, 1.10, 0.85),
    band_hi: (8600.0, 1.1, 0.70, 1.30),
    shell: (1200.0, 1.8, 0.20),
    grain_period: 3,
    grain_depth: 0.05,
    bursts: 1,
    burst_spacing: 0.0060,
    burst_jitter: 0.0,
    burst_falloff: 1.0,
    attack_tau_k: (0.0090, 0.0250),
    gain_trim: 1.23,
    ..SHAKER_WSC
};

/// snap: a single ultra-tight tick — one burst, no tail.
const SHAKER_SNAP: ShakerPreset = ShakerPreset {
    attack: 1.0,
    tone: 0.7,
    length: 0.0,
    decay_k: (0.008, 0.020),
    brightness_k: (0.60, 0.50),
    band_shift_k: (0.95, 0.45),
    density: 0.35,
    band_lo: (6600.0, 1.8, 1.10, 1.10),
    band_hi: (11800.0, 1.6, 1.05, 1.30),
    shell: (2600.0, 2.4, 0.10),
    grain_period: 4,
    grain_depth: 0.40,
    bursts: 1,
    burst_spacing: 0.0020,
    burst_jitter: 0.0,
    burst_falloff: 1.0,
    attack_tau_k: (0.0001, 0.0006),
    gain_trim: 3.062,
    ..SHAKER_WSC
};

pub fn shaker_preset(name: Option<&str>) -> &'static ShakerPreset {
    match name {
        Some("tambourine") => &SHAKER_TAMBOURINE,
        Some("maraca") => &SHAKER_MARACA,
        Some("cabasa") => &SHAKER_CABASA,
        Some("808") => &SHAKER_808,
        Some("glass") => &SHAKER_GLASS,
        Some("doom") => &SHAKER_DOOM,
        Some("crush") => &SHAKER_CRUSH,
        Some("air") => &SHAKER_AIR,
        Some("snap") => &SHAKER_SNAP,
        _ => &SHAKER_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedShaker {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    pub decay: f64,
    pub density: f64,
    pub brightness: f64,
    pub jingle: f64,
    pub velocity_tilt: f64,
    /// Multiplier applied to both band centers (tone + note tracking + tune).
    pub band_shift: f64,
    pub attack_tau: f64,
    pub internal: &'static ShakerPreset,
}

pub fn resolve_shaker(params: Option<&ShakerParams>) -> ResolvedShaker {
    resolve_shaker_at(params, &STILL)
}

/// As [`resolve_shaker`], with this hit's moving macros.
pub fn resolve_shaker_at(params: Option<&ShakerParams>, off: &[f64; 8]) -> ResolvedShaker {
    let pre = shaker_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedShaker {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        decay: p(params.and_then(|x| x.decay), reach(length, pre.length, pre.decay_k.0 + pre.length * pre.decay_k.1, (0.005, 0.8), true)),
        density: m(off, args, live, "density", params.and_then(|x| x.density), pre.density),
        brightness: p(params.and_then(|x| x.brightness), reach(tone, pre.tone, pre.brightness_k.0 + pre.tone * pre.brightness_k.1, (0.05, 2.0), false)),
        jingle: p(params.and_then(|x| x.jingle), pre.jingle),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        band_shift: reach(tone, pre.tone, pre.band_shift_k.0 + pre.tone * pre.band_shift_k.1, (0.3, 2.5), true),
        attack_tau: reach(attack, pre.attack, pre.attack_tau_k.0 + (1.0 - pre.attack) * pre.attack_tau_k.1, (0.06, 5e-05), true),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// SHAKER — a cloud of impacts, not noise with an envelope.
//
// The ear hears granularity directly: what separates a maraca (a few
// big seeds) from a cabasa (hundreds of tiny beads) is the DENSITY of
// the impact cloud, not the filter. Two cheap mechanisms model it:
//
//   GRAIN   — the noise is amplitude-modulated by a sample-and-hold
//             random signal held for `grain_period` samples. Short
//             hold = fine sand; long hold = big rattling seeds.
//   BURSTS  — a handful of jittered sub-hits inside the one stroke,
//             because particles do not all land at the same instant.
//
// `tambourine` adds two high-Q rings that outlive the cloud exciting
// them: the jingles.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_shaker(params: &Option<ShakerParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    let t = info.sample_index as f64 / info.sample_rate;

    let note_freq = if info.frequency > 20.0 { info.frequency } else { DRUM_REF_FREQ };
    if state.resolved_shaker.is_none() {
        let rs = resolve_shaker_at(params.as_ref(), &state.macro_mod);
        let pre = rs.internal;
        // Unpitched: `tune`/`Fm` colour the bands, they do not
        // transpose them.
        let shift = rs.band_shift
            * rs.tune
            * (note_freq / DRUM_REF_FREQ).powf(pre.pitch_track);
        state.shaker_bp_low.bandpass(info.sample_rate, pre.band_lo.0 * shift, pre.band_lo.1);
        state.shaker_bp_high.bandpass(info.sample_rate, pre.band_hi.0 * shift, pre.band_hi.1);
        state.shaker_shell_bp.bandpass(info.sample_rate, pre.shell.0 * shift, pre.shell.1);
        state.shaker_jingle_1.bandpass(info.sample_rate, (pre.jingle_bp.0).0 * shift, (pre.jingle_bp.0).1);
        state.shaker_jingle_2.bandpass(info.sample_rate, (pre.jingle_bp.1).0 * shift, (pre.jingle_bp.1).1);
        state.onset = rs.onset;
        state.resolved_shaker = Some(rs);
    }
    let rs = state.resolved_shaker.unwrap();
    let pre = rs.internal;
    let decay = rs.decay;

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let bright_vel = rs.brightness * (0.55 + 0.85 * aggression * rs.velocity_tilt);
    // A hard shake throws the particles together — denser cloud,
    // faster onset. A soft one lets them spill.
    let density_vel = (rs.density * (0.60 + 0.75 * aggression)).clamp(0.0, 1.0);
    let attack_tau = (rs.attack_tau * (1.30 - 0.55 * aggression)).max(0.00005);

    // ─── Burst train — the macro grain ───────────────────────────
    let n = pre.bursts.max(1);
    let mut env = 0.0;
    let mut burst_start = 0.0;
    for k in 0..n {
        if t >= burst_start {
            let local = t - burst_start;
            let level = pre.burst_falloff.powi(k as i32);
            env += level
                * fast_exp(-local * 3.0 / decay)
                * (1.0 - fast_exp(-local / attack_tau));
        }
        let jit = state.phase_jitter(0x5AA4_0000 ^ (k as u64))
            / (std::f64::consts::PI / 15.0); // [-1, 1]
        burst_start += pre.burst_spacing * (1.0 + jit * pre.burst_jitter);
    }
    // Bursts overlap, so normalise by √n rather than n — matches how
    // uncorrelated impacts actually sum in level.
    env /= (n as f64).sqrt();

    // ─── Grain — the micro texture ───────────────────────────────
    // Sample-and-hold on a deterministic hash: free, reproducible,
    // and the hold length maps directly onto particle size.
    let idx = state.haas_index(info.sample_index);
    let hold = (pre.grain_period.max(1) as f64 * info.sample_rate / 48000.0).max(1.0)
        as usize;
    let sh = fast_noise(idx / hold, state.noise_seed(0x5AA4_6241));
    let grain = (1.0 + pre.grain_depth * density_vel * sh).max(0.0);

    let white = fast_noise(idx, state.noise_seed(0x5AA4_A11)) * grain;

    let lo = state.shaker_bp_low.process(white)
        * pre.band_lo.2
        * fast_exp(-t * 3.0 * pre.band_lo.3 / decay);
    let hi = state.shaker_bp_high.process(white)
        * pre.band_hi.2
        * bright_vel
        * fast_exp(-t * 3.0 * pre.band_hi.3 / decay);
    let shell = state.shaker_shell_bp.process(white) * pre.shell.2;
    let cloud = (lo + hi + shell) * env * onset_ramp(t);

    // ─── Jingles ─────────────────────────────────────────────────
    // Rung by the same particle cloud that drives the shells, but
    // with their own much slower decay — a tambourine's rings carry
    // long after the beads have stopped.
    let jingle = if rs.jingle > 0.0 {
        let ring_env = fast_exp(-t * 3.0 * pre.jingle_decay / decay);
        let exc = white * fast_exp(-t * 3.0 / decay);
        (state.shaker_jingle_1.process(exc) + state.shaker_jingle_2.process(exc) * 0.8)
            * ring_env
            * rs.jingle
            * onset_ramp(t)
    } else {
        0.0
    };

    tape_sat(cloud + jingle) * info.gain * SHAKER_GAIN * pre.gain_trim
}
