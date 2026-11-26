//! Thin wrapper for the lalrpop-generated draw grammar. Handles the one piece
//! of source rewriting the default lalrpop lexer can't: `τ` → `tau` (in
//! `grammar_helpers::preprocess`).

use crate::draw::ast::{without_about_note_mark, DrawExpr, DrawOp, DrawPipeline, ABOUT_NOTE_MARK};
use crate::draw::draw_grammar::{ExprParser, PipelineParser};
use crate::draw::grammar_helpers as h;

/// Draw parse errors go through `dsl_parse_error::DslParseError` for consistent
/// pretty source-context display across all kintaro DSLs.
pub use crate::dsl_parse_error::DslParseError as ParseError;

/// A draw body, parsed. The body of a `Brush { … }` arrives with
/// [`ABOUT_NOTE_MARK`] at its head and comes back as one
/// [`DrawOp::AboutNote`] holding its ops; a `Draw { … }` body comes back as
/// its ops. The mark is read as a space, so every byte offset in an error
/// is where the composer wrote it.
pub fn parse_pipeline(src: &str) -> Result<DrawPipeline, ParseError> {
    let about_note = without_about_note_mark(src).1;
    let body = if about_note { src.replacen(ABOUT_NOTE_MARK, " ", 1) } else { src.to_string() };
    let rewritten = h::preprocess(&body);
    let pipeline = PipelineParser::new()
        .parse(&rewritten)
        .map_err(|e| ParseError::from_lalrpop("draw", e, &rewritten))?;
    if about_note {
        return Ok(DrawPipeline { ops: vec![DrawOp::AboutNote(pipeline.ops)] });
    }
    Ok(pipeline)
}

/// Parse a bare EXPRESSION with the shared expression grammar.
///
/// Law 4 says the visual DSLs share one expression language. warp and draw
/// share the AST, but brush `wgsl` captured its expressions with regexes,
/// because there was no way to call this grammar from outside a pipeline —
/// which is how wgsl ended up with its own dialect (quoted strings, an
/// uppercase-vs-lowercase lexer split, `Cycle` handled by a text rewrite).
/// This is that missing entry point.
pub fn parse_expr(src: &str) -> Result<DrawExpr, ParseError> {
    let rewritten = h::preprocess(src);
    ExprParser::new()
        .parse(&rewritten)
        .map_err(|e| ParseError::from_lalrpop("expression", e, &rewritten))
}

/// The names these had while a hand-written parser stood beside the grammar.
pub use self::{parse_expr as parse_expr_lalrpop, parse_pipeline as parse_pipeline_lalrpop};

#[cfg(test)]
mod range_tests {
    use super::parse_pipeline;
    use crate::draw::ast::{for_each_expr, for_each_expr_mut, rule_has_span, DrawExpr, DrawOp, MoveKind};

    fn only_op(src: &str) -> DrawOp {
        let mut ops = parse_pipeline(src).unwrap_or_else(|e| panic!("{src}: {e}")).ops;
        assert_eq!(ops.len(), 1, "{src}");
        ops.pop().unwrap()
    }

    fn rule_of(src: &str) -> Vec<DrawOp> {
        match only_op(src) {
            DrawOp::Count { rule, .. } => rule,
            other => panic!("{src}: not a counted bracket: {other:?}"),
        }
    }

    fn stops_short_of(op: &DrawOp, is_the_range: impl Fn(&DrawOp) -> bool) -> bool {
        matches!(op, DrawOp::HalfOpen(range) if is_the_range(range))
    }

    #[test]
    fn a_range_that_stops_short_is_the_same_range_marked() {
        let closed = rule_of("Overlay 4 [Rz 0..1]");
        let short = rule_of("Overlay 4 [Rz 0..<1]");
        assert_eq!(closed, vec![DrawOp::Span(MoveKind::Rz, vec![DrawExpr::Lit(0.0), DrawExpr::Lit(1.0)])]);
        assert_eq!(short, vec![DrawOp::HalfOpen(Box::new(closed[0].clone()))]);
    }

    #[test]
    fn every_word_that_takes_a_range_takes_one_that_stops_short() {
        for word in ["Xa", "Ya", "Za", "Xm", "Ym", "Zm", "Sm", "Rx", "Ry", "Rz", "Bm", "Am", "Ta", "Vm"] {
            let rule = rule_of(&format!("Overlay 4 [{word} 0..<1]"));
            assert!(stops_short_of(&rule[0], |r| matches!(r, DrawOp::Span(..))), "{word}: {rule:?}");
        }
        let points = rule_of("Overlay 4 [(0, 0)..<(1, 0)]");
        assert!(stops_short_of(&points[0], |r| matches!(r, DrawOp::OffsetSpan(..))), "{points:?}");
        let colours = rule_of("Overlay 4 [Tint (1, 0, 0)..<(0, 0, 1)]");
        assert!(stops_short_of(&colours[0], |r| matches!(r, DrawOp::TintSpan(..))), "{colours:?}");
    }

    #[test]
    fn it_reads_with_or_without_spaces_and_beside_arithmetic() {
        let tight = rule_of("Overlay 12 [Xa 0.1 | Rz 0..<1]");
        assert_eq!(tight, rule_of("Overlay 12 [Xa 0.1 | Rz 0 ..< 1]"));
        assert_eq!(tight.len(), 2);
        let sums = rule_of("Overlay 12 [Rz (1/4)..<(1/4 + 1) | Xa -0.1..<-0.2]");
        assert!(sums.iter().all(|op| matches!(op, DrawOp::HalfOpen(_))), "{sums:?}");
    }

    #[test]
    fn a_curve_may_stop_short_of_its_last_stop_only() {
        let curve = rule_of("Overlay 9 [(0, 0)..(1, 1)..<(2, 0)]");
        assert!(stops_short_of(&curve[0], |r| matches!(r, DrawOp::OffsetSpan(points) if points.len() == 3)), "{curve:?}");
        let sizes = rule_of("Overlay 9 [Sm 1..2..<1]");
        assert!(stops_short_of(&sizes[0], |r| matches!(r, DrawOp::Span(MoveKind::Sm, stops) if stops.len() == 3)), "{sizes:?}");
        for wrong in ["Overlay 9 [Sm 1..<2..1]", "Overlay 9 [(0, 0)..<(1, 1)..(2, 0)]", "Overlay 9 [Tint (1, 1, 1)..<(0, 0, 0)..<(1, 0, 0)]"] {
            let refused = parse_pipeline(wrong).expect_err(wrong).to_string();
            assert!(refused.contains("`..<` goes before the last value of a range only"), "{wrong}: {refused}");
        }
    }

    #[test]
    fn a_rule_holding_one_is_a_path_as_with_any_range() {
        assert!(rule_has_span(&rule_of("Overlay 4 [Rz 0..<1]")));
        assert!(rule_has_span(&rule_of("Overlay 4 [Xa 0.1 | Overlay [AsIs, Rz 0..<1]]")));
    }

    #[test]
    fn one_inside_a_nested_count_belongs_to_that_count() {
        assert!(!rule_has_span(&rule_of("Overlay 4 [Overlay 3 [Rz 0..<1]]")));
    }

    #[test]
    fn its_values_are_reached_by_the_one_walker() {
        let mut rule = rule_of("Overlay 4 [Rz first..<last]");
        let mut names = Vec::new();
        for_each_expr(&rule[0], &mut |e| {
            if let DrawExpr::Field(name) = e {
                names.push(name.clone());
            }
        });
        assert_eq!(names, ["first", "last"]);
        for_each_expr_mut(&mut rule[0], &mut |e| *e = DrawExpr::Lit(0.5));
        let halves = DrawOp::Span(MoveKind::Rz, vec![DrawExpr::Lit(0.5), DrawExpr::Lit(0.5)]);
        assert_eq!(rule[0], DrawOp::HalfOpen(Box::new(halves)));
    }
}
