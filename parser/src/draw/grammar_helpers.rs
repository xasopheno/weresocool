//! Helpers for the lalrpop-generated draw grammar.

use crate::draw::ast::{DrawExpr, DrawOp, MoveKind};

/// Pre-process the raw draw block body: replace `τ` with `tau` so the rest of
/// the lexer stays ASCII.
pub fn preprocess(src: &str) -> String {
    src.replace('τ', "tau")
}

pub use crate::dsl_expr::parse_rational;

/// The values of a range and whether it stops short of its last one
/// (`a..<b`), from the first value and each later one with the separator
/// written before it. `..<` may only be the last separator: `a..<b..c` has
/// no value to stop short of.
pub fn stops<T>((first, rest): (T, Vec<(bool, T)>)) -> Result<(Vec<T>, bool), &'static str> {
    let last = rest.len().saturating_sub(1);
    if rest.iter().take(last).any(|(short, _)| *short) {
        return Err("`..<` goes before the last value of a range only: `a..b..<c` stops one step short of c");
    }
    let short = rest.last().is_some_and(|(short, _)| *short);
    let mut values = vec![first];
    values.extend(rest.into_iter().map(|(_, value)| value));
    Ok((values, short))
}

/// A refusal the grammar hands back, worded like the others: the byte it
/// was written at, then why.
pub fn refused<L, T>(at: usize, why: &str) -> lalrpop_util::ParseError<L, T, &'static str> {
    lalrpop_util::ParseError::User { error: Box::leak(format!("{at}: {why}").into_boxed_str()) as &'static str }
}

/// A range that stops short of its last value is the same range, marked.
fn ranged(range: DrawOp, short: bool) -> DrawOp {
    if short { DrawOp::HalfOpen(Box::new(range)) } else { range }
}

/// A move with one value is a move; with several (`a..b`) it is a span.
pub fn move_op(k: MoveKind, mut v: Vec<DrawExpr>, short: bool) -> DrawOp {
    if v.len() == 1 {
        DrawOp::Move(k, v.pop().unwrap())
    } else {
        ranged(DrawOp::Span(k, v), short)
    }
}

/// A run of points joined by `..` is a span of moves.
pub fn offset_span_op(points: Vec<crate::draw::ast::Point3>, short: bool) -> DrawOp {
    ranged(DrawOp::OffsetSpan(points), short)
}

/// One colour is a tint; several joined by `..` are a span.
pub fn tint_op(mut v: Vec<crate::draw::ast::Rgba>, short: bool) -> DrawOp {
    if v.len() == 1 {
        let [r, g, b, a] = v.pop().unwrap();
        DrawOp::Tint { r, g, b, a }
    } else {
        ranged(DrawOp::TintSpan(v), short)
    }
}

/// `Color [ … ]` inside a bracket: the named colours as a tint (one) or a
/// span of tints (several), marked `Paint` so the stamp is built plain and
/// the colour seen is the colour written. `Err` names the word that is not a
/// colour.
pub fn colour_ops(names: Vec<String>) -> Result<Vec<DrawOp>, String> {
    use weresocool_ast::{color::ColorValue, CssOrHex};
    let mut stops = Vec::with_capacity(names.len());
    for n in names {
        let one = if n.starts_with('#') { CssOrHex::Hex(n.clone()) } else { CssOrHex::Css(n.clone()) };
        match weresocool_ast::color::parse_color_set(vec![one], None) {
            Ok(ColorValue::ColorSet { colors, .. }) if !colors.is_empty() => {
                let c = &colors[0];
                stops.push([DrawExpr::Lit(c.r), DrawExpr::Lit(c.g), DrawExpr::Lit(c.b), DrawExpr::DefaultLit(1.0)]);
            }
            _ => return Err(n),
        }
    }
    Ok(vec![DrawOp::Paint, tint_op(stops, false)])
}
