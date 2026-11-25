use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::fast_sin;
use crate::voice::SampleInfo;
use weresocool_ast::HiHatParams;

// ═══════════════════════════════════════════════════════════════════════
// HIHAT (closed + open share a preset; open only changes decay coefficients)
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HiHatPreset {
    // Macro centers.
    pub attack: f64,
    pub metal: f64,
    pub length: f64,
    // Formula coefficients.
    /// decay_rate = base + (1 − length) × range; (closed, open) pairs.
    pub decay_closed_k: (f64, f64),
    pub decay_open_k: (f64, f64),
    pub shimmer_k: (f64, f64),       // on metal
    pub brightness_k: (f64, f64),    // on metal
    pub attack_amount_k: (f64, f64), // on attack
    pub pitch_drop_k: (f64, f64),    // on attack
    // Direct param defaults.
    pub ping_amount: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// Cymbal "size": multiplies all 22 mode ratios (>1 = smaller/brighter).
    pub mode_freq_scale: f64,
    /// Spectral tilt across the mode bank: amp ×= tilt^(i/21). 1.0 neutral,
    /// >1 favors high modes (909 sizzle), <1 darkens (808 square-bank).
    pub mode_amp_tilt: f64,
    /// Nonlinear modal coupling drive (today: 0.06).
    pub coupling: f64,
    /// Air noise bands: (center Hz, Q, gain, decay multiplier) × 2.
    pub air_lo: (f64, f64, f64, f64),
    pub air_hi: (f64, f64, f64, f64),
    /// Shimmer/air blend (today: 0.45 / 0.55).
    pub mix: (f64, f64),
    /// Highpass keeping modes out of the kick band (Hz).
    pub hp_cutoff: f64,
    /// Ping: freq multiplier on f_base, clamp range, decay tau (s).
    pub ping_freq_mult: f64,
    pub ping_clamp: (f64, f64),
    pub ping_tau: f64,
    pub gain_trim: f64,
}

pub(super) const HIHAT_WSC: HiHatPreset = HiHatPreset {
    attack: 0.5,
    metal: 0.5,
    length: 0.5,
    decay_closed_k: (30.0, 18.0),
    decay_open_k: (6.0, 4.0),
    shimmer_k: (0.9, 0.4),
    brightness_k: (0.5, 0.6),
    attack_amount_k: (0.15, 0.35),
    pitch_drop_k: (0.008, 0.016),
    ping_amount: 0.18,
    velocity_tilt: 0.4,
    mode_freq_scale: 1.0,
    mode_amp_tilt: 1.0,
    coupling: 0.06,
    air_lo: (6000.0, 4.0, 1.6, 0.85),
    air_hi: (11000.0, 3.0, 1.2, 1.55),
    mix: (0.45, 0.55),
    hp_cutoff: 1500.0,
    ping_freq_mult: 4.5,
    ping_clamp: (1800.0, 3500.0),
    ping_tau: 0.0030,
    gain_trim: 1.0,
};

/// 808: dark metallic square-bank character — low modes favored, less air.
const HIHAT_808: HiHatPreset = HiHatPreset {
    decay_closed_k: (34.0, 18.0),
    decay_open_k: (7.0, 4.0),
    shimmer_k: (0.85, 0.30),
    brightness_k: (0.40, 0.45),
    attack_amount_k: (0.10, 0.25),
    ping_amount: 0.10,
    mode_freq_scale: 1.06,
    mode_amp_tilt: 0.55,
    coupling: 0.04,
    air_lo: (5200.0, 4.5, 1.3, 0.90),
    air_hi: (9500.0, 3.5, 0.8, 1.60),
    mix: (0.55, 0.45),
    ping_freq_mult: 4.0,
    gain_trim: 1.801,
    ..HIHAT_WSC
};

/// 909: bright noisy sizzle — air-forward, high modes up, crisp attack.
const HIHAT_909: HiHatPreset = HiHatPreset {
    attack: 0.65,
    decay_closed_k: (28.0, 16.0),
    decay_open_k: (5.5, 3.5),
    shimmer_k: (0.95, 0.40),
    brightness_k: (0.65, 0.60),
    attack_amount_k: (0.25, 0.40),
    ping_amount: 0.12,
    mode_amp_tilt: 1.6,
    coupling: 0.05,
    air_lo: (6800.0, 3.5, 1.8, 0.85),
    air_hi: (12000.0, 2.8, 1.7, 1.45),
    mix: (0.35, 0.65),
    gain_trim: 0.63,
    ..HIHAT_WSC
};

/// trap: the tight tick for hat rolls — very fast decay, strong attack.
const HIHAT_TRAP: HiHatPreset = HiHatPreset {
    attack: 0.7,
    decay_closed_k: (44.0, 22.0),
    decay_open_k: (8.0, 5.0),
    shimmer_k: (0.95, 0.40),
    brightness_k: (0.60, 0.55),
    attack_amount_k: (0.30, 0.40),
    pitch_drop_k: (0.012, 0.020),
    ping_amount: 0.25,
    velocity_tilt: 0.6,
    mode_freq_scale: 1.12,
    mode_amp_tilt: 1.3,
    air_lo: (6500.0, 4.0, 1.5, 0.90),
    air_hi: (11500.0, 3.0, 1.4, 1.50),
    mix: (0.40, 0.60),
    ping_freq_mult: 5.0,
    ping_clamp: (2200.0, 4000.0),
    ping_tau: 0.0024,
    gain_trim: 0.989,
    ..HIHAT_WSC
};

/// acoustic: a looser, live pair — longer ring, more modal beating.
const HIHAT_ACOUSTIC: HiHatPreset = HiHatPreset {
    attack: 0.4,
    decay_closed_k: (22.0, 14.0),
    decay_open_k: (4.5, 3.0),
    shimmer_k: (0.90, 0.40),
    brightness_k: (0.55, 0.55),
    attack_amount_k: (0.10, 0.25),
    ping_amount: 0.08,
    velocity_tilt: 0.6,
    coupling: 0.09,
    air_lo: (5800.0, 3.5, 1.5, 0.80),
    air_hi: (10500.0, 2.8, 1.1, 1.40),
    mix: (0.50, 0.50),
    gain_trim: 0.946,
    ..HIHAT_WSC
};

/// dust: lofi — air pulled down, dark modes, thin and papery.
const HIHAT_DUST: HiHatPreset = HiHatPreset {
    metal: 0.35,
    decay_closed_k: (34.0, 18.0),
    decay_open_k: (7.0, 4.0),
    shimmer_k: (0.85, 0.30),
    brightness_k: (0.35, 0.40),
    attack_amount_k: (0.10, 0.20),
    ping_amount: 0.06,
    velocity_tilt: 0.3,
    mode_amp_tilt: 0.5,
    coupling: 0.04,
    air_lo: (5000.0, 4.5, 1.0, 0.95),
    air_hi: (8800.0, 3.5, 0.5, 1.70),
    mix: (0.50, 0.50),
    hp_cutoff: 1800.0,
    gain_trim: 2.229,
    ..HIHAT_WSC
};

/// glass: a tiny bright cymbal — high mode scale, extreme upper tilt, lots
/// of sparkling air, long ring. The brightest, most crystalline hat.
const HIHAT_GLASS: HiHatPreset = HiHatPreset {
    metal: 0.75,
    length: 0.6,
    decay_closed_k: (22.0, 16.0),
    decay_open_k: (4.0, 3.0),
    shimmer_k: (0.95, 0.45),
    brightness_k: (0.75, 0.62),
    ping_amount: 0.12,
    mode_freq_scale: 1.20,
    mode_amp_tilt: 2.0,
    coupling: 0.04,
    air_lo: (7500.0, 3.5, 1.7, 0.85),
    air_hi: (14000.0, 2.5, 1.7, 1.55),
    mix: (0.40, 0.60),
    hp_cutoff: 1800.0,
    ping_freq_mult: 5.5,
    gain_trim: 0.621,
    ..HIHAT_WSC
};

/// doom: a huge dark gong-plate — large size (mode scale 0.85), dark tilt,
/// heavy clangy beating (coupling 0.12), very long. Cavernous, not crisp.
const HIHAT_DOOM: HiHatPreset = HiHatPreset {
    metal: 0.5,
    length: 0.75,
    decay_closed_k: (20.0, 14.0),
    decay_open_k: (3.5, 2.5),
    shimmer_k: (0.85, 0.35),
    brightness_k: (0.35, 0.40),
    ping_amount: 0.06,
    mode_freq_scale: 0.85,
    mode_amp_tilt: 0.55,
    coupling: 0.12,
    air_lo: (4500.0, 3.5, 1.6, 0.92),
    air_hi: (8000.0, 2.8, 1.1, 1.55),
    mix: (0.58, 0.42),
    hp_cutoff: 1000.0,
    gain_trim: 1.017,
    ..HIHAT_WSC
};

/// crush: a harsh clangy cymbal — maxed modal coupling (0.16) so the modes
/// intermodulate into a metallic clang, bright and noisy. The trash-can hat.
const HIHAT_CRUSH: HiHatPreset = HiHatPreset {
    attack: 0.7,
    metal: 0.7,
    decay_closed_k: (30.0, 18.0),
    decay_open_k: (5.5, 3.5),
    shimmer_k: (0.98, 0.45),
    brightness_k: (0.70, 0.60),
    attack_amount_k: (0.30, 0.40),
    ping_amount: 0.20,
    mode_freq_scale: 1.05,
    mode_amp_tilt: 1.3,
    coupling: 0.16,
    air_lo: (6000.0, 4.5, 1.9, 0.88),
    air_hi: (11000.0, 3.5, 1.7, 1.50),
    mix: (0.45, 0.55),
    ping_freq_mult: 5.0,
    gain_trim: 0.84,
    ..HIHAT_WSC
};

/// air: pure breath — modes pulled way down (tilt 0.6) so the air bands
/// dominate (mix .70 toward air, air gains boosted), soft attack, long wash.
/// A whispered cymbal, almost no metallic ping.
const HIHAT_AIR: HiHatPreset = HiHatPreset {
    attack: 0.15,
    metal: 0.4,
    length: 0.6,
    decay_closed_k: (24.0, 14.0),
    decay_open_k: (3.5, 2.5),
    shimmer_k: (0.90, 0.35),
    brightness_k: (0.45, 0.45),
    attack_amount_k: (0.05, 0.15),
    ping_amount: 0.03,
    velocity_tilt: 0.4,
    mode_freq_scale: 0.95,
    mode_amp_tilt: 0.6,
    coupling: 0.08,
    air_lo: (5500.0, 3.0, 2.0, 0.80),
    air_hi: (10000.0, 2.4, 1.6, 1.40),
    mix: (0.30, 0.70),
    hp_cutoff: 1400.0,
    gain_trim: 0.493,
    ..HIHAT_WSC
};

/// snap: a tiny dry tick — fastest decay of any hat, strong attack, bright.
/// All click, no wash — the inverse of `air`.
const HIHAT_SNAP: HiHatPreset = HiHatPreset {
    attack: 0.8,
    metal: 0.55,
    decay_closed_k: (52.0, 24.0),
    decay_open_k: (9.0, 5.0),
    shimmer_k: (0.95, 0.40),
    brightness_k: (0.62, 0.55),
    attack_amount_k: (0.30, 0.40),
    pitch_drop_k: (0.012, 0.020),
    ping_amount: 0.22,
    velocity_tilt: 0.6,
    mode_freq_scale: 1.15,
    mode_amp_tilt: 1.4,
    coupling: 0.04,
    air_lo: (6800.0, 4.2, 1.4, 0.92),
    air_hi: (12000.0, 3.2, 1.3, 1.48),
    mix: (0.42, 0.58),
    ping_freq_mult: 5.2,
    ping_clamp: (2200.0, 4200.0),
    ping_tau: 0.0022,
    gain_trim: 1.188,
    ..HIHAT_WSC
};

pub fn hihat_preset(name: Option<&str>) -> &'static HiHatPreset {
    match name {
        Some("808") => &HIHAT_808,
        Some("909") => &HIHAT_909,
        Some("trap") => &HIHAT_TRAP,
        Some("acoustic") => &HIHAT_ACOUSTIC,
        Some("dust") => &HIHAT_DUST,
        Some("glass") => &HIHAT_GLASS,
        Some("doom") => &HIHAT_DOOM,
        Some("crush") => &HIHAT_CRUSH,
        Some("air") => &HIHAT_AIR,
        Some("snap") => &HIHAT_SNAP,
        _ => &HIHAT_WSC,
    }
}

/// 22-mode cymbal table — first 22 Bessel-function zeros for a circular
/// plate, with intentional close pairs for *beating*. `(ratio, base_amp,
/// decay_mult)`. Per-preset character comes from `mode_freq_scale` (size)
/// and `mode_amp_tilt` (spectral tilt) applied at resolution; brightness
/// continues to scale modes 8+ per-sample (velocity-driven).
pub const HIHAT_MODES: [(f64, f64, f64); 22] = [
    (1.000, 0.14, 1.0),
    (1.594, 0.18, 1.3),
    (1.612, 0.13, 1.35), // beats with 1.594
    (2.135, 0.16, 1.7),
    (2.295, 0.18, 1.9),
    (2.310, 0.12, 1.95), // beats with 2.295
    (2.653, 0.15, 2.3),
    (2.917, 0.14, 2.7),
    (3.156, 0.13, 3.1),
    (3.500, 0.11, 3.6),
    (3.598, 0.09, 3.7), // beats with 3.500
    (3.652, 0.08, 3.8), // beats with 3.598
    (4.060, 0.09, 4.4),
    (4.131, 0.07, 4.5), // beats with 4.060
    (4.601, 0.08, 5.2),
    (4.832, 0.07, 5.5),
    (5.158, 0.06, 6.0),
    (5.412, 0.05, 6.5),
    (5.872, 0.05, 7.0),
    (6.205, 0.04, 7.7),
    (6.560, 0.04, 8.4),
    (6.957, 0.03, 9.2),
];

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedHiHat {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    /// `metal`'s multiplier on the air bands and the mode highpass.
    pub metal_scale: f64,
    pub tune: f64,
    pub decay_rate: f64,
    pub shimmer: f64,
    pub brightness: f64,
    pub attack_amount: f64,
    pub ping_amount: f64,
    pub pitch_drop: f64,
    pub velocity_tilt: f64,
    /// Per-mode amplitudes with the preset's spectral tilt baked in
    /// (`base_amp × mode_amp_tilt^(i/21)`) — precomputed because the mode
    /// loop runs per sample and `powf` is not free.
    pub mode_amp: [f64; 22],
    pub internal: &'static HiHatPreset,
}

pub fn resolve_hihat(params: Option<&HiHatParams>, open: bool) -> ResolvedHiHat {
    resolve_hihat_at(params, open, &STILL)
}

/// As [`resolve_hihat`], with this hit's moving macros.
pub fn resolve_hihat_at(params: Option<&HiHatParams>, open: bool, off: &[f64; 8]) -> ResolvedHiHat {
    let pre = hihat_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let metal = m(off, args, live, "metal", params.and_then(|x| x.metal), pre.metal);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    let decay_k = if open { pre.decay_open_k } else { pre.decay_closed_k };
    let mut mode_amp = [0.0; 22];
    for (i, (_, base_amp, _)) in HIHAT_MODES.iter().enumerate() {
        mode_amp[i] = base_amp * pre.mode_amp_tilt.powf(i as f64 / 21.0);
    }
    ResolvedHiHat {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        decay_rate: p(params.and_then(|x| x.decay_rate), reach(length, pre.length, decay_k.0 + (1.0 - pre.length) * decay_k.1, if open { (40.0, 1.2) } else { (150.0, 3.0) }, true)),
        shimmer: p(params.and_then(|x| x.shimmer), reach(metal, pre.metal, pre.shimmer_k.0 + pre.metal * pre.shimmer_k.1, (0.5, 1.8), false)),
        brightness: p(params.and_then(|x| x.brightness), reach(metal, pre.metal, pre.brightness_k.0 + pre.metal * pre.brightness_k.1, (0.05, 2.0), false)),
        attack_amount: p(params.and_then(|x| x.attack_amount), reach(attack, pre.attack, pre.attack_amount_k.0 + pre.attack * pre.attack_amount_k.1, (0.0, 1.5), false)),
        ping_amount: p(params.and_then(|x| x.ping_amount), pre.ping_amount),
        pitch_drop: p(params.and_then(|x| x.pitch_drop), reach(attack, pre.attack, pre.pitch_drop_k.0 + pre.attack * pre.pitch_drop_k.1, (0.0, 0.08), false)),
        // `metal` also moves where the metal sits: the air bands and the
        // highpass over the modes, together, up to an octave down or more
        // than an octave up.
        metal_scale: reach(metal, pre.metal, 1.0, (0.35, 2.2), true),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        mode_amp,
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// HIHAT — dense modal cymbal model + bandpassed metallic noise
//
// Real cymbals have *dozens* of significant modes at inharmonic
// ratios (Chladni patterns on a circular plate). Six sines, like
// the previous version, sounds like a tuned bell — not a hihat.
// This version uses 10 modes at carefully chosen inharmonic ratios
// (no integer relations), plus a comb-stage "metal noise" gated by
// the modal envelope so the noise contribution decays *with* the
// metal instead of leaking out behind it.
//
// The 10 ratios come from a stretched golden-mean inspired set
// chosen so no two are within 5% of any integer ratio — this is
// what creates the dense, atonal "tssssh" we associate with
// cymbals.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_hihat(open: &bool, params: &Option<HiHatParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    if let Some(y) = crate::produced::hihat(*open, params.as_ref(), &info, state) {
        return y;
    }
    let t = info.sample_index as f64 / info.sample_rate;

    // ─── Per-note resolution + filter setup ───────────────────────
    // Bandpass cascade on noise = metallic "tssh." The mode
    // highpass uses TPT SVF; we don't sweep it (cymbals don't),
    // but the TPT version is more numerically robust for the
    // very high cutoff we run. Air band centers/Qs are preset
    // knobs (808 is darker, 909 airier).
    let info_freq = if info.frequency > 20.0 { info.frequency } else { HIHAT_DEFAULT_FREQ };
    if state.resolved_hihat.is_none() {
        let rh = resolve_hihat_at(params.as_ref(), *open, &state.macro_mod);
        let pre = rh.internal;
        let top = info.sample_rate * 0.45;
        state.hihat_bp_low.bandpass(info.sample_rate, (pre.air_lo.0 * rh.metal_scale).min(top), pre.air_lo.1);
        state.hihat_bp_high.bandpass(info.sample_rate, (pre.air_hi.0 * rh.metal_scale).min(top), pre.air_hi.1);
        state.coupling_z = 0.0;
        state.onset = rh.onset;
        state.resolved_hihat = Some(rh);
    }
    let rh = state.resolved_hihat.unwrap();
    let pre = rh.internal;
    let (tune, decay_rate, shimmer_mult) = (rh.tune, rh.decay_rate, rh.shimmer);
    let (brightness, attack_amount) = (rh.brightness, rh.attack_amount);
    let (ping_amount, pitch_drop) = (rh.ping_amount, rh.pitch_drop);

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let brightness_vel = brightness * (0.55 + 0.85 * aggression * rh.velocity_tilt);
    let attack_vel = 0.35 + 1.20 * aggression;
    let ping_vel = 0.15 + 1.30 * aggression;

    // Every exponential this voice needs, stepped in one pass —
    // the order here is the cache's contract, matching the reads
    // below.
    let env_rates = [
        6.0,
        decay_rate * pre.air_lo.3,
        decay_rate * pre.air_hi.3,
        1.0 / pre.ping_tau,
        1.0 / 0.0015,
    ];
    state.sync_envs(ENV_KIND_HIHAT, &env_rates, info.sample_rate, info.sample_index);
    let env = state.env_val;

    // Slight pitch droop — cymbals lose high-end energy first.
    let pitch_drop_mult = 1.0 + pitch_drop * env[0];
    let base_freq = info_freq * tune * shimmer_mult * pitch_drop_mult;

    // 22-mode cymbal — first 22 Bessel-function zeros for a circular
    // plate (the actual physics of cymbal vibration), with three
    // intentional close pairs to create *beating*. Real cymbals have
    // 50-100 modes; 22 is plenty for perceptual realism while
    // keeping the compute reasonable. The table lives in
    // `presets::HIHAT_MODES`; the preset bends it via
    // `mode_freq_scale` (cymbal size) and the per-note tilted
    // amplitudes in `rh.mode_amp`. Brightness keeps scaling
    // modes 8+ per-sample (it's velocity-driven).
    //
    // Each mode also receives a tiny phase modulation from
    // `coupling_z` — the sum of the previous sample's mode outputs.
    // This is the nonlinear coupling that makes modes "talk to each
    // other" and creates the alive, shimmering character of real
    // metal instead of a static stacked-sines chord.
    let coupling_drive = state.coupling_z * pre.coupling;

    // Per-note constants (mode multipliers, phase jitter, decay
    // envelopes) come from the cache; per sample only the moving
    // base frequency and the coupling phase change. `w` folds
    // `TAU · base_freq · t` so each mode costs one multiply for
    // its frequency, one for its phase, and one `sin`.
    state.sync_modes(MODE_KIND_HIHAT, 0xCAFE_0000, pre.mode_freq_scale, decay_rate, info.sample_rate, info.sample_index, &rh.mode_amp);
    let w = TAU * base_freq * t;
    let nyquist = info.sample_rate * 0.5;
    let mut shimmer_low = 0.0;
    let mut shimmer_high = 0.0;
    for i in 0..state.mode_active {
        let k = state.mode_k[i];
        if base_freq * k >= nyquist { continue; }
        let phase = w * k + coupling_drive + state.mode_j[i];
        let voice = fast_sin(phase) * rh.mode_amp[i] * state.mode_env[i];
        if i >= 8 { shimmer_high += voice } else { shimmer_low += voice }
    }
    // Brightness scales modes 8+ only — folded in once instead of
    // per mode.
    let shimmer = shimmer_low + shimmer_high * brightness_vel;
    state.coupling_z = shimmer;

    // Highpass keeps modes out of the kick band.
    let shimmer_hp = state.hihat_hp.process_hp(shimmer, info.sample_rate, (pre.hp_cutoff * rh.metal_scale).min(info.sample_rate * 0.45), 0.7);

    // ─── Air — band-decay cascade ─────────────────────────────────
    // Real cymbals shed high-frequency energy first: the >12 kHz
    // sizzle dies in 200-500ms while the 5-9 kHz content holds
    // for a full second-plus. Split the noise across two bands
    // with DIFFERENT decay rates so the cymbal "darkens" as it
    // rings, exactly like a real hi-hat.
    let white = fast_noise(state.haas_index(info.sample_index),
                            state.noise_seed(0xCAFE_A11));
    let air_lo = state.hihat_bp_low.process(white);
    let air_hi = state.hihat_bp_high.process(white);
    let air_lo_env = env[1]; // low band lingers
    let air_hi_env = env[2]; // high band dies faster
    let air_signal = (air_lo * air_lo_env * pre.air_lo.2
                   + air_hi * air_hi_env * pre.air_hi.2)
                   * onset_ramp(t);

    // ─── Attack ping — pitched stick-contact bell tone ────────────
    // Closed hi-hats have a brief tonal ping at the attack (the
    // stick striking the edge of the cymbal). A 2.5 kHz sine
    // burst with a ~3ms decay; scaled hard by velocity so soft
    // hits stay airy and hard hits have a clearly audible "ting."
    let ping_freq = (info_freq * tune * pre.ping_freq_mult).clamp(pre.ping_clamp.0, pre.ping_clamp.1);
    let ping_env = env[3];
    let ping_jit = state.phase_jitter(0x9_1B_F00D);
    let ping = fast_sin(TAU * ping_freq * t + ping_jit) * ping_env * ping_vel * ping_amount;

    // ─── Sharp attack — stick contact noise ───────────────────────
    let attack_env = env[4];
    let attack_noise = bright_noise(state.haas_index(info.sample_index),
                                     (state.note_counter as u64).wrapping_mul(0x1234_56_F00D))
                     * attack_env * attack_amount * attack_vel
                     * onset_ramp(t);

    let tone = shimmer_hp * pre.mix.0 + air_signal * pre.mix.1 + attack_noise + ping;

    tape_sat(tone) * info.gain * HIHAT_GAIN * pre.gain_trim
}
