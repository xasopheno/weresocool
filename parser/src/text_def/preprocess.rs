//! Strip `text NAME = { "…" }` blocks before any other DSL sees them.
//!
//! Same scan-and-blank shape as the light extractor, and for the same reason:
//! a text def is a leaf, nothing refers to one from inside a warp or a draw
//! body, and the audio path has no use for it. Blocks are replaced byte for
//! byte with spaces so every downstream byte-span stays aligned.

use crate::dsl_extract::{extract_defs, DefError};
use crate::dsl_parse_error::DslParseError;
use crate::text_def::ast::TextDef;
use crate::text_def::text_grammar::BodyParser;

#[derive(Debug)]
pub struct TextPreprocessed {
    /// Source with every `text NAME = { … }` block blanked.
    pub stripped: String,
    /// Parsed text defs, in source order.
    pub texts: Vec<TextDef>,
}

/// Why the texts could not be read: the error every def kind shares.
pub type TextPreprocessError = DefError;

pub fn extract_texts(source: &str) -> Result<TextPreprocessed, TextPreprocessError> {
    let found = extract_defs(source, "text", |block| {
        BodyParser::new()
            .parse(&block.body)
            .map(|(string, fields)| TextDef::from_fields(block.name.clone(), string, fields))
            .map_err(|e| DslParseError::from_lalrpop("text", e, &block.body))
    })?;
    Ok(TextPreprocessed { stripped: found.stripped, texts: found.items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_a_string_and_its_placement() {
        let src = "text secret = { \"REMEMBER\", size: 0.42, at: (0, 0.1) }\nx = { Fm 1 }";
        let pre = extract_texts(src).unwrap();
        assert_eq!(pre.texts.len(), 1);
        assert_eq!(pre.texts[0].name, "secret");
        assert_eq!(pre.texts[0].string, "REMEMBER");
        assert!(pre.texts[0].size.is_some() && pre.texts[0].at.is_some());
        assert_eq!(pre.stripped.len(), src.len());
        assert!(pre.stripped.contains("x = { Fm 1 }"));
    }

    #[test]
    fn the_string_is_the_only_required_term() {
        let pre = extract_texts("text a = { \"HI\" }").unwrap();
        assert_eq!(pre.texts[0].string, "HI");
        assert!(pre.texts[0].size.is_none());
    }

    #[test]
    fn a_def_merely_starting_with_text_is_left_alone() {
        let src = "texture = { Fm 1 }";
        assert_eq!(extract_texts(src).unwrap().stripped, src);
        assert!(extract_texts(src).unwrap().texts.is_empty());
    }
}
