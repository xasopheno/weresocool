//! Warp DSL — parsing + extraction half (bevy-free).
//!
//! `.socool source → preprocess::extract_warps → parser → AST`. The visual
//! half (codegen → WGSL, lint, tweak, inspector) lives in the kintaro crate;
//! this half is enough to STRIP warp blocks from a composition so weresocool
//! can parse the audio, and to hand the parsed `WarpDef`s to that visual half.

pub mod ast;
pub mod preprocess;
pub mod compose;

// The lalrpop-generated parser for the warp DSL.
// Grammar source: `src/warp/warp_grammar.lalrpop` (compiled by build.rs).
pub mod grammar_helpers;
pub mod parser;
/// The old name of [`parser`].
pub use parser as parser_lalrpop;
lalrpop_util::lalrpop_mod!(
    #[allow(clippy::all)]
    #[allow(dead_code)]
    pub warp_grammar,
    "/warp/warp_grammar.rs"
);

/// The tag a warp clause leaves on the notes that flow through it, where it
/// was written: `| air` becomes `| #kwarp_air`. A note's tags say which
/// warps it went through, inner first, so a colour whose notes went
/// different ways can be given one brush per way.
pub const TAG_PREFIX: &str = "kwarp_";

pub use ast::{Source, WarpBlendMode, WarpDef, WarpExpr, WarpOp, WarpPipeline};
pub use preprocess::{extract_warps, Preprocessed, PreprocessError};
