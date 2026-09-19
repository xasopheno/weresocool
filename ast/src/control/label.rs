//! Give every knob its place: the grammar allocated its slot before it knew
//! which def it was in. Walk each def's parameters in source order; each
//! knob gets its group, its path, its text and its default range.

use super::{default_range, label_of, CtlError};
use crate::effects::{ModParam, VoiceFilter};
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

/// Visit every written parameter in `term`, in source order. `counts` is
/// per op keyword and belongs to the def, so nested terms keep counting.
pub fn visit_params(term: &mut Term, counts: &mut HashMap<&'static str, usize>, f: &mut dyn FnMut(Site, &mut ModParam)) {
    let Term::Op(op) = term else { return };
    let site = |op: &'static str, counts: &mut HashMap<&'static str, usize>| {
        let n = counts.entry(op).or_insert(0);
        let index = *n;
        *n += 1;
        index
    };
    macro_rules! opt_keys {
        ($op:literal, $params:expr, [$($key:ident),*]) => {{
            let index = site($op, counts);
            $( if let Some(p) = &mut $params.$key { f(Site { op: $op, index, key: Some(stringify!($key)) }, p); } )*
        }};
    }
    match op {
        Op::TransposeM { m } => f(Site { op: "Fm", index: site("Fm", counts), key: None }, m),
        Op::TransposeA { a } => f(Site { op: "Fa", index: site("Fa", counts), key: None }, a),
        Op::Gain { m } => f(Site { op: "Gm", index: site("Gm", counts), key: None }, m),
        Op::PanA { a } => f(Site { op: "Pa", index: site("Pa", counts), key: None }, a),
        Op::Xa { a } => f(Site { op: "Xa", index: site("Xa", counts), key: None }, a),
        Op::Ya { a } => f(Site { op: "Ya", index: site("Ya", counts), key: None }, a),
        Op::Za { a } => f(Site { op: "Za", index: site("Za", counts), key: None }, a),
        Op::Ry { a } => f(Site { op: "Ry", index: site("Ry", counts), key: None }, a),
        Op::VoiceFilter { filter: VoiceFilter { mode, cutoff, q } } => {
            let op: &'static str = match mode {
                crate::FilterMode::Lowpass => "Lowpass",
                crate::FilterMode::Highpass => "Highpass",
                crate::FilterMode::Bandpass => "Bandpass",
            };
            let index = site(op, counts);
            f(Site { op, index, key: Some("cutoff") }, cutoff);
            f(Site { op, index, key: Some("q") }, q);
        }
        Op::Delay { params } => opt_keys!("Delay", params, [time, feedback, mix, damp, cross]),
        Op::Reverb { params } => opt_keys!("Reverb", params, [size, damp, mix]),
        Op::Room { params } => opt_keys!("Room", params, [size, damp]),
        Op::Filter { params } => opt_keys!("Filter", params, [cutoff, res, drive]),
        Op::Drive { params } => opt_keys!("Drive", params, [gain, out]),
        Op::Ring { params } => opt_keys!("Ring", params, [fm, depth]),
        Op::Comb { params } => opt_keys!("Comb", params, [fm, feedback, damp, mix]),
        Op::Crush { params } => opt_keys!("Crush", params, [bits, rate, mix]),
        Op::Grain { params } => opt_keys!("Grain", params, [size, density, pitch, spray, freeze, mix]),
        Op::Limit { params } => opt_keys!("Limit", params, [gain, ceiling, release, lookahead]),
        Op::At { placement } => opt_keys!("At", placement, [x, y, z]),
        Op::Sequence { operations }
        | Op::Overlay { operations }
        | Op::Compose { operations }
        | Op::Choose { operations }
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
        for k in &v.knobs {
            for (slot, _) in &k.slots {
                let Some(c) = defs.surface.controls.get_mut(*slot as usize) else { continue };
                if !c.group.is_empty() {
                    continue;
                }
                c.group = name.clone();
                c.path = CtlPath { def: name.clone(), op: "value".to_string(), index: 0, key: None, lfo_key: None };
                if c.label.is_empty() {
                    c.label = name.clone();
                }
                if c.id.is_empty() {
                    c.id = name.clone();
                }
                if let Some((a, b)) = c.span {
                    c.text = source.get(a..b).map(str::to_string);
                    c.def_offset = def_start.map(|d| a.saturating_sub(d));
                }
                finish(c);
            }
        }
    }
    for name in global_names(defs) {
        let Some(Term::Op(_)) = defs.ops.get(&name) else { continue };
        let mut term = defs.ops.get(&name).cloned().unwrap();
        let def_start = defs.spans.get_def(&name).map(|s| s.start);
        let surface = &mut defs.surface;
        visit_params(&mut term, &mut HashMap::new(), &mut |site, p| {
            let mut fill = |slot: u32, lfo_key: Option<CtlKey>| {
                let Some(c) = surface.controls.get_mut(slot as usize) else { return };
                if !c.group.is_empty() {
                    return;
                }
                c.group = name.clone();
                c.path = CtlPath { def: name.clone(), op: site.op.to_string(), index: site.index, key: site.key.map(str::to_string), lfo_key };
                if let Some((a, b)) = c.span {
                    c.text = source.get(a..b).map(str::to_string);
                    c.def_offset = def_start.map(|d| a.saturating_sub(d));
                }
                finish(c);
            };
            use crate::effects::LfoCtl;
            for s in p.knob_slots() {
                fill(s, None);
            }
            if let Some(l) = &p.lfo {
                for s in LfoCtl::key_slots(&l.ctl.rate, &l.ctl.rate_later) {
                    fill(s, Some(CtlKey::Rate));
                }
                for s in LfoCtl::key_slots(&l.ctl.depth, &l.ctl.depth_later) {
                    fill(s, Some(CtlKey::Depth));
                }
                for s in LfoCtl::key_slots(&l.ctl.phase, &l.ctl.phase_later) {
                    fill(s, Some(CtlKey::Phase));
                }
            }
        });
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
        finish(c);
    }
    // A knob inside a function body has no def to call home.
    for c in &mut defs.surface.controls {
        if c.group.is_empty() {
            c.group = "(unplaced)".to_string();
            finish(c);
        }
    }
    defs.surface.regroup();
    Ok(())
}
