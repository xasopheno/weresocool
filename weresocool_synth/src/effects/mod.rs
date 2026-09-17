//! Bus effects — stateful processors that sit AFTER voice synthesis, on the
//! continuous stereo signal, and persist across notes and buffers.
//!
//! Everything here is language-agnostic: parameters arrive as f64 (samples,
//! Hz, 0..1 ratios) and an effect instance is addressed by an opaque `u64`
//! id. The `.socool` side (rational params, `l`-unit times, source-site ids)
//! is projected into these types by `weresocool_instrument`, exactly the way
//! `DistortionDef` mirrors `Distortion`.
//!
//! Routing lives in [`bus::BusTree`]: a voice's audio for one op is added
//! into the node named by the op's whole effect chain; each node's output
//! feeds the node for the chain minus its head, until the chain is empty and
//! the signal lands on master. Two ops that share the same DOWNSTREAM chain
//! share one instance of every effect on it — `Overlay [a | Delay, b] |
//! Reverb` puts `a` through the delay into the same reverb `b` reaches
//! directly.

pub mod bus;
pub mod comb;
pub mod crush;
pub mod delay;
pub mod drive;
pub mod filter;
pub mod grain;
pub mod limit;
pub mod lfo;
pub mod reverb;
pub mod ring;

use serde::{Deserialize, Serialize};

pub use bus::BusTree;
pub use comb::{Comb, CombDef};
pub use crush::{Crush, CrushDef};
pub use delay::Delay;
pub use grain::{GrainDef, Granular};
pub use drive::{Drive, DriveShape};
pub use filter::{FilterMode, Svf};
pub use limit::{Limit, LimitDef};
pub use lfo::{LfoDef, LfoShape};
pub use reverb::ReverbFx;
pub use ring::Ring;

/// A parameter value: a constant, optionally wobbled by an LFO. The LFO is
/// additive in the parameter's own units (`depth` is samples for a delay
/// time, a 0..1 ratio for a mix). Evaluated per sample from the absolute
/// sample position, so the result never depends on block size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    pub base: f64,
    pub lfo: Option<LfoDef>,
}

impl Signal {
    pub const fn constant(base: f64) -> Self {
        Self { base, lfo: None }
    }

    #[inline(always)]
    pub fn at(&self, sample: u64, sample_rate: f64) -> f64 {
        match self.lfo {
            None => self.base,
            Some(lfo) => self.base + lfo.at(sample, sample_rate),
        }
    }

    pub fn is_modulated(&self) -> bool {
        self.lfo.is_some_and(|l| l.depth != 0.0)
    }

    /// Largest value this signal can reach — the LFO swings ±depth.
    pub fn max(&self) -> f64 {
        self.base + self.lfo.map_or(0.0, |l| l.depth.abs())
    }
}

/// A one-pole slew on a control value. A stepped modulator (`Sh`,
/// `Square`) into a resonant filter or a gain clicks on a rack too; the
/// rack's answer is a slew limiter, and so is ours: every modulated
/// parameter passes through one of these with a [`SLEW_SECONDS`] time
/// constant. Per-sample state, so block size still cannot leak in. Starts
/// AT the first target, so an unmodulated parameter is untouched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slew {
    y: f64,
    coef: f64,
    started: bool,
}

pub const SLEW_SECONDS: f64 = 0.003;

impl Slew {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            y: 0.0,
            coef: 1.0 - (-1.0 / (SLEW_SECONDS * sample_rate)).exp(),
            started: false,
        }
    }

    #[inline(always)]
    pub fn next(&mut self, target: f64) -> f64 {
        if !self.started {
            self.started = true;
            self.y = target;
        } else {
            self.y += (target - self.y) * self.coef;
        }
        self.y
    }
}

/// Feedback delay parameters, in render units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DelayDef {
    /// Delay time in SAMPLES (the language's `l`-unit time × basis.l × sr).
    pub time: Signal,
    /// Feedback ratio 0..1.
    pub feedback: Signal,
    /// Wet/dry mix 0..1.
    pub mix: Signal,
    /// High-frequency damping in the feedback path, 0 (none) .. 1 (dark).
    pub damp: Signal,
    /// Stereo cross-feed of the feedback: 0 = each side repeats itself,
    /// 1 = ping-pong.
    pub cross: Signal,
}

/// Plate reverb parameters, all 0..1 ratios.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbDef {
    /// Tank decay: 0 = a small room, 1 = a very long tail.
    pub size: Signal,
    /// High-frequency damping of the tail.
    pub damp: Signal,
    /// Wet/dry mix.
    pub mix: Signal,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum FxKind {
    Delay(DelayDef),
    Reverb(ReverbDef),
    Filter(filter::FilterDef),
    Drive(drive::DriveDef),
    Ring(ring::RingDef),
    Comb(comb::CombDef),
    Crush(crush::CrushDef),
    Grain(grain::GrainDef),
    Limit(limit::LimitDef),
    /// A `Reverb` fed with the distance law taken back out, and fully wet.
    /// Same tank; the mixer is what differs. See `bus::BusTree::add`.
    Room(ReverbDef),
}

pub use drive::DriveDef;
pub use filter::FilterDef;
pub use ring::RingDef;

/// One effect on an op's chain: its parameters, and an `id` that is a hash
/// of those parameters as written (basis-scaled rationals). Same settings ⇒
/// same id ⇒ same instance. Both effects are linear, so two writers sharing
/// an instance sound exactly like two instances would — and a re-parse in
/// watch mode finds its tails still ringing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FxDef {
    pub id: u64,
    pub kind: FxKind,
}

/// A running effect instance.
pub trait Effect {
    /// Adopt new parameters. Called every time audio is routed into the
    /// instance, so it must be cheap when nothing changed.
    fn set_kind(&mut self, kind: &FxKind);
    /// Process one block IN PLACE. `start_sample` is the absolute position
    /// of `l[0]` on the piece clock — the LFO time base.
    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64);
}
