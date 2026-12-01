//! The warp parser: a thin wrapper invoking the lalrpop-generated grammar.
//! This is the sole warp parser (the old hand-written `parser.rs` was removed
//! once the differential test proved AST parity across every shipped `.socool`).

use crate::warp::ast::{Chan, WarpPipeline};
use crate::warp::warp_grammar::{OpsOnlyPipelineParser, PipelineParser, PipelineWithStateParser};

/// Warp parse errors go through `dsl_parse_error::DslParseError` for consistent
/// pretty source-context display across all kintaro DSLs.
pub use crate::dsl_parse_error::DslParseError as ParseError;

pub fn parse_pipeline(src: &str) -> Result<WarpPipeline, ParseError> {
    PipelineParser::new()
        .parse(src)
        .map_err(|e| ParseError::from_lalrpop("warp", e, src))
}

/// Parse a warp body that may begin with a `state { name: chan, ... }` block.
pub fn parse_pipeline_with_state(
    src: &str,
) -> Result<(Vec<(String, Chan)>, WarpPipeline), ParseError> {
    PipelineWithStateParser::new()
        .parse(src)
        .map_err(|e| ParseError::from_lalrpop("warp", e, src))
}

/// Parse an ops-only warp body (no source — implicit `Prev`). Used by the
/// inline `| warp { … }` form and by `background` bodies that start straight
/// at an op (`Raw { … } | Bloom …`).
pub fn parse_ops_only(src: &str) -> Result<WarpPipeline, ParseError> {
    OpsOnlyPipelineParser::new()
        .parse(src)
        .map_err(|e| ParseError::from_lalrpop("warp", e, src))
}

/// The names these had while a hand-written parser stood beside the grammar.
pub use self::{
    parse_ops_only as parse_ops_only_lalrpop, parse_pipeline as parse_pipeline_lalrpop,
    parse_pipeline_with_state as parse_pipeline_with_state_lalrpop,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_adds_no_written_numbers() {
        for src in ["Color [#c7b594] | Bm 2", "Scene | Color [#c7b594] | Bm 2", "Scene | Overlay Stack [Color [#26101a], AsIs] | Bm 2"] {
            let ops = format!("{:?}", parse_pipeline(src).expect("parses").ops);
            let written = ops.matches(" Lit(").count() + ops.matches("[Lit(").count() + ops.matches("(Lit(").count();
            assert_eq!(written, 1, "only the 2 is written in `{src}`: {ops}");
        }
    }

    #[test]
    fn a_colour_first_is_the_colour_and_after_a_picture_is_a_tint() {
        use crate::warp::ast::{Chan, WarpOp};
        let ground = parse_pipeline("Color [#c7b594] | Bm 1").expect("a colour opens a picture");
        assert!(matches!(ground.ops[0], WarpOp::Set { field: Chan::Rgb, .. }), "{:?}", ground.ops);
        let layer = parse_ops_only("Color [#c7b594] | Bm 1").expect("a colour opens a layer");
        assert!(matches!(layer.ops[0], WarpOp::Set { field: Chan::Rgb, .. }), "{:?}", layer.ops);
        let tinted = parse_pipeline("Scene | Color [#c7b594]").expect("a colour follows a picture");
        assert!(matches!(tinted.ops[0], WarpOp::Tint(..)), "{:?}", tinted.ops);
        let under = parse_pipeline("Prev | Overlay Stack [Color [#c7b594], AsIs]").expect("a colour opens an item");
        let WarpOp::Overlay { layers, .. } = &under.ops[0] else { panic!("{:?}", under.ops) };
        assert!(matches!(layers[0][0], WarpOp::Set { field: Chan::Rgb, .. }), "{:?}", layers[0]);
        assert!(matches!(layers[0][1], WarpOp::Set { field: Chan::A, .. }), "{:?}", layers[0]);
    }

    /// The block NAMES CHANNELS; it does not choose a buffer. `state` said
    /// otherwise, and 17 of the 36 defs that use it name only visible
    /// channels — so `fields` is the honest keyword and `state` is an alias
    /// those 17 keep working under.
    #[test]
    fn fields_and_state_are_the_same_block() {
        let a = parse_pipeline_with_state("fields { pigment: RGB, height: Sx } Prev")
            .expect("fields parses");
        let b = parse_pipeline_with_state("state { pigment: RGB, height: Sx } Prev")
            .expect("state still parses");
        assert_eq!(a, b);
        assert_eq!(a.0.len(), 2);
        assert_eq!(a.0[0], ("pigment".to_string(), Chan::Rgb));
        assert_eq!(a.0[1], ("height".to_string(), Chan::Sx));
    }

    /// A name is still a name — `fields` becoming a keyword must not stop a
    /// composer calling a channel `fields`.
    #[test]
    fn the_keyword_is_still_usable_as_a_field_name() {
        let (names, _) = parse_pipeline_with_state("fields { fields: Sx } Prev")
            .expect("parses");
        assert_eq!(names[0].0, "fields");
    }

    /// A file is a source like any other: its path is kept as written.
    #[test]
    fn a_picture_and_a_film_are_sources() {
        let film = parse_pipeline("Video(\"clips/rain.mp4\") | Rz 0.02").expect("a film parses");
        assert_eq!(film.source, crate::warp::Source::Media("clips/rain.mp4".to_string()));
        assert_eq!(film.ops.len(), 1);
        let still = parse_pipeline("Image(\"wall.png\")").expect("a picture parses");
        assert_eq!(still.source, crate::warp::Source::Media("wall.png".to_string()));
    }

    /// A colour pass keeps its keys as written and in the order written,
    /// and refuses a key it does not have.
    #[test]
    fn a_colour_pass_keeps_its_keys_in_the_order_written() {
        let graded = parse_pipeline("Scene | ColorGrade { contrast: 1.2, exposure: 0.5 }").expect("parses");
        match &graded.ops[0] {
            crate::warp::WarpOp::ColorGrade(keys) => {
                let names: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
                assert_eq!(names, vec!["contrast", "exposure"]);
            }
            other => panic!("not a colour pass: {other:?}"),
        }
        assert!(parse_pipeline("Scene | ColorGrade").is_ok());
        assert!(parse_pipeline("Scene | ColorGrade { brightness: 1 }").is_err());
        assert!(parse_pipeline("Scene | ColorGrade { gain: 1, gain: 2 }").is_err());
    }
}
