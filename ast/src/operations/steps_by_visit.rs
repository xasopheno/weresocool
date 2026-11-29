//! Which ops step with the visit.
//!
//! A cell `[a, b, c]` in a slot picks its element by the visit: the
//! `Repeat` iteration, the `Seq`/`Overlay` child, the `Accum` step. Written
//! BEFORE one of those in a pipe — `x | Lm [2, 1] | Seq [a, b, c]` — the
//! cell has no visit of its own yet, so `Seq` and its kin take the op
//! inside and apply it per child, at the child's visit. This is the test
//! that decides which ops they take: an op whose value, however deep (a
//! named value, a def, a function's argument), is a cell.
//!
//! A draw (`Rr`, `Rc`) does not count: it rolls under the seed, and the
//! roll is the same wherever the op is applied, so there is nothing to
//! gain by moving it.

use crate::effects::ResolveLater;
use crate::{Defs, Op, Term};

/// Does this term, applied here, read a cell at the visit?
pub fn steps_by_visit(term: &Term, defs: &Defs) -> bool {
    term_steps(term, defs, 0)
}

fn term_steps(term: &Term, defs: &Defs, depth: u32) -> bool {
    if depth > 64 {
        return false;
    }
    match term {
        Term::Op(op) => op_steps(op, defs, depth),
        Term::Nf(_) => false,
        Term::FunDef(f) => term_steps(&f.term, defs, depth + 1),
    }
}

fn any(terms: &[Term], defs: &Defs, depth: u32) -> bool {
    terms.iter().any(|t| term_steps(t, defs, depth + 1))
}

fn op_steps(op: &Op, defs: &Defs, depth: u32) -> bool {
    let env = defs.value_env();
    match op {
        // A value slot.
        Op::Part { from, to } => [from, to].into_iter().flatten().any(|end| end.steps_by_visit(&env)),
        Op::Length { m } | Op::Silence { m } | Op::Lag { m } | Op::From { m } | Op::PanM { m } | Op::Xm { m } | Op::Ym { m } | Op::Zm { m } => m.steps_by_visit(&env),
        Op::TransposeM { m } | Op::Gain { m } => m.steps_by_visit(&env),
        Op::TransposeA { a } | Op::PanA { a } | Op::Xa { a } | Op::Ya { a } | Op::Za { a } | Op::Ry { a } => a.steps_by_visit(&env),
        Op::FmOsc2 { index, .. } => index.steps_by_visit(&env),
        Op::Square { width } => width.as_ref().map_or(false, |w| w.steps_by_visit(&env)),
        Op::ValueArg(v) => v.steps_by_visit(&env),

        // Parameter blocks.
        Op::Reverb { params } => params.steps_by_visit(&env),
        Op::Delay { params } => params.steps_by_visit(&env),
        Op::Filter { params } => params.steps_by_visit(&env),
        Op::Drive { params } => params.steps_by_visit(&env),
        Op::Ring { params } => params.steps_by_visit(&env),
        Op::Comb { params } => params.steps_by_visit(&env),
        Op::Crush { params } => params.steps_by_visit(&env),
        Op::Grain { params, pattern } => params.steps_by_visit(&env) || pattern.as_ref().is_some_and(|t| any(std::slice::from_ref(t.as_ref()), defs, depth)),
        Op::Limit { params } => params.steps_by_visit(&env),
        Op::Plugin { params } => params.steps_by_visit(&env),
        Op::Resonator { params } => params.steps_by_visit(&env),
        Op::Room { params } => params.steps_by_visit(&env),
        Op::Loop { chain, params } => params.steps_by_visit(&env) || any(chain, defs, depth),
        Op::At { placement } => placement.steps_by_visit(&env),
        Op::VoiceFilter { filter } => filter.steps_by_visit(&env),
        Op::Body { body } => body.steps_by_visit(&env),

        // Drums: the arguments that were not a plain number.
        Op::Kick { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Snare { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::HiHat { params, .. } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Clap { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Rimshot { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Tom { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Ride { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Crash { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Shaker { params } => drum(params.as_ref().map(|p| &p.waves), defs),
        Op::Cowbell { params } => drum(params.as_ref().map(|p| &p.waves), defs),

        // A cell with ops on its elements.
        Op::Cycle { .. } => true,

        // Containers that pass the visit through.
        Op::Compose { operations } | Op::Choose { operations } | Op::Slice { operations } => any(operations, defs, depth),
        Op::ModulateBy { operations, output } => any(operations, defs, depth) || output.as_ref().map_or(false, |o| any(o, defs, depth)),
        Op::Lambda { term, .. } => term_steps(term, defs, depth + 1),
        Op::Focus { main, op_to_apply, .. } => term_steps(main, defs, depth + 1) || term_steps(op_to_apply, defs, depth + 1),
        Op::WithLengthRatioOf { main, with_length_of } => {
            main.as_ref().map_or(false, |m| term_steps(m, defs, depth + 1)) || term_steps(with_length_of, defs, depth + 1)
        }

        // A name: what it stands for.
        Op::Id(name) => defs.ops.get(name).map_or(false, |t| term_steps(t, defs, depth + 1)),
        Op::FunctionCall { name, args } => {
            any(args, defs, depth) || defs.ops.get(name).map_or(false, |t| term_steps(t, defs, depth + 1))
        }

        // These bind a visit of their own: a cell inside steps by it.
        Op::Sequence { .. } | Op::Overlay { .. } | Op::Repeat { .. } | Op::Accum { .. } => false,

        // No value slot, or one this walk does not see (`Ext`): applied in
        // place, as before.
        _ => false,
    }
}

fn drum(waves: Option<&crate::DrumWaves>, defs: &Defs) -> bool {
    let env = defs.value_env();
    waves.map_or(false, |w| w.0.iter().any(|a| a.value.steps_by_visit(&env)))
}
