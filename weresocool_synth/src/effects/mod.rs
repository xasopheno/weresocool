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
pub mod filter;
pub mod grain;
pub mod limit;
pub mod lfo;
pub mod loop_fx;
pub mod plugin;
pub mod reverb;
pub mod ring;
pub mod sample;

use serde::{Deserialize, Serialize};

pub use resonator::{Resonator, ResonatorDef};
pub use bus::BusTree;
pub use comb::{Comb, CombDef};
pub use crush::{Crush, CrushDef};
pub use delay::Delay;
pub use grain::{GrainDef, Granular};
pub use drive::{saturate, Drive, DriveShape};
pub use filter::{FilterMode, Svf};
pub use limit::{Limit, LimitDef};
pub use loop_fx::{LoopDef, LoopFx};
pub use lfo::{LfoDef, LfoShape};
pub use plugin::{NoteEvent, PluginDef, PluginFx};
pub use reverb::ReverbFx;
pub use ring::Ring;
pub use sample::{SampleDef, SampleFx};

/// A parameter value on a bus stage: a constant plus terms, each a depth
/// times a product of waves — the same polynomial a point's slot is
/// (`modulation::Poly`), so a bus key takes what a slot takes: any shape,
/// a knob (a `Ctl` wave), either clock. Evaluated per sample from the
/// piece clock and the note clock the bus hands the stage, so the result
/// never depends on block size.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Signal {
    pub base: f64,
    #[serde(default)]
    pub terms: Vec<crate::modulation::TermDef>,
    /// How far the terms can reach, given every knob's range and every
    /// wave's unit swing: what a delay line is sized for.
    #[serde(default)]
    pub bound: f64,
}

impl Signal {
    pub const fn constant(base: f64) -> Self {
        Self { base, terms: Vec::new(), bound: 0.0 }
    }

    /// A constant with one built-in wave on the piece clock.
    pub fn lfo(base: f64, lfo: LfoDef) -> Self {
        let wave = crate::modulation::Wave {
            rate_hz: lfo.rate_hz,
            phase: lfo.phase,
            shape: crate::modulation::WaveShape::Builtin(lfo.shape),
            clock: crate::modulation::Clock::Piece,
            ctl: None,
        };
        Self { base, terms: vec![crate::modulation::TermDef { depth: lfo.depth, waves: vec![wave] }], bound: lfo.depth.abs() }
    }

    #[inline(always)]
    pub fn at(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> f64 {
        let mut v = self.base;
        for t in &self.terms {
            v += t.waves.iter().fold(t.depth, |acc, w| acc * w.at(piece_at, note_at, sample_rate));
        }
        v
    }

    pub fn is_modulated(&self) -> bool {
        self.terms.iter().any(|t| t.depth != 0.0)
    }

    /// True if any wave reads the note clock: the stage then needs an
    /// instance per voice, and the note's start from the bus.
    pub fn uses_note(&self) -> bool {
        self.terms.iter().any(|t| t.waves.iter().any(|w| w.clock == crate::modulation::Clock::Note))
    }

    /// Largest value this signal can reach.
    pub fn max(&self) -> f64 {
        self.base + self.bound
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
    Loop(LoopDef),
    /// A `Reverb` fed with the distance law taken back out, and fully wet.
    /// Same tank; the mixer is what differs. See `bus::BusTree::add`.
    Room(ReverbDef),
    /// Somebody else's instrument or effect, hosted. See [`plugin`].
    Plugin(PluginDef),
    /// A recording played by the notes. See [`sample`].
    Sample(SampleDef),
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
    /// A key on the note clock: this stage gets an instance per voice, and
    /// hears where each note starts.
    #[serde(default)]
    pub per_note: bool,
}

impl FxKind {
    /// Every parameter signal this stage reads.
    pub fn signals(&self) -> Vec<&Signal> {
        match self {
            FxKind::Delay(d) => vec![&d.time, &d.feedback, &d.mix, &d.damp, &d.cross, &d.drive],
            FxKind::Reverb(r) | FxKind::Room(r) => {
                let mut v = vec![&r.size, &r.damp, &r.mix, &r.low, &r.high, &r.width, &r.freeze, &r.shimmer];
                v.extend(r.decay.iter());
                v.extend(r.predelay.iter());
                v
            }
            FxKind::Filter(f) => vec![&f.cutoff_hz, &f.res, &f.drive, &f.gain],
            FxKind::Drive(d) => vec![&d.gain, &d.out],
            FxKind::Ring(r) => vec![&r.rate_hz, &r.depth],
            FxKind::Comb(c) => vec![&c.rate_hz, &c.feedback, &c.damp, &c.mix, &c.drive],
            FxKind::Crush(c) => vec![&c.bits, &c.rate_hz, &c.mix],
            FxKind::Grain(g) => vec![&g.size, &g.density, &g.pitch, &g.spray, &g.freeze, &g.mix, &g.from, &g.scan, &g.spread, &g.jitter, &g.reverse, &g.loose, &g.attack, &g.sync],
            FxKind::Limit(x) => vec![&x.gain, &x.ceiling, &x.release],
            FxKind::Resonator(b) => vec![&b.rate_hz, &b.modes, &b.decay, &b.bright, &b.spread, &b.mix, &b.drive, &b.strike],
            FxKind::Loop(l) => {
                let mut v = vec![&l.gain, &l.damp, &l.drive, &l.mix];
                v.extend(l.time.iter());
                v.extend(l.rate_hz.iter());
                v.extend(l.chain.iter().flat_map(|f| f.kind.signals()));
                v
            }
            FxKind::Plugin(p) => vec![&p.level],
            FxKind::Sample(_) => Vec::new(),
        }
    }

    pub fn uses_note(&self) -> bool {
        self.signals().iter().any(|s| s.uses_note())
    }

    /// A stage that is the note's sound: it hears each note start and
    /// plays it, in place of what the voice made.
    pub fn plays_notes(&self) -> bool {
        match self {
            FxKind::Plugin(_) | FxKind::Sample(_) => true,
            FxKind::Grain(g) => g.file.is_some(),
            _ => false,
        }
    }
}

/// A running effect instance.
pub trait Effect {
    /// Adopt new parameters. Called every time audio is routed into the
    /// instance, so it must be cheap when nothing changed.
    fn set_kind(&mut self, kind: &FxKind);
    /// Process one block IN PLACE. `start_sample` is the absolute position
    /// of `l[0]` on the piece clock; `note_start` the same on the note
    /// clock — where the note feeding this instance is, at `l[0]`.
    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64);
    /// The notes that start in the block about to be processed, each at its
    /// offset from `start_sample`. Only a stage that plays notes listens.
    fn notes(&mut self, _start_sample: u64, _events: &[(usize, NoteEvent)]) {}
}

#[cfg(test)]
mod signal_tests {
    use super::*;
    use crate::modulation::{Clock, TermDef, Wave, WaveShape};
    use weresocool_shared::{ParamTable, TEST_SLOT_BASE};

    /// A knob is a wave: the term is `depth × (table − offset)`, zero until
    /// the knob moves, and the bound is what the line is sized for.
    #[test]
    fn a_knob_term_moves_the_signal_and_sizes_for_its_bound() {
        let slot = TEST_SLOT_BASE + 3;
        ParamTable::global().set(slot, 0.25);
        let knob = Wave { rate_hz: 0.0, phase: 0.0, shape: WaveShape::Ctl { slot, offset: 0.25 }, clock: Clock::Piece, ctl: None };
        let s = Signal { base: 100.0, terms: vec![TermDef { depth: 400.0, waves: vec![knob] }], bound: 700.0 };
        assert!(s.is_modulated());
        assert_eq!(s.at(0, 0, 48_000.0), 100.0);
        ParamTable::global().set(slot, 0.5);
        assert_eq!(s.at(0, 0, 48_000.0), 200.0);
        assert_eq!(s.max(), 800.0);
    }

    /// A wave on the note clock reads the note, not the piece.
    #[test]
    fn a_note_clock_wave_reads_the_note() {
        let env = Wave { rate_hz: 1.0, phase: 0.0, shape: WaveShape::Env(vec![1.0, 0.0]), clock: Clock::Note, ctl: None };
        let s = Signal { base: 0.0, terms: vec![TermDef { depth: 1.0, waves: vec![env] }], bound: 1.0 };
        assert!(s.uses_note());
        assert!((s.at(1_000_000, 0, 48_000.0) - 1.0).abs() < 1e-9, "at the note's start, whatever the piece clock");
        assert!((s.at(0, 24_000, 48_000.0) - 0.5).abs() < 1e-9, "half a second in");
    }
}
