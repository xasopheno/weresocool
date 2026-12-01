//! Give every knob its place: the grammar allocated its slot before it knew
//! which def it was in. Walk each def's parameters in source order; each
//! knob gets its group, its path, its text and its default range.

use super::{default_range, default_scale, label_of, CtlError};
use crate::effect_block::EffectBlock;
use crate::effects::{ModParam, VoiceBody, VoiceFilter};
use crate::{Defs, Op, Term};
use std::collections::HashMap;
use weresocool_shared::{Control, CtlKey, CtlPath};

/// One place a written parameter sits: the op keyword, which occurrence of
/// it in the def, and the argument name for a filter or bus stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub op: &'static str,
    pub index: usize,
    pub key: Option<&'static str>,
}

/// Which occurrence of `op` in its def this is: `counts` is per op keyword
/// and belongs to the def, so nested terms keep counting.
fn site(op: &'static str, counts: &mut HashMap<&'static str, usize>) -> usize {
    let n = counts.entry(op).or_insert(0);
    let index = *n;
    *n += 1;
    index
}

/// One site for the block, then each number written in it under its key, in
/// the order the block's own table lists them.
fn label_numbers<P: EffectBlock>(
    params: &mut P,
    counts: &mut HashMap<&'static str, usize>,
    f: &mut dyn FnMut(Site, &mut ModParam),
) {
    let index = site(P::OP, counts);
    for (key, number) in params.numbers_mut() {
        f(Site { op: P::OP, index, key: Some(key) }, number);
    }
}

/// Each number written in a block, as a value site.
fn value_numbers<'a, P: EffectBlock>(params: &'a P, f: &mut dyn FnMut(ValueSite<'a>)) {
    for (_, number) in params.numbers() {
        f(ValueSite::Param(number));
    }
}

/// Each number written in a block gets its draws keyed from `next`.
fn rekey_numbers<P: EffectBlock>(params: &mut P, next: &mut dyn FnMut() -> usize) {
    for (_, number) in params.numbers_mut() {
        number.rekey_draws(next);
    }
}

/// Visit every written parameter in `term`, in source order. `counts` is
/// per op keyword and belongs to the def, so nested terms keep counting.
pub fn visit_params(term: &mut Term, counts: &mut HashMap<&'static str, usize>, f: &mut dyn FnMut(Site, &mut ModParam)) {
    let Term::Op(op) = term else { return };
    match op {
        Op::TransposeM { m } => f(Site { op: "Fm", index: site("Fm", counts), key: None }, m),
        Op::TransposeA { a } => f(Site { op: "Fa", index: site("Fa", counts), key: None }, a),
        Op::Gain { m } => f(Site { op: "Gm", index: site("Gm", counts), key: None }, m),
        Op::PanA { a } => f(Site { op: "Pa", index: site("Pa", counts), key: None }, a),
        Op::Xa { a } => f(Site { op: "Xa", index: site("Xa", counts), key: None }, a),
        Op::Ya { a } => f(Site { op: "Ya", index: site("Ya", counts), key: None }, a),
        Op::Za { a } => f(Site { op: "Za", index: site("Za", counts), key: None }, a),
        Op::Ry { a } => f(Site { op: "Ry", index: site("Ry", counts), key: None }, a),
        Op::FmOsc2 { index, .. } => f(Site { op: "FmOsc", index: site("FmOsc", counts), key: Some("index") }, index),
        Op::VoiceFilter { filter: VoiceFilter { mode, cutoff, q, gain } } => {
            let op: &'static str = mode.name();
            let index = site(op, counts);
            f(Site { op, index, key: Some("cutoff") }, cutoff);
            f(Site { op, index, key: Some("q") }, q);
            f(Site { op, index, key: Some("gain") }, gain);
        }
        Op::Body { body: VoiceBody { fm, modes, decay, bright, spread, mix, drive, strike, .. } } => {
            let index = site("Body", counts);
            f(Site { op: "Body", index, key: Some("fm") }, fm);
            f(Site { op: "Body", index, key: Some("modes") }, modes);
            f(Site { op: "Body", index, key: Some("decay") }, decay);
            f(Site { op: "Body", index, key: Some("bright") }, bright);
            f(Site { op: "Body", index, key: Some("spread") }, spread);
            f(Site { op: "Body", index, key: Some("mix") }, mix);
            f(Site { op: "Body", index, key: Some("drive") }, drive);
            f(Site { op: "Body", index, key: Some("strike") }, strike);
        }
        Op::Delay { params } => label_numbers(params, counts, f),
        Op::Reverb { params } => label_numbers(params, counts, f),
        Op::Room { params } => label_numbers(params, counts, f),
        Op::Filter { params } => label_numbers(params, counts, f),
        Op::Drive { params } => label_numbers(params, counts, f),
        Op::Ring { params } => label_numbers(params, counts, f),
        Op::Comb { params } => label_numbers(params, counts, f),
        Op::Crush { params } => label_numbers(params, counts, f),
        Op::Grain { params, pattern } => {
            label_numbers(params, counts, f);
            if let Some(t) = pattern {
                visit_params(t, counts, f);
            }
        }
        Op::Limit { params } => label_numbers(params, counts, f),
        Op::Plugin { params } => {
            let index = site("Plugin", counts);
            for (key, p) in [("key", &mut params.key), ("bend", &mut params.bend), ("level", &mut params.level)] {
                if let Some(p) = p { f(Site { op: "Plugin", index, key: Some(key) }, p); }
            }
            super::labelling_unit(Some((&params.name, params.state.as_deref())));
            for (key, p) in params.params.iter_mut() {
                f(Site { op: "Plugin", index, key: Some(crate::effects::intern(key)) }, p);
            }
            super::labelling_unit(None);
        }
        Op::Resonator { params } => label_numbers(params, counts, f),
        Op::Loop { chain, params } => {
            label_numbers(params, counts, f);
            for t in chain {
                visit_params(t, counts, f);
            }
        }
        Op::At { placement } => label_numbers(placement, counts, f),
        Op::Sequence { operations }
        | Op::Overlay { operations }
        | Op::Compose { operations }
        | Op::Choose { operations }
        | Op::Slice { operations }
        | Op::Cycle { operations }
        | Op::Repeat { operations, .. }
        | Op::Accum { operations, .. } => {
            for t in operations {
                visit_params(t, counts, f);
            }
        }
        Op::ModulateBy { operations, output } => {
            for t in operations {
                visit_params(t, counts, f);
            }
            if let Some(out) = output {
                for t in out {
                    visit_params(t, counts, f);
                }
            }
        }
        Op::WithLengthRatioOf { main, with_length_of } => {
            if let Some(m) = main {
                visit_params(m, counts, f);
            }
            visit_params(with_length_of, counts, f);
        }
        Op::Focus { main, op_to_apply, .. } => {
            visit_params(main, counts, f);
            visit_params(op_to_apply, counts, f);
        }
        Op::Lambda { term, .. } => visit_params(term, counts, f),
        Op::FunctionCall { args, .. } => {
            for t in args {
                visit_params(t, counts, f);
            }
        }
        _ => {}
    }
}

/// One place a value is written: a parameter (with its Lfo), or a bare
/// value — a constant position (`Lm`), a function's value argument.
pub enum ValueSite<'a> {
    Param(&'a ModParam),
    Value(&'a crate::effects::Value),
}

/// Visit every value written in `term`, in source order.
pub fn visit_values<'a>(term: &'a Term, f: &mut dyn FnMut(ValueSite<'a>)) {
    use crate::effects::Const;
    let Term::Op(op) = term else { return };
    let konst = |m: &'a Const, f: &mut dyn FnMut(ValueSite<'a>)| {
        if let Const::Later(v) = m {
            f(ValueSite::Value(v));
        }
    };
    macro_rules! opt_keys {
        ($params:expr, [$($key:ident),*]) => {{
            $( if let Some(p) = &$params.$key { f(ValueSite::Param(p)); } )*
        }};
    }
    match op {
        Op::TransposeM { m } | Op::Gain { m } => f(ValueSite::Param(m)),
        Op::TransposeA { a } | Op::PanA { a } | Op::Xa { a } | Op::Ya { a } | Op::Za { a } | Op::Ry { a } => f(ValueSite::Param(a)),
        Op::Length { m } | Op::Lag { m } | Op::Silence { m } | Op::PanM { m } | Op::Xm { m } | Op::Ym { m } | Op::Zm { m } => konst(m, f),
        Op::Part { from, to } => {
            for end in [from, to].into_iter().flatten() {
                konst(end, f);
            }
        }
        Op::ValueArg(v) => f(ValueSite::Value(v)),
        Op::FmOsc2 { index, .. } => f(ValueSite::Param(index)),
        Op::VoiceFilter { filter: VoiceFilter { cutoff, q, gain, .. } } => {
            f(ValueSite::Param(cutoff));
            f(ValueSite::Param(q));
            f(ValueSite::Param(gain));
        }
        Op::Body { body: VoiceBody { fm, modes, decay, bright, spread, mix, drive, strike, .. } } => {
            for p in [fm, modes, decay, bright, spread, mix, drive, strike] {
                f(ValueSite::Param(p));
            }
        }
        Op::Delay { params } => value_numbers(params, f),
        Op::Reverb { params } => value_numbers(params, f),
        Op::Room { params } => value_numbers(params, f),
        Op::Filter { params } => value_numbers(params, f),
        Op::Drive { params } => value_numbers(params, f),
        Op::Ring { params } => value_numbers(params, f),
        Op::Comb { params } => value_numbers(params, f),
        Op::Crush { params } => value_numbers(params, f),
        Op::Grain { params, pattern } => {
            value_numbers(params, f);
            if let Some(t) = pattern {
                visit_values(t, f);
            }
        }
        Op::Limit { params } => value_numbers(params, f),
        Op::Plugin { params } => {
            opt_keys!(params, [key, bend, level]);
            for (_, p) in &params.params { f(ValueSite::Param(p)); }
        }
        Op::Resonator { params } => value_numbers(params, f),
        Op::Loop { chain, params } => {
            value_numbers(params, f);
            for t in chain {
                visit_values(t, f);
            }
        }
        Op::At { placement } => value_numbers(placement, f),
        Op::Sequence { operations }
        | Op::Overlay { operations }
        | Op::Compose { operations }
        | Op::Choose { operations }
        | Op::Slice { operations }
        | Op::Cycle { operations }
        | Op::Repeat { operations, .. }
        | Op::Accum { operations, .. }
        | Op::FunctionCall { args: operations, .. } => {
            for t in operations {
                visit_values(t, f);
            }
        }
        Op::ModulateBy { operations, output } => {
            for t in operations {
                visit_values(t, f);
            }
            if let Some(out) = output {
                for t in out {
                    visit_values(t, f);
                }
            }
        }
        Op::WithLengthRatioOf { main, with_length_of } => {
            if let Some(m) = main {
                visit_values(m, f);
            }
            visit_values(with_length_of, f);
        }
        Op::Focus { main, op_to_apply, .. } => {
            visit_values(main, f);
            visit_values(op_to_apply, f);
        }
        Op::Lambda { term, .. } => visit_values(term, f),
        // A drum's written arguments: a name, a cell, a draw, a wave.
        Op::Kick { params: Some(p) } => drum_values(&p.waves, f),
        Op::Snare { params: Some(p) } => drum_values(&p.waves, f),
        Op::HiHat { params: Some(p), .. } => drum_values(&p.waves, f),
        Op::Clap { params: Some(p) } => drum_values(&p.waves, f),
        Op::Rimshot { params: Some(p) } => drum_values(&p.waves, f),
        Op::Tom { params: Some(p) } => drum_values(&p.waves, f),
        Op::Ride { params: Some(p) } => drum_values(&p.waves, f),
        Op::Crash { params: Some(p) } => drum_values(&p.waves, f),
        Op::Shaker { params: Some(p) } => drum_values(&p.waves, f),
        Op::Cowbell { params: Some(p) } => drum_values(&p.waves, f),
        _ => {}
    }
}

fn drum_values<'a>(w: &'a crate::ast::DrumWaves, f: &mut dyn FnMut(ValueSite<'a>)) {
    for a in &w.0 {
        f(ValueSite::Value(&a.value));
    }
}

/// Every draw in `term` gets its key from `next`, in source order.
pub fn rekey_draws(term: &mut Term, next: &mut dyn FnMut() -> usize) {
    use crate::effects::Const;
    let Term::Op(op) = term else { return };
    let konst = |m: &mut Const, next: &mut dyn FnMut() -> usize| {
        if let Const::Later(v) = m {
            v.rekey_draws(next);
        }
    };
    macro_rules! opt_keys {
        ($params:expr, [$($key:ident),*]) => {{
            $( if let Some(p) = &mut $params.$key { p.rekey_draws(next); } )*
        }};
    }
    match op {
        Op::TransposeM { m } | Op::Gain { m } => m.rekey_draws(next),
        Op::TransposeA { a } | Op::PanA { a } | Op::Xa { a } | Op::Ya { a } | Op::Za { a } | Op::Ry { a } => a.rekey_draws(next),
        Op::Length { m } | Op::Lag { m } | Op::Silence { m } | Op::PanM { m } | Op::Xm { m } | Op::Ym { m } | Op::Zm { m } => konst(m, next),
        Op::Part { from, to } => {
            for end in [from, to].into_iter().flatten() {
                konst(end, next);
            }
        }
        Op::ValueArg(v) => v.rekey_draws(next),
        Op::FmOsc2 { index, .. } => index.rekey_draws(next),
        Op::VoiceFilter { filter: VoiceFilter { cutoff, q, gain, .. } } => {
            cutoff.rekey_draws(next);
            q.rekey_draws(next);
            gain.rekey_draws(next);
        }
        Op::Body { body: VoiceBody { fm, modes, decay, bright, spread, mix, drive, strike, .. } } => {
            for p in [fm, modes, decay, bright, spread, mix, drive, strike] {
                p.rekey_draws(next);
            }
        }
        Op::Delay { params } => rekey_numbers(params, next),
        Op::Reverb { params } => rekey_numbers(params, next),
        Op::Room { params } => rekey_numbers(params, next),
        Op::Filter { params } => rekey_numbers(params, next),
        Op::Drive { params } => rekey_numbers(params, next),
        Op::Ring { params } => rekey_numbers(params, next),
        Op::Comb { params } => rekey_numbers(params, next),
        Op::Crush { params } => rekey_numbers(params, next),
        Op::Grain { params, pattern } => {
            rekey_numbers(params, next);
            if let Some(t) = pattern {
                rekey_draws(t, next);
            }
        }
        Op::Limit { params } => rekey_numbers(params, next),
        Op::Plugin { params } => {
            opt_keys!(params, [key, bend, level]);
            for (_, p) in params.params.iter_mut() { p.rekey_draws(next); }
        }
        Op::Resonator { params } => rekey_numbers(params, next),
        Op::Loop { chain, params } => {
            rekey_numbers(params, next);
            for t in chain {
                rekey_draws(t, next);
            }
        }
        Op::At { placement } => rekey_numbers(placement, next),
        Op::Sequence { operations }
        | Op::Overlay { operations }
        | Op::Compose { operations }
        | Op::Choose { operations }
        | Op::Slice { operations }
        | Op::Cycle { operations }
        | Op::Repeat { operations, .. }
        | Op::Accum { operations, .. }
        | Op::FunctionCall { args: operations, .. } => {
            for t in operations {
                rekey_draws(t, next);
            }
        }
        Op::ModulateBy { operations, output } => {
            for t in operations {
                rekey_draws(t, next);
            }
            if let Some(out) = output {
                for t in out {
                    rekey_draws(t, next);
                }
            }
        }
        Op::WithLengthRatioOf { main, with_length_of } => {
            if let Some(m) = main {
                rekey_draws(m, next);
            }
            rekey_draws(with_length_of, next);
        }
        Op::Focus { main, op_to_apply, .. } => {
            rekey_draws(main, next);
            rekey_draws(op_to_apply, next);
        }
        Op::Lambda { term, .. } => rekey_draws(term, next),
        _ => {}
    }
}

/// A draw's key: the def it is in and its place there, so it survives a
/// reformat and an edit elsewhere in the file.
fn draw_key(def: &str, ordinal: usize) -> usize {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in def.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    (h.wrapping_add((ordinal as u64).wrapping_mul(0x9e3779b97f4a7c15))) as usize
}

/// Fill a control's range and label from its path, keeping what was written
/// (NaN = unwritten).
fn finish(c: &mut Control) {
    let (lo, hi, unit) = default_range(&c.path, c.init);
    if !c.min.is_finite() {
        c.min = lo;
    }
    if !c.max.is_finite() {
        c.max = hi;
    }
    if c.min > c.init {
        c.min = c.init;
    }
    if c.max < c.init {
        c.max = c.init;
    }
    c.unit = unit.to_string();
    if c.scale.is_none() {
        c.scale = Some(default_scale(&c.path, c.min));
    }
    if c.label.is_empty() {
        c.label = label_of(&c.path);
    }
    if c.id.is_empty() {
        c.id = c.path.to_id();
    }
}

fn global_names(defs: &Defs) -> Vec<String> {
    defs.ops
        .iter()
        .filter(|(scope, _)| scope.as_str() == "global")
        .flat_map(|(_, scope)| scope.keys().cloned())
        .collect()
}

/// Label every knob in `defs`. Runs on the raw defs, before normalization
/// inlines `Id`s, so a knob belongs to the def that wrote it.
pub fn label(defs: &mut Defs, source: &str) -> Result<(), CtlError> {
    // Value defs first: `speed = ^2` owns its knob, and a def that says
    // `Fm speed` must not claim it.
    let value_names: Vec<String> = defs.values.keys().cloned().collect();
    for name in value_names {
        let Some(v) = defs.values.get(&name).cloned() else { continue };
        let def_start = defs.spans.get_def(&name).map(|s| s.start);
        let surface = &mut defs.surface;
        let mut fill = |slot: u32, lfo_key: Option<CtlKey>| {
            let Some(c) = surface.controls.get_mut(slot as usize) else { return };
            if !c.group.is_empty() {
                return;
            }
            c.group = name.clone();
            c.path = CtlPath { def: name.clone(), op: "value".to_string(), index: 0, key: None, lfo_key };
            let suffix = match lfo_key {
                Some(CtlKey::Rate) => " rate",
                Some(CtlKey::Depth) => " depth",
                Some(CtlKey::Phase) => " phase",
                _ => "",
            };
            if c.label.is_empty() {
                c.label = format!("{name}{suffix}");
            }
            if c.id.is_empty() {
                c.id = format!("{name}{}", suffix.replace(' ', "."));
            }
            if let Some((a, b)) = c.span {
                c.text = source.get(a..b).map(str::to_string);
                c.def_offset = def_start.map(|d| a.saturating_sub(d));
                c.lead = def_start.and_then(|d| lead_of(source, d, a));
            }
            finish(c);
        };
        for k in &v.knobs {
            for (slot, _) in &k.slots {
                fill(*slot, None);
            }
            // `w = Lfo { rate: ^1/8, depth: ^1, … }`: the wave's own knobs
            // are the def's too. A depth knob is a `Ctl` wave in the term
            // (`Value::lfo`), the rate and phase knobs ride the wave.
            for w in &k.waves {
                if let crate::effects::LfoShape::Ctl { slot, .. } = &w.shape {
                    fill(*slot, Some(CtlKey::Depth));
                }
                for s in crate::effects::LfoCtl::key_slots(&w.ctl.rate, &[]) {
                    fill(s, Some(CtlKey::Rate));
                }
                for s in crate::effects::LfoCtl::key_slots(&w.ctl.phase, &[]) {
                    fill(s, Some(CtlKey::Phase));
                }
            }
        }
    }
    for name in global_names(defs) {
        let Some(Term::Op(_)) = defs.ops.get(&name) else { continue };
        let mut term = defs.ops.get(&name).cloned().unwrap();
        let def_start = defs.spans.get_def(&name).map(|s| s.start);
        let surface = &mut defs.surface;
        visit_params(&mut term, &mut HashMap::new(), &mut |site, p| {
            let mut fill = |slot: u32, lfo_key: Option<CtlKey>, moves: Option<&str>, amount: bool| {
                let Some(c) = surface.controls.get_mut(slot as usize) else { return };
                if !c.group.is_empty() {
                    return;
                }
                c.group = name.clone();
                c.path = CtlPath { def: name.clone(), op: site.op.to_string(), index: site.index, key: site.key.map(str::to_string), lfo_key };
                if let Some((a, b)) = c.span {
                    c.text = source.get(a..b).map(str::to_string);
                    c.def_offset = def_start.map(|d| a.saturating_sub(d));
                    c.lead = def_start.and_then(|d| lead_of(source, d, a));
                }
                // An amount is bipolar: below zero it pulls the other way.
                if amount {
                    if !c.min.is_finite() {
                        c.min = -1.0;
                    }
                    if !c.max.is_finite() {
                        c.max = 1.0;
                    }
                }
                c.moves = moves.map(str::to_string);
                finish(c);
            };
            use crate::effects::LfoCtl;
            // A slot that moves (`Gm ^3/2 + ^1/4 * Rr(^-1..^1)`) is a centre
            // with its amounts under it, the same as a drum's macro.
            let value = crate::effects::Value { constant: p.base, knobs: p.knobs.clone(), later: p.later.clone() };
            match super::movers::knob_roles(&value) {
                Some(roles) if !roles.centre.is_empty() => {
                    for s in roles.centre {
                        fill(s, None, Some(&roles.moves), false);
                    }
                    for (s, mover) in roles.amounts {
                        fill(s, Some(CtlKey::Depth), Some(&mover), true);
                    }
                }
                Some(roles) => {
                    // No centre, nothing to fold under: every knob a row.
                    for s in p.knob_slots() {
                        fill(s, None, Some(&roles.moves), false);
                    }
                }
                None => {
                    for s in p.knob_slots() {
                        fill(s, None, None, false);
                    }
                }
            }
            if let Some(l) = &p.lfo {
                for s in LfoCtl::key_slots(&l.ctl.rate, &l.ctl.rate_later) {
                    fill(s, Some(CtlKey::Rate), None, false);
                }
                for s in LfoCtl::key_slots(&l.ctl.depth, &l.ctl.depth_later) {
                    fill(s, Some(CtlKey::Depth), None, false);
                }
                for s in LfoCtl::key_slots(&l.ctl.phase, &l.ctl.phase_later) {
                    fill(s, Some(CtlKey::Phase), None, false);
                }
            }
        });
    }
    // A knob on a drum's argument was named with its op and key as it was
    // read, and no visit finds it: it belongs to the def its number is
    // written in. Both kinds land here, the structural ones and the
    // macros the synth reads live.
    let def_spans: Vec<(String, usize, usize)> = defs.spans.defs.iter().map(|(n, s)| (n.clone(), s.start, s.end)).collect();
    let mut taken: Vec<String> = defs.surface.controls.iter().map(|c| c.id.clone()).collect();
    for c in defs.surface.controls.iter_mut() {
        if !c.group.is_empty() || c.path.key.is_none() {
            continue;
        }
        let Some((a, b)) = c.span else { continue };
        let Some((name, start, _)) = def_spans.iter().find(|(_, s, e)| a >= *s && a < *e) else { continue };
        c.group = name.clone();
        c.path.def = name.clone();
        c.text = source.get(a..b).map(str::to_string);
        c.def_offset = Some(a - start);
        c.lead = lead_of(source, *start, a);
        // Two knobs on one argument (`length: ^1/2 + ^1/3 * Rr(-1..1)`),
        // or on the same key of two drums in a def, are told apart by index.
        if c.id.is_empty() {
            while taken.contains(&c.path.to_id()) {
                c.path.index += 1;
            }
            taken.push(c.path.to_id());
        }
        finish(c);
    }
    // Draws are keyed by def and place, not byte offset.
    let value_names: Vec<String> = defs.values.keys().cloned().collect();
    for name in &value_names {
        let mut ordinal = 0;
        let mut next = || {
            ordinal += 1;
            draw_key(name, ordinal)
        };
        if let Some(v) = defs.values.get_mut(name) {
            v.rekey_draws(&mut next);
        }
    }
    for name in global_names(defs) {
        let Some(mut term) = defs.ops.get(&name).cloned() else { continue };
        let mut ordinal = 0;
        let mut next = || {
            ordinal += 1;
            draw_key(&name, ordinal)
        };
        match &mut term {
            Term::FunDef(fun) => rekey_draws(&mut fun.term, &mut next),
            other => rekey_draws(other, &mut next),
        }
        defs.ops.insert("global", &name, term);
    }

    // A structural knob folded to its number at parse, so no walk finds it:
    // it belongs to the def whose span holds it. The header's anchor is the
    // opening brace of the file.
    let def_spans: Vec<(String, crate::Span)> = defs
        .spans
        .defs
        .iter()
        .map(|(n, s)| (n.clone(), *s))
        .collect();
    let header_start = source.find('{').unwrap_or(0);
    let mut per_def: HashMap<(String, String), usize> = HashMap::new();
    for c in &mut defs.surface.controls {
        if !c.structural || c.text.is_some() {
            continue;
        }
        let Some((a, b)) = c.span else { continue };
        if c.group == "header" {
            c.path = CtlPath { def: String::new(), op: c.path.op.clone(), index: 0, key: None, lfo_key: None };
            c.text = source.get(a..b).map(str::to_string);
            c.def_offset = Some(a.saturating_sub(header_start));
            c.lead = lead_of(source, header_start, a);
            if c.path.op == "rand_seed" && c.step.is_none() {
                c.step = Some(1.0);
            }
            if c.label.is_empty() {
                c.label = c.path.op.clone();
            }
            if c.id.is_empty() {
                c.id = c.path.op.clone();
            }
            finish(c);
            continue;
        }
        if !c.group.is_empty() {
            continue;
        }
        let Some((def, span)) = def_spans.iter().find(|(_, s)| s.start <= a && b <= s.end) else { continue };
        let index = per_def.entry((def.clone(), c.path.op.clone())).or_insert(0);
        c.group = def.clone();
        c.path = CtlPath { def: def.clone(), op: c.path.op.clone(), index: *index, key: None, lfo_key: None };
        *index += 1;
        c.text = source.get(a..b).map(str::to_string);
        c.def_offset = Some(a.saturating_sub(span.start));
        c.lead = lead_of(source, span.start, a);
        finish(c);
    }
    // A knob inside a function body has no def to call home.
    for c in &mut defs.surface.controls {
        if c.group.is_empty() {
            c.group = "(unplaced)".to_string();
            finish(c);
        }
    }
    mark_reachable(defs, source);
    defs.surface.regroup();
    Ok(())
}

/// A knob belongs to this piece only if `main` can reach the def that
/// wrote it. An `import` brings a file's whole surface with it —
/// including the library's own audition `main` — and none of that is the
/// piece's unless the piece uses it.
///
/// Reachability is read off the source: within a def's own text, any word
/// that names another def is a reference. It is a superset (a name in a
/// comment counts) and errs toward showing a knob rather than hiding one.
///
/// An imported def's text is in the other file. Its file read it when it
/// parsed, and the import brought the result in as `defs.refs` under its
/// prefix, so a `drill.boom` that reaches `drill.kick` still does.
fn mark_reachable(defs: &mut Defs, source: &str) {
    use std::collections::{HashMap, HashSet};
    let mut names: HashSet<String> = global_names(defs).into_iter().collect();
    names.extend(defs.values.keys().cloned());
    // What each def mentions: read off this file's text, and for what is
    // not in this file, what its own file read.
    let mut refs: HashMap<String, Vec<String>> = HashMap::new();
    for name in &names {
        let Some(span) = defs.spans.get_def(name) else { continue };
        let Some(text) = source.get(span.start..span.end) else { continue };
        let mut out = Vec::new();
        for line in text.lines() {
            let code = line.split("--").next().unwrap_or("");
            for word in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')) {
                if word != name && names.contains(word) {
                    out.push(word.to_string());
                }
            }
        }
        refs.insert(name.clone(), out);
    }
    for (name, out) in &defs.refs {
        refs.entry(name.clone()).or_insert_with(|| out.clone());
    }
    defs.refs = refs.clone();
    if !names.contains("main") {
        return;
    }
    // Everything `main` reaches, transitively.
    let mut seen: HashSet<String> = HashSet::new();
    let mut stack = vec!["main".to_string()];
    while let Some(n) = stack.pop() {
        if !seen.insert(n.clone()) {
            continue;
        }
        for r in refs.get(&n).into_iter().flatten() {
            stack.push(r.clone());
        }
    }
    for c in defs.surface.controls.iter_mut() {
        c.used = c.group.is_empty() || seen.contains(&c.group);
    }
}

/// The few characters before the literal at `at`, no further back than its
/// def's start.
fn lead_of(source: &str, def_start: usize, at: usize) -> Option<String> {
    const LONGEST: usize = 24;
    let mut from = at.saturating_sub(LONGEST).max(def_start.min(at));
    while from < at && !source.is_char_boundary(from) {
        from += 1;
    }
    source.get(from..at).map(str::to_string)
}
