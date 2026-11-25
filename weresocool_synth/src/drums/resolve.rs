//! Built-in drum preset tables + per-note parameter resolution.
//!
//! Design: presets are not flat knob settings — they replace the *formula
//! coefficients* behind the macro knobs. Today's default kick computes
//! `click_amount = 0.10 + attack × 0.35`; a preset supplies its own
//! `(base, slope)` pair, so the user's `attack` macro keeps working on every
//! preset, scaled to that preset's character. Resolution precedence per
//! field: explicit user param → preset formula evaluated at (user macro,
//! else preset macro center).
//!
//! Presets also carry INTERNAL knobs with no DSL exposure (pitch-envelope
//! shape, cymbal mode scale, wire tunings, compressor settings). This is
//! what makes `Kick 909` genuinely different from `Kick 808` instead of
//! just "different numbers on the same machine" — while the language
//! surface stays small.
//!
//! The preset NAMES are declared in `weresocool_ast::drum_presets` (the
//! parser validates against them at parse time); `tables_match_ast_names`
//! below keeps the two in sync. `wsc` is the signature voicing and is what
//! a bare `Kick` / `Snare` / `HiHat` resolves to.
//!
//! Everything here is resolved ONCE per note (cached in `DrumState`,
//! invalidated by `DrumState::reset()` on each note-on) — it also removes
//! the per-sample `Rational64 → f64` conversion chains the drums used to do.

use weresocool_shared::r_to_f64;

/// Per-drum parallel-compression settings (threshold/ratio are the
/// soft-knee curve; dry/wet the parallel blend; times in seconds).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Comp {
    pub threshold: f64,
    pub ratio: f64,
    pub dry: f64,
    pub wet: f64,
    pub attack_s: f64,
    pub release_s: f64,
}

#[inline]
pub(crate) fn p(o: Option<num_rational::Rational64>, default: f64) -> f64 {
    o.map(r_to_f64).unwrap_or(default)
}

/// A macro knob, read now. If the surface is turning this one, its slot
/// is what the drum is; otherwise it is the number written, or what the
/// preset says. Called once at each note's start, so a turn is heard on
/// the next hit and the piece is never parsed again for it.
/// Where a macro puts a parameter.
///
/// A macro is a position in its drum family's space, not a nudge around one
/// preset. At the preset's own macro value `m0` the parameter is exactly
/// the preset's (`rest`) — a drum written at its preset's numbers sounds as
/// it always did. From there it runs to the family's ends: the value at
/// macro 0 and at macro 1, set past what every preset in the family reaches
/// to the limits of the parameter. `log` moves in ratios (times,
/// frequencies, rates, multipliers), otherwise in differences (amounts,
/// mixes). So every preset can reach the whole of what its drum can be,
/// starting from its own character.
pub(crate) fn reach(m: f64, m0: f64, rest: f64, ends: (f64, f64), log: bool) -> f64 {
    let m = m.clamp(0.0, 1.0);
    let (t, end) = if m >= m0 {
        if m0 >= 1.0 {
            return rest;
        }
        ((m - m0) / (1.0 - m0), ends.1)
    } else {
        ((m0 - m) / m0, ends.0)
    };
    if log && rest > 0.0 && end > 0.0 {
        rest * (end / rest).powf(t)
    } else {
        rest + (end - rest) * t
    }
}

/// How long a drum takes to arrive, from its `attack`. At or above the
/// preset's own attack it arrives at once, as it always did, and `attack`
/// is the click; below it the whole drum fades in, over as much as 30 ms at
/// 0 — a mallet, a brush, a hand, instead of a stick. So `attack` is soft
/// to hard across all of its travel, not only its top half.
pub(crate) fn onset(attack: f64, m0: f64) -> f64 {
    reach(attack, m0, 0.0, (0.03, 0.0), false)
}

pub(crate) fn macro_value(off: &[f64; 8], args: Option<&weresocool_ast::DrumWaves>, live: &[(String, u32)], key: &str, written: Option<num_rational::Rational64>, default: f64) -> f64 {
    m(off, args, live, key, written, default)
}

pub(super) fn m(off: &[f64; 8], args: Option<&weresocool_ast::DrumWaves>, live: &[(String, u32)], key: &str, written: Option<num_rational::Rational64>, default: f64) -> f64 {
    let at = match live.iter().find(|(k, _)| k == key) {
        Some((_, slot)) => weresocool_shared::ParamTable::global().get(*slot),
        None => p(written, default),
    };
    // A moving macro (`Snare pop { tone: wander }`) adds where its wave is
    // at this hit, and stays inside the drum's space.
    let v = match weresocool_ast::drum_presets::macro_index(key).and_then(|k| off.get(k as usize)) {
        Some(&d) if d != 0.0 => (at + d).clamp(0.0, 1.0),
        _ => at,
    };
    // A macro written as something that moves (`tone: ^1/2 + 1/4 *
    // Rr(-1..1)`) tells the surface where this hit landed, on its first
    // knob.
    if let Some(a) = args.and_then(|w| w.0.iter().find(|a| a.key == key)) {
        if let Some(&slot) = a.value.knob_slots().first() {
            weresocool_shared::HitTrail::global().report(slot, v);
        }
    }
    v
}

/// No moving macros: every drum resolved outside a voice.
pub const STILL: [f64; 8] = [0.0; 8];

/// A pitch sweep's depth above its settled pitch, scaled: `range` is the
/// starting multiple (1 = no sweep). Exactly `range` when `k` is 1.
pub(super) fn sweep_depth(range: f64, k: f64) -> f64 {
    if k == 1.0 { range } else { 1.0 + (range - 1.0) * k }
}
