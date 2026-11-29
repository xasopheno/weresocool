//! The control surface: what a piece puts on knobs, and how the knobs reach
//! the sound.
//!
//! A knob is a number with a `^` on it, written where the number is:
//!
//! ```text
//! pad = {
//!   Saw
//!   | Gm ^1 { max: 3, name: "pad" }
//!   | Lowpass { cutoff: Lfo { base: ^8 { max: 40 }, rate: ^1/4, depth: ^6 }, q: ^2 }
//!   | Delay Ctl { time: 3/16, feedback: 1/2, mix: 1/3 }
//! }
//! ```
//!
//! `^r` goes anywhere a value goes: a point slot, a filter's or bus stage's
//! argument, the `base`, `rate`, `depth` or `phase` of an `Lfo { }`. A
//! trailing `{ min, max, step, style, name }` is optional. `Ctl` before a
//! block (`Delay Ctl { … }`, `Lowpass Ctl { … }`, `Lfo Ctl { … }`) puts a
//! `^` on every number in it.
//!
//! The value becomes a WAVE on the slot's polynomial: the constant stays the
//! written number and one term worth `table − number` is added (see
//! [`crate::effects::Term::terms_of`]). Until someone turns the knob the
//! term is zero, so a knob changes nothing about the sound it is written on,
//! and the ring's own laws say what `Gm ^2 | Gm 1/2` means. The voice reads
//! the table on its control grid; an offline render seeds the table from
//! the written numbers first, so a print is what the source says.
//!
//! The grammar allocates a knob's slot as it parses; [`label`] then walks
//! each def to give the knob its group (the def), its path and its default
//! range. "Save to source" ([`write_back`]) overwrites the number after the
//! `^` and nothing else.

mod defaults;
mod label;
mod movers;
mod write_back;

pub use defaults::{default_range, default_scale, labelling_unit, set_unit_ranges, UnitRanges};
pub use label::{label, visit_params, visit_values, Site, ValueSite};
pub use movers::{knob_roles, what_moves, KnobRoles};
pub use write_back::{what_to_write, write_back};
pub use weresocool_shared::{mic_slot_name, rational_text, Control, CtlKey, CtlPath, CtlScale, CtlStyle, Group, Surface, MIC_F, MIC_G, MIC_ON};

use crate::Span;
use num_rational::Rational64;

/// An error with a byte offset, for the parser's line/column display.
#[derive(Clone, Debug, PartialEq)]
pub struct CtlError {
    pub at: usize,
    pub msg: String,
}

impl CtlError {
    pub fn new(at: usize, msg: impl Into<String>) -> Self {
        Self { at, msg: msg.into() }
    }
}

/// The keys a knob's `{ … }` may write.
pub const CTL_KEYS: &[&str] = &["name", "min", "max", "step", "style", "scale", "group"];

/// A knob as written: the number, where it is, and its options.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CtlOpts {
    pub name: Option<String>,
    pub value: Rational64,
    /// The number's span, for "Save to source".
    pub value_span: Option<Span>,
    pub min: Option<Rational64>,
    pub max: Option<Rational64>,
    pub step: Option<Rational64>,
    pub style: Option<CtlStyle>,
    pub scale: Option<CtlScale>,
    /// The panel the knob is drawn in, when the composer names one.
    pub group: Option<String>,
}

/// A human label from a path: `Gm`, `Lowpass cutoff`, `Fm rate`.
pub fn label_of(path: &CtlPath) -> String {
    let mut s = path.op.clone();
    if let Some(k) = &path.key {
        s.push(' ');
        s.push_str(k);
    }
    match path.lfo_key {
        Some(CtlKey::Rate) => s.push_str(" rate"),
        Some(CtlKey::Depth) => s.push_str(" depth"),
        Some(CtlKey::Phase) => s.push_str(" phase"),
        _ => {}
    }
    if path.index > 0 {
        s.push_str(&format!(" [{}]", path.index));
    }
    s
}
