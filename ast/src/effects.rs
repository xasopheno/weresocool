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
    /// `Sh`: sample-and-hold — a new random level each cycle, held.
    SampleHold,
    /// `Walk`: the same random levels, glided between.
    Walk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum FilterMode {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum DriveShape {
    #[default]
    Tanh,
    Fold,
    Clip,
}

/// `Lfo { base: 3/4, rate: 1/4, depth: 1/16, shape: Tri, phase: 1/4 }`
///
/// `base` is the value being wobbled and belongs to the [`ModParam`], not
/// here — it is accepted as a key so that a modulated parameter looks like
/// every other block in the language rather than needing an operator of its
/// own.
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

/// `Filter { cutoff: 4 ~ Lfo { … }, res: 3/4, drive: 2, mode: Lowpass }`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct FilterParams {
    /// Cutoff as a ratio of `f`, like `Lowpass`.
    pub cutoff: Option<ModParam>,
    /// Resonance 0..1.
    pub res: Option<ModParam>,
    /// Input drive; 0 bypasses the saturator.
    pub drive: Option<ModParam>,
    pub mode: Option<FilterMode>,
}

/// `Drive { gain: 4, out: 1/2, shape: Fold }`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct DriveParams {
    pub gain: Option<ModParam>,
    pub out: Option<ModParam>,
    pub shape: Option<DriveShape>,
}

/// `Ring { fm: 3/2, depth: 1 }` — the modulator is `fm × f` Hz.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct RingParams {
    pub fm: Option<ModParam>,
    pub depth: Option<ModParam>,
}

/// `Comb { fm: 1, feedback: 19/20, damp: 1/2, mix: 1/2 }` — a resonator tuned to `fm × f`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CombParams {
    pub fm: Option<ModParam>,
    pub feedback: Option<ModParam>,
    pub damp: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// `Crush { bits: 6, rate: 8, mix: 1 }` — `rate` is a sample-hold rate as a ratio of `f`; 0 is off.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CrushParams {
    pub bits: Option<ModParam>,
    pub rate: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// `Grain { size: 1/8, density: 8, pitch: 2, spray: 1/2, freeze: 0, mix: 1/2 }`
/// — `size` and `spray` in `l` units, `density` in grains per `l`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct GrainParams {
    pub size: Option<ModParam>,
    pub density: Option<ModParam>,
    pub pitch: Option<ModParam>,
    pub spray: Option<ModParam>,
    pub freeze: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// `Limit { gain: 2, ceiling: 49/50, release: 1/16, lookahead: 1/64 }` — a
/// brick wall. `release` and `lookahead` are in `l` units; `ceiling` is a
/// fraction of full scale; `gain` is how hard you drive into it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct LimitParams {
    pub gain: Option<ModParam>,
    pub ceiling: Option<ModParam>,
    pub release: Option<ModParam>,
    pub lookahead: Option<ModParam>,
}

/// What a `Mod` moves. `Fm` and `Fa` both reach the note's frequency; the
/// difference is only whether depth was written as a ratio of `f` or in Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum ModTarget {
    #[default]
    Fm,
    Fa,
    Gm,
    Pa,
}

/// `Mod { on: Fm, rate: 1/4, depth: 1/16, shape: Tri, phase: 0 }` — an LFO on
/// one of the note's own parameters. Composes by concatenation, like filters
/// and effects, because the parameters themselves compose algebraically and a
/// modulated rational has no product.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Modulation {
    pub target: ModTarget,
    pub lfo: Lfo,
}

pub const MOD_KEYS: &[&str] = &["on", "rate", "depth", "shape", "phase"];
pub const LIMIT_KEYS: &[&str] = &["gain", "ceiling", "release", "lookahead"];
pub const COMB_KEYS: &[&str] = &["fm", "feedback", "damp", "mix"];
pub const CRUSH_KEYS: &[&str] = &["bits", "rate", "mix"];
pub const GRAIN_KEYS: &[&str] = &["size", "density", "pitch", "spray", "freeze", "mix"];
pub const DELAY_KEYS: &[&str] = &["time", "feedback", "mix", "damp", "cross"];
pub const REVERB_KEYS: &[&str] = &["size", "damp", "mix"];
pub const FILTER_KEYS: &[&str] = &["cutoff", "res", "drive", "mode"];
pub const DRIVE_KEYS: &[&str] = &["gain", "out", "shape"];
pub const RING_KEYS: &[&str] = &["fm", "depth"];
pub const LFO_KEYS: &[&str] = &["base", "rate", "depth", "shape", "phase"];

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

impl FilterParams {
    /// `cutoff 4, res 1/2, drive 1, mode Lowpass`.
    pub fn resolved(&self) -> ResolvedFilter {
        ResolvedFilter {
            cutoff: or_default(&self.cutoff, 4, 1),
            res: or_default(&self.res, 1, 2),
            drive: or_default(&self.drive, 1, 1),
            mode: self.mode.unwrap_or_default(),
        }
    }
}

impl DriveParams {
    /// `gain 2, out 1/2, shape Tanh`.
    pub fn resolved(&self) -> ResolvedDrive {
        ResolvedDrive {
            gain: or_default(&self.gain, 2, 1),
            out: or_default(&self.out, 1, 2),
            shape: self.shape.unwrap_or_default(),
        }
    }
}

impl RingParams {
    /// `fm 3/2, depth 1`.
    pub fn resolved(&self) -> ResolvedRing {
        ResolvedRing {
            fm: or_default(&self.fm, 3, 2),
            depth: or_default(&self.depth, 1, 1),
        }
    }
}

impl CombParams {
    /// `fm 1, feedback 9/10, damp 1/2, mix 1/2`.
    pub fn resolved(&self) -> ResolvedComb {
        ResolvedComb {
            fm: or_default(&self.fm, 1, 1),
            feedback: or_default(&self.feedback, 9, 10),
            damp: or_default(&self.damp, 1, 2),
            mix: or_default(&self.mix, 1, 2),
        }
    }
}

impl CrushParams {
    /// `bits 8, rate 0 (off), mix 1`.
    pub fn resolved(&self) -> ResolvedCrush {
        ResolvedCrush {
            bits: or_default(&self.bits, 8, 1),
            rate: or_default(&self.rate, 0, 1),
            mix: or_default(&self.mix, 1, 1),
        }
    }
}

impl GrainParams {
    /// `size 1/8, density 8, pitch 1, spray 0, freeze 0, mix 1/2`.
    pub fn resolved(&self) -> ResolvedGrain {
        ResolvedGrain {
            size: or_default(&self.size, 1, 8),
            density: or_default(&self.density, 8, 1),
            pitch: or_default(&self.pitch, 1, 1),
            spray: or_default(&self.spray, 0, 1),
            freeze: or_default(&self.freeze, 0, 1),
            mix: or_default(&self.mix, 1, 2),
        }
    }
}

impl LimitParams {
    /// `gain 1, ceiling 49/50, release 1/16, lookahead 1/64`.
    pub fn resolved(&self) -> ResolvedLimit {
        ResolvedLimit {
            gain: or_default(&self.gain, 1, 1),
            ceiling: or_default(&self.ceiling, 49, 50),
            release: or_default(&self.release, 1, 16),
            lookahead: or_default(&self.lookahead, 1, 64),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedLimit {
    pub gain: ModParam,
    pub ceiling: ModParam,
    pub release: ModParam,
    pub lookahead: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedComb {
    pub fm: ModParam,
    pub feedback: ModParam,
    pub damp: ModParam,
    pub mix: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedCrush {
    pub bits: ModParam,
    pub rate: ModParam,
    pub mix: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedGrain {
    pub size: ModParam,
    pub density: ModParam,
    pub pitch: ModParam,
    pub spray: ModParam,
    pub freeze: ModParam,
    pub mix: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedFilter {
    pub cutoff: ModParam,
    pub res: ModParam,
    pub drive: ModParam,
    pub mode: FilterMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedDrive {
    pub gain: ModParam,
    pub out: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedRing {
    pub fm: ModParam,
    pub depth: ModParam,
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
    Filter(FilterParams),
    Drive(DriveParams),
    Ring(RingParams),
    Comb(CombParams),
    Crush(CrushParams),
    Grain(GrainParams),
    Limit(LimitParams),
}

/// `At { x: 1/2, y: 0, z: 2 }` — a place in the room, per voice.
///
/// The listener is at the origin, `x` to the right, `y` up, `z` forward, and
/// the distance `r = sqrt(x² + y² + z²)` has `r = 1` as the reference where
/// nothing is changed. Unlike `Pa`, which tilts a level between two channels,
/// this drives the cues a head actually uses: an interaural delay, a head
/// shadow, a pinna notch for height, and a distance law.
///
/// Every coordinate is a [`ModParam`], so each takes `~ Lfo`, and that is the
/// point. A position that moves is far easier to hear than one that stands
/// still, and two LFOs a quarter cycle apart trace a circle around the head:
///
/// ```text
/// At { x: 0 ~ Lfo { rate: 1/4, depth: 1 },
///      z: 0 ~ Lfo { rate: 1/4, depth: 1, phase: 1/4 } }
/// ```
///
/// Composition is "the last one wins", like `osc_type` — a point is in one
/// place, so `a | At { … } | At { … }` is the second place, not both.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct Placement {
    pub x: Option<ModParam>,
    pub y: Option<ModParam>,
    pub z: Option<ModParam>,
    /// How much of this voice reaches the shared `Room`, at the reference
    /// distance. Default 0.
    ///
    /// This is the distance cue that level alone cannot give. Level and air
    /// absorption both fall with distance, so on their own a far sound is just
    /// a quiet dull near one. What says "far" is the RATIO of direct to
    /// reverberant: the direct drops as 1/r while the reverberant field barely
    /// moves, and the balance tips. The send here is distance-INDEPENDENT on
    /// purpose, so that ratio falls out on its own.
    pub room: Option<ModParam>,
}

pub const AT_KEYS: &[&str] = &["x", "y", "z", "room"];

/// `Room { size: 3/4, damp: 1/2 }` — the one shared space every `At`'s `room`
/// send feeds. Declared anywhere; the outer one wins, like a placement.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct RoomParams {
    pub size: Option<ModParam>,
    pub damp: Option<ModParam>,
}

pub const ROOM_KEYS: &[&str] = &["size", "damp"];

impl RoomParams {
    pub fn resolved(&self) -> (ModParam, ModParam) {
        let half = || ModParam::constant(Rational64::new(1, 2));
        (
            self.size.clone().unwrap_or_else(|| ModParam::constant(Rational64::new(3, 4))),
            self.damp.clone().unwrap_or_else(half),
        )
    }
}

impl Placement {
    /// Fill in the defaults: dead ahead at the reference distance, sending
    /// nothing to the room.
    pub fn resolved(&self) -> (ModParam, ModParam, ModParam, ModParam) {
        let zero = || ModParam::constant(Rational64::new(0, 1));
        (
            self.x.clone().unwrap_or_else(zero),
            self.y.clone().unwrap_or_else(zero),
            self.z.clone().unwrap_or_else(|| ModParam::constant(Rational64::new(1, 1))),
            self.room.clone().unwrap_or_else(zero),
        )
    }
}
