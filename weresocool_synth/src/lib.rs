// weresocool_synth - Generic audio synthesis engine
// Standalone and reusable, independent of WereSoCool language types

mod asr;
pub mod distortion;
pub mod drums;
pub mod effects;
pub mod modulation;
pub mod spatial;
mod frequency;
mod gain;
mod loudness;
pub mod oscillator;
pub mod presets;
pub mod produced;
mod sample;
mod waveform;
pub mod tables;
pub mod stereo_waveform;
pub mod voice;

#[cfg(test)]
mod asr_test;

// Re-export key types
pub use self::{
    distortion::{DistortionDef, process_distortions},
    effects::{ResonatorDef, BusTree, CombDef, CrushDef, DelayDef, DriveDef, DriveShape, FilterDef, FilterMode, FxDef, FxKind, GrainDef, LfoDef, LimitDef, LoopDef, LfoShape, NoteEvent, Follow as NoteFollow, PluginDef, ReverbDef, RingDef, Signal},
    effects::grain::{prepare as grain_prepare, Step as GrainStep, StepMoves as GrainStepMoves},
    effects::sample::{lengths_from_files as sample_lengths_from_files, path_of as sample_path, prepare as sample_prepare, SampleDef},
    effects::plugin::{rack as plugin_rack, touched as plugin_touched, forget_touch as plugin_forget_touch, forget_touches as plugin_forget_touches, learn as plugin_learn, Touch as PluginTouch, knob_ranges_from_units as plugin_knob_ranges_from_units, show_window as plugin_show_window, tend_windows as plugin_tend_windows, RackEntry as PluginRackEntry, preload as plugin_preload, edit as plugin_edit, list as plugin_list, params as plugin_params, ParamInfo as PluginParamInfo, set_state_dir as set_plugin_state_dir, set_state_piece as set_plugin_state_piece, state_path as plugin_state_path},
    oscillator::{Basis, Oscillator},
    stereo_waveform::{Normalize, StereoWaveform},
    voice::Voice,
};
pub use modulation::{knobs_at, Clock as ModClock, KnobTermDef, ModDef, ModTarget, Poly, TermDef, Wave as ModWave, WaveCtl, WaveShape};
pub use spatial::{PlacementDef, Spatializer};

// Re-export from dependencies
pub use weresocool_ast::{OscType, ASR};
pub mod voice_filter;
pub use voice_filter::VoiceFilterDef;
pub mod voice_body;
pub use voice_body::{VoiceBody, VoiceBodyDef};
pub mod modal;
pub use modal::ModeSet;

/// Generic synthesis operation interface
///
/// This trait defines the interface that any synthesis operation must implement
/// to be rendered by the synthesis engine. It provides all the parameters needed
/// for audio generation without coupling to any specific language or composition system.
///
/// All methods should be zero-cost abstractions (inline to direct field access).
pub trait SynthOp: Send + Sync {
    // Core audio parameters

    /// Frequency in Hz
    fn frequency(&self) -> f64;

    /// Left channel gain (0.0 to 2.0+)
    fn gain_left(&self) -> f64;

    /// Right channel gain (0.0 to 2.0+)
    fn gain_right(&self) -> f64;

    /// Pan position (-1.0 to 1.0)
    fn pan(&self) -> f64;

    /// Duration in samples
    fn duration_samples(&self) -> usize;

    // Synthesis parameters

    /// Oscillator type (Sine, Saw, Square, etc.)
    fn oscillator_type(&self) -> &OscType;

    /// Biquad filter definitions to apply
    fn filters(&self) -> &[VoiceFilterDef];

    /// Modal bodies that follow the note — see `crate::voice_body`.
    fn bodies(&self) -> &[VoiceBodyDef] {
        &[]
    }

    /// How far behind the world this note hears, in samples: the knobs, the mic
    /// and every wave on the piece clock are read this far back.
    fn lag(&self) -> usize {
        0
    }

    /// Attack envelope duration in samples
    fn envelope_attack(&self) -> f64;

    /// Decay envelope duration in samples
    fn envelope_decay(&self) -> f64;

    /// ASR (Attack/Sustain/Release) envelope type
    fn asr_type(&self) -> ASR;

    /// Portamento (pitch slide) amount (0-1024+)
    fn portamento(&self) -> usize;

    /// Reverb amount (0.0 to 1.0), None = no reverb
    fn reverb(&self) -> Option<f64>;

    /// Whether this op's bus chain begins with a `Room`. Such an op is the
    /// send arm of `Overlay [Gm 1, Gm 1/20 | Room { … }]`: its whole output
    /// goes into the room, and a room is fed by the SOURCE, not by an ear —
    /// the interaural delay, the shadow and the notch have no business in a
    /// reverberant field, and the distance law is taken back out anyway. So
    /// the arm skips the head entirely. Half the work of every sent voice,
    /// and a cleaner room.
    fn feeds_room_first(&self) -> bool {
        false
    }

    /// The gain of this op's room send, or zero for none. `Overlay [Gm 1,
    /// Gm k | Room { … }]` is rendered as ONE voice whose pre-head signal,
    /// times `k`, goes to the room — see `fuse_room_sends` in the
    /// instrument. The send is taken before the head because a room is fed
    /// by the source, not by an ear.
    fn room_send_gain(&self) -> f64 {
        0.0
    }

    /// `Some(unit gains)` when this op's written gain is zero but a wave
    /// rides its gain: `Gm Lfo { base: 0, … }`. The wave is then the whole
    /// gain — no attack, no decay, no ramp from the last op; the voice's
    /// gain is the unit gain times the wave, and a rest after it carries the
    /// wave on. `None` for every ordinary op.
    fn term_base(&self) -> Option<(f64, f64)> {
        None
    }

    /// Initial oscillator phase (radians) to seed at voice birth.
    /// `None` = legacy behavior (phase integrates from 0).
    fn initial_phase(&self) -> Option<f64> {
        None
    }

    /// Distortion effects to apply (wavefolder, etc.) - stackable
    fn distortions(&self) -> &[DistortionDef];

    /// Per-voice modulation riding this op — an LFO on its own pitch, gain or
    /// place. See `crate::modulation`.
    fn modulations(&self) -> &[modulation::ModDef] {
        &[]
    }

    /// Where this op sits, if it was placed. See `crate::spatial`. The voice
    /// renders it for a head only when [`SynthOp::binaural`] says so; the
    /// placement itself is also what the eye draws from.
    fn placement(&self) -> Option<&spatial::PlacementDef> {
        None
    }

    /// Render the placement binaurally.
    fn binaural(&self) -> bool {
        false
    }

    /// Absolute position of this op's first sample in the piece. The clock the
    /// modulations read, so it must not restart per note or per block.
    fn modulation_start(&self) -> u64 {
        0
    }

    // State tracking

    /// Current sample index within the operation
    fn sample_index(&self) -> usize;

    /// Position on the NOTE clock at this op's first sample. Usually the same
    /// as `sample_index`; a rest that carries the previous note's release
    /// continues that note's clock instead of starting its own.
    fn note_sample_index(&self) -> u64 {
        self.sample_index() as u64
    }

    /// Total samples in the operation
    fn total_samples(&self) -> usize;

    /// Whether the next operation's left channel is silent (for envelope)
    fn next_left_silent(&self) -> bool;

    /// Whether the next operation's right channel is silent (for envelope)
    fn next_right_silent(&self) -> bool;

    /// Whether this operation ends the voice (reset state)
    fn next_out(&self) -> bool;
}

/// Offset modulation for voice rendering
/// Used to apply external modulation sources (e.g., LFO, follower, randomness)
#[derive(Debug, Clone, Copy)]
pub struct Offset {
    pub freq: f64,
    pub gain: f64,
}

impl Offset {
    pub const fn default() -> Self {
        Self {
            freq: 1.0,
            gain: 1.0,
        }
    }
}
