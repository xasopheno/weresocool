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

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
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
    /// `Env [a, b, c, …]`: ONE SHOT. The points sit equally spaced across one
    /// cycle, straight lines between them; before the cycle the first point
    /// holds, after it the last does. On the note clock this is an envelope
    /// — and a rest continues the note's clock, so it stays where it ended.
    Env(Vec<Rational64>),
    /// `Table [a, b, c, …]`: the same points, PERIODIC — the last glides back
    /// to the first and the cycle repeats. Any periodic shape, by samples.
    Table(Vec<Rational64>),
    /// `Steps [a, b, c, …]`: periodic and HELD — each value for its share of
    /// the cycle, no glide. A step sequencer, on a gain or a pitch.
    Steps(Vec<Rational64>),
    /// `Fn \`…\``: a function of the phase — see [`crate::fn_expr`].
    Fn(String),
}

impl LfoShape {
    /// Only the six built-in shapes may drive a bus stage's parameter; the
    /// data-carrying ones belong to the point's own slots.
    pub fn is_builtin(&self) -> bool {
        !matches!(self, LfoShape::Env(_) | LfoShape::Table(_) | LfoShape::Steps(_) | LfoShape::Fn(_))
    }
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

/// Which clock a wave reads.
///
/// `Piece` is the absolute sample position: eight notes with eight start times
/// share one rotation, and a render is identical offline, live, at any block
/// size and across a seek. `Note` restarts at each note's first sample, for
/// envelopes and anything else that belongs to the note rather than the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum LfoClock {
    #[default]
    Piece,
    Note,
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
    /// Piece clock or note clock. Bus effects have no note, so only a point's
    /// own parameters may read the note clock.
    pub clock: LfoClock,
}

/// One factor of a modulation term: a wave, without a depth.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Wave {
    pub rate: Rational64,
    pub shape: LfoShape,
    pub phase: Rational64,
    pub clock: LfoClock,
}

/// One term of a modulated slot: a depth times a PRODUCT of waves.
///
/// A slot on the point is a constant plus a list of these, and that set is a
/// commutative ring. Adding two modulated values concatenates their terms;
/// multiplying by a constant scales the depths; multiplying two modulated values
/// distributes, and the cross term is a term whose wave list is the
/// concatenation of both. So `Fm Lfo{…} | Fm Lfo{…}` has an exact meaning, and
/// nothing is approximated or refused.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Term {
    pub target: ModTarget,
    pub depth: Rational64,
    pub waves: Vec<Wave>,
}

impl Term {
    pub fn from_lfo(target: ModTarget, lfo: &Lfo) -> Self {
        Term {
            target,
            depth: lfo.depth,
            waves: vec![Wave { rate: lfo.rate, shape: lfo.shape.clone(), phase: lfo.phase, clock: lfo.clock }],
        }
    }

    pub fn scaled(&self, k: Rational64) -> Self {
        Term { target: self.target, depth: rmul(self.depth, k), waves: self.waves.clone() }
    }

    /// The cross term of two terms on the same slot.
    pub fn times(&self, other: &Term) -> Self {
        let mut waves = self.waves.clone();
        waves.extend(other.waves.iter().cloned());
        Term { target: self.target, depth: rmul(self.depth, other.depth), waves }
    }
}

fn rmul(a: Rational64, b: Rational64) -> Rational64 {
    // Multiply in i128 so the product cannot overflow on the way to being
    // reduced; fall back to f64 only if even the reduced result will not fit,
    // the way the rest of the algebra does.
    let n = *a.numer() as i128 * *b.numer() as i128;
    let d = *a.denom() as i128 * *b.denom() as i128;
    let g = gcd(n.abs(), d);
    let (n, d) = (n / g, d / g);
    if n.abs() <= i64::MAX as i128 && d <= i64::MAX as i128 {
        Rational64::new(n as i64, d as i64)
    } else {
        let x = (*a.numer() as f64 / *a.denom() as f64) * (*b.numer() as f64 / *b.denom() as f64);
        num_rational::Ratio::approximate_float(x).unwrap_or_else(|| Rational64::new(0, 1))
    }
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 { 1 } else { a }
}

/// `(c_a + A) × (c_b + B)` for the terms of ONE multiplicative slot: returns
/// the term list of the product. The constant part, `c_a × c_b`, is the
/// caller's, because it lives in the rational slot and not here.
pub fn mul_terms(a: &[Term], c_a: Rational64, b: &[Term], c_b: Rational64) -> Vec<Term> {
    let mut out = Vec::with_capacity(a.len() + b.len() + a.len() * b.len());
    out.extend(a.iter().map(|t| t.scaled(c_b)));
    out.extend(b.iter().map(|t| t.scaled(c_a)));
    for x in a {
        for y in b {
            out.push(x.times(y));
        }
    }
    out.retain(|t| *t.depth.numer() != 0);
    out
}

/// A parameter as written: a value, optionally `~ Lfo { … }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ModParam {
    pub base: Rational64,
    pub lfo: Option<Lfo>,
}

/// A filter inside the voice: `Lowpass { cutoff: 30, q: 1 }`. A processor in
/// the fixed order oscillator → distortion → filters → placement. `cutoff` is
/// a ratio of the point's `f`, `q` is the resonance; both take an `Lfo`, and
/// as the point's own parameters they take every shape and either clock.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct VoiceFilter {
    pub mode: FilterMode,
    pub cutoff: ModParam,
    pub q: ModParam,
}

pub const VOICE_FILTER_KEYS: &[&str] = &["cutoff", "q"];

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
    /// Position offsets and the turn, all additive slots.
    Xa,
    Ya,
    Za,
    Ry,
}

impl ModTarget {
    /// A position slot, rendered by the placement rather than the voice's
    /// frequency and gain path.
    pub fn is_position(self) -> bool {
        matches!(self, ModTarget::Xa | ModTarget::Ya | ModTarget::Za | ModTarget::Ry)
    }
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
pub const LFO_KEYS: &[&str] = &["base", "rate", "depth", "shape", "phase", "clock"];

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
    /// The room the listener is in. See [`RoomParams`].
    Room(RoomParams),
}

/// LEGACY. `At { x: 1/2, y: 0, z: 2 }` is `Xa 1/2 | Ya 0 | Za 1 | Binaural`:
/// position is three slots on the point with the offset law, and `Binaural`
/// is the marker that renders them for a head. `z` here is ABSOLUTE, as it
/// always was, so it becomes an offset from the reference distance of 1.
/// Still parses; nothing prints it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct Placement {
    pub x: Option<ModParam>,
    pub y: Option<ModParam>,
    pub z: Option<ModParam>,
}

pub const AT_KEYS: &[&str] = &["x", "y", "z"];

/// `Room { size: 3/4, damp: 1/2 }` — a stage on the bus: the reverberant field
/// of the space the listener is in.
///
/// It is a `Reverb` with one line of difference: its input is the signal with
/// the DISTANCE LAW taken back out, because a room's reverberant field does not
/// fall with source distance while an effect on the sound does. That is the
/// only way the ratio of direct to reverberant can become the distance cue. It
/// is fully wet, and a send is a parallel copy at a gain, which the language
/// already has:
///
/// ```text
/// hall = { Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }] }
/// ```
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

