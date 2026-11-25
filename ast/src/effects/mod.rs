//! Bus effects as the language sees them: rational parameters, times in
//! `l` units, an LFO clocked in cycles per `l`.
//!
//! `| Delay { time: 3/8, feedback: 1/2 } | Reverb { size: 3/4 }` pushes one
//! [`EffectDef`] per op onto every point it touches, in signal order. Points
//! that end up with the same chain suffix share one running instance of
//! each effect on it (see `weresocool_synth::effects`), so a named patch
//! applied to two lines is one delay fed by both — the modular-synth reading
//! of "one module, two cables in".
//!
//! Every parameter is optional in source; the defaults live in
//! [`DelayParams::resolved`] / [`ReverbParams::resolved`] so the formatter
//! can print exactly what was written.

mod params;

pub use crate::modulation::*;
pub use crate::placement::*;
pub use crate::value::*;
pub use params::*;
