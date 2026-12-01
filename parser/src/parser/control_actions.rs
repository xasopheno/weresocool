//! Grammar actions for what moves a number: knobs, cells, `Mod` and `Lfo`.
use num_rational::Rational64;
use weresocool_ast::control::CtlOpts;
use weresocool_ast::effects::Value;
use weresocool_ast::{Defs, Span};
use super::effect_actions::{or_param_error, written, EffectVal};
use super::grammar_actions::{param_error, validate_fn};

/// Validate a drum preset name at parse time. Generic over the lexer token
/// type so the lalrpop action's `?` can convert the error directly. Unknown
/// names get an error listing the available presets — much better UX than
/// a silent fallback (typos should never quietly change the sound).
/// One `key: value` inside `Lfo { … }` — a value (with its span), a shape
/// name, or a clock.
#[derive(Debug, Clone, PartialEq)]
pub enum LfoArg {
    /// A value, with its span when it is a plain number.
    Val(weresocool_ast::Value, Option<Span>),
    Shape(weresocool_ast::LfoShape),
    Clock(weresocool_ast::LfoClock),
}

/// Where a parameter's numbers are, so a block-level `Ctl` can knob them:
/// the bare value's span, or its Lfo's key spans.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModSpans {
    pub value: Option<Span>,
    pub lfo: LfoSpans,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LfoSpans {
    pub base: Option<Span>,
    pub rate: Option<Span>,
    pub depth: Option<Span>,
    pub phase: Option<Span>,
}

/// One `key: value` inside a knob's `{ … }`.
#[derive(Debug, Clone, PartialEq)]
pub enum CtlArg {
    Num(Rational64, Span),
    Str(String),
    Style(weresocool_ast::control::CtlStyle),
    Scale(weresocool_ast::control::CtlScale),
}

/// `^value { name, min, max, step, style, scale }`.
pub fn ctl_decl<T>(
    location: usize,
    value: Rational64,
    value_span: Span,
    kv: Vec<(String, CtlArg)>,
) -> Result<CtlOpts, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::control::CTL_KEYS;
    let mut o = CtlOpts { value, value_span: Some(value_span), ..Default::default() };
    let mut seen: Vec<String> = Vec::new();
    for (name, v) in kv {
        if seen.contains(&name) {
            return param_error(location, format!("knob key `{name}` given twice"));
        }
        seen.push(name.clone());
        let want_num = |v: &CtlArg| -> Result<Rational64, lalrpop_util::ParseError<usize, T, String>> {
            match v {
                CtlArg::Num(r, _) => Ok(*r),
                _ => param_error(location, format!("knob `{name}` wants a number")),
            }
        };
        match name.as_str() {
            "name" => match v {
                CtlArg::Str(s) => o.name = Some(s),
                _ => return param_error(location, "knob `name` wants a string: `name: \"pad\"`".to_string()),
            },
            "group" => match v {
                CtlArg::Str(s) => o.group = Some(s),
                _ => return param_error(location, "knob `group` wants a string: `group: \"body\"`".to_string()),
            },
            "min" => o.min = Some(want_num(&v)?),
            "max" => o.max = Some(want_num(&v)?),
            "step" => o.step = Some(want_num(&v)?),
            "style" => match v {
                CtlArg::Style(st) => o.style = Some(st),
                _ => return param_error(location, "knob `style` is Slider, Knob or Toggle".to_string()),
            },
            "scale" => match v {
                CtlArg::Scale(sc) => o.scale = Some(sc),
                _ => return param_error(location, "knob `scale` is Log or Linear".to_string()),
            },
            _ => return param_error(location, format!("unknown knob key `{name}` — keys: {}", CTL_KEYS.join(", "))),
        }
    }
    if let (Some(lo), Some(hi)) = (o.min, o.max) {
        if lo > hi {
            return param_error(location, format!("knob min {lo} is above max {hi}"));
        }
    }
    Ok(o)
}

/// `low..here..high`, or `low..high` resting at `low`: a value chosen in a
/// range. Written all in whole numbers, it moves by whole numbers.
pub fn chosen_in_range<T>(
    location: usize,
    low: (Rational64, Span, bool),
    second: (Rational64, Span, bool),
    third: Option<(Rational64, Span, bool)>,
    mut written_options: Vec<(String, CtlArg)>,
    surface: &mut weresocool_shared::Surface,
) -> Result<(Value, Option<Span>), lalrpop_util::ParseError<usize, T, String>> {
    let (here, high) = match third {
        Some(high) => (second, high),
        None => (low, second),
    };
    if here.0 < low.0 || here.0 > high.0 {
        return param_error(location, format!("`{}..{}..{}`: the value in the middle is outside its range", low.0, here.0, high.0));
    }
    let all_whole = low.2 && here.2 && high.2;
    let step_is_written = written_options.iter().any(|(key, _)| key == "step");
    let mut options = vec![
        ("min".to_string(), CtlArg::Num(low.0, low.1)),
        ("max".to_string(), CtlArg::Num(high.0, high.1)),
    ];
    if all_whole && !step_is_written {
        options.push(("step".to_string(), CtlArg::Num(Rational64::new(1, 1), here.1)));
    }
    options.append(&mut written_options);
    let decl = ctl_decl(location, here.0, here.1, options)?;
    let slot = alloc_ctl(surface, location, &decl)?;
    Ok((Value::knob(slot, here.0), None))
}

/// Take a slot for a knob. Its def, path and defaults are filled by
/// `control::label` once the def is known; until then the unwritten range
/// is NaN.
pub fn alloc_ctl<T>(
    surface: &mut weresocool_shared::Surface,
    location: usize,
    decl: &CtlOpts,
) -> Result<u32, lalrpop_util::ParseError<usize, T, String>> {
    let f = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
    let control = weresocool_shared::Control {
        slot: 0,
        id: decl.name.clone().unwrap_or_default(),
        label: decl.name.clone().unwrap_or_default(),
        group: String::new(),
        path: Default::default(),
        init: f(decl.value),
        min: decl.min.map(f).unwrap_or(f64::NAN),
        max: decl.max.map(f).unwrap_or(f64::NAN),
        step: decl.step.map(f),
        style: decl.style.unwrap_or_default(),
        scale: decl.scale,
        unit: String::new(),
        span: decl.value_span.map(|s| (s.start, s.end)),
        text: None,
        def_offset: None,
        lead: None,
        file: None,
        structural: false,
        used: true,
        moves: None,
        place: decl.group.clone(),
        recording: None,
        lasts: None,
    };
    surface.alloc(control).map_err(|m| lalrpop_util::ParseError::User { error: format!("{location}:param:{m}") })
}

/// The slots a value's knobs live in.
pub fn knob_slots(v: &Value) -> Vec<u32> {
    v.knobs.iter().flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect()
}

/// A number that cannot vary in time, with a knob in it: the knob is
/// structural (turning it rewrites the source), named for `op`, and the
/// value is what was written — a knob term is zero at its written number.
/// A cell or a draw in it stays, to resolve at the visit.
pub fn structural(defs: &mut Defs, op: &str, group: Option<&str>, mut v: Value) -> Value {
    let slots = v.fold_knobs();
    if !slots.is_empty() {
        defs.surface.mark_structural(&slots, op, None, group);
    }
    v
}

/// A drum's argument: a number read at parse, so a knob on it is
/// structural — turning it writes the number back and the piece reloads,
/// which is how a drum is tuned: from where it was to where it sounds
/// right. `Kick 808 Ctl { … }` (`defs.drum_ctl`) puts one on every
/// number written; `attack: ^1/2` puts one on that number.
pub fn drum_number<T>(
    defs: &mut Defs,
    location: usize,
    op: &str,
    name: String,
    mut v: Value,
    span: Span,
) -> Result<(String, Rational64, Option<u32>, Option<weresocool_ast::DrumArg>), lalrpop_util::ParseError<usize, T, String>> {
    // A name, a cell, a draw or a wave is kept as written: it is resolved at
    // each visit, where a cell steps, a draw rolls, and a macro's wave
    // becomes a term the voice reads at each hit (`normalize::drum_visit`).
    if !v.later.is_empty() || v.has_waves() {
        // A knob written inside it (`tone: ^1/2 + ^1/4 * Rr(-1..1)`) is
        // named for its drum and key like any drum knob, so the surface
        // shows it, and told what moves the macro, so the surface can draw
        // the hits under it. A knob on the plain part is the centre; one
        // that scales a moving term — inside a cell's or draw's coefficient,
        // or riding a wave — is that term's amount, either side of the
        // centre, so it is a `depth` on the same path. Both stay in the
        // value, where the voice reads them with the rest.
        let weresocool_ast::control::KnobRoles { centre, mut amounts, moves } = weresocool_ast::control::knob_roles(&v).expect("it moves");
        // With no centre there is no row to fold them under: every knob is
        // a knob of the macro, side by side.
        if centre.is_empty() && !amounts.is_empty() {
            let all: Vec<u32> = amounts.iter().map(|(s, _)| *s).collect();
            defs.surface.name_slots(&all, op, Some(&name), None);
            for &s in &all {
                if let Some(c) = defs.surface.controls.get_mut(s as usize) {
                    c.moves = Some(moves.clone());
                }
            }
            amounts.clear();
        }
        if !centre.is_empty() {
            defs.surface.name_slots(&centre, op, Some(&name), None);
            for &s in &centre {
                if let Some(c) = defs.surface.controls.get_mut(s as usize) {
                    c.moves = Some(moves.clone());
                }
            }
        }
        for (s, mover) in amounts {
            defs.surface.name_slots(&[s], op, Some(&name), None);
            if let Some(c) = defs.surface.controls.get_mut(s as usize) {
                c.path.lfo_key = Some(weresocool_shared::CtlKey::Depth);
                if !c.min.is_finite() {
                    c.min = -1.0;
                }
                if !c.max.is_finite() {
                    c.max = 1.0;
                }
                c.moves = Some(mover);
            }
        }
        return Ok((name.clone(), Rational64::new(0, 1), None, Some(weresocool_ast::DrumArg { key: name, value: v })));
    }
    let mut slots = v.fold_knobs();
    if slots.is_empty() && defs.drum_ctl {
        let decl = CtlOpts { value: v.constant, value_span: Some(span), ..Default::default() };
        slots.push(alloc_ctl(&mut defs.surface, location, &decl)?);
    }
    // A macro is read at each note's start, so its knob is an ordinary
    // live one; everything under it is read at parse and rewrites the
    // source when it is turned.
    let live = weresocool_ast::drum_presets::is_macro(op, &name);
    if !slots.is_empty() {
        if live {
            defs.surface.name_slots(&slots, op, Some(&name), None);
        } else {
            defs.surface.mark_structural(&slots, op, Some(&name), None);
        }
    }
    let r = v
        .resolve(&defs.value_env(), &defs.rand_ctx, 0)
        .map(|r| r.constant)
        .map_err(|m| lalrpop_util::ParseError::User { error: format!("{}:param:{} (this number is read at parse: define it above)", location, m) })?;
    Ok((name, r, if live { slots.first().copied() } else { None }, None))
}

/// `Sample("take.wav") { from: 76, to: 79, formant: 1 }`. Every key is read
/// at parse, so a knob on one is structural: turning it writes the number
/// back and the piece reloads. `from` and `to` reach from the start of the
/// recording to its end, and the three that are on or off are switches.
/// `Sample("take.wav") Ctl { … }` (`all`) puts a knob on every number.
pub fn sample_params<T>(
    defs: &mut Defs,
    location: usize,
    file: String,
    all: bool,
    keys: Vec<(String, Value, Option<Span>)>,
) -> Result<weresocool_ast::Term, lalrpop_util::ParseError<usize, T, String>> {
    let mut params = weresocool_ast::effects::SampleParams { file, ..Default::default() };
    let whole = weresocool_ast::effects::recording_seconds(&params.file);
    for (key, mut v, span) in keys {
        let is_a_switch = matches!(key.as_str(), "fine" | "formant" | "hit" | "stretch");
        if !is_a_switch && !matches!(key.as_str(), "from" | "to") {
            return param_error(location, format!("Sample has no key `{key}`: it takes `from` and `to`, in seconds, and `stretch: 1`, `fine: 1`, `formant: 1` and `hit: 1`"));
        }
        let mut slots = v.fold_knobs();
        if let (true, true, Some(span)) = (slots.is_empty(), all, span) {
            slots.push(alloc_ctl(&mut defs.surface, location, &CtlOpts { value: v.constant, value_span: Some(span), ..Default::default() })?);
        }
        defs.surface.mark_structural(&slots, "Sample", Some(&key), None);
        for &slot in &slots {
            let Some(control) = defs.surface.controls.get_mut(slot as usize) else { continue };
            if is_a_switch {
                control.style = weresocool_ast::control::CtlStyle::Toggle;
                (control.min, control.max, control.step) = (0.0, 1.0, Some(1.0));
            } else {
                if !control.min.is_finite() {
                    control.min = 0.0;
                }
                if let (false, Some(whole)) = (control.max.is_finite(), whole) {
                    control.max = whole;
                }
                control.recording = Some(params.file.clone());
            }
        }
        let value = v
            .resolve(&defs.value_env(), &defs.rand_ctx, 0)
            .map(|r| r.constant)
            .map_err(|m| lalrpop_util::ParseError::User { error: format!("{location}:param:{m} (this number is read at parse: define it above)") })?;
        let on = value != Rational64::from_integer(0);
        match key.as_str() {
            "from" => params.from = Some(value),
            "to" => params.to = Some(value),
            "fine" => params.fine = on,
            "formant" => params.formant = on,
            "stretch" => params.stretch = on,
            _ => params.hit = on,
        }
    }
    Ok(weresocool_ast::Term::Op(weresocool_ast::Op::Sample { params }))
}

/// A block's arguments, with a knob on every number in them when `all`
/// (`Delay Ctl { … }`); otherwise just the arguments, spans dropped. On a
/// bus stage (`bus`) an Lfo's rate, depth and phase take no knob yet, so
/// only its base is knobbed there.
pub fn knob_all<T>(
    surface: &mut weresocool_shared::Surface,
    location: usize,
    all: bool,
    bus: bool,
    kv: Vec<(String, EffectVal, ModSpans)>,
) -> Result<Vec<(String, EffectVal)>, lalrpop_util::ParseError<usize, T, String>> {
    let mut out = Vec::with_capacity(kv.len());
    for (name, value, spans) in kv {
        let value = match value {
            EffectVal::Mod(mut m) if all => {
                let knob = |surface: &mut weresocool_shared::Surface, v: Rational64, sp: Option<Span>| -> Result<Option<u32>, lalrpop_util::ParseError<usize, T, String>> {
                    match sp {
                        Some(sp) => Ok(Some(alloc_ctl(surface, location, &CtlOpts { value: v, value_span: Some(sp), ..Default::default() })?)),
                        None => Ok(None),
                    }
                };
                let term = |slot: Option<u32>, v: Rational64| slot.map(|s| vec![weresocool_ast::KnobTerm::one(s, v)]).unwrap_or_default();
                match &mut m.lfo {
                    None => {
                        if m.knobs.is_empty() {
                            m.knobs = term(knob(surface, m.base, spans.value)?, m.base);
                        }
                    }
                    Some(l) => {
                        if m.knobs.is_empty() {
                            m.knobs = term(knob(surface, m.base, spans.lfo.base)?, m.base);
                        }
                        if !bus {
                            if l.ctl.rate.is_empty() {
                                l.ctl.rate = term(knob(surface, l.rate, spans.lfo.rate)?, l.rate);
                            }
                            if l.ctl.depth.is_empty() {
                                l.ctl.depth = term(knob(surface, l.depth, spans.lfo.depth)?, l.depth);
                            }
                            if l.ctl.phase.is_empty() {
                                l.ctl.phase = term(knob(surface, l.phase, spans.lfo.phase)?, l.phase);
                            }
                        }
                    }
                }
                EffectVal::Mod(m)
            }
            other => other,
        };
        out.push((name, value));
    }
    Ok(out)
}

/// Legacy. `Mod { on: Fm, rate: 1/4, depth: 1/16 [, shape, phase] }` is
/// `Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }`, and parses to exactly that op,
/// so the two render bit-for-bit alike. `Fa` and `Pa` are additive and get a
/// base of 0; `Fm` and `Gm` multiply and get 1.
pub fn mod_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::Op, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::{LfoClock, LfoShape, ModParam, Op};
    let mut v = written(location, "Mod", weresocool_ast::effects::MOD_KEYS, kv)?;

    let on = or_param_error(location, v.word("on", &["Fm", "Fa", "Gm", "Pa"]))?;
    let Some(on) = on else {
        return param_error(location, "Mod needs `on` — one of Fm, Fa, Gm, Pa".to_string());
    };
    let rate = or_param_error(location, v.number("rate"))?;
    let depth = or_param_error(location, v.number("depth"))?;
    let Some(rate) = rate else {
        return param_error(location, "Mod needs `rate` (cycles per l)".to_string());
    };
    let Some(depth) = depth else {
        return param_error(location, "Mod needs `depth`".to_string());
    };
    let shape = match or_param_error(location, v.word("shape", &["Sine", "Tri", "Saw", "Square", "Sh", "Walk"]))? {
        Some("Tri") => LfoShape::Triangle,
        Some("Saw") => LfoShape::Saw,
        Some("Square") => LfoShape::Square,
        Some("Sh") => LfoShape::SampleHold,
        Some("Walk") => LfoShape::Walk,
        _ => LfoShape::Sine,
    };
    let phase = or_param_error(location, v.number("phase"))?;
    let lfo = weresocool_ast::Lfo {
        rate: rate.base,
        depth: depth.base,
        shape,
        phase: phase.map_or_else(|| Rational64::new(0, 1), |p| p.base),
        clock: LfoClock::Piece,
        ctl: Default::default(),
    };
    let one = Rational64::new(1, 1);
    let zero = Rational64::new(0, 1);
    Ok(match on {
        "Fa" => Op::TransposeA { a: ModParam { base: zero, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        "Gm" => Op::Gain { m: ModParam { base: one, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        "Pa" => Op::PanA { a: ModParam { base: zero, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        _ => Op::TransposeM { m: ModParam { base: one, lfo: Some(lfo), knobs: vec![], later: vec![] } },
    })
}

/// `Lfo { rate, depth [, shape, phase] }`. `rate` and `depth` are required:
/// an LFO with neither is a typo, not a modulation.
/// `Lfo { base: 3/4, rate: 1/4, depth: 1/16 }` — a whole modulated parameter.
///
/// `base` is the value being wobbled. It lives on the `ModParam` rather than on
/// the `Lfo`, but it is written inside the block so that a modulated parameter
/// is an ordinary `Name { key: value }` like everything else in the language
/// instead of needing an infix operator nothing else uses. Omitted, it is 0.
pub fn lfo_def<T>(
    location: usize,
    all: bool,
    kv: Vec<(String, LfoArg)>,
    surface: &mut weresocool_shared::Surface,
    _values: &weresocool_ast::Values,
) -> Result<(Rational64, weresocool_ast::Lfo, Vec<weresocool_ast::KnobTerm>, LfoSpans, Vec<weresocool_ast::Later>), lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::effects::LFO_KEYS;
    let mut base = None;
    let mut rate = None;
    let mut depth = None;
    let mut shape = None;
    let mut phase = None;
    let mut clock = None;
    for (name, value) in kv {
        let slot: &mut Option<LfoArg> = match name.as_str() {
            "base" => &mut base,
            "rate" => &mut rate,
            "depth" => &mut depth,
            "shape" => &mut shape,
            "phase" => &mut phase,
            "clock" => &mut clock,
            _ => {
                return param_error(
                    location,
                    format!("unknown Lfo key `{}` — keys: {}", name, LFO_KEYS.join(", ")),
                )
            }
        };
        if slot.is_some() {
            return param_error(location, format!("Lfo key `{}` given twice", name));
        }
        *slot = Some(value);
    }
    // Each numeric key: its constant part, its knob part, and where its
    // number is. Under `Lfo Ctl { }` a plain number becomes a knob.
    let mut spans = LfoSpans::default();
    let val = |name: &str, v: Option<LfoArg>, surface: &mut weresocool_shared::Surface, span_out: &mut Option<Span>| -> Result<Option<(Rational64, Vec<weresocool_ast::KnobTerm>, Vec<weresocool_ast::Later>)>, lalrpop_util::ParseError<usize, T, String>> {
        match v {
            Some(LfoArg::Val(v, sp)) if v.has_waves() => {
                let _ = sp;
                return Err(lalrpop_util::ParseError::User { error: format!("{}:param:Lfo `{}` cannot ride a wave; a value with an Lfo in it goes on the parameter, not on an Lfo's key", location, name) });
            }
            Some(LfoArg::Val(v, sp)) => {
                if let Some(sp) = sp {
                    *span_out = Some(sp);
                    if all {
                        let slot = alloc_ctl(surface, location, &CtlOpts { value: v.constant, value_span: Some(sp), ..Default::default() })?;
                        return Ok(Some((v.constant, vec![weresocool_ast::KnobTerm::one(slot, v.constant)], Vec::new())));
                    }
                }
                Ok(Some((v.constant, v.knobs, v.later)))
            }
            Some(LfoArg::Shape(_)) | Some(LfoArg::Clock(_)) => param_error(location, format!("Lfo `{}` wants a number", name)),
            None => Ok(None),
        }
    };
    let (rate, rate_knobs, rate_later) = val("rate", rate, surface, &mut spans.rate)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `rate` (cycles per l)", location),
    })?;
    let (depth, depth_knobs, depth_later) = val("depth", depth, surface, &mut spans.depth)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `depth`", location),
    })?;
    let (phase, phase_knobs, phase_later) = val("phase", phase, surface, &mut spans.phase)?.unwrap_or_else(|| (Rational64::new(0, 1), Vec::new(), Vec::new()));
    let shape = match shape {
        // A value named inside a `Fn` is read live, as its knobs.
        Some(LfoArg::Shape(weresocool_ast::LfoShape::Fn(src))) => {
            validate_fn(location, &src)?;
            weresocool_ast::LfoShape::Fn(src)
        }
        Some(LfoArg::Shape(s)) => s,
        Some(_) => {
            return param_error(location, "Lfo `shape` is Sine, Tri, Saw, Square, Sh, Walk, Env [ … ], Table [ … ], Steps [ … ] or Fn `…`".to_string())
        }
        None => weresocool_ast::LfoShape::Sine,
    };
    match &shape {
        weresocool_ast::LfoShape::Env(p) | weresocool_ast::LfoShape::Table(p) | weresocool_ast::LfoShape::Steps(p) if p.is_empty() => {
            return param_error(location, "Lfo shape needs at least one point".to_string())
        }
        _ => {}
    }
    let clock = match clock {
        Some(LfoArg::Clock(c)) => c,
        Some(_) => return param_error(location, "Lfo `clock` is Piece or Note".to_string()),
        None => weresocool_ast::LfoClock::Piece,
    };
    let (base, base_knobs, base_later) = val("base", base, surface, &mut spans.base)?.unwrap_or_else(|| (Rational64::new(0, 1), Vec::new(), Vec::new()));
    let ctl = weresocool_ast::LfoCtl { rate: rate_knobs, depth: depth_knobs, phase: phase_knobs, rate_later, depth_later, phase_later };
    Ok((base, weresocool_ast::Lfo { rate, depth, shape, phase, clock, ctl }, base_knobs, spans, base_later))
}
