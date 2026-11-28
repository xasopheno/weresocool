//! How a number is printed: rationals, values, knobs, and the slots that
//! move.
use super::*;

pub(super) fn format_rational<'a>(arena: &'a Arena<'a>, r: &Rational64) -> DocBuilder<'a, Arena<'a>> {
    let denom = *r.denom();
    let numer = *r.numer();

    if denom == 1 {
        // Integer
        arena.text(numer.to_string())
    } else if looks_like_float(numer, denom) {
        // Looks like it was originally a float - format as decimal
        let decimal_places = (denom as f64).log10() as usize;
        let value = numer as f64 / denom as f64;
        arena.text(format!("{:.prec$}", value, prec = decimal_places))
    } else {
        // Fraction
        arena.text(format!("{}/{}", numer, denom))
    }
}

/// Heuristic to detect if a rational was originally written as a float.
/// A float-originated rational has:
/// - Denominator that is a power of 10
/// - Numerator that is NOT evenly divisible by a simple factor that would make it "pretty"
///
/// For example:
/// - 91/10 (from 9.1) → true (91 doesn't reduce to a nice fraction with denom 10)
/// - 9/10 (from writing 9/10) → false (this looks like an intentional fraction)
/// - 5/10 → false (reduces to 1/2, so user would have written 1/2)
pub(super) fn looks_like_float(numer: i64, denom: i64) -> bool {
    if !is_power_of_10(denom) {
        return false;
    }

    // If the fraction would reduce to a simpler form, it's probably intentional
    // Check if gcd(numer, denom) > 1 - if so, the fraction would have been reduced
    // Since Rational64 auto-reduces, if we're here with denom as power of 10,
    // it means gcd(numer, denom) == 1

    // Special case: very small denominators like 10 could be intentional fractions
    // like 9/10, 7/10, 3/10. These are common musical ratios.
    // But 91/10, 127/10 are almost certainly from floats.

    // Heuristic: if |numer| > denom, it was probably a float
    // Because 9/10, 3/10, 1/10 are common fractions, but 91/10, 311/10 are floats
    numer.abs() > denom
}

/// Check if n is a power of 10
pub(super) fn is_power_of_10(n: i64) -> bool {
    if n <= 0 {
        return false;
    }
    let mut x = n;
    while x > 1 {
        if x % 10 != 0 {
            return false;
        }
        x /= 10;
    }
    x == 1
}

/// `Lm 2`, or `Lm [1, 1/2]` when the number is a cell or a draw.
pub(super) fn format_const_op<'a>(
    arena: &'a Arena<'a>,
    ctx: &FormatContext,
    name: &'static str,
    m: &weresocool_ast::Const,
) -> DocBuilder<'a, Arena<'a>> {
    match m {
        weresocool_ast::Const::Fixed(r) => format_single_rational_op(arena, name, r),
        weresocool_ast::Const::Later(v) => arena.text(name).append(arena.text(" ")).append(format_full_value(arena, &ctx.defs.surface, v)),
    }
}

/// A value with what it does not know yet: `[1, 3/2, 2]`, `Rr(-1..1)`,
/// `Rc(1, 2)`, or the sum of such things scaled.
pub(super) fn format_full_value<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    v: &weresocool_ast::Value,
) -> DocBuilder<'a, Arena<'a>> {
    use weresocool_ast::LaterKind;
    let one = Rational64::new(1, 1);
    let later = |l: &weresocool_ast::Later| -> DocBuilder<'a, Arena<'a>> {
        match &l.kind {
            LaterKind::Name(n) => arena.text(n.clone()),
            LaterKind::Cycle(items) => {
                let docs: Vec<_> = items.iter().map(|i| format_full_value(arena, surface, i)).collect();
                arena.text("[").append(arena.intersperse(docs, arena.text(", "))).append(arena.text("]"))
            }
            // Plain numbers need no brackets, and a range from nothing is
            // written by its other end alone.
            LaterKind::Range(lo, hi) if lo.knobs.is_empty() && lo.later.is_empty() && hi.knobs.is_empty() && hi.later.is_empty() => {
                let ends = if *lo.constant.numer() == 0 { format_rational(arena, &hi.constant) } else { format_rational(arena, &lo.constant).append(arena.text("..")).append(format_rational(arena, &hi.constant)) };
                arena.text("Rr ").append(ends)
            }
            LaterKind::Range(lo, hi) => arena.text("Rr(").append(format_full_value(arena, surface, lo)).append(arena.text("..")).append(format_full_value(arena, surface, hi)).append(arena.text(")")),
            LaterKind::Choice(cs) => {
                let docs: Vec<_> = cs.iter().map(|c| format_rational(arena, c)).collect();
                arena.text("Rc(").append(arena.intersperse(docs, arena.text(", "))).append(arena.text(")"))
            }
        }
    };
    let plain_is_zero = *v.constant.numer() == 0 && v.knobs.is_empty();
    if plain_is_zero && v.later.len() == 1 && v.later[0].coef == weresocool_ast::Value::constant(one) {
        return later(&v.later[0]);
    }
    let mut parts = vec![];
    if !plain_is_zero || v.later.is_empty() {
        parts.push(format_value(arena, surface, &v.constant, &v.knobs));
    }
    for l in &v.later {
        let term = if l.coef == weresocool_ast::Value::constant(one) {
            later(l)
        } else {
            format_full_value(arena, surface, &l.coef).append(arena.text(" * ")).append(later(l))
        };
        parts.push(term);
    }
    arena.intersperse(parts, arena.text(" + "))
}

pub(super) fn format_single_rational_op<'a>(
    arena: &'a Arena<'a>,
    name: &'static str,
    value: &Rational64,
) -> DocBuilder<'a, Arena<'a>> {
    arena
        .text(name)
        .append(arena.text(" "))
        .append(format_rational(arena, value))
}

/// A value with knobs. One plain knob prints as `^2`, or `^2 { min: 0, max:
/// 4 }` with what was written (the formatter's parse allocated it; the
/// surface holds its keys, NaN = unwritten). Anything else — a named value,
/// arithmetic — prints as its number: the source text is kept for every def
/// the formatter can find, so this is the fallback only.
pub(super) fn format_value<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    constant: &Rational64,
    knobs: &[weresocool_ast::KnobTerm],
) -> DocBuilder<'a, Arena<'a>> {
    let one = Rational64::new(1, 1);
    match knobs {
        [k] if k.coef == one && k.slots.len() == 1 && k.slots[0].1 == *constant => format_knob(arena, surface, k.slots[0].0, constant),
        _ => format_rational(arena, constant),
    }
}

pub(super) fn format_knob<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    slot: u32,
    value: &Rational64,
) -> DocBuilder<'a, Arena<'a>> {
    if let Some(name) = weresocool_ast::control::mic_slot_name(slot) {
        return arena.text(name);
    }
    let mut parts = vec![];
    if let Some(c) = surface.controls.get(slot as usize) {
        let num = |v: f64| arena.text(weresocool_ast::control::rational_text(v, None));
        if !c.id.is_empty() {
            parts.push(arena.text(format!("name: \"{}\"", c.id)));
        }
        if c.min.is_finite() {
            parts.push(arena.text("min: ").append(num(c.min)));
        }
        if c.max.is_finite() {
            parts.push(arena.text("max: ").append(num(c.max)));
        }
        if let Some(step) = c.step {
            parts.push(arena.text("step: ").append(num(step)));
        }
        match c.style {
            weresocool_ast::control::CtlStyle::Slider => {}
            weresocool_ast::control::CtlStyle::Knob => parts.push(arena.text("style: Knob")),
            weresocool_ast::control::CtlStyle::Toggle => parts.push(arena.text("style: Toggle")),
        }
        match c.scale {
            Some(weresocool_ast::control::CtlScale::Log) => parts.push(arena.text("scale: Log")),
            Some(weresocool_ast::control::CtlScale::Linear) => parts.push(arena.text("scale: Linear")),
            None => {}
        }
    }
    let head = arena.text("^").append(format_rational(arena, value));
    if parts.is_empty() {
        return head;
    }
    head.append(arena.text(" { ")).append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
}

pub(super) fn format_mod_param<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    p: &weresocool_ast::ModParam,
) -> DocBuilder<'a, Arena<'a>> {
    let base = if p.later.is_empty() {
        format_value(arena, surface, &p.base, &p.knobs)
    } else {
        format_full_value(arena, surface, &weresocool_ast::Value { constant: p.base, knobs: p.knobs.clone(), later: p.later.clone() })
    };
    let Some(lfo) = &p.lfo else { return base };
    // A shape with nothing written around it prints as itself. See the
    // grammar's `BareShape`: one cycle per `l`, its own numbers as the
    // value, and the clock each shape is for.
    if is_bare_shape(p, lfo) {
        use weresocool_ast::LfoShape;
        let points = |name: &'static str, pts: &[Rational64]| {
            let items: Vec<_> = pts.iter().map(|v| format_rational(arena, v)).collect();
            arena
                .text(name)
                .append(arena.text(" ["))
                .append(arena.intersperse(items, arena.text(", ")))
                .append(arena.text("]"))
        };
        return match &lfo.shape {
            LfoShape::Env(pts) => points("Env", pts),
            LfoShape::Table(pts) => points("Table", pts),
            LfoShape::Steps(pts) => points("Steps", pts),
            LfoShape::Fn(src) => arena.text("Fn `").append(arena.text(src.clone())).append(arena.text("`")),
            _ => unreachable!("is_bare_shape allows only the data shapes"),
        };
    }
    // `Lfo { base: …, … }`, not `… ~ Lfo { … }`. A modulated parameter is an
    // ordinary block like everything else; the old infix spelling still parses
    // but nothing prints it any more. A zero base is left out, the same way an
    // unwritten `phase` or a `Sine` shape is.
    let mut parts = vec![];
    if *p.base.numer() != 0 || !p.knobs.is_empty() || !p.later.is_empty() {
        parts.push(arena.text("base: ").append(base));
    }
    let knob_or = |knobs: &[weresocool_ast::KnobTerm], v: &Rational64| format_value(arena, surface, v, knobs);
    parts.push(arena.text("rate: ").append(knob_or(&lfo.ctl.rate, &lfo.rate)));
    parts.push(arena.text("depth: ").append(knob_or(&lfo.ctl.depth, &lfo.depth)));
    let points = |name: &'static str, pts: &[Rational64]| {
        let items: Vec<_> = pts.iter().map(|r| format_rational(arena, r)).collect();
        arena
            .text("shape: ")
            .append(arena.text(name))
            .append(arena.text(" ["))
            .append(arena.intersperse(items, arena.text(", ")))
            .append(arena.text("]"))
    };
    match &lfo.shape {
        weresocool_ast::LfoShape::Sine => {}
        weresocool_ast::LfoShape::Triangle => parts.push(arena.text("shape: Tri")),
        weresocool_ast::LfoShape::Saw => parts.push(arena.text("shape: Saw")),
        weresocool_ast::LfoShape::Square => parts.push(arena.text("shape: Square")),
        weresocool_ast::LfoShape::SampleHold => parts.push(arena.text("shape: Sh")),
        weresocool_ast::LfoShape::Walk => parts.push(arena.text("shape: Walk")),
        weresocool_ast::LfoShape::Env(p) => parts.push(points("Env", p)),
        weresocool_ast::LfoShape::Table(p) => parts.push(points("Table", p)),
        weresocool_ast::LfoShape::Steps(p) => parts.push(points("Steps", p)),
        weresocool_ast::LfoShape::Fn(src) => {
            parts.push(arena.text("shape: Fn `").append(arena.text(src.clone())).append(arena.text("`")))
        }
        // A knob is never a written shape; it rides a term, not an Lfo.
        weresocool_ast::LfoShape::Ctl { .. } => {}
    }
    if *lfo.phase.numer() != 0 || !lfo.ctl.phase.is_empty() {
        parts.push(arena.text("phase: ").append(knob_or(&lfo.ctl.phase, &lfo.phase)));
    }
    if lfo.clock == weresocool_ast::LfoClock::Note {
        parts.push(arena.text("clock: Note"));
    }
    arena
        .text("Lfo { ")
        .append(arena.intersperse(parts, arena.text(", ")))
        .append(arena.text(" }"))
}
