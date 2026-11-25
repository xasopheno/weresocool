use super::dsp::*;
use super::resolve::*;
use super::state::*;
use crate::tables::{fast_exp, fast_sin, fast_tanh};
use crate::voice::SampleInfo;
use weresocool_ast::SnareParams;

// ═══════════════════════════════════════════════════════════════════════
// SNARE
// ═══════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SnarePreset {
    // Macro centers.
    pub attack: f64,
    pub wires: f64,
    pub tone: f64,
    pub length: f64,
    // Formula coefficients: value = k.0 + k.1 × macro.
    pub shell_decay_k: (f64, f64),       // on length
    pub wire_decay_k: (f64, f64),        // on wires
    pub wire_mix_k: (f64, f64),          // on wires
    pub attack_amount_k: (f64, f64),     // on attack
    pub shell_pitch_range_k: (f64, f64), // on attack
    pub head_damping_k: (f64, f64),      // on tone (slope is negative today)
    pub crack_k: (f64, f64),             // on attack
    pub bright_shift_k: (f64, f64),      // on tone — scales the wire band freqs
    // Direct param defaults.
    pub shell_tune: f64,
    pub shell_pitch_decay: f64,
    pub saturation: f64,
    pub crack_freq: f64,
    pub ks_mix: f64,
    pub velocity_tilt: f64,
    // ── Internal-only knobs ──
    /// The snare's natural fundamental in Hz, and how strongly it tracks the
    /// played note. `f_base = base_pitch · tune · (note/185)^pitch_track`:
    /// `pitch_track` 1.0 fully tracks the note (the classic behavior — a
    /// 185 Hz `base_pitch` then reproduces `f_base = note·tune` exactly);
    /// lower values pin the drum to its own register so a low bass root
    /// doesn't drag the snare into the mud. Each character kit sits in its
    /// own register, which is most of what makes them sound like different
    /// drums rather than one drum re-EQ'd.
    pub base_pitch: f64,
    pub pitch_track: f64,
    /// The four wire resonance frequencies (Hz) before `bright_shift`.
    pub wire_freqs: [f64; 4],
    pub wire_qs: [f64; 4],
    pub wire_gains: [f64; 4],
    /// Broadband highpassed-noise bed under the resonant wire bands —
    /// the dense "rattle"; bands alone whistle.
    pub wire_bed_gain: f64,
    /// Head mode ratios: (top second mode, bottom second mode).
    pub mode_ratios: (f64, f64),
    /// Head mode amplitudes: top1, top2, bot1, bot2.
    pub mode_amps: [f64; 4],
    /// Beater bandpass (center Hz, Q) and ring make-up gain.
    pub beater_bp: (f64, f64),
    pub beater_gain: f64,
    /// Crack comb taps (spike, body) — sets the noise-burst register.
    pub crack_taps: (usize, usize),
    pub crack_gain: f64,
    /// Mid-band crack waveshaper: drive = base + vel × slope; mix likewise.
    pub mid_crack_drive_k: (f64, f64),
    pub mid_crack_mix_k: (f64, f64),
    pub comp: Comp,
    pub drive_out: f64,
    pub gain_trim: f64,
}

pub(super) const SNARE_WSC: SnarePreset = SnarePreset {
    attack: 0.5,
    wires: 0.5,
    tone: 0.5,
    length: 0.5,
    shell_decay_k: (0.09, 0.10),
    wire_decay_k: (0.14, 0.16),
    wire_mix_k: (0.35, 0.35),
    attack_amount_k: (0.18, 0.32),
    // Subtle and FAST — wide slow pitch glides read as "boing", the
    // classic fake-snare tell. Real heads settle within ~20 ms.
    shell_pitch_range_k: (0.08, 0.16),
    head_damping_k: (1.8, -0.7),
    crack_k: (0.2, 0.4),
    bright_shift_k: (1.0, 0.4),
    shell_tune: 1.74,
    shell_pitch_decay: 60.0,
    saturation: 0.20,
    crack_freq: 3000.0,
    ks_mix: 0.55,
    velocity_tilt: 0.5,
    // A snare sits in its own register. It follows the played note a
    // little — a low root darkens it, it does not become a tom.
    base_pitch: 185.0,
    pitch_track: 0.3,
    wire_freqs: [2610.0, 4365.0, 5985.0, 7290.0],
    wire_qs: [4.0, 3.4, 2.8, 2.3],
    wire_gains: [1.8, 1.3, 0.85, 0.55],
    wire_bed_gain: 1.1,
    mode_ratios: (1.59, 1.51),
    mode_amps: [0.36, 0.20, 0.26, 0.14],
    beater_bp: (3500.0, 5.0),
    beater_gain: 4.6,
    crack_taps: (6, 10),
    crack_gain: 1.9,
    // Drive ceiling kept moderate: at full velocity the old (1.5, 4.0)
    // slope pushed the 2-5 kHz tap to 7.5× tanh — buzzy, not cracky.
    mid_crack_drive_k: (1.5, 2.5),
    mid_crack_mix_k: (0.25, 0.40),
    comp: Comp { threshold: 0.30, ratio: 4.5, dry: 0.55, wet: 0.90, attack_s: 0.005, release_s: 0.060 },
    drive_out: 0.60,
    gain_trim: 1.0,
};

/// 808: the tight noise-forward snap. Wires scaled dark, short shell,
/// little tonal body — closer to a shaped noise burst than a drum.
const SNARE_808: SnarePreset = SnarePreset {
    wires: 0.65,
    shell_decay_k: (0.07, 0.08),
    wire_decay_k: (0.10, 0.12),
    wire_mix_k: (0.50, 0.35),
    attack_amount_k: (0.10, 0.20),
    shell_pitch_range_k: (0.08, 0.15),
    crack_k: (0.15, 0.30),
    bright_shift_k: (0.85, 0.30),
    shell_tune: 1.80,
    saturation: 0.30,
    crack_freq: 2500.0,
    ks_mix: 0.30,
    wire_gains: [1.9, 1.2, 0.6, 0.35],
    wire_bed_gain: 1.45,
    mode_amps: [0.30, 0.12, 0.18, 0.08],
    beater_bp: (2800.0, 4.0),
    beater_gain: 3.0,
    crack_gain: 1.6,
    comp: Comp { threshold: 0.28, ratio: 4.0, dry: 0.60, wet: 0.85, attack_s: 0.005, release_s: 0.070 },
    gain_trim: 0.713,
    ..SNARE_WSC
};

/// 909: tonal body + a bright wide noise burst, punchy compression.
const SNARE_909: SnarePreset = SnarePreset {
    attack: 0.6,
    tone: 0.7,
    shell_decay_k: (0.10, 0.10),
    wire_decay_k: (0.12, 0.14),
    wire_mix_k: (0.40, 0.35),
    attack_amount_k: (0.25, 0.35),
    shell_pitch_range_k: (0.10, 0.18),
    crack_k: (0.30, 0.45),
    bright_shift_k: (1.10, 0.40),
    shell_tune: 1.65,
    saturation: 0.35,
    crack_freq: 3500.0,
    ks_mix: 0.40,
    wire_bed_gain: 1.55,
    mode_ratios: (1.50, 1.45),
    mode_amps: [0.42, 0.22, 0.22, 0.10],
    beater_bp: (4000.0, 5.0),
    beater_gain: 4.5,
    crack_gain: 2.1,
    comp: Comp { threshold: 0.24, ratio: 5.5, dry: 0.50, wet: 1.00, attack_s: 0.004, release_s: 0.050 },
    drive_out: 0.70,
    gain_trim: 0.847,
    ..SNARE_WSC
};

/// trap: bright, short, aggressive mid-band crack — the modern produced snap.
const SNARE_TRAP: SnarePreset = SnarePreset {
    attack: 0.7,
    tone: 0.7,
    shell_decay_k: (0.08, 0.08),
    wire_decay_k: (0.08, 0.10),
    wire_mix_k: (0.40, 0.30),
    attack_amount_k: (0.30, 0.40),
    shell_pitch_range_k: (0.15, 0.22),
    crack_k: (0.40, 0.45),
    bright_shift_k: (1.15, 0.40),
    saturation: 0.45,
    crack_freq: 4200.0,
    ks_mix: 0.40,
    wire_gains: [1.6, 1.4, 1.0, 0.7],
    wire_bed_gain: 1.45,
    beater_bp: (4200.0, 5.5),
    beater_gain: 5.0,
    crack_taps: (5, 8),
    crack_gain: 2.4,
    mid_crack_drive_k: (2.0, 3.0),
    mid_crack_mix_k: (0.35, 0.45),
    comp: Comp { threshold: 0.20, ratio: 6.5, dry: 0.45, wet: 1.05, attack_s: 0.004, release_s: 0.050 },
    drive_out: 0.80,
    gain_trim: 0.653,
    ..SNARE_WSC
};

/// brush: head-dominant, long shell, soft beater — acoustic-adjacent.
const SNARE_BRUSH: SnarePreset = SnarePreset {
    attack: 0.35,
    wires: 0.4,
    shell_decay_k: (0.18, 0.16),
    wire_decay_k: (0.18, 0.18),
    wire_mix_k: (0.20, 0.25),
    attack_amount_k: (0.08, 0.15),
    shell_pitch_range_k: (0.10, 0.20),
    crack_k: (0.08, 0.20),
    saturation: 0.10,
    crack_freq: 2600.0,
    ks_mix: 0.80,
    velocity_tilt: 0.7,
    wire_gains: [1.5, 1.1, 0.7, 0.45],
    wire_bed_gain: 0.7,
    mode_amps: [0.42, 0.24, 0.24, 0.12],
    beater_bp: (2600.0, 3.5),
    beater_gain: 2.5,
    crack_gain: 1.0,
    mid_crack_drive_k: (1.2, 2.5),
    mid_crack_mix_k: (0.15, 0.30),
    comp: Comp { threshold: 0.34, ratio: 3.0, dry: 0.70, wet: 0.60, attack_s: 0.006, release_s: 0.090 },
    gain_trim: 1.225,
    ..SNARE_WSC
};

/// dust: lofi — dark wires, low crack, soft comp. Sampled-off-vinyl snare.
const SNARE_DUST: SnarePreset = SnarePreset {
    tone: 0.3,
    shell_decay_k: (0.10, 0.10),
    wire_decay_k: (0.10, 0.12),
    wire_mix_k: (0.30, 0.30),
    attack_amount_k: (0.10, 0.20),
    crack_k: (0.10, 0.25),
    bright_shift_k: (0.80, 0.25),
    saturation: 0.40,
    crack_freq: 2200.0,
    ks_mix: 0.50,
    velocity_tilt: 0.3,
    wire_freqs: [2070.0, 3510.0, 4770.0, 5850.0],
    wire_gains: [1.6, 1.0, 0.5, 0.25],
    wire_bed_gain: 0.8,
    beater_bp: (2400.0, 4.0),
    beater_gain: 2.8,
    crack_gain: 1.1,
    mid_crack_drive_k: (1.8, 3.0),
    mid_crack_mix_k: (0.25, 0.40),
    comp: Comp { threshold: 0.30, ratio: 4.0, dry: 0.60, wet: 0.80, attack_s: 0.005, release_s: 0.080 },
    drive_out: 0.85,
    gain_trim: 0.799,
    ..SNARE_WSC
};

/// glass: a high singing bell-snare — sits up at ~250 Hz (its own register,
/// barely tracking the note), loud long-ringing tonal modes for the bell,
/// and bright shimmering wires kept PRESENT (not recessed) so it sparkles.
/// Crack near zero. A pitched, ringing instrument.
const SNARE_GLASS: SnarePreset = SnarePreset {
    tone: 0.8,
    wires: 0.5,
    length: 0.65,
    base_pitch: 250.0,
    pitch_track: 0.25,
    shell_decay_k: (0.20, 0.18),
    wire_decay_k: (0.14, 0.14),
    wire_mix_k: (0.36, 0.28),
    attack_amount_k: (0.10, 0.20),
    crack_k: (0.03, 0.08),
    bright_shift_k: (1.35, 0.40),
    shell_tune: 1.50,
    saturation: 0.05,
    crack_freq: 4200.0,
    ks_mix: 0.35,
    wire_freqs: [3240.0, 5175.0, 6750.0, 8100.0],
    wire_gains: [1.5, 1.4, 1.2, 0.9],
    wire_bed_gain: 0.85,
    mode_ratios: (1.59, 2.14),
    mode_amps: [0.50, 0.34, 0.30, 0.18],
    beater_bp: (5000.0, 6.0),
    beater_gain: 2.8,
    crack_gain: 0.8,
    mid_crack_drive_k: (1.0, 1.5),
    mid_crack_mix_k: (0.08, 0.18),
    comp: Comp { threshold: 0.34, ratio: 2.5, dry: 0.68, wet: 0.65, attack_s: 0.005, release_s: 0.090 },
    drive_out: 0.45,
    gain_trim: 1.162,
    ..SNARE_WSC
};

/// doom: a deep cavernous tom-snare — bottom head tuned WAY down
/// (shell_tune 0.55), bottom modes dominant, dark low wires, very long
/// ring. Massive and clean — opposite of glass on the dark/bright axis.
const SNARE_DOOM: SnarePreset = SnarePreset {
    attack: 0.4,
    wires: 0.45,
    tone: 0.2,
    length: 0.85,
    base_pitch: 100.0,
    pitch_track: 0.35,
    shell_decay_k: (0.30, 0.25),
    wire_decay_k: (0.16, 0.16),
    wire_mix_k: (0.30, 0.28),
    attack_amount_k: (0.10, 0.20),
    crack_k: (0.08, 0.18),
    bright_shift_k: (0.65, 0.20),
    shell_tune: 0.55,
    saturation: 0.25,
    crack_freq: 2000.0,
    ks_mix: 0.55,
    wire_freqs: [1710.0, 2790.0, 3960.0, 4950.0],
    wire_gains: [1.8, 1.2, 0.7, 0.4],
    wire_bed_gain: 1.0,
    mode_ratios: (1.40, 1.35),
    mode_amps: [0.30, 0.10, 0.48, 0.30],
    beater_bp: (2200.0, 3.5),
    beater_gain: 2.8,
    crack_taps: (8, 12),
    crack_gain: 1.4,
    mid_crack_drive_k: (1.2, 2.0),
    mid_crack_mix_k: (0.12, 0.25),
    comp: Comp { threshold: 0.28, ratio: 4.0, dry: 0.58, wet: 0.90, attack_s: 0.006, release_s: 0.110 },
    drive_out: 0.7,
    gain_trim: 1.272,
    ..SNARE_WSC
};

/// crush: a distorted industrial snare — saturation slammed, mid-crack
/// driven hard into the tanh square (3.5-5×), output clipped. Buzzy, brutal.
const SNARE_CRUSH: SnarePreset = SnarePreset {
    attack: 0.7,
    wires: 0.6,
    tone: 0.55,
    base_pitch: 165.0,
    pitch_track: 0.4,
    shell_decay_k: (0.11, 0.11),
    wire_decay_k: (0.13, 0.15),
    wire_mix_k: (0.45, 0.35),
    attack_amount_k: (0.25, 0.38),
    crack_k: (0.42, 0.45),
    bright_shift_k: (0.95, 0.35),
    shell_tune: 1.65,
    saturation: 0.95,
    crack_freq: 3000.0,
    ks_mix: 0.45,
    wire_freqs: [2430.0, 4050.0, 5625.0, 6975.0],
    wire_gains: [1.8, 1.5, 1.0, 0.7],
    wire_bed_gain: 1.5,
    mode_amps: [0.34, 0.16, 0.20, 0.10],
    beater_bp: (3600.0, 5.0),
    beater_gain: 4.5,
    crack_taps: (5, 8),
    crack_gain: 2.4,
    // Drive the 2-5 kHz tap WAY past the linear zone so the whole snare
    // squares off into buzz — this is the dominant timbre, not an accent.
    mid_crack_drive_k: (5.0, 7.0),
    mid_crack_mix_k: (0.60, 0.65),
    comp: Comp { threshold: 0.15, ratio: 9.0, dry: 0.35, wet: 1.20, attack_s: 0.004, release_s: 0.060 },
    drive_out: 1.6,
    gain_trim: 0.454,
    ..SNARE_WSC
};

/// air: a brushed breath-snare — NO crack, NO beater (both ~0). A broad
/// low-gain noise bed carries everything (wire_bed 1.8, resonant bands
/// recessed), long sizzle wash, tiny tonal body. All texture, no snap.
const SNARE_AIR: SnarePreset = SnarePreset {
    attack: 0.15,
    wires: 0.5,
    tone: 0.45,
    length: 0.65,
    base_pitch: 200.0,
    pitch_track: 0.2,
    shell_decay_k: (0.14, 0.14),
    wire_decay_k: (0.22, 0.22),
    wire_mix_k: (0.55, 0.30),
    attack_amount_k: (0.02, 0.06),
    crack_k: (0.01, 0.05),
    bright_shift_k: (0.85, 0.25),
    shell_tune: 1.74,
    saturation: 0.08,
    crack_freq: 2400.0,
    ks_mix: 0.35,
    wire_freqs: [2250.0, 3600.0, 4950.0, 6300.0],
    wire_gains: [0.9, 0.7, 0.5, 0.35],
    wire_bed_gain: 1.8,
    mode_amps: [0.18, 0.08, 0.12, 0.06],
    beater_bp: (2400.0, 3.0),
    beater_gain: 1.5,
    crack_taps: (8, 14),
    crack_gain: 0.6,
    mid_crack_drive_k: (1.0, 1.5),
    mid_crack_mix_k: (0.05, 0.12),
    comp: Comp { threshold: 0.36, ratio: 2.5, dry: 0.72, wet: 0.55, attack_s: 0.008, release_s: 0.120 },
    drive_out: 0.5,
    gain_trim: 0.9,
    ..SNARE_WSC
};

/// snap: a gated click-snare — crack and beater forward, shell and wire
/// decays slammed to near-zero (0.03-0.05s), tiny tonal body. Pure dry
/// "pak" with no ring and no sizzle tail. Opposite of air.
const SNARE_SNAP: SnarePreset = SnarePreset {
    attack: 0.85,
    wires: 0.4,
    tone: 0.6,
    length: 0.1,
    base_pitch: 220.0,
    pitch_track: 0.3,
    shell_decay_k: (0.03, 0.03),
    wire_decay_k: (0.04, 0.05),
    wire_mix_k: (0.40, 0.30),
    attack_amount_k: (0.35, 0.40),
    crack_k: (0.45, 0.45),
    bright_shift_k: (1.15, 0.35),
    shell_tune: 1.68,
    saturation: 0.20,
    crack_freq: 3600.0,
    ks_mix: 0.25,
    wire_freqs: [2700.0, 4500.0, 6075.0, 7425.0],
    wire_gains: [1.6, 1.3, 0.9, 0.6],
    wire_bed_gain: 1.2,
    mode_amps: [0.28, 0.12, 0.14, 0.06],
    beater_bp: (3800.0, 5.5),
    beater_gain: 5.5,
    crack_taps: (4, 7),
    crack_gain: 2.6,
    mid_crack_drive_k: (2.0, 3.0),
    mid_crack_mix_k: (0.35, 0.45),
    comp: Comp { threshold: 0.22, ratio: 6.0, dry: 0.50, wet: 0.95, attack_s: 0.003, release_s: 0.035 },
    drive_out: 0.7,
    gain_trim: 1.015,
    ..SNARE_WSC
};

pub fn snare_preset(name: Option<&str>) -> &'static SnarePreset {
    match name {
        Some("808") => &SNARE_808,
        Some("909") => &SNARE_909,
        Some("trap") => &SNARE_TRAP,
        Some("brush") => &SNARE_BRUSH,
        Some("dust") => &SNARE_DUST,
        Some("glass") => &SNARE_GLASS,
        Some("doom") => &SNARE_DOOM,
        Some("crush") => &SNARE_CRUSH,
        Some("air") => &SNARE_AIR,
        Some("snap") => &SNARE_SNAP,
        _ => &SNARE_WSC,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedSnare {
    /// Seconds the drum takes to arrive (`onset`); 0 at the preset's attack.
    pub onset: f64,
    pub tune: f64,
    pub shell_decay: f64,
    pub wire_decay: f64,
    pub wire_mix: f64,
    pub shell_tune: f64,
    pub attack_amount: f64,
    pub shell_pitch_decay: f64,
    pub shell_pitch_range: f64,
    pub head_damping_ratio: f64,
    pub saturation: f64,
    pub crack: f64,
    pub crack_freq: f64,
    pub ks_mix: f64,
    pub velocity_tilt: f64,
    /// Wire-band frequency multiplier from the `tone` macro.
    pub bright_shift: f64,
    /// The resolved fundamental in Hz. `resolve_snare` seeds this assuming
    /// the note sits at the neutral 185 Hz; the synth overwrites it once the
    /// actual played frequency is known (see `base_pitch` / `pitch_track`).
    pub base_freq: f64,
    pub internal: &'static SnarePreset,
}

pub fn resolve_snare(params: Option<&SnareParams>) -> ResolvedSnare {
    resolve_snare_at(params, &STILL)
}

/// As [`resolve_snare`], with this hit's moving macros.
pub fn resolve_snare_at(params: Option<&SnareParams>, off: &[f64; 8]) -> ResolvedSnare {
    let pre = snare_preset(params.and_then(|p| p.preset.as_deref()));
    let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
    let args = params.map(|x| &x.waves);
    let attack = m(off, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
    let wires = m(off, args, live, "wires", params.and_then(|x| x.wires), pre.wires);
    let tone = m(off, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
    let length = m(off, args, live, "length", params.and_then(|x| x.length), pre.length);
    ResolvedSnare {
        onset: onset(attack, pre.attack),
        tune: p(params.and_then(|x| x.tune), 1.0),
        shell_decay: p(params.and_then(|x| x.shell_decay), reach(length, pre.length, pre.shell_decay_k.0 + pre.length * pre.shell_decay_k.1, (0.02, 1.2), true)),
        wire_decay: p(params.and_then(|x| x.wire_decay), reach(wires, pre.wires, pre.wire_decay_k.0 + pre.wires * pre.wire_decay_k.1, (0.02, 1.0), true)
            // `length` rings the wires out too, not only the shell.
            * reach(length, pre.length, 1.0, (0.3, 3.0), true)),
        wire_mix: p(params.and_then(|x| x.wire_mix), reach(wires, pre.wires, pre.wire_mix_k.0 + pre.wires * pre.wire_mix_k.1, (0.0, 1.0), false)),
        shell_tune: p(params.and_then(|x| x.shell_tune), pre.shell_tune),
        attack_amount: p(params.and_then(|x| x.attack_amount), reach(attack, pre.attack, pre.attack_amount_k.0 + pre.attack * pre.attack_amount_k.1, (0.0, 1.5), false)),
        shell_pitch_decay: p(params.and_then(|x| x.shell_pitch_decay), pre.shell_pitch_decay),
        shell_pitch_range: p(params.and_then(|x| x.shell_pitch_range), reach(attack, pre.attack, pre.shell_pitch_range_k.0 + pre.attack * pre.shell_pitch_range_k.1, (0.02, 0.6), false)),
        head_damping_ratio: p(params.and_then(|x| x.head_damping_ratio), reach(tone, pre.tone, pre.head_damping_k.0 + pre.tone * pre.head_damping_k.1, (2.5, 0.9), false)),
        saturation: p(params.and_then(|x| x.saturation), pre.saturation),
        crack: p(params.and_then(|x| x.crack), reach(attack, pre.attack, pre.crack_k.0 + pre.attack * pre.crack_k.1, (0.0, 1.8), false)),
        crack_freq: p(params.and_then(|x| x.crack_freq), pre.crack_freq),
        ks_mix: p(params.and_then(|x| x.ks_mix), pre.ks_mix),
        velocity_tilt: p(params.and_then(|x| x.velocity_tilt), pre.velocity_tilt),
        bright_shift: reach(tone, pre.tone, pre.bright_shift_k.0 + pre.tone * pre.bright_shift_k.1, (0.4, 2.5), true),
        // Seeded at the neutral note; the synth recomputes with the real one.
        base_freq: pre.base_pitch * p(params.and_then(|x| x.tune), 1.0),
        internal: pre,
    }
}

// ═════════════════════════════════════════════════════════════════════
// SNARE — multi-mode drum + sympathetic wires + noise-burst crack
//
// Physical model in spirit:
//   - Top head: 2 inharmonic modes (Bessel-like ratios), pitched
//     by `info.frequency * tune`. Top head decays slowly.
//   - Bottom head: 2 modes at `shell_tune` × top, decays faster.
//   - Wires: bright bandpassed noise SHAPED by the head envelopes
//     — sympathetic vibration is how real wires get triggered.
//   - Crack: a true noise burst (not pure sines) at the attack,
//     gives the "snap" without sounding like a beep.
//   - Beater click: very brief comb-noise burst (~1 ms).
//
// Why noise-shaped-by-modes? Real snare wires don't ring on their
// own — they're driven by the bottom head. So when the head
// envelope falls, the wire energy falls with it. This is what
// makes a great snare sound "alive" instead of static.
// ═════════════════════════════════════════════════════════════════════
#[inline]
pub(crate) fn render_snare(params: &Option<SnareParams>, info: SampleInfo, state: &mut DrumState) -> f64 {
    if let Some(y) = crate::produced::snare(params.as_ref(), &info, state) {
        return y;
    }
    let t = info.sample_index as f64 / info.sample_rate;

    // ─── Per-note resolution + filter setup ───────────────────────
    // Preset + user params flatten ONCE per note. The wire
    // spectrum is modelled with FOUR bandpasses at the preset's
    // wire resonance frequencies (real wires aren't a smooth
    // hiss — they have specific resonances; wsc uses measured
    // 5.8/9.7/13.3/16.2 kHz, dust shifts the whole set down).
    // Q and amplitude taper with frequency, matching measured
    // snare spectra.
    let info_freq = if info.frequency > 20.0 { info.frequency } else { SNARE_DEFAULT_FREQ };
    if state.resolved_snare.is_none() {
        let mut rs = resolve_snare_at(params.as_ref(), &state.macro_mod);
        let pre = rs.internal;
        // The snare's fundamental sits at its own register
        // (`base_pitch`), tracking the played note only as far as
        // `pitch_track` allows — so a low bass root doesn't drag
        // the snare into the mud. wsc (185 Hz, track 1.0) keeps
        // the exact historical `f_base = note · tune`.
        rs.base_freq = pre.base_pitch * rs.tune
            * (info_freq / SNARE_DEFAULT_FREQ).powf(pre.pitch_track);
        state.snare_wires.bandpass(info.sample_rate, pre.wire_freqs[0] * rs.bright_shift, pre.wire_qs[0]);
        state.snare_wires_2.bandpass(info.sample_rate, pre.wire_freqs[1] * rs.bright_shift, pre.wire_qs[1]);
        state.snare_wires_3.bandpass(info.sample_rate, pre.wire_freqs[2] * rs.bright_shift, pre.wire_qs[2]);
        state.snare_wires_4.bandpass(info.sample_rate, pre.wire_freqs[3] * rs.bright_shift, pre.wire_qs[3]);
        state.snare_wire_hp.highpass(info.sample_rate, 1300.0 * rs.bright_shift, 0.7);
        state.snare_wire_lp.lowpass(info.sample_rate, (6500.0 * rs.bright_shift).min(16_000.0), 0.6);
        state.snare_beater_bp.bandpass(info.sample_rate, pre.beater_bp.0, pre.beater_bp.1);
        state.snare_crack_bp.bandpass(info.sample_rate, rs.crack_freq, 1.4);
        // Head-mode jitter and the compressor's time constants are
        // fixed for the note — resolved here rather than re-derived
        // (eight hashes and two `exp`) on every sample.
        for i in 0..4 {
            let id = 0x5_DEAD_0001 + i as u64;
            state.snare_jit[i] = state.phase_jitter(id);
            state.snare_fjit[i] = state.freq_jitter(id);
        }
        state.snare_comp_atk = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.attack_s));
        state.snare_comp_rel = 1.0 - fast_exp(-1.0 / (info.sample_rate * pre.comp.release_s));
        state.onset = rs.onset;
        state.resolved_snare = Some(rs);
    }
    let rs = state.resolved_snare.unwrap();
    let pre = rs.internal;
    let f_base = rs.base_freq;
    let (shell_decay, wire_decay, wire_mix) = (rs.shell_decay, rs.wire_decay, rs.wire_mix);
    let (shell_tune, attack_amount) = (rs.shell_tune, rs.attack_amount);
    let (shell_pitch_decay, shell_pitch_range) = (rs.shell_pitch_decay, rs.shell_pitch_range);
    let (head_damping_ratio, saturation_amount) = (rs.head_damping_ratio, rs.saturation);
    let (crack_amount, snare_ks_mix) = (rs.crack, rs.ks_mix);

    let velocity = info.gain.clamp(0.0, 1.0);
    let aggression = vel_curve(velocity);
    let wire_mix_vel = wire_mix * (0.55 + 0.85 * aggression * rs.velocity_tilt);
    // Velocity-modulated drives. Soft hits = round, no crack;
    // hard hits = full crack, more saturation, more wire.
    let crack_vel = 0.30 + 1.30 * aggression;
    let beater_vel = 0.40 + 1.00 * aggression;
    let sat_vel = 0.45 + 0.80 * aggression;
    let mid_crack_vel = 0.20 + 1.30 * aggression;

    // ─── Membrane modes (top + bottom head) ───────────────────────
    // Inharmonic ratios approximate the first few modes of a
    // circular membrane. The top head carries the fundamental and
    // a brighter overtone; the bottom head sits an octave-ish above
    // and decays faster.
    // Every exponential this voice needs, stepped in one pass.
    // Order is the cache's contract — keep it in sync with the
    // reads below.
    let env_rates = [
        shell_pitch_decay,
        3.0 / shell_decay,
        3.0 * 1.4 / shell_decay,
        3.0 * head_damping_ratio / shell_decay,
        3.0 * head_damping_ratio * 1.6 / shell_decay,
        3.0 / 0.006,
        3.0 / wire_decay,
        1.0 / 0.0010,
        1.0 / 0.0050,
    ];
    state.sync_envs(ENV_KIND_SNARE, &env_rates, info.sample_rate, info.sample_index);
    let env = state.env_val;

    // Nothing left to render: every envelope that drives this
    // voice — head, wires, crack — is past audibility, so the
    // rest of the chain can only produce silence. A drum note
    // that rings out under a long op used to keep paying full
    // price for the remainder.
    if env[1] < DRUM_SILENCE && env[6] < DRUM_SILENCE && env[8] < DRUM_SILENCE {
        return 0.0;
    }

    let pitch_mult = 1.0 + shell_pitch_range * env[0];
    let top_f1 = f_base * pitch_mult;
    let top_f2 = f_base * pre.mode_ratios.0 * pitch_mult;          // (1,1) mode
    let bot_f1 = f_base * shell_tune * pitch_mult;
    let bot_f2 = f_base * shell_tune * pre.mode_ratios.1 * pitch_mult;

    let top_amp1 = env[1];
    let top_amp2 = env[2];
    let bot_amp1 = env[3];
    let bot_amp2 = env[4];

    // Raw head — sine modes with phase + freq jitter for L/R width.
    let [j1, j2, j3, j4] = state.snare_jit;
    let [fj1, fj2, fj3, fj4] = state.snare_fjit;
    let head_sines = fast_sin(TAU * top_f1 * fj1 * t + j1) * pre.mode_amps[0] * top_amp1
                   + fast_sin(TAU * top_f2 * fj2 * t + j2) * pre.mode_amps[1] * top_amp2
                   + fast_sin(TAU * bot_f1 * fj3 * t + j3) * pre.mode_amps[2] * bot_amp1
                   + fast_sin(TAU * bot_f2 * fj4 * t + j4) * pre.mode_amps[3] * bot_amp2;

    // ─── KS body — physical-model membrane character ─────────────
    // Voice-independent excitation seed so L and R produce the
    // same snare body — body is centered in the stereo image,
    // wires/crack/beater carry all the width. Just like the kick.
    if t < 0.003 {
        let mono_seed = (state.note_counter as u64)
            .wrapping_mul(0xBABE_F00D_5A11_5A11);
        let burst = fast_noise(info.sample_index, mono_seed);
        state.snare_ks.excite(burst * 0.5);
    }
    let snare_delay = info.sample_rate / (top_f1 * pitch_mult).max(40.0);
    let snare_lg = ks_loop_gain(snare_delay, shell_decay, info.sample_rate)
        .clamp(0.70, 0.985);
    let snare_lp = 0.35 + 0.20 * (1.0 - top_amp1);
    let ks_body = state.snare_ks.process(snare_delay, snare_lg, snare_lp) * snare_ks_mix;
    let head_raw = head_sines + ks_body;
    let shell_cutoff_hi = (f_base * 8.0).clamp(800.0, 6000.0);
    let shell_cutoff_lo = (f_base * 2.5).clamp(300.0, 2500.0);
    let shell_cutoff = shell_cutoff_lo + (shell_cutoff_hi - shell_cutoff_lo) * top_amp1;
    let head = state.snare_shell_lp.process_lp(head_raw, info.sample_rate, shell_cutoff, 1.5);

    // ─── Wires: 4-band spectral envelope on white noise ───────────
    // Real snare wires don't have a smooth-bandpass spectrum;
    // they have peaks at specific resonance frequencies of the
    // wire material. Tapping all four bands and summing with
    // amplitude-weights matching measured spectra gives a much
    // more identifiable "snare wire" timbre than two BPs.
    // Per-note seed + Haas delay for stereo width.
    let white = fast_noise(state.haas_index(info.sample_index),
                            state.noise_seed(0x717E_5));
    // Dense broadband bed (bright noise → highpass) carries the
    // "rattle"; the four resonant bands color it. Bands alone
    // sounded like hollow whistle. Band sum scaled down to make
    // room for the bed at equal wire level.
    let bed_raw = fast_noise(state.haas_index(info.sample_index), state.noise_seed(0x717E_BED));
    let bed = state.snare_wire_lp.process(state.snare_wire_hp.process(bed_raw)) * pre.wire_bed_gain * 1.3;
    let bands = state.snare_wires.process(white) * pre.wire_gains[0]
              + state.snare_wires_2.process(white) * pre.wire_gains[1]
              + state.snare_wires_3.process(white) * pre.wire_gains[2]
              + state.snare_wires_4.process(white) * pre.wire_gains[3];
    let wires_filtered = bed + bands * 0.65;
    // Attack-weighted hard: the first ~6 ms of wire spray IS the
    // "snap" of a snare — the tail is sizzle, not snap. The
    // attack component scales with velocity aggression so hard
    // hits pop and ghosts stay smooth.
    let wire_attack = env[5];
    let wire_tail = env[6];
    let sympathy = 0.4 + 0.6 * bot_amp1;
    let wire_snap = 0.85 * (0.6 + 0.6 * aggression);
    let wire_env = (wire_attack * wire_snap + wire_tail * 0.85) * sympathy * onset_ramp(t);
    let wires = wires_filtered * wire_env;

    // ─── Crack: noise burst with per-note seed variation ──────────
    // Two stages: a sub-ms spike (comb-shaped around 4-6 kHz) and
    // a slightly slower body. The per-note noise seed means
    // consecutive snare hits have DIFFERENT noise patterns —
    // critical for breaking the "drum machine" perceptual tell.
    let crack_spike_env = env[7];
    let crack_body_env = env[8];
    // TRANSIENTS MONO, TAILS WIDE: short noise bursts with
    // independent L/R noise have RANDOM interaural correlation —
    // each hit localizes randomly hard-left or hard-right, which
    // reads as "pops jumping side to side" on rolls/stutters.
    // The crack/beater (the transient) use a voice-independent
    // seed; only the 3-sample Haas lag differentiates channels —
    // a stable, slightly-wide center. Wires/air keep their
    // decorrelated width in the enveloped sustain.
    let crack_seed = (state.note_counter as u64).wrapping_mul(0xC4AC_BEEF_0001);
    let crack_idx = state.haas_index(info.sample_index);
    let crack_spike = (comb_noise(crack_idx, crack_seed, pre.crack_taps.0) * 1.4
                    +  bright_noise(crack_idx, crack_seed) * 0.6)
                    * crack_spike_env;
    let crack_body = comb_noise(crack_idx,
                                 (state.note_counter as u64).wrapping_mul(0xC4AC_FACE_0001), pre.crack_taps.1) * crack_body_env;
    let crack = (crack_spike + crack_body * 0.5) * crack_amount * crack_vel * pre.crack_gain
        * onset_ramp(t);

    // ─── Beater impact — bandpass filter excited by noise burst ───
    // The high-Q bandpass at 3.5 kHz rings briefly when excited;
    // we excite it with a sub-millisecond noise burst so the
    // ring carries the chaotic stick character. Much more like
    // a real beater than a bare bright-noise envelope.
    let beater_excite = if info.sample_index < 6 {
        fast_noise(state.haas_index(info.sample_index),
                   (state.note_counter as u64).wrapping_mul(0xBEAD_F00D_0001)) * 1.2
    } else {
        0.0
    };
    let beater_raw = state.snare_beater_bp.process(beater_excite);
    let beater = beater_raw * attack_amount * beater_vel * pre.beater_gain;

    // ─── Mix: saturate the BODY only, bursts stay clean ──────────
    // soft_saturate's x/(1+|x|) asymptote at 1.0 used to sit on
    // the WHOLE mix — the crack/beater transient slammed into the
    // ceiling while the body sat in the linear zone, collapsing
    // an ~8:1 transient-to-body ratio down to ~2:1. No amount of
    // burst gain could add snap; it only saturated harder (and
    // the `attack` macro audibly went BACKWARDS). Saturating the
    // shell alone keeps the warmth where it belongs and lets the
    // transient stand clean on top.
    let head_component = head * (0.85 - wire_mix_vel * 0.45);
    let wire_component = wires * (0.75 + wire_mix_vel * 1.3);

    let decay_progress = 1.0 - top_amp1;
    let sat_eff = saturation_amount * sat_vel;
    let drive = 1.0 + sat_eff * (1.0 + decay_progress);
    let body_sat = soft_saturate(head_component, drive);
    let tone = body_sat + wire_component + crack + beater;

    // Mid-band crack: 2-5 kHz drive depth tied tightly to velocity.
    // At low velocity the mid-crack is nearly absent (ghost notes
    // stay round); at high velocity it's the dominant character.
    let mid = state.snare_crack_bp.process(tone);
    let crack_drive = pre.mid_crack_drive_k.0 + mid_crack_vel * pre.mid_crack_drive_k.1;
    let mid_crushed = fast_tanh(mid * crack_drive) * 0.5;
    let saturated = tone + mid_crushed * (pre.mid_crack_mix_k.0 + mid_crack_vel * pre.mid_crack_mix_k.1);

    // Parallel comp — fast attack to catch the crack peak, medium
    // release so the wire/body sustains push through.
    state.snare_comp_env = peak_follow(
        state.snare_comp_env, saturated, state.snare_comp_atk, state.snare_comp_rel);
    let comp_gain = compress_gain(state.snare_comp_env, pre.comp.threshold, pre.comp.ratio);
    let punchy = saturated * pre.comp.dry + (saturated * comp_gain) * pre.comp.wet;

    tape_sat(punchy * pre.drive_out) * info.gain * SNARE_GAIN * pre.gain_trim
}
