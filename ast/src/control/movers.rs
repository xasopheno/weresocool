//! What moves a value, and which of its knobs do what.
//!
//! `^1/2 + ^1/4 * Rr(^-1..^1)` has four knobs: a centre, the amount that
//! scales the draw, and the draw's two ends. A drum macro and a point slot
//! read the same polynomial, so the surface tells them apart the same way:
//! the centre is the row, the rest fold under it as the `+` tier.

use crate::effects::{LaterKind, Value};
use num_rational::Rational64;

/// What moves a value, in a word for the surface: the name it reads (an
/// imported one first, `kit.wander`), else what kind of thing it is — a
/// draw, a cell, a wave.
pub fn what_moves(v: &Value) -> String {
    let names: Vec<String> = v.names().into_iter().map(|(n, _)| n).collect();
    if let Some(n) = names.iter().find(|n| n.contains('.')).or(names.first()) {
        return n.clone();
    }
    match v.later.first().map(|l| &l.kind) {
        Some(LaterKind::Range(..) | LaterKind::Choice(_)) => "draw",
        Some(LaterKind::Cycle(_)) => "cell",
        _ => "wave",
    }
    .to_string()
}

/// A moving value's knobs, by what they do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnobRoles {
    /// Knobs on the plain part: the row, the number the rest move around.
    pub centre: Vec<u32>,
    /// Knobs that scale a moving term, or sit inside one (a draw's ends),
    /// each with the word for what moves it (`draw`, `draw from`, `drift`).
    pub amounts: Vec<(u32, String)>,
    /// What moves the value as a whole.
    pub moves: String,
}

/// The roles of a value's knobs, or `None` when nothing in it moves (a
/// plain number, a plain knob).
pub fn knob_roles(v: &Value) -> Option<KnobRoles> {
    if v.later.is_empty() && !v.has_waves() {
        return None;
    }
    let centre: Vec<u32> = v.knobs.iter().filter(|k| k.waves.is_empty()).flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect();
    let mut amounts: Vec<(u32, String)> = v.knobs.iter().filter(|k| !k.waves.is_empty()).flat_map(|k| k.slots.iter().map(|(s, _)| (*s, "wave".to_string()))).collect();
    for l in &v.later {
        let term = Value { constant: Rational64::new(0, 1), knobs: Vec::new(), later: vec![l.clone()] };
        let mover = what_moves(&term);
        amounts.extend(l.coef.knob_slots().into_iter().map(|s| (s, mover.clone())));
        // A knob on either end of a draw's range: how far it can go that
        // way (`Rr(^-1..^1)`).
        if let LaterKind::Range(lo, hi) = &l.kind {
            amounts.extend(lo.knob_slots().into_iter().map(|s| (s, format!("{mover} from"))));
            amounts.extend(hi.knob_slots().into_iter().map(|s| (s, format!("{mover} to"))));
        }
    }
    Some(KnobRoles { centre, amounts, moves: what_moves(v) })
}
