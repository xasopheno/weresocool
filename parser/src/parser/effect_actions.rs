//! Grammar actions for effect blocks and the voice's own blocks (filters,
//! bodies, exciters, `FmOsc`, `Plugin`).
use num_rational::Rational64;
use weresocool_ast::effects::Value;
use weresocool_ast::{Defs, Op, Term};
use super::control_actions::structural;
use super::grammar_actions::{handle_fit_length_recursively, handle_prefix_binders, param_error};

/// One `key: value` inside an effect block — a (modulatable) number, or a
/// word such as `Bandpass` or `Fold`.
pub use weresocool_ast::effect_block::EffectVal;
use weresocool_ast::effect_block::{EffectBlock, Written};

/// What an effect block's own reading said is wrong, as the grammar's error.
pub(super) fn or_param_error<T, V>(
    location: usize,
    read: Result<V, String>,
) -> Result<V, lalrpop_util::ParseError<usize, T, String>> {
    read.or_else(|msg| param_error(location, msg))
}

/// The parameters of any effect whose keys are a table (`Delay`, `Reverb`,
/// `Filter`, … — see `weresocool_ast::effect_block`): each key read by name
/// into the field of that name. Which effect is the type asked for.
pub fn effect_block<P: EffectBlock, T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<P, lalrpop_util::ParseError<usize, T, String>> {
    or_param_error(location, P::from_pairs(kv))
}

/// What was written in a block whose reading is its own (a required key, a
/// default, a key the block does not know until the piece is read): checked
/// against `keys`, then asked for by name.
pub(super) fn written<'k, T>(
    location: usize,
    op: &'k str,
    keys: &'k [&'k str],
    kv: Vec<(String, EffectVal)>,
) -> Result<Written<'k>, lalrpop_util::ParseError<usize, T, String>> {
    or_param_error(location, Written::read(op, keys, kv))
}

/// A cell whose elements carry ops, taken from `defs.cell_tails` when the
/// value is that cell alone: `[v0, v1 | ops, …]`.
fn take_cell_tails(defs: &mut Defs, v: &Value) -> Option<(Vec<Value>, Vec<Vec<Term>>)> {
    if *v.constant.numer() != 0 || !v.knobs.is_empty() || v.later.len() != 1 {
        return None;
    }
    let l = &v.later[0];
    let weresocool_ast::LaterKind::Cycle(elems) = &l.kind else { return None };
    if l.coef != Value::constant(Rational64::new(1, 1)) {
        return None;
    }
    let tails = defs.cell_tails.remove(&l.at)?;
    Some((elems.clone(), tails))
}

/// A slot op on a value: the op, or — when the value is a cell with ops on
/// its elements — a `Cycle` of the op on each element with its ops after.
pub fn slot_cell(defs: &mut Defs, m: weresocool_ast::ModParam, make: &dyn Fn(weresocool_ast::ModParam) -> Op) -> Term {
    let v = Value { constant: m.base, knobs: m.knobs.clone(), later: m.later.clone() };
    if m.lfo.is_none() {
        if let Some((elems, tails)) = take_cell_tails(defs, &v) {
            let operations = elems
                .into_iter()
                .zip(tails)
                .map(|(e, tail)| {
                    let mut ops = vec![Term::Op(make(weresocool_ast::ModParam::from_value(&e)))];
                    ops.extend(tail);
                    // The tail is a pipe of its own: `Repeat` and `FitLength`
                    // in it bind what came before them in the element.
                    Term::Op(Op::Compose { operations: handle_fit_length_recursively(handle_prefix_binders(ops)) })
                })
                .collect();
            return Term::Op(Op::Cycle { operations });
        }
    }
    Term::Op(make(m))
}

/// The same for a constant position (`Lm [1, 1/2 | Gm 0]`).
pub fn const_cell(defs: &mut Defs, op: &str, v: Value, make: &dyn Fn(weresocool_ast::effects::Const) -> Op) -> Term {
    if let Some((elems, tails)) = take_cell_tails(defs, &v) {
        let operations = elems
            .into_iter()
            .zip(tails)
            .map(|(e, tail)| {
                let e = structural(defs, op, None, e);
                let mut ops = vec![Term::Op(make(weresocool_ast::effects::Const::from_value(e)))];
                ops.extend(tail);
                Term::Op(Op::Compose { operations: handle_fit_length_recursively(handle_prefix_binders(ops)) })
            })
            .collect();
        return Term::Op(Op::Cycle { operations });
    }
    let v = structural(defs, op, None, v);
    Term::Op(make(weresocool_ast::effects::Const::from_value(v)))
}

/// `FmOsc { ratio, index, feedback }`: `ratio` and `feedback` are constants,
/// `index` is a slot and takes anything a slot takes.
pub fn fm_osc_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
    surface: &mut weresocool_shared::Surface,
) -> Result<Term, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = written(location, "FmOsc", &["ratio", "index", "feedback"], kv)?;
    // `ratio` and `feedback` are numbers; a knob on one (`FmOsc Ctl { … }`)
    // is structural, like a knob on a length.
    let mut constant = |key: &str, v: Option<EffectVal>, default: Rational64| -> Result<Rational64, lalrpop_util::ParseError<usize, T, String>> {
        match v {
            None => Ok(default),
            Some(EffectVal::Mod(m)) if m.lfo.is_none() && m.later.is_empty() => {
                let slots: Vec<u32> = m.knobs.iter().flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect();
                if !slots.is_empty() {
                    surface.mark_structural(&slots, "FmOsc", None, None);
                }
                Ok(m.base)
            }
            Some(EffectVal::Mod(_)) => param_error(location, format!("FmOsc `{key}` is a number; `index` is the one that moves")),
            Some(EffectVal::Word(w)) => param_error(location, format!("FmOsc `{key}` wants a number, not `{w}`")),
            Some(EffectVal::Str(w)) => param_error(location, format!("FmOsc `{key}` wants a number, not `\"{w}\"`")),
        }
    };
    let ratio = constant("ratio", v.take("ratio"), Rational64::new(1, 1))?;
    let index = match v.take("index") {
        Some(EffectVal::Mod(m)) => m,
        Some(EffectVal::Word(w)) => return param_error(location, format!("FmOsc `index` wants a number, not `{w}`")),
        Some(EffectVal::Str(w)) => return param_error(location, format!("FmOsc `index` wants a number, not `\"{w}\"`")),
        None => weresocool_ast::ModParam::constant(Rational64::new(1, 1)),
    };
    let feedback = constant("feedback", v.take("feedback"), Rational64::new(0, 1))?;
    Ok(Term::Op(Op::FmOsc2 { ratio, index, feedback }))
}

/// `Plugin { name: "Neutone Terra", state: "kit", key: 36 }`.
pub fn plugin_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::PluginParams, lalrpop_util::ParseError<usize, T, String>> {
    let (kv, own): (Vec<_>, Vec<_>) = kv.into_iter().partition(|(k, _)| weresocool_ast::effects::PLUGIN_KEYS.contains(&k.as_str()));
    let mut params: Vec<(String, weresocool_ast::ModParam)> = Vec::with_capacity(own.len());
    for (key, value) in own {
        if params.iter().any(|(k, _)| *k == key) {
            return param_error(location, format!("Plugin key `{key}` given twice"));
        }
        let m = match value {
            EffectVal::Mod(m) => m,
            EffectVal::Word(w) => return param_error(location, format!("Plugin `{}` wants a number, not `{}`", key, w)),
            EffectVal::Str(w) => return param_error(location, format!("Plugin `{}` wants a number, not `\"{}\"`", key, w)),
        };
        params.push((key, m));
    }
    let mut v = written(location, "Plugin", weresocool_ast::effects::PLUGIN_KEYS, kv)?;
    let text = |key: &str, v: Option<EffectVal>| match v {
        Some(EffectVal::Str(s)) => Ok(Some(s)),
        Some(_) => param_error(location, format!("Plugin `{key}` wants a name in quotes")),
        None => Ok(None),
    };
    let Some(name) = text("name", v.take("name"))? else {
        return param_error(location, "Plugin wants a `name`: Plugin { name: \"Neutone Terra\" }".to_string());
    };
    Ok(weresocool_ast::PluginParams {
        name,
        state: text("state", v.take("state"))?,
        key: or_param_error(location, v.number("key"))?,
        bend: or_param_error(location, v.number("bend"))?,
        level: or_param_error(location, v.number("level"))?,
        params,
    })
}

/// `Lowpass { cutoff: 30, q: 1 }` and its siblings. A voice filter belongs to
/// the point, so its parameters take every shape and either clock.
pub fn voice_filter_params<T>(
    location: usize,
    mode: weresocool_ast::FilterMode,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::effects::VoiceFilter, lalrpop_util::ParseError<usize, T, String>> {
    let name = mode.name();
    let mut v = written(location, name, weresocool_ast::effects::VOICE_FILTER_KEYS, kv)?;
    let one = || weresocool_ast::ModParam::constant(Rational64::new(1, 1));
    let cutoff = or_param_error(location, v.number("cutoff"))?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:{} needs `cutoff` (a ratio of f)", location, name),
    })?;
    let q = or_param_error(location, v.number("q"))?.unwrap_or_else(one);
    let gain = or_param_error(location, v.number("gain"))?.unwrap_or_else(one);
    Ok(weresocool_ast::effects::VoiceFilter { mode, cutoff, q, gain })
}

/// `Strike { hard: 1/2 }`, `Bow { pressure: 1/2, velocity: 1/2 }`: plain
/// numbers, in key order, `None` where unwritten.
pub fn exciter_params<T>(
    location: usize,
    op: &str,
    keys: &[&str],
    kv: Vec<(String, EffectVal)>,
) -> Result<Vec<Option<Rational64>>, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = written(location, op, keys, kv)?;
    keys.iter()
        .map(|key| match v.take(key) {
            Some(EffectVal::Mod(m)) if m.lfo.is_none() && m.knobs.is_empty() && m.later.is_empty() => Ok(Some(m.base)),
            Some(EffectVal::Mod(_)) => param_error(location, format!("{} `{}` is a number: the note is its clock, so no Lfo, knob or cell here yet", op, key)),
            Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", op, key, w)),
            Some(EffectVal::Str(w)) => param_error(location, format!("{} `{}` wants a number, not `\"{}\"`", op, key, w)),
            None => Ok(None),
        })
        .collect()
}

/// `Body { fm: 1, modes: 12, decay: 3/2, bright: 3/4, spread: 3/2, mix: 1/2, drive: 1, shape: Tanh }`.
/// A body belongs to the point, so its parameters take every shape and
/// either clock. Unwritten keys take the defaults.
pub fn voice_body_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::VoiceBody, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = written(location, "Body", weresocool_ast::effects::VOICE_BODY_KEYS, kv)?;
    let d = weresocool_ast::VoiceBody::default();
    let mut number_or = |key: &str, default: weresocool_ast::ModParam| {
        or_param_error(location, v.number(key)).map(|written| written.unwrap_or(default))
    };
    let fm = number_or("fm", d.fm)?;
    let modes = number_or("modes", d.modes)?;
    let decay = number_or("decay", d.decay)?;
    let bright = number_or("bright", d.bright)?;
    let spread = number_or("spread", d.spread)?;
    let mix = number_or("mix", d.mix)?;
    let drive = number_or("drive", d.drive)?;
    let shape = or_param_error(location, v.field::<Option<weresocool_ast::DriveShape>>("shape"))?.unwrap_or_default();
    let ratios = or_param_error(location, v.field::<Option<weresocool_ast::ModeSet>>("ratios"))?.unwrap_or_default();
    let strike = or_param_error(location, v.number("strike"))?.unwrap_or(d.strike);
    Ok(weresocool_ast::VoiceBody { fm, modes, decay, bright, spread, mix, drive, shape, ratios, strike })
}
