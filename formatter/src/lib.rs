//! WereSoCool source code formatter
//!
//! This crate provides formatting capabilities for `.socool` files.
//! It parses source code into an AST and then pretty-prints it back
//! to a canonical format.
//!
//! ## Canonical spellings
//! A def is printed as written, whitespace normalized, with every old
//! spelling rewritten to the one the language documents — see
//! [`modernize`] for the table. `weresocool fmt -i` is how a piece moves
//! forward.

mod config;
mod error;
mod format;
mod format_ast;
pub mod modernize;
mod text;

pub use config::FormatConfig;
pub use error::FormatError;
pub use format_ast::{FormatDef, FormatNode, FormatParseResult, FormatTerm, Span};

use weresocool_parser::{Init, ParsedComposition};

/// Format source code string. Works on the text, statement by statement,
/// so it formats any piece the current language reads, with no parse.
pub fn format_source(source: &str, _config: &FormatConfig) -> Result<String, FormatError> {
    Ok(text::format_text(source))
}

/// Format with access to original source (for span-based text extraction)
pub fn format_with_source(parsed: &ParsedComposition, source: &str, config: &FormatConfig) -> String {
    format::format_composition_with_source(parsed, source, source, config)
}

/// Format a parsed composition
pub fn format_parsed(parsed: &ParsedComposition, config: &FormatConfig) -> String {
    format::format_composition(parsed, config)
}

/// Format just an Init block
pub fn format_init(init: &Init, config: &FormatConfig) -> String {
    format::format_init_block(init, config)
}
