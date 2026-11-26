//! The audio grammar and what stands around it.
//!
//! - [`front`]: a piece read from a file or a string, its imports, and how
//!   an error is reported.
//! - [`effect_actions`], [`control_actions`], [`grammar_actions`]: the
//!   functions the grammar (`socool.lalrpop`) calls as it builds the tree.
//!
//! Everything is re-exported here, so `parser::parse_file` and the names
//! the grammar imports stay where they were.
lalrpop_mod!(pub socool);

pub mod control_actions;
pub mod effect_actions;
pub mod front;
pub mod grammar_actions;

pub use control_actions::*;
pub use effect_actions::*;
pub use front::*;
pub use grammar_actions::*;
