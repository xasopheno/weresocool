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

use num_rational::Rational64;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default,
)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
}

/// `Lfo { rate: 1/4, depth: 1/16, shape: Tri, phase: 1/4 }`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Lfo {
    /// Cycles per `l` (the piece's base length), so a faster piece wobbles
    /// faster with it.
    pub rate: Rational64,
    /// Peak excursion, in the units of the parameter it rides.
    pub depth: Rational64,
    pub shape: LfoShape,
    /// Starting phase in cycles, 0..1.
    pub phase: Rational64,
}

/// A parameter as written: a value, optionally `~ Lfo { … }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ModParam {
    pub base: Rational64,
    pub lfo: Option<Lfo>,
}

impl ModParam {
    pub fn constant(base: Rational64) -> Self {
        Self { base, lfo: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct DelayParams {
    /// Delay time in `l` units.
    pub time: Option<ModParam>,
    /// Feedback ratio 0..1.
    pub feedback: Option<ModParam>,
    /// Wet/dry 0..1.
    pub mix: Option<ModParam>,
    /// Feedback-path darkening 0..1.
    pub damp: Option<ModParam>,
    /// Stereo cross-feed 0 (straight) .. 1 (ping-pong).
    pub cross: Option<ModParam>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct ReverbParams {
    /// Tail length 0..1.
    pub size: Option<ModParam>,
    /// Tail darkening 0..1.
    pub damp: Option<ModParam>,
    /// Wet/dry 0..1.
    pub mix: Option<ModParam>,
}

pub const DELAY_KEYS: &[&str] = &["time", "feedback", "mix", "damp", "cross"];
pub const REVERB_KEYS: &[&str] = &["size", "damp", "mix"];
pub const LFO_KEYS: &[&str] = &["rate", "depth", "shape", "phase"];

fn r(n: i64, d: i64) -> Rational64 {
    Rational64::new(n, d)
}

fn or_default(p: &Option<ModParam>, n: i64, d: i64) -> ModParam {
    p.clone().unwrap_or_else(|| ModParam::constant(r(n, d)))
}

impl DelayParams {
    /// Every parameter filled in: `time 1/4, feedback 1/2, mix 1/3, damp 1/2, cross 0`.
    pub fn resolved(&self) -> ResolvedDelay {
        ResolvedDelay {
            time: or_default(&self.time, 1, 4),
            feedback: or_default(&self.feedback, 1, 2),
            mix: or_default(&self.mix, 1, 3),
            damp: or_default(&self.damp, 1, 2),
            cross: or_default(&self.cross, 0, 1),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl ReverbParams {
    /// Every parameter filled in: `size 1/2, damp 1/2, mix 1/4`.
    pub fn resolved(&self) -> ResolvedReverb {
        ResolvedReverb {
            size: or_default(&self.size, 1, 2),
            damp: or_default(&self.damp, 1, 2),
            mix: or_default(&self.mix, 1, 4),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedDelay {
    pub time: ModParam,
    pub feedback: ModParam,
    pub mix: ModParam,
    pub damp: ModParam,
    pub cross: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedReverb {
    pub size: ModParam,
    pub damp: ModParam,
    pub mix: ModParam,
}

/// One effect on a point's chain, as written.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum EffectDef {
    Delay(DelayParams),
    Reverb(ReverbParams),
}
