#[macro_use]
extern crate lalrpop_util;
// ── kintaro-DSL front end ──────────────────────────────────────────────
// The extended-language layer that runs BEFORE the socool grammar: `use`
// imports, parameterized defs, warp/draw/surface block extraction (each with
// its own lalrpop grammar), palette hoisting, and the shared expr/scanning
// helpers. Text in, text + ASTs out — the visual codegen for these ASTs
// lives in kintaro (bevy side).
pub mod draw;
pub mod dsl_expr;
pub mod dsl_extract;
pub mod front_end;
pub mod dsl_imports;
pub mod dsl_compose;
pub mod dsl_let;
pub mod dsl_params;
pub mod draw_warp_ops;
/// The old name of [`draw_warp_ops`].
pub use draw_warp_ops as dsl_surface;
pub mod dsl_parse_error;
pub mod camera;
pub mod canvas;
pub mod color_def;
pub mod light;
pub mod text_def;
pub mod palette;
pub mod surface_dsl;
pub mod layer;
pub mod warp;

pub mod error_handling;
/// Re-exported so hosts that only depend on the parser (kintaro) can offer
/// the same did-you-mean suggestions the audio front end does.
pub use weresocool_error::nearest_names;
pub mod float_to_rational;
pub mod imports;
#[allow(clippy::all)]
pub mod parser;
pub mod tests;
#[cfg(test)]
mod control_test;
#[cfg(test)]
mod test;

pub use self::parser::{
    filename_to_vec_string, parse_file, parse_for_format, parse_to_raw_ast, reject_wgsl_blocks,
    FormatParseResult, Init, ParsedComposition,
};
