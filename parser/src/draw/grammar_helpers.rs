//! Helpers for the lalrpop-generated draw grammar.

use crate::draw::ast::{DrawExpr, DrawOp, MoveKind};

/// Pre-process the raw draw block body: replace `τ` with `tau` so the rest of
/// the lexer stays ASCII.
pub fn preprocess(src: &str) -> String {
    src.replace('τ', "tau")
}

/// Fold a `RATIONAL` token (`"a/b"`) to `a/b` as f32.
pub fn parse_rational(s: &str) -> f32 {
    let mut it = s.split('/');
    let a: f32 = it.next().unwrap().parse().unwrap();
    let b: f32 = it.next().unwrap().parse().unwrap();
    a / b
}

/// A move with one value is a move; with several (`a..b`) it is a span.
pub fn move_op(k: MoveKind, mut v: Vec<DrawExpr>) -> DrawOp {
    if v.len() == 1 {
        DrawOp::Move(k, v.pop().unwrap())
    } else {
        DrawOp::Span(k, v)
    }
}

/// One colour is a tint; several joined by `..` are a span.
pub fn tint_op(mut v: Vec<crate::draw::ast::Rgba>) -> DrawOp {
    if v.len() == 1 {
        let [r, g, b, a] = v.pop().unwrap();
        DrawOp::Tint { r, g, b, a }
    } else {
        DrawOp::TintSpan(v)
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
    Ok(vec![DrawOp::Paint, tint_op(stops)])
}
