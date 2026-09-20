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

pub mod resonator;
pub mod bus;
pub mod comb;
pub mod crush;
pub mod delay;
pub mod drive;
pub mod feedback;
pub mod filter;
pub mod grain;
pub mod limit;
pub mod lfo;
pub mod loop_fx;
pub mod reverb;
pub mod ring;

use serde::{Deserialize, Serialize};
use weresocool_shared::ParamTable;

pub use resonator::{Resonator, ResonatorDef};
pub use bus::BusTree;
pub use comb::{Comb, CombDef};
pub use crush::{Crush, CrushDef};
pub use delay::Delay;
pub use grain::{GrainDef, Granular};
pub use drive::{saturate, Drive, DriveShape};
pub use feedback::{Feedback, FeedbackDef};
pub use filter::{FilterMode, Svf};
pub use limit::{Limit, LimitDef};
pub use loop_fx::{LoopDef, LoopFx};
pub use lfo::{LfoDef, LfoShape};
pub use reverb::ReverbFx;
pub use ring::Ring;

/// A parameter value: a constant, optionally wobbled by an LFO. The LFO is
/// additive in the parameter's own units (`depth` is samples for a delay
/// time, a 0..1 ratio for a mix). Evaluated per sample from the absolute
/// sample position, so the result never depends on block size.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Signal {
    pub base: f64,
    pub lfo: Option<LfoDef>,
    /// The knob part of the value, in this signal's unit: zero until a knob
    /// moves.
    #[serde(default)]
    pub knobs: Vec<crate::modulation::KnobTermDef>,
    /// How far the knob part can reach, so a delay line can be sized for
    /// where the knobs can go rather than where they started.
    #[serde(default)]
    pub knob_bound: f64,
}

impl Signal {
    pub const fn constant(base: f64) -> Self {
        Self { base, lfo: None, knobs: Vec::new(), knob_bound: 0.0 }
    }

    #[inline(always)]
    fn base_now(&self, sample: u64, sample_rate: f64) -> f64 {
        if self.knobs.is_empty() {
            self.base
        } else {
            self.base + crate::modulation::knobs_at_time(&self.knobs, sample, sample_rate)
        }
    }

    #[inline(always)]
    pub fn at(&self, sample: u64, sample_rate: f64) -> f64 {
        match self.lfo {
            None => self.base_now(sample, sample_rate),
            Some(lfo) => self.base_now(sample, sample_rate) + lfo.at(sample, sample_rate),
        }
    }

    pub fn is_modulated(&self) -> bool {
        !self.knobs.is_empty() || self.lfo.is_some_and(|l| l.depth != 0.0)
    }

    /// Largest value this signal can reach — the LFO swings ±depth, and the
    /// knobs can be turned to their tops.
    pub fn max(&self) -> f64 {
        self.base + self.knob_bound + self.lfo.map_or(0.0, |l| l.depth.abs())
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Drive into a `tanh` in the feedback path; 0 bypasses it. With it
    /// in the loop the feedback may pass 1 and the repeats hold instead of
    /// running away.
    #[serde(default = "zero_signal")]
    pub drive: Signal,
    /// What the drive saturates with.
    #[serde(default)]
    pub shape: DriveShape,
}

/// Plate reverb parameters, all 0..1 ratios.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReverbDef {
    /// The room: 0 a bright little box, 1 twice the paper's plate.
    pub size: Signal,
    /// High-frequency damping of the tail.
    pub damp: Signal,
    /// Wet/dry mix.
    pub mix: Signal,
    /// Tank feedback 0..1; `None` follows `size` as the plate always did.
    #[serde(default)]
    pub decay: Option<Signal>,
    /// Predelay in seconds; `None` follows `size` as the plate always did.
    #[serde(default)]
    pub predelay: Option<Signal>,
    /// Cut the lows out of the wet, 0..1.
    #[serde(default = "zero_signal")]
    pub low: Signal,
    /// Dull the wet, 0..1.
    #[serde(default = "zero_signal")]
    pub high: Signal,
    /// Stereo width of the wet, 0 mono .. 1.
    #[serde(default = "one_signal")]
    pub width: Signal,
    /// Above 1/2 the tank holds.
    #[serde(default = "zero_signal")]
    pub freeze: Signal,
    /// Octave-up feedback into the tank, 0..1.
    #[serde(default = "zero_signal")]
    pub shimmer: Signal,
}

fn zero_signal() -> Signal {
    Signal::constant(0.0)
}
fn one_signal() -> Signal {
    Signal::constant(1.0)
}

impl ReverbDef {
    /// The three-knob plate: everything else at its default.
    pub fn plain(size: Signal, damp: Signal, mix: Signal) -> Self {
        ReverbDef { size, damp, mix, decay: None, predelay: None, low: zero_signal(), high: zero_signal(), width: one_signal(), freeze: zero_signal(), shimmer: zero_signal() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    Resonator(ResonatorDef),
    Feedback(FeedbackDef),
    Loop(LoopDef),
    /// Onto the named line, and on.
    Send(String),
    /// The named line, a block late, as this chain's source.
    Recv(String),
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[cfg(test)]
mod signal_tests {
    use super::*;
    use weresocool_shared::TEST_SLOT_BASE;

    /// A wave a value carried onto a bus stage: the term is the wave, and
    /// a knob in the same term scales it.
    #[test]
    fn a_wave_in_a_knob_term_moves_the_signal() {
        let slot = TEST_SLOT_BASE + 4;
        ParamTable::global().set(slot, 1.0);
        let lfo = crate::effects::LfoDef { rate_hz: 1.0, depth: 1.0, phase: 0.25, shape: crate::effects::LfoShape::Sine };
        let term = crate::modulation::KnobTermDef { coef: 2.0, slots: vec![(slot, 0.0)], lfos: vec![lfo] };
        let s = Signal { base: 10.0, lfo: None, knobs: vec![term], knob_bound: 0.0 };
        assert!((s.at(0, 48_000.0) - 12.0).abs() < 1e-9, "10 + 2 × (1 − 0) × sin at its peak");
        assert!((s.at(24_000, 48_000.0) - 8.0).abs() < 1e-9, "half a cycle later, the trough");
        ParamTable::global().set(slot, 0.0);
        assert!((s.at(0, 48_000.0) - 10.0).abs() < 1e-9, "the knob at its offset: no term");
    }

    #[test]
    fn a_knob_on_a_signal_is_scaled_into_its_unit_and_sizes_for_its_top() {
        let slot = TEST_SLOT_BASE + 3;
        ParamTable::global().set(slot, 0.25);
        // Written `^1/4`, scale 400: base 100, term 400 × (table − 1/4).
        let term = crate::modulation::KnobTermDef { coef: 400.0, slots: vec![(slot, 0.25)], lfos: Vec::new() };
        let bound = term.bound(&[(0.0, 2.0); 256]);
        let s = Signal { base: 100.0, lfo: None, knobs: vec![term], knob_bound: bound };
        assert!(s.is_modulated());
        assert_eq!(s.at(0, 48_000.0), 100.0);
        ParamTable::global().set(slot, 0.5);
        assert_eq!(s.at(0, 48_000.0), 200.0);
        assert_eq!(s.max(), 800.0, "the delay line is sized for the knob's top, not its init");
    }
}
