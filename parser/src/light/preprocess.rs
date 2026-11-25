//! Strip `light NAME = { … }` blocks from .socool source before the audio
//! grammar sees them, returning the parsed defs.
//!
//! Same scan-and-blank shape as `warp::preprocess::extract_warps`, minus
//! everything that made that one long: a light has no pipeline, no chain, no
//! attachment, and nothing refers to it from inside an audio def. It is the
//! smallest possible extractor, and deliberately so — a light is a fact about
//! the piece, not a program.
//!
//! Blocks are replaced BYTE-FOR-BYTE with spaces (newlines kept) so every
//! downstream byte offset — the promote pass's source scan above all — stays
//! aligned with the original file.

use crate::dsl_extract::{extract_defs, DefError};
use crate::dsl_parse_error::DslParseError;
use crate::light::ast::LightDef;
use crate::light::light_grammar::FieldsParser;

#[derive(Debug)]
pub struct LightPreprocessed {
    /// Source with every `light NAME = { … }` block blanked.
    pub stripped: String,
    /// Parsed light defs, in source order.
    pub lights: Vec<LightDef>,
}

/// Why the lights could not be read: the error every def kind shares.
pub type LightPreprocessError = DefError;

pub fn extract_lights(source: &str) -> Result<LightPreprocessed, LightPreprocessError> {
    let found = extract_defs(source, "light", |block| {
        FieldsParser::new()
            .parse(&block.body)
            .map(|fields| LightDef::from_fields(block.name.clone(), fields))
            .map_err(|e| DslParseError::from_lalrpop("light", e, &block.body))
    })?;
    Ok(LightPreprocessed { stripped: found.stripped, lights: found.items })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl_expr::Expr;

    #[test]
    fn extracts_a_directional_light() {
        let src = "light sun = { from: (-1, 1, 0), color: #ffd9a8, gain: 1.0 }\nx = { Fm 1 }";
        let pre = extract_lights(src).unwrap();
        assert_eq!(pre.lights.len(), 1);
        let l = &pre.lights[0];
        assert_eq!(l.name, "sun");
        assert_eq!(l.color.as_deref(), Some("#ffd9a8"));
        assert_eq!(l.gain, Some(Expr::Lit(1.0)));
        assert!(!l.ambient);
        assert!(l.from.is_some());
        // The audio source keeps its bytes and its lines.
        assert_eq!(pre.stripped.len(), src.len());
        assert!(pre.stripped.contains("x = { Fm 1 }"));
        assert!(!pre.stripped.contains("sun"));
    }

    #[test]
    fn ambient_needs_no_direction() {
        let pre = extract_lights("light sky = { ambient, color: skyblue, gain: 0.35 }").unwrap();
        let l = &pre.lights[0];
        assert!(l.ambient);
        assert!(l.from.is_none());
        assert_eq!(l.color.as_deref(), Some("skyblue"));
    }

    #[test]
    fn fields_are_expressions() {
        let pre = extract_lights("light sun = { from: (sin(clock * 0.1), 1, 0) }").unwrap();
        let (x, _, _) = pre.lights[0].from.clone().unwrap();
        assert!(matches!(x, Expr::Call(_, _)));
    }

    #[test]
    fn a_def_merely_starting_with_light_is_left_alone() {
        let src = "lighthouse = { Fm 1 }";
        let pre = extract_lights(src).unwrap();
        assert!(pre.lights.is_empty());
        assert_eq!(pre.stripped, src);
    }
}
