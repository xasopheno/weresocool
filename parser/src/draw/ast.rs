//! AST for the draw DSL.
//!
//! A draw is a function from a FIGURE (a list of marks) to a figure. A note
//! arrives as a figure of one mark at the note's place; the ops run
//! left-to-right, each taking the figure the previous one made. See kintaro's
//! `docs/DRAW.md`.
//!
//! Everything is one of four kinds:
//!
//! - **move** every mark: `Xa Ya Za Xm Ym Zm Sm Sa Rx Ry Rz`, a tuple `(x, y)`
//! - **multiply** the figure: `Overlay` / `Seq`, with a written list or with a
//!   count and a rule
//! - **finish** the marks: `Tint Gradient Warm Into`
//! - **place** the figure: `Xf Yf Pin`
//!
//! plus `Lm` (time), `Pick` (one mark along the figure), `AsIs` and `None`.

// The expression sublanguage is shared across the visual DSLs — see
// `crate::dsl_expr` (DSL_STYLE Law 4). `DrawExpr` is an alias so draw keeps its
// spelling while the AST stays single-source.
pub use crate::dsl_expr::{BinOp, Expr as DrawExpr, MarkField, MathFn, NoteField};

/// Cardinal axes, for rotations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// The one-number moves. Each acts on every mark of the figure, about the
/// note's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveKind {
    /// Move, in frame units.
    Xa,
    Ya,
    Za,
    /// Stretch positions along one axis.
    Xm,
    Ym,
    Zm,
    /// Scale the figure: positions and mark sizes together.
    Sm,
    /// Size of each mark along one of its own axes. Size only: where the
    /// marks are is `Xm Ym Zm`.
    Smx,
    Smy,
    Smz,
    /// Turn, in turns.
    Rx,
    Ry,
    Rz,
    /// Brightness: multiply the mark's colour.
    Bm,
    /// Coverage: multiply the mark's alpha — less paint, not darker paint.
    Am,
    /// Time: the mark is born this much later, in l-units.
    Ta,
    /// Speed: multiply how fast the mark goes its `Direction`.
    Vm,
}

impl MoveKind {
    pub fn name(self) -> &'static str {
        match self {
            MoveKind::Xa => "Xa",
            MoveKind::Ya => "Ya",
            MoveKind::Za => "Za",
            MoveKind::Xm => "Xm",
            MoveKind::Ym => "Ym",
            MoveKind::Zm => "Zm",
            MoveKind::Sm => "Sm",
            MoveKind::Smx => "Smx",
            MoveKind::Smy => "Smy",
            MoveKind::Smz => "Smz",
            MoveKind::Rx => "Rx",
            MoveKind::Ry => "Ry",
            MoveKind::Rz => "Rz",
            MoveKind::Bm => "Bm",
            MoveKind::Am => "Am",
            MoveKind::Ta => "Ta",
            MoveKind::Vm => "Vm",
        }
    }

    /// Multiplies (rather than adds): its "nothing" is 1, not 0.
    pub fn multiplies(self) -> bool {
        matches!(self, MoveKind::Xm | MoveKind::Ym | MoveKind::Zm | MoveKind::Sm | MoveKind::Smx | MoveKind::Smy | MoveKind::Smz | MoveKind::Bm | MoveKind::Am | MoveKind::Vm)
    }
}

/// A colour multiply: `(r, g, b, a)`.
pub type Rgba = [DrawExpr; 4];

/// A point written as a tuple: `(x, y)` or `(x, y, z)`.
pub type Point3 = (DrawExpr, DrawExpr, DrawExpr);

/// One op in a draw pipeline.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawOp {
    /// `Xa 0.1`, `Rz 1/4`, `Sm 0.96` …
    Move(MoveKind, DrawExpr),
    /// `(x, y)` / `(x, y, z)`: move by a vector.
    Offset(Point3),
    /// `Direction(x, y, z)`: which way the mark goes over its life. Only the
    /// way counts (the vector is taken at unit length); `Vm` is how fast, in
    /// units per unit of life. A way in the world: later turns and scales
    /// of the figure do not change it. In a `Seq` each leg goes on from
    /// where the one before stopped.
    Direction(Point3),
    /// `Xa 0.1..0.5`, `Rz 0..1/4`, `Sm 1..2..1`: a value spread across the
    /// copies of a counted bracket. Two stops: straight. More: a smooth curve
    /// through them. Outside a count the host refuses it: over a mark's life
    /// is written with `Age`.
    Span(MoveKind, Vec<DrawExpr>),
    /// `(0, 0)..(0.3, 0.1)`, `p0..p1..p2`: a line, or a smooth curve through
    /// several points — across the copies of its counted bracket, or over
    /// the mark's life outside one.
    OffsetSpan(Vec<Point3>),
    /// `Rz 0..<1`, `(0, 0)..<(1, 0)`, `Tint a..<b`: the range it holds,
    /// stopping one step short of its last value. Where `a..b` gives copy k
    /// of n its value at `k / (n - 1)`, this gives it the value at `k / n`:
    /// n values evenly over [a, b), so a full turn does not land its last
    /// copy on its first. Always holds a `Span`, an `OffsetSpan` or a
    /// `TintSpan`.
    HalfOpen(Box<DrawOp>),

    /// `Color [ … ]` written inside a bracket: these marks take their colour
    /// from the draw and not from the voice's palette, so the brush's stamp is
    /// built plain. Always followed by the `Tint`/`TintSpan` that carries the
    /// colours; on its own it does nothing to a mark.
    Paint,
    /// Multiply every mark's colour by `(r, g, b, a)`. Composes with the
    /// brush's palette. Args are expressions; `Stroke` ramps along a figure.
    Tint { r: DrawExpr, g: DrawExpr, b: DrawExpr, a: DrawExpr },
    /// `Tint (1, 0.4, 0.4)..(1, 1, 1)`: a colour multiply that runs across
    /// the copies of a counted bracket, or over the mark's life outside one.
    TintSpan(Vec<Rgba>),
    /// Ramp the VOICE's palette across this figure, along a direction (or a
    /// named `light`, or the piece's first light).
    Gradient {
        x: Option<DrawExpr>,
        y: Option<DrawExpr>,
        z: Option<DrawExpr>,
        light: Option<String>,
    },
    /// THE MARKS FALL INTO A WORD: move the figure onto one pen stroke of a
    /// `text` def. `t` 0 leaves it, 1 lands it.
    Into { name: String, t: DrawExpr },
    /// Shift colour along the warm–cool axis at constant lightness. Negative
    /// is cool.
    Warm(DrawExpr),

    /// Keep only the single (interpolated) mark at fraction `t` along the
    /// figure.
    Pick(DrawExpr),

    /// Scale time, exactly as in audio: every mark's start and length.
    Lm(DrawExpr),
    /// The figure unchanged.
    AsIs,

    /// `Overlay [a, b, c]`: each item applied to the figure; results joined.
    Overlay { items: Vec<Vec<DrawOp>> },
    /// `Seq [a, b, c]`: the same, one after another in time.
    Seq { items: Vec<Vec<DrawOp>> },
    /// `Overlay n [rule]` / `Seq n [rule]`: n copies of the figure. Copy 0 is
    /// the figure untouched. If the rule holds a span (`a..b`), copy k takes
    /// every span's value at `k / (n - 1)` (`k / n` for `a..<b`) and the rule
    /// is applied once; if not, copy k is the rule applied k times. `seq` lays the copies out one
    /// after another in time.
    Count { seq: bool, n: DrawExpr, rule: Vec<DrawOp> },

    /// The body of a `Brush { … }`: the marks of one note. Every move in it
    /// is about the note, in a bracket or out of one — `Xm Ym Zm` multiply a
    /// mark's offset from the note, `Rx Ry Rz` turn it about the note, `X Y
    /// Z` read that offset — and `Sm` is the size of the mark at every
    /// depth. Always the whole of a pipeline (see `parse_pipeline`), so a
    /// voice wearing a `Draw` and a `Brush` runs each by its own rule.
    AboutNote(Vec<DrawOp>),
}

/// The byte the surface writes at the head of a `Brush { … }` body when it
/// lowers it to a draw block (`draw_warp_ops::lower`); `parse_pipeline` reads
/// it as "this whole body is about the note".
pub const ABOUT_NOTE_MARK: char = '@';

/// `body` without the mark at its head, and whether it had one.
pub fn without_about_note_mark(body: &str) -> (&str, bool) {
    match body.trim_start().strip_prefix(ABOUT_NOTE_MARK) {
        Some(rest) => (rest, true),
        None => (body, false),
    }
}

/// A draw pipeline: ops applied left to right to the note's figure.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawPipeline {
    pub ops: Vec<DrawOp>,
}

/// A top-level `draw NAME = { … }` definition.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawDef {
    pub name: String,
    pub pipeline: DrawPipeline,
}

// ---------------------------------------------------------------------------
// THE ONE WALKER
// ---------------------------------------------------------------------------
//
// "What does this op contain" is answered here and nowhere else, so a pass
// that needs to look inside every op cannot forget one.

/// Visit every op list an op contains.
///
/// (`HalfOpen` holds one range and no list: what a pass needs of it, its
/// values, is reached through [`for_each_expr`].)
///
/// EXHAUSTIVE ON PURPOSE — no `_` arm. A new nesting op is a compile error
/// here rather than a silent gap somewhere else.
pub fn for_each_child<'a>(op: &'a DrawOp, f: &mut dyn FnMut(&'a [DrawOp])) {
    match op {
        DrawOp::Overlay { items } | DrawOp::Seq { items } => {
            for it in items {
                f(it);
            }
        }
        DrawOp::Count { rule, .. } => f(rule),
        DrawOp::AboutNote(body) => f(body),
        DrawOp::Move(..)
        | DrawOp::Offset(..)
        | DrawOp::Direction(..)
        | DrawOp::Span(..)
        | DrawOp::OffsetSpan(..)
        | DrawOp::HalfOpen(..)
        | DrawOp::Tint { .. }
        | DrawOp::TintSpan(..)
        | DrawOp::Paint
        | DrawOp::Gradient { .. }
        | DrawOp::Into { .. }
        | DrawOp::Warm(..)
        | DrawOp::Pick(..)
        | DrawOp::Lm(..)
        | DrawOp::AsIs => {}
    }
}

/// Mutable twin of [`for_each_child`].
pub fn for_each_child_mut<'a>(op: &'a mut DrawOp, f: &mut dyn FnMut(&'a mut Vec<DrawOp>)) {
    match op {
        DrawOp::Overlay { items } | DrawOp::Seq { items } => {
            for it in items {
                f(it);
            }
        }
        DrawOp::Count { rule, .. } => f(rule),
        DrawOp::AboutNote(body) => f(body),
        DrawOp::Move(..)
        | DrawOp::Offset(..)
        | DrawOp::Direction(..)
        | DrawOp::Span(..)
        | DrawOp::OffsetSpan(..)
        | DrawOp::HalfOpen(..)
        | DrawOp::Tint { .. }
        | DrawOp::TintSpan(..)
        | DrawOp::Paint
        | DrawOp::Gradient { .. }
        | DrawOp::Into { .. }
        | DrawOp::Warm(..)
        | DrawOp::Pick(..)
        | DrawOp::Lm(..)
        | DrawOp::AsIs => {}
    }
}

/// Depth-first over every op in a chain, including nested ones.
pub fn visit_ops<'a>(ops: &'a [DrawOp], f: &mut dyn FnMut(&'a DrawOp)) {
    for op in ops {
        f(op);
        for_each_child(op, &mut |child| visit_ops(child, f));
    }
}

/// True if any op in the chain (at any depth) satisfies `pred`.
pub fn any_op(ops: &[DrawOp], pred: &mut dyn FnMut(&DrawOp) -> bool) -> bool {
    let mut found = false;
    visit_ops(ops, &mut |op| {
        if pred(op) {
            found = true;
        }
    });
    found
}

/// Every expression an op carries directly (not those of nested ops; the
/// range a `HalfOpen` holds is its own).
pub fn for_each_expr<'a>(op: &'a DrawOp, f: &mut dyn FnMut(&'a DrawExpr)) {
    match op {
        DrawOp::Move(_, e)
        | DrawOp::Warm(e)
        | DrawOp::Pick(e)
        | DrawOp::Lm(e) => f(e),
        DrawOp::TintSpan(stops) => {
            for c in stops {
                for e in c {
                    f(e);
                }
            }
        }
        DrawOp::Into { t, .. } => f(t),
        DrawOp::Offset((x, y, z)) | DrawOp::Direction((x, y, z)) => {
            f(x);
            f(y);
            f(z);
        }
        DrawOp::Span(_, stops) => stops.iter().for_each(|e| f(e)),
        DrawOp::OffsetSpan(pts) => {
            for (x, y, z) in pts {
                f(x);
                f(y);
                f(z);
            }
        }
        DrawOp::Tint { r, g, b, a } => {
            f(r);
            f(g);
            f(b);
            f(a);
        }
        DrawOp::Paint => {}
        DrawOp::Gradient { x, y, z, .. } => {
            for e in [x, y, z].into_iter().flatten() {
                f(e);
            }
        }
        DrawOp::Count { n, .. } => f(n),
        DrawOp::HalfOpen(range) => for_each_expr(range, f),
        DrawOp::Overlay { .. } | DrawOp::Seq { .. } | DrawOp::AboutNote(_) | DrawOp::AsIs => {}
    }
}

/// Mutable twin of [`for_each_expr`].
pub fn for_each_expr_mut(op: &mut DrawOp, f: &mut dyn FnMut(&mut DrawExpr)) {
    match op {
        DrawOp::Move(_, e)
        | DrawOp::Warm(e)
        | DrawOp::Pick(e)
        | DrawOp::Lm(e) => f(e),
        DrawOp::TintSpan(stops) => {
            for c in stops {
                for e in c {
                    f(e);
                }
            }
        }
        DrawOp::Into { t, .. } => f(t),
        DrawOp::Offset((x, y, z)) | DrawOp::Direction((x, y, z)) => {
            f(x);
            f(y);
            f(z);
        }
        DrawOp::Span(_, stops) => stops.iter_mut().for_each(|e| f(e)),
        DrawOp::OffsetSpan(pts) => {
            for (x, y, z) in pts {
                f(x);
                f(y);
                f(z);
            }
        }
        DrawOp::Tint { r, g, b, a } => {
            f(r);
            f(g);
            f(b);
            f(a);
        }
        DrawOp::Paint => {}
        DrawOp::Gradient { x, y, z, .. } => {
            for e in [x, y, z].into_iter().flatten() {
                f(e);
            }
        }
        DrawOp::Count { n, .. } => f(n),
        DrawOp::HalfOpen(range) => for_each_expr_mut(range, f),
        DrawOp::Overlay { .. } | DrawOp::Seq { .. } | DrawOp::AboutNote(_) | DrawOp::AsIs => {}
    }
}

/// True if a counted rule holds a span of its own (not one inside a nested
/// counted bracket, which belongs to that bracket).
pub fn rule_has_span(rule: &[DrawOp]) -> bool {
    fn walk(ops: &[DrawOp]) -> bool {
        ops.iter().any(|op| match op {
            DrawOp::Span(..) | DrawOp::OffsetSpan(..) | DrawOp::TintSpan(..) | DrawOp::HalfOpen(..) => true,
            DrawOp::Count { .. } => false,
            DrawOp::Overlay { items } | DrawOp::Seq { items } => items.iter().any(|it| walk(it)),
            _ => false,
        })
    }
    walk(rule)
}

#[cfg(test)]
mod walker_tests {
    use super::*;

    fn lit(v: f32) -> DrawExpr {
        DrawExpr::Lit(v)
    }

    #[test]
    fn descends_into_lists_and_rules() {
        let ops = vec![DrawOp::Overlay {
            items: vec![vec![DrawOp::Count {
                seq: true,
                n: lit(3.0),
                rule: vec![DrawOp::Into { name: "word".into(), t: lit(1.0) }],
            }]],
        }];
        let mut found = None;
        visit_ops(&ops, &mut |o| {
            if let DrawOp::Into { name, .. } = o {
                found = Some(name.clone());
            }
        });
        assert_eq!(found.as_deref(), Some("word"));
    }

    #[test]
    fn a_span_belongs_to_its_nearest_count() {
        let inner = DrawOp::Count {
            seq: false,
            n: lit(4.0),
            rule: vec![DrawOp::Span(MoveKind::Xa, vec![lit(0.0), lit(1.0)])],
        };
        assert!(!rule_has_span(&[inner.clone()]));
    }
}
