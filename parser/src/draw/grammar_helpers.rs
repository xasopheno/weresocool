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

/// `At (x, y[, z])`. An axis written as the note's own field for that axis
/// (`Note.x` in the x slot) is left to the note.
pub fn at_op(x: DrawExpr, y: DrawExpr, z: Option<DrawExpr>) -> DrawOp {
    use crate::draw::ast::NoteField;
    let keep = |e: DrawExpr, f: NoteField| match e {
        DrawExpr::Note(g) if g == f => None,
        e => Some(e),
    };
    DrawOp::At { x: keep(x, NoteField::X), y: keep(y, NoteField::Y), z: z.and_then(|z| keep(z, NoteField::Z)) }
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
