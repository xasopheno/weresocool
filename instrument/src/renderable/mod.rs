pub mod render_voice;

use crate::{Basis, Oscillator, StereoWaveform};
use num_rational::Rational64;
use num_traits::CheckedMul;
pub use render_voice::{renderables_to_render_voices, RenderVoice};
use serde::{Deserialize, Serialize};
use weresocool_ast::{
    NormalForm, OscType,
    PointOp, ASR, Distortion,
    Defs,
};
use weresocool_error::Error;
pub(crate) use weresocool_shared::{lossy_rational_mul, r_to_f64, Settings, timing_now, timing_print};
use std::hash::{Hash, Hasher};
use weresocool_ast::effects::{EffectDef, ModParam, Term as ModTerm};
use weresocool_synth::{VoiceBodyDef, VoiceFilterDef, LoopDef, ResonatorDef, CombDef, CrushDef, DelayDef, LimitDef, ModClock, ModDef, ModTarget, ModWave, Poly, TermDef, DistortionDef, DriveDef, DriveShape, FilterDef, FilterMode, FxDef, FxKind, GrainDef, LfoShape, Offset, PlacementDef, ReverbDef, RingDef, Signal};

/// A room send folded onto a voice: the gain the send arm was written with,
/// and the arm's whole chain, `Room` first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomSend {
    pub gain: f64,
    pub chain: Vec<FxDef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderOp {
    pub f: f64,
    pub p: f64,
    pub l: f64,
    pub g: (f64, f64),
    /// Time
    pub t: f64,
    pub attack: f64,
    pub decay: f64,
    pub asr: ASR,
    pub samples: usize,
    pub index: usize,
    pub total_samples: usize,
    pub voice: usize,
    pub event: usize,
    pub portamento: usize,
    pub reverb: Option<f64>,
    pub osc_type: OscType,
    pub next_l_silent: bool,
    pub next_r_silent: bool,
    pub names: Vec<String>,
    pub filters: Vec<VoiceFilterDef>,
    /// Modal bodies the note strikes, in series — see `weresocool_synth::voice_body`.
    #[serde(default)]
    pub bodies: Vec<VoiceBodyDef>,
    /// The defs this op came through; the mixer mutes and solos by them.
    #[serde(default)]
    pub groups: Vec<String>,
    /// How far behind the world this point hears, in samples. See `weresocool_ast::Op::Lag`.
    #[serde(default)]
    pub lag: usize,
    pub distortions: Vec<DistortionDef>,
    /// Bus effect chain in signal order — NOT rendered by the voice. The
    /// mixer routes this op's audio through shared instances keyed by the
    /// chain. See `weresocool_synth::effects`.
    #[serde(default)]
    pub effects: Vec<FxDef>,
    /// Per-voice modulation riding this op. Unlike `effects` this never leaves
    /// the voice: the oscillator reads it per sample.
    #[serde(default)]
    pub modulations: Vec<ModDef>,
    /// Where this op sits — present iff the point was placed by any position
    /// op. The eye reads it whether or not the point is `Binaural`; the ear
    /// reads it only when it is. Per voice, like `modulations`: the two voices
    /// ARE the two ears, so each reads the same position and disagrees about
    /// it exactly as a head does. Evaluate it at a time with
    /// [`PlacementDef::at`].
    #[serde(default)]
    pub placement: Option<PlacementDef>,
    /// Render the placement for a head.
    #[serde(default)]
    pub binaural: bool,
    pub next_out: bool,
    /// Scalar gain (pre-pan), derived from g * basis.g
    pub gain_scalar: f64,
    /// The extension registry (visual + midi payloads) in render space.
    /// Synthesis never reads it. See `RenderExt`.
    #[serde(default)]
    pub ext: RenderExt,
    /// Initial oscillator phase (radians) to seed at voice birth, from
    /// `PointOp.phase`. `None` = legacy behavior (integrate from 0).
    #[serde(default)]
    pub initial_phase: Option<f64>,
    /// Samples already elapsed on the NOTE clock when this op starts. Zero for
    /// a note. A rest — or the end pad — is the release of the note before
    /// it, so it carries that note's processing and continues its note clock
    /// from here rather than restarting it: a `clock: Note` gain that ended at
    /// zero stays at zero through the rest instead of swelling back in.
    #[serde(default)]
    pub note_clock_offset: u64,
    /// This op's room send, when `Overlay [Gm 1, Gm k | Room { … }]` was
    /// folded into one voice — see [`fuse_room_sends`]. The pre-head signal
    /// times `gain` goes down `chain`, whose head is the `Room`.
    #[serde(default)]
    pub room_send: Option<RoomSend>,
    /// The channel gains this point would have at `Gm 1` — the basis gain
    /// through the pan — so that a point whose written gain is zero but
    /// which carries a wave on its gain (`Gm Lfo { base: 0, … }`) has a
    /// gain for the wave to be: the wave times this.
    #[serde(default)]
    pub unit_g: (f64, f64),
}

/// The EXTENSION REGISTRY in f64/render space — the projection of
/// `weresocool_ast::Ext` across the rational→float boundary. One projection
/// (`RenderExt::from_point_op`) owns every conversion (color grading applied,
/// gradient/mix flattened, fit bands to f64); nothing is inlined at call
/// sites, so a new ext field that must reach the renderer has exactly one
/// place to live.
///
/// Synthesis reads NOTHING in here (same invariant as `Ext`). The one
/// documented exception: `layer`'s presence types the point as a clip
/// upstream, which zeroes the RenderOp's audio gains at conversion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderExt {
    /// Visual crossfade ratio of the l-basis (synthesis-inert; kintaro reads it)
    pub fade: f64,
    /// Visual payload: Some(layer) = this op is a LAYER CLIP. Audio gains are
    /// ZEROED at conversion (silence by type); opacity rides layer_opacity.
    pub layer: Option<String>,
    pub layer_opacity: f64,
    /// Layers this (sounding) note DRIVES while it plays — `bd | pulse`
    /// stamped through the NormalForm. The switching timeline reads these.
    pub attach: Vec<String>,
    /// Color hash IDs (kept as `Vec<u64>` to avoid ~4.3M stringification allocations
    /// per render on a typical heavy composition). The conversion to `Vec<String>`
    /// happens at the visualization boundary in `VisualizationAdapter`, where it's
    /// memoized over the small set of distinct IDs. Color grading is already
    /// APPLIED here (`get_transformed_colors`) — these are post-grade IDs.
    pub colors: Vec<u64>,
    pub midi: Vec<u8>,
    /// Color gradient direction (if Some, use gradient distribution)
    pub color_gradient: Option<(f32, f32, f32)>,
    /// Color mix: 0 = pure gradient, 1 = pure random
    pub color_mix: f32,
    /// Visual Fit bands per axis (x, y, z) in world space — from
    /// `FitX/FitY/FitZ`. Sound-inert; kintaro measures per-brush extents
    /// over ops sharing a band and solves the affine.
    pub fit_vis: [Option<(f64, f64)>; 3],
    /// Layer placement: scale (Sm), offset in screen fractions (Xa/Ya),
    /// rotation in turns (Rz).
    pub scale: f64,
    pub xa: f64,
    pub ya: f64,
    pub rot: f64,
}

impl RenderExt {
    /// Const identity — usable from RenderOp's `const fn` constructors.
    pub const fn init() -> Self {
        Self {
            fade: 1.0,
            layer: None,
            layer_opacity: 1.0,
            attach: Vec::new(),
            colors: Vec::new(),
            midi: Vec::new(),
            color_gradient: None,
            color_mix: 1.0,
            fit_vis: [None; 3],
            scale: 1.0,
            xa: 0.0,
            ya: 0.0,
            rot: 0.0,
        }
    }

    /// THE projection: `PointOp.ext` (rational world) → `RenderExt` (f64
    /// world). Grading applied to colors, distribution flattened, fit bands
    /// converted. `layer_opacity` is computed by the caller (it needs the
    /// basis-scaled gains).
    pub fn from_point_op(
        point_op: &PointOp,
        color_map: &mut weresocool_ast::color::ColorMap,
        layer_opacity: f64,
    ) -> Self {
        let v = &point_op.ext.visual;
        Self {
            fade: r_to_f64(v.fade),
            layer: v.layer.clone(),
            layer_opacity,
            attach: v.attach.clone(),
            colors: point_op.get_transformed_colors(color_map).into_owned(),
            midi: point_op.ext.midi.channels.clone(),
            color_gradient: v.color_distribution.gradient,
            color_mix: v.color_distribution.mix,
            fit_vis: v.fit_vis.map(|band| band.map(|(a, b)| (r_to_f64(a), r_to_f64(b)))),
            scale: r_to_f64(v.scale),
            xa: r_to_f64(v.xa),
            ya: r_to_f64(v.ya),
            rot: r_to_f64(v.rot),
        }
    }
}

impl Default for RenderExt {
    fn default() -> Self {
        Self::init()
    }
}

impl RenderOp {
    pub fn init_fglps(f: f64, g: (f64, f64), l: f64, p: f64, s: usize) -> Self {
        Self {
            f,
            p,
            g,
            l,
            t: 0.0,
            reverb: None,
            attack: 512_f64,
            decay: 512_f64,
            asr: ASR::Long,
            samples: s,
            total_samples: s,
            index: 0,
            voice: 0,
            event: 0,
            portamento: 512,
            osc_type: OscType::None,
            next_l_silent: false,
            next_r_silent: false,
            next_out: false,
            names: Vec::new(),
            filters: Vec::new(),
            bodies: Vec::new(),
            groups: Vec::new(),
            lag: 0,
            distortions: Vec::new(),
            effects: Vec::new(),
            modulations: Vec::new(),
            placement: None,
            binaural: false,
            gain_scalar: 1.0,
            ext: RenderExt::init(),
            initial_phase: None,
            note_clock_offset: 0,
            room_send: None,
            unit_g: (0.0, 0.0),
        }
    }

    pub const fn init_fglp(f: f64, g: (f64, f64), l: f64, p: f64, settings: &Settings) -> Self {
        Self {
            f,
            p,
            g,
            l,
            t: 0.0,
            reverb: None,
            attack: settings.sample_rate,
            decay: settings.sample_rate,
            asr: ASR::Long,
            samples: settings.sample_rate as usize,
            total_samples: settings.sample_rate as usize,
            index: 0,
            voice: 0,
            event: 0,
            portamento: 1024,
            osc_type: OscType::None,
            next_l_silent: false,
            next_r_silent: false,
            next_out: false,
            names: Vec::new(),
            filters: Vec::new(),
            bodies: Vec::new(),
            groups: Vec::new(),
            lag: 0,
            distortions: Vec::new(),
            effects: Vec::new(),
            modulations: Vec::new(),
            placement: None,
            binaural: false,
            gain_scalar: 1.0,
            ext: RenderExt::init(),
            initial_phase: None,
            note_clock_offset: 0,
            room_send: None,
            unit_g: (0.0, 0.0),
        }
    }
    pub fn init_silent_with_length(l: f64) -> Self {
        Self {
            f: 0.0,
            g: (0.0, 0.0),
            p: 0.0,
            l,
            t: 0.0,
            reverb: None,
            attack: Settings::global().sample_rate,
            decay: Settings::global().sample_rate,
            asr: ASR::Long,
            samples: Settings::global().sample_rate as usize,
            total_samples: Settings::global().sample_rate as usize,
            index: 0,
            voice: 0,
            event: 0,
            portamento: 1024,
            osc_type: OscType::None,
            next_l_silent: true,
            next_r_silent: true,
            next_out: false,
            names: Vec::new(),
            filters: Vec::new(),
            bodies: Vec::new(),
            groups: Vec::new(),
            lag: 0,
            distortions: Vec::new(),
            effects: Vec::new(),
            modulations: Vec::new(),
            placement: None,
            binaural: false,
            gain_scalar: 0.0,
            ext: RenderExt::init(),
            initial_phase: None,
            note_clock_offset: 0,
            room_send: None,
            unit_g: (0.0, 0.0),
        }
    }

    pub const fn init_silent_with_length_osc_type_reverb_and_filters(
        l: f64,
        osc_type: OscType,
        reverb: Option<f64>,
        filters: Vec<VoiceFilterDef>,
        sample_rate: f64,
    ) -> Self {
        Self {
            f: 0.0,
            g: (0.0, 0.0),
            p: 0.0,
            l,
            t: 0.0,
            reverb,
            attack: sample_rate,
            decay: sample_rate,
            asr: ASR::Long,
            samples: sample_rate as usize,
            total_samples: sample_rate as usize,
            index: 0,
            voice: 0,
            event: 0,
            portamento: 1024,
            osc_type,
            next_l_silent: true,
            next_r_silent: true,
            next_out: false,
            names: vec![],
            filters,
            bodies: Vec::new(),
            groups: Vec::new(),
            lag: 0,
            distortions: vec![],
            effects: vec![],
            modulations: vec![],
            placement: None,
            binaural: false,
            gain_scalar: 0.0,
            ext: RenderExt::init(),
            initial_phase: None,
            note_clock_offset: 0,
            room_send: None,
            unit_g: (0.0, 0.0),
        }
    }
}

// SynthOp trait implementation is at the end of the file

// Offset moved to weresocool_synth

pub trait Renderable<T> {
    fn render(&mut self, oscillator: &mut Oscillator, _offset: Option<&Offset>) -> StereoWaveform;
}

impl RenderOp {
    /// Render, keeping the shared-room send gain that comes with it.
    pub fn render_with_send(
        &mut self,
        oscillator: &mut Oscillator,
        _offset: Option<&Offset>,
    ) -> weresocool_synth::oscillator::Rendered {
        // The mic reaches a voice through its slots (`Mic.f`, `Mic.g`), not
        // through an offset: every voice plays as written.
        let o = Offset::default();
        oscillator.update(self, &o);
        oscillator.generate_with_send(self, &o)
    }
}

impl Renderable<RenderOp> for RenderOp {
    fn render(&mut self, oscillator: &mut Oscillator, _offset: Option<&Offset>) -> StereoWaveform {
        let o = Offset::default();
        oscillator.update(self, &o);
        oscillator.generate(self, &o)
    }
}
impl Renderable<Vec<RenderOp>> for Vec<RenderOp> {
    fn render(&mut self, oscillator: &mut Oscillator, offset: Option<&Offset>) -> StereoWaveform {
        let mut result: StereoWaveform = StereoWaveform::new(0);

        // `iter_mut` + direct call avoids a deep `RenderOp::clone()` per op per buffer.
        // `render` only forwards `&Op` into the oscillator, so the
        // clone was never necessary — it existed to satisfy the `&mut self` receiver.
        for op in self.iter_mut() {
            if op.samples > 0 {
                let stereo_waveform = op.render(oscillator, offset);
                result.append(stereo_waveform);
            }
        }

        result
    }
}

// Implement SynthOp trait from weresocool_synth
impl weresocool_synth::SynthOp for RenderOp {
    #[inline(always)]
    fn frequency(&self) -> f64 {
        self.f
    }

    #[inline(always)]
    fn gain_left(&self) -> f64 {
        self.g.0
    }

    #[inline(always)]
    fn gain_right(&self) -> f64 {
        self.g.1
    }

    #[inline(always)]
    fn pan(&self) -> f64 {
        self.p
    }

    #[inline(always)]
    fn duration_samples(&self) -> usize {
        self.samples
    }

    #[inline(always)]
    fn oscillator_type(&self) -> &OscType {
        &self.osc_type
    }

    #[inline(always)]
    fn filters(&self) -> &[VoiceFilterDef] {
        &self.filters
    }

    #[inline(always)]
    fn bodies(&self) -> &[VoiceBodyDef] {
        &self.bodies
    }

    #[inline(always)]
    fn lag(&self) -> usize {
        self.lag
    }

    #[inline(always)]
    fn envelope_attack(&self) -> f64 {
        self.attack
    }

    #[inline(always)]
    fn envelope_decay(&self) -> f64 {
        self.decay
    }

    #[inline(always)]
    fn asr_type(&self) -> ASR {
        self.asr
    }

    #[inline(always)]
    fn portamento(&self) -> usize {
        self.portamento
    }

    #[inline(always)]
    fn reverb(&self) -> Option<f64> {
        self.reverb
    }

    #[inline(always)]
    fn initial_phase(&self) -> Option<f64> {
        self.initial_phase
    }

    #[inline(always)]
    fn sample_index(&self) -> usize {
        self.index
    }

    fn note_sample_index(&self) -> u64 {
        self.index as u64 + self.note_clock_offset
    }

    fn feeds_room_first(&self) -> bool {
        self.effects.first().is_some_and(|f| matches!(f.kind, FxKind::Room(_)))
    }

    fn room_send_gain(&self) -> f64 {
        self.room_send.as_ref().map_or(0.0, |s| s.gain)
    }

    fn term_base(&self) -> Option<(f64, f64)> {
        if self.gain_scalar == 0.0
            && self.modulations.iter().any(|m| m.target == ModTarget::Gain && !m.is_knob_delta())
        {
            Some(self.unit_g)
        } else {
            None
        }
    }

    #[inline(always)]
    fn total_samples(&self) -> usize {
        self.total_samples
    }

    #[inline(always)]
    fn next_left_silent(&self) -> bool {
        self.next_l_silent
    }

    #[inline(always)]
    fn next_right_silent(&self) -> bool {
        self.next_r_silent
    }

    #[inline(always)]
    fn next_out(&self) -> bool {
        self.next_out
    }

    #[inline(always)]
    fn modulations(&self) -> &[ModDef] {
        &self.modulations
    }

    #[inline(always)]
    fn placement(&self) -> Option<&PlacementDef> {
        self.placement.as_ref()
    }

    #[inline(always)]
    fn binaural(&self) -> bool {
        self.binaural
    }


    /// Absolute position of this op's first sample. `t` is the note's start in
    /// seconds and `index` how far into it this batch begins.
    #[inline(always)]
    fn modulation_start(&self) -> u64 {
        (self.t * Settings::global().sample_rate) as u64 + self.index as u64
    }

    #[inline(always)]
    fn distortions(&self) -> &[DistortionDef] {
        &self.distortions
    }
}

/// Make `op` — a rest, or the end pad — the release of `prev`: the same
/// processing, and the note clock continued from where `prev` ends.
fn carry_release(op: &mut RenderOp, prev: &RenderOp) {
    op.filters = prev.filters.clone();
    op.distortions = prev.distortions.clone();
    op.effects = prev.effects.clone();
    op.modulations = prev.modulations.clone();
    op.placement = prev.placement.clone();
    op.binaural = prev.binaural;
    op.note_clock_offset = prev.note_clock_offset + prev.total_samples as u64;
    op.room_send = prev.room_send.clone();
    op.unit_g = prev.unit_g;
}

fn pointop_to_renderop(
    point_op: &PointOp,
    time: &mut Rational64,
    voice: usize,
    event: usize,
    basis: &Basis,
    next: Option<&PointOp>,
    color_map: &mut weresocool_ast::color::ColorMap,
    sample_rate: f64,
    ctl_ranges: &[(f64, f64)],
) -> RenderOp {
    let mut next_l_gain = 0.0;
    let mut next_r_gain = 0.0;
    let mut next_out = false;
    let next_silent;

    match next {
        Some(op) => {
            let (l, r) = point_op_to_gains(op, basis);
            next_l_gain = l;
            next_r_gain = r;
            next_silent = op.is_rest();
            next_out = op.is_out;
        }

        None => next_silent = true,
    }

    let next_l_silent = next_silent || next_l_gain == 0.0;
    let next_r_silent = next_silent || next_r_gain == 0.0;

    let (f, g, p, l) = calculate_fgpl(basis, point_op);

    // LAYER CLIPS: silence by TYPE — audio gains zeroed here, the point's g
    // (basis-scaled) rides as OPACITY instead. Synthesis can't hear a clip.
    // Opacity comes from the point's OWN g, not the audio gains: a layer
    // point is frequency-silent by construction (fm=0), so calculate_fgpl
    // zeroes its audio gains — the Gm-composed g survives on the point.
    let is_layer = point_op.ext.visual.layer.is_some();
    let audio_g = if is_layer { (0.0, 0.0) } else { g };
    let layer_opacity = if is_layer {
        r_to_f64(point_op.g * basis.g).clamp(0.0, 1.0)
    } else {
        1.0
    };

    let render_op = RenderOp {
        f,
        g: audio_g,
        p,
        l,
        t: r_to_f64(*time),
        reverb: point_op.reverb.map(r_to_f64),
        index: 0,
        samples: (l * sample_rate).round() as usize,
        total_samples: (l * sample_rate).round() as usize,
        attack: r_to_f64(point_op.attack * basis.a) * sample_rate,
        decay: r_to_f64(point_op.decay * basis.d) * sample_rate,
        osc_type: point_op.osc_type.clone(),
        asr: point_op.asr,
        portamento: (r_to_f64(point_op.portamento) * 1024_f64) as usize,
        voice,
        event,
        next_l_silent,
        next_r_silent,
        names: point_op.names.to_vec(),
        filters: point_op.filters.iter().map(|f| voice_filter_to_def(f, basis)).collect(),
        bodies: point_op.bodies.iter().map(|b| voice_body_to_def(b, basis)).collect(),
        groups: point_op.groups.0.to_vec(),
        lag: (r_to_f64(point_op.lag * basis.l) * sample_rate).round() as usize,
        distortions: point_op.distortions.iter().map(distortion_to_def).collect(),
        effects: point_op
            .effects
            .iter()
            .map(|e| effect_to_fx(e, basis, sample_rate, ctl_ranges))
            .collect(),
        modulations: point_op
            .modulations
            .iter()
            .filter(|t| !t.target.is_position())
            .map(|t| term_to_def(t, basis, point_op))
            .collect(),
        placement: if point_op.placed { Some(placement_to_def(point_op, basis)) } else { None },
        binaural: point_op.binaural,
        next_out,
        gain_scalar: r_to_f64(point_op.g * basis.g).clamp(0.0, 2.0),
        ext: RenderExt::from_point_op(point_op, color_map, layer_opacity),
        initial_phase: point_op.phase.map(r_to_f64),
        note_clock_offset: 0,
        room_send: None,
        unit_g: unit_gains(basis, point_op),
    };

    *time += point_op.l * basis.l;

    if render_op.f > 0.0 && render_op.gain_scalar > 0.0 {
        for fx in &render_op.effects {
            if let FxKind::Sample(def) = &fx.kind {
                weresocool_synth::sample_prepare(def, render_op.total_samples, render_op.f, sample_rate);
            }
        }
    }

    render_op
}

/// Project a written effect into render units. `time` (in `l` units) and an
/// LFO `rate` (cycles per `l`) scale by `basis.l`, like every other length
/// in the language; the instance id is a hash of the written, basis-scaled
/// parameters so identical settings share one running effect.
/// Project a written distortion into render units. Shared by the op itself
/// and by its release pad, so the two cannot disagree.
fn distortion_to_def(d: &Distortion) -> DistortionDef {
    match d {
                Distortion::Wavefolder { threshold, stages, input_gain, output_gain } => DistortionDef::Wavefolder {
                    threshold: r_to_f64(*threshold),
                    stages: *stages,
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::SoftClip { threshold, input_gain, output_gain } => DistortionDef::SoftClip {
                    threshold: r_to_f64(*threshold),
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Overdrive { input_gain, output_gain } => DistortionDef::Overdrive {
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Bitcrusher { bits, input_gain, output_gain } => DistortionDef::Bitcrusher {
                    bits: *bits,
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Tanh { input_gain, output_gain } => DistortionDef::Tanh {
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
    }
}

/// Project a written parameter into render units. `rate` is cycles per `l`, so
/// it scales with the piece's tempo like every other length; `scale` converts
/// the base and the depth into whatever unit the parameter is in. A knob on
/// the knob part is scaled the same way; `ctl_ranges` is each slot's range,
/// so a delay line is sized for where the knobs can go.
fn mod_to_signal(p: &ModParam, scale: f64, l_seconds: f64, ctl_ranges: &[(f64, f64)]) -> Signal {
    let poly = mod_param_to_poly(p, scale, l_seconds);
    // Each term reaches |depth| times what its waves can: a knob wave as
    // far as its range, any other wave a unit either way.
    let bound = poly
        .terms
        .iter()
        .map(|t| {
            t.waves.iter().fold(t.depth.abs(), |acc, w| match w.shape {
                weresocool_synth::WaveShape::Ctl { slot, offset } => {
                    let (lo, hi) = ctl_ranges.get(slot as usize).copied().unwrap_or((offset, offset));
                    acc * (lo - offset).abs().max((hi - offset).abs())
                }
                _ => acc,
            })
        })
        .sum();
    Signal { base: poly.base, terms: poly.terms, bound }
}

/// A value's knob part in render units: the coefficients scaled, the
/// offsets as written.
fn knob_terms(terms: &[weresocool_ast::KnobTerm], scale: f64) -> Vec<weresocool_synth::KnobTermDef> {
    terms
        .iter()
        .map(|k| weresocool_synth::KnobTermDef {
            coef: r_to_f64(k.coef) * scale,
            slots: k.slots.iter().map(|(s, o)| (*s, r_to_f64(*o))).collect(),
        })
        .collect()
}

/// A plugin is one unit per `name` and `state`, whatever key each place in
/// the piece pins its notes to and whatever the tempo.
fn plugin_id(p: &weresocool_ast::PluginParams) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("Plugin", &p.name, &p.state).hash(&mut hasher);
    hasher.finish()
}

fn effect_to_fx(def: &EffectDef, basis: &Basis, sample_rate: f64, ctl_ranges: &[(f64, f64)]) -> FxDef {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    def.hash(&mut hasher);
    basis.l.hash(&mut hasher);
    basis.f.hash(&mut hasher);
    let id = match def {
        EffectDef::Plugin(p) => plugin_id(p),
        _ => hasher.finish(),
    };

    let l_seconds = r_to_f64(basis.l);
    let f_hz = r_to_f64(basis.f);
    let signal = |p: &ModParam, scale: f64| mod_to_signal(p, scale, l_seconds, ctl_ranges);

    let kind = match def {
        EffectDef::Delay(p) => {
            let p = p.resolved();
            FxKind::Delay(DelayDef {
                time: signal(&p.time, l_seconds * sample_rate),
                feedback: signal(&p.feedback, 1.0),
                mix: signal(&p.mix, 1.0),
                damp: signal(&p.damp, 1.0),
                cross: signal(&p.cross, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Reverb(p) => {
            let p = p.resolved();
            FxKind::Reverb(ReverbDef {
                size: signal(&p.size, 1.0),
                damp: signal(&p.damp, 1.0),
                mix: signal(&p.mix, 1.0),
                decay: p.decay.as_ref().map(|d| signal(d, 1.0)),
                predelay: p.predelay.as_ref().map(|d| signal(d, l_seconds)),
                low: signal(&p.low, 1.0),
                high: signal(&p.high, 1.0),
                width: signal(&p.width, 1.0),
                freeze: signal(&p.freeze, 1.0),
                shimmer: signal(&p.shimmer, 1.0),
            })
        }
        // Same tank as `Reverb`; the mixer feeds it differently and runs it
        // wet. `mix` here is a placeholder the bus overrides.
        EffectDef::Room(p) => {
            let (size, damp) = p.resolved();
            FxKind::Room(ReverbDef::plain(signal(&size, 1.0), signal(&damp, 1.0), Signal::constant(1.0)))
        }
        EffectDef::Filter(p) => {
            let p = p.resolved();
            FxKind::Filter(FilterDef {
                cutoff_hz: signal(&p.cutoff, f_hz),
                res: signal(&p.res, 1.0),
                drive: signal(&p.drive, 1.0),
                mode: filter_mode(p.mode),
                gain: signal(&p.gain, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Drive(p) => {
            let p = p.resolved();
            FxKind::Drive(DriveDef {
                gain: signal(&p.gain, 1.0),
                out: signal(&p.out, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Ring(p) => {
            let p = p.resolved();
            FxKind::Ring(RingDef {
                rate_hz: signal(&p.fm, f_hz),
                depth: signal(&p.depth, 1.0),
            })
        }
        EffectDef::Comb(p) => {
            let p = p.resolved();
            FxKind::Comb(CombDef {
                rate_hz: signal(&p.fm, f_hz),
                feedback: signal(&p.feedback, 1.0),
                damp: signal(&p.damp, 1.0),
                mix: signal(&p.mix, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Resonator(p) => {
            let p = p.resolved();
            FxKind::Resonator(ResonatorDef {
                rate_hz: signal(&p.fm, f_hz),
                modes: signal(&p.modes, 1.0),
                decay: signal(&p.decay, l_seconds),
                bright: signal(&p.bright, 1.0),
                spread: signal(&p.spread, 1.0),
                mix: signal(&p.mix, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
                ratios: mode_set(p.ratios),
                strike: signal(&p.strike, 1.0),
            })
        }
        EffectDef::Loop(p) => {
            let p = p.resolved();
            FxKind::Loop(LoopDef {
                chain: p.chain.iter().map(|e| effect_to_fx(e, basis, sample_rate, ctl_ranges)).collect(),
                time: p.time.as_ref().map(|t| signal(t, l_seconds * sample_rate)),
                rate_hz: p.fm.as_ref().map(|f| signal(f, f_hz)),
                gain: signal(&p.gain, 1.0),
                damp: signal(&p.damp, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
                mix: signal(&p.mix, 1.0),
            })
        }
        EffectDef::Crush(p) => {
            let p = p.resolved();
            FxKind::Crush(CrushDef {
                bits: signal(&p.bits, 1.0),
                rate_hz: signal(&p.rate, f_hz),
                mix: signal(&p.mix, 1.0),
            })
        }
        EffectDef::Plugin(p) => {
            let state = p.state.as_ref().map(|s| weresocool_synth::plugin_state_path(s).to_string_lossy().into_owned());
            weresocool_synth::plugin_preload(&p.name, state.as_deref(), sample_rate);
            FxKind::Plugin(weresocool_synth::PluginDef {
            name: p.name.clone(),
            state,
            key: p.key.as_ref().map(|k| r_to_f64(k.base).round().clamp(0.0, 127.0) as u8),
            bend: p.bend.as_ref().map_or(2.0, |b| r_to_f64(b.base)),
            level: p.level.as_ref().map_or(Signal::constant(1.0), |g| signal(g, 1.0)),
            params: p.params.iter().map(|(k, v)| (k.clone(), signal(v, 1.0))).collect(),
            })
        }
        EffectDef::Sample(p) => {
            let seconds = |r: &num_rational::Rational64| r_to_f64(*r);
            FxKind::Sample(weresocool_synth::SampleDef {
                file: weresocool_synth::sample_path(&p.file),
                from: p.from.as_ref().map_or(0.0, seconds),
                to: p.to.as_ref().map(seconds),
                part: p.part.as_ref().map_or((0.0, 1.0), |(a, b)| (seconds(a), seconds(b))),
                fine: p.fine,
                formant: p.formant,
                hit: p.hit,
                root_hz: f_hz,
            })
        }
        EffectDef::Limit(p) => {
            let p = p.resolved();
            let seconds = l_seconds * sample_rate;
            FxKind::Limit(LimitDef {
                gain: signal(&p.gain, 1.0),
                ceiling: signal(&p.ceiling, 1.0),
                release: signal(&p.release, seconds),
                // A delay line's length, not a knob: the base value only.
                lookahead: r_to_f64(p.lookahead.base) * seconds,
            })
        }
        EffectDef::Grain(p) => {
            let p = p.resolved();
            let samples_per_l = l_seconds * sample_rate;
            FxKind::Grain(GrainDef {
                size: signal(&p.size, samples_per_l),
                density: signal(&p.density, 1.0 / l_seconds),
                pitch: signal(&p.pitch, 1.0),
                spray: signal(&p.spray, samples_per_l),
                freeze: signal(&p.freeze, 1.0),
                mix: signal(&p.mix, 1.0),
            })
        }
    };
    let per_note = kind.uses_note();
    FxDef { id, kind, per_note }
}

/// Project a written modulation into render units. `rate` is cycles per `l`
/// like every other LFO; `depth` lands in the target's own units — `Fm`'s
/// ratio of `f` becomes Hz here so the voice has one frequency path.
/// One position slot in render units: `offset × scale` plus its terms, the
/// terms' depths scaled too, exactly as `Pa`'s are by `pm`.
/// A written parameter — `30`, or `Lfo { base: 30, … }` — as a polynomial in
/// time, scaled into render units.
fn mod_param_to_poly(p: &ModParam, scale: f64, l_seconds: f64) -> Poly {
    // The same terms a point slot gets: the Lfo term and the knob's delta
    // term, so a knob on a filter cutoff retunes it on the control grid.
    Poly {
        base: r_to_f64(p.base) * scale,
        terms: weresocool_ast::ModTerm::terms_of(weresocool_ast::ModTarget::Fa, p)
            .iter()
            .map(|t| TermDef {
                depth: r_to_f64(t.depth) * scale,
                waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
            })
            .collect(),
    }
}

/// `Lowpass { cutoff: 30, q: 1 }` in render units: cutoff a ratio of `f`
/// becomes Hz, `q` is as written.
fn voice_filter_to_def(f: &weresocool_ast::effects::VoiceFilter, basis: &Basis) -> VoiceFilterDef {
    let l_seconds = r_to_f64(basis.l);
    VoiceFilterDef {
        mode: filter_mode(f.mode),
        cutoff: mod_param_to_poly(&f.cutoff, r_to_f64(basis.f), l_seconds),
        q: mod_param_to_poly(&f.q, 1.0, l_seconds),
        gain: mod_param_to_poly(&f.gain, 1.0, l_seconds),
    }
}

/// `Body { … }` in render units: `fm` stays a ratio (of the note, applied
/// by the voice), `decay` in `l` becomes seconds.
fn voice_body_to_def(b: &weresocool_ast::VoiceBody, basis: &Basis) -> VoiceBodyDef {
    let l_seconds = r_to_f64(basis.l);
    VoiceBodyDef {
        fm: mod_param_to_poly(&b.fm, 1.0, l_seconds),
        modes: mod_param_to_poly(&b.modes, 1.0, l_seconds),
        decay: mod_param_to_poly(&b.decay, l_seconds, l_seconds),
        bright: mod_param_to_poly(&b.bright, 1.0, l_seconds),
        spread: mod_param_to_poly(&b.spread, 1.0, l_seconds),
        mix: mod_param_to_poly(&b.mix, 1.0, l_seconds),
        drive: mod_param_to_poly(&b.drive, 1.0, l_seconds),
        shape: drive_shape(b.shape),
        ratios: mode_set(b.ratios),
        strike: mod_param_to_poly(&b.strike, 1.0, l_seconds),
    }
}

fn mode_set(m: weresocool_ast::ModeSet) -> weresocool_synth::ModeSet {
    use weresocool_synth::ModeSet as S;
    match m {
        weresocool_ast::ModeSet::Free => S::Free,
        weresocool_ast::ModeSet::Bar => S::Bar,
        weresocool_ast::ModeSet::Marimba => S::Marimba,
        weresocool_ast::ModeSet::Bell => S::Bell,
        weresocool_ast::ModeSet::Drum => S::Drum,
    }
}

fn filter_mode(m: weresocool_ast::FilterMode) -> FilterMode {
    match m {
        weresocool_ast::FilterMode::Lowpass => FilterMode::Lowpass,
        weresocool_ast::FilterMode::Bandpass => FilterMode::Bandpass,
        weresocool_ast::FilterMode::Highpass => FilterMode::Highpass,
        weresocool_ast::FilterMode::Notch => FilterMode::Notch,
        weresocool_ast::FilterMode::Peak => FilterMode::Peak,
        weresocool_ast::FilterMode::Lowshelf => FilterMode::Lowshelf,
        weresocool_ast::FilterMode::Highshelf => FilterMode::Highshelf,
        weresocool_ast::FilterMode::Ladder => FilterMode::Ladder,
    }
}

fn drive_shape(s: weresocool_ast::DriveShape) -> DriveShape {
    match s {
        weresocool_ast::DriveShape::Tanh => DriveShape::Tanh,
        weresocool_ast::DriveShape::Fold => DriveShape::Fold,
        weresocool_ast::DriveShape::Clip => DriveShape::Clip,
    }
}

fn axis_poly(point_op: &PointOp, target: weresocool_ast::ModTarget, offset: Rational64, scale: Rational64, l_seconds: f64) -> Poly {
    let k = r_to_f64(scale);
    Poly {
        base: r_to_f64(offset) * k,
        terms: point_op
            .modulations
            .iter()
            .filter(|t| t.target == target)
            .map(|t| TermDef {
                depth: r_to_f64(t.depth) * k,
                waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
            })
            .collect(),
    }
}

fn wave_shape_to_def(s: &weresocool_ast::LfoShape) -> weresocool_synth::WaveShape {
    use weresocool_ast::LfoShape as S;
    use weresocool_synth::WaveShape as W;
    match s {
        S::Env(p) => W::Env(p.iter().map(|r| r_to_f64(*r)).collect()),
        S::Table(p) => W::Table(p.iter().map(|r| r_to_f64(*r)).collect()),
        S::Steps(p) => W::Steps(p.iter().map(|r| r_to_f64(*r)).collect()),
        // The parser validated the text; a failure here would be a parser bug.
        S::Fn(src) => W::Fn(weresocool_ast::fn_expr::parse(src).expect("Fn was validated at parse time")),
        S::Ctl { slot, offset } => W::Ctl { slot: *slot, offset: r_to_f64(*offset) },
        builtin => W::Builtin(lfo_shape_to_def(builtin)),
    }
}

fn wave_to_def(w: &weresocool_ast::Wave, l_seconds: f64) -> ModWave {
    ModWave {
        rate_hz: r_to_f64(w.rate) / l_seconds,
        phase: r_to_f64(w.phase),
        shape: wave_shape_to_def(&w.shape),
        clock: match w.clock {
            weresocool_ast::LfoClock::Piece => ModClock::Piece,
            weresocool_ast::LfoClock::Note => ModClock::Note,
        },
        ctl: (!w.ctl.is_empty()).then(|| weresocool_synth::WaveCtl {
            // The knobs are in cycles per `l`; the wave wants Hz.
            rate: knob_terms(&w.ctl.rate, 1.0 / l_seconds),
            phase: knob_terms(&w.ctl.phase, 1.0),
        }),
    }
}

/// The point's position for a head: the three axes and the turn as
/// polynomials in time, and the listener's frame to add after the rotation.
pub fn placement_to_def(point_op: &PointOp, basis: &Basis) -> PlacementDef {
    use weresocool_ast::ModTarget as T;
    let l = r_to_f64(basis.l);
    let one = Rational64::new(1, 1);
    PlacementDef {
        x: axis_poly(point_op, T::Xa, point_op.xa, point_op.xm, l),
        y: axis_poly(point_op, T::Ya, point_op.ya, point_op.ym, l),
        z: axis_poly(point_op, T::Za, point_op.za, point_op.zm, l),
        ry: axis_poly(point_op, T::Ry, point_op.ry, one, l),
        origin: [r_to_f64(basis.x), r_to_f64(basis.y), r_to_f64(basis.z)],
    }
}


/// The six built-in shapes, for a bus stage's `LfoDef`. The data-carrying
/// shapes never reach a bus stage: the parser refuses them there.
fn lfo_shape_to_def(s: &weresocool_ast::LfoShape) -> LfoShape {
    match s {
        weresocool_ast::LfoShape::Sine => LfoShape::Sine,
        weresocool_ast::LfoShape::Triangle => LfoShape::Triangle,
        weresocool_ast::LfoShape::Saw => LfoShape::Saw,
        weresocool_ast::LfoShape::Square => LfoShape::Square,
        weresocool_ast::LfoShape::SampleHold => LfoShape::SampleHold,
        weresocool_ast::LfoShape::Walk => LfoShape::Walk,
        weresocool_ast::LfoShape::Env(_)
        | weresocool_ast::LfoShape::Table(_)
        | weresocool_ast::LfoShape::Steps(_)
        | weresocool_ast::LfoShape::Fn(_)
        | weresocool_ast::LfoShape::Ctl { .. } => {
            unreachable!("the parser keeps Env, Table, Steps, Fn and knobs off bus stages")
        }
    }
}

/// Project one modulation term into render units.
///
/// Depths arrive in slot units and leave in the target's: an `Fm` term is a
/// ratio of `f` and becomes Hz; an `Fa` term is Hz already; a `Gm` term is
/// divided by the point's written gain so the voice can apply `1 + v` to a
/// gain that already includes `g`; a `Pa` term is scaled by `pm`, because the
/// pan is `(pa + Σ terms) × pm` and the voice tilts by the modulated part.
fn term_to_def(t: &ModTerm, basis: &Basis, point_op: &PointOp) -> ModDef {
    let l_seconds = r_to_f64(basis.l);
    let (target, scale) = match t.target {
        weresocool_ast::ModTarget::Fm => (ModTarget::Frequency, r_to_f64(basis.f)),
        weresocool_ast::ModTarget::Fa => (ModTarget::Frequency, 1.0),
        weresocool_ast::ModTarget::Gm => {
            // Relative to the written gain — or, when that is zero, in units
            // of the point's gain at `Gm 1` (`RenderOp::unit_g`): the wave is
            // then the whole gain. See `SynthOp::term_base`.
            let g = r_to_f64(point_op.g);
            (ModTarget::Gain, if g == 0.0 { 1.0 } else { 1.0 / g })
        }
        weresocool_ast::ModTarget::Pa => (ModTarget::Pan, r_to_f64(point_op.pm)),
        weresocool_ast::ModTarget::Index => (ModTarget::Index, 1.0),
        weresocool_ast::ModTarget::Width => (ModTarget::Width, 1.0),
        weresocool_ast::ModTarget::Macro(k) => (ModTarget::Macro(k), 1.0),
        t if t.is_position() => unreachable!("position terms are rendered by the placement, not the voice"),
        _ => unreachable!(),
    };
    ModDef {
        target,
        depth: r_to_f64(t.depth) * scale,
        waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
    }
}

/// The one pan law. `pa` is the offset, `pm` scales it, and the header's `p`
/// is added last — the offset law, the same one position will follow, because
/// a pan has no reference to multiply against.
///
/// There used to be three different formulas for this: the gains used
/// `pa·pm + basis.p`, the reported `RenderOp.p` used `basis.p·pm + pa`, and the
/// visualiser used `(basis.p + pa)·pm`. They agreed only when `basis.p = 0` and
/// `pm = 1`. Now they all call this.
pub fn pan_of(basis: &Basis, point_op: &PointOp) -> f64 {
    r_to_f64(point_op.pa) * r_to_f64(point_op.pm) + r_to_f64(basis.p)
}

/// Left and right gains for a point: a linear pan of the point's gain.
/// `-1` is the left ear and `1` the right, the way `Xa` and the MIDI pan
/// read it. It was the other way round until 2026-11-04, and kintaro drew
/// every note at `-pan` to hide it.
///
/// This used to add a term called `ild` to BOTH channels. It was not an
/// interaural level difference — it landed on the channel SUM, not the
/// difference — and its two arguments were swapped at the one call site that
/// mattered, so what it actually produced was a level ripple of up to 0.75 dB
/// with a period of about 565 Hz against pitch, scaled by pan. Nothing about
/// that was a head. The binaural model in `weresocool_synth::spatial` is.
/// The channel gains at `Gm 1`: the basis gain through the pan.
pub fn unit_gains(basis: &Basis, point_op: &PointOp) -> (f64, f64) {
    let g = r_to_f64(basis.g);
    let pan = pan_of(basis, point_op);
    (g * (1.0 - pan) / 2.0, g * (1.0 + pan) / 2.0)
}

pub fn point_op_to_gains(point_op: &PointOp, basis: &Basis) -> (f64, f64) {
    if *point_op.g.numer() == 0 {
        return (0.0, 0.0);
    }
    let g = r_to_f64(point_op.g) * r_to_f64(basis.g);
    let pan = pan_of(basis, point_op);
    (g * (1.0 - pan) / 2.0, g * (1.0 + pan) / 2.0)
}

pub fn m_a_and_basis_to_f64(basis: Rational64, m: Rational64, a: Rational64) -> f64 {
    r_to_f64(
        basis
            .checked_mul(&m)
            .unwrap_or_else(|| lossy_rational_mul(basis, m)),
    ) + r_to_f64(a)
}


pub fn calculate_fgpl(basis: &Basis, point_op: &PointOp) -> (f64, (f64, f64), f64, f64) {
    let settings = Settings::global();
    let p = pan_of(basis, point_op);

    let (mut f, mut g) = if point_op.is_rest() {
        (0.0, (0.0, 0.0))
    } else {
        let f = m_a_and_basis_to_f64(basis.f, point_op.fm, point_op.fa);
        let g = point_op_to_gains(point_op, basis);
        (f, g)
    };
    let l = r_to_f64(point_op.l * basis.l);
    if f < settings.min_freq {
        f = 0.0;
        g = (0.0, 0.0);
    };

    (f, g, p, l)
}

pub fn nf_to_vec_renderable(
    composition: &NormalForm,
    defs: &mut Defs,
    basis: &Basis,
) -> Result<Vec<Vec<RenderOp>>, Error> {
    nf_to_vec_renderable_with(composition, defs, basis, true)
}

/// As [`nf_to_vec_renderable`], with the room-send fusion switchable — for
/// the test that proves the fused render is the unfused one.
pub fn nf_to_vec_renderable_with(
    composition: &NormalForm,
    defs: &mut Defs,
    basis: &Basis,
    fuse: bool,
) -> Result<Vec<Vec<RenderOp>>, Error> {
    // We have `composition: &NormalForm` already and only read `.operations` below,
    // so cloning the whole NF was pure waste — a previous comment claimed clone was
    // "much faster than the old approach", but the actual cheapest option is no clone
    // at all. Saves ~110ms on drum_sounds.socool (634 voices, 714k ops).
    let settings = Settings::global();
    let ctl_ranges = defs.surface.slot_ranges();

    let render_start = timing_now!();
    let result: Vec<Vec<RenderOp>> = composition
        .operations
        .iter()
        .enumerate()
        .map(|(voice, vec_point_op)| {
            create_render_ops(
                voice,
                vec_point_op,
                basis,
                settings.sample_rate,
                settings.pad_end,
                &mut defs.colors,
                &ctl_ranges,
            )
        })
        .collect();
    timing_print!("[nf_to_vec_renderable] create_render_ops: {:?} ({} voices, {} total ops)",
        render_start.elapsed(),
        composition.operations.len(),
        composition.operations.iter().map(|v| v.len()).sum::<usize>());

    let mut result = result;
    if fuse {
        fuse_room_sends(&mut result);
    }
    // A point that hears the world behind needs the world's past kept: every
    // knob the piece has, and the mic.
    let longest = result.iter().flatten().map(|op| op.lag).max().unwrap_or(0);
    if longest > 0 {
        let reach = weresocool_shared::History::reach();
        if longest as u64 > reach {
            let l = r_to_f64(basis.l);
            return Err(Error::with_msg(format!(
                "Lag reaches back at most {:.1} seconds ({:.2} l); this piece asks for {:.1}",
                reach as f64 / Settings::global().sample_rate,
                reach as f64 / Settings::global().sample_rate / l,
                longest as f64 / Settings::global().sample_rate
            )));
        }
        let history = weresocool_shared::History::global();
        for slot in 0..defs.surface.controls.len() as u32 {
            history.track(slot);
        }
        for slot in [weresocool_shared::MIC_F, weresocool_shared::MIC_G, weresocool_shared::MIC_ON] {
            history.track(slot);
        }
    }
    Ok(result)
}

/// Whether `arm` is `dry` with a `Room` put in front of its chain and its gain
/// scaled by one constant — the two voices `Overlay [Gm 1, Gm k | Room { … }]`
/// makes of one element. `k` is learned from the first sounding op and must
/// hold for every op after.
fn is_send_arm_of(dry: &RenderOp, arm: &RenderOp, k: &mut Option<f64>) -> bool {
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-12);
    let same_chain = arm.effects.len() == dry.effects.len() + 1
        && matches!(arm.effects[0].kind, FxKind::Room(_))
        && arm.effects[1..].iter().zip(&dry.effects).all(|(a, b)| a.id == b.id);
    if !same_chain {
        return false;
    }
    let same = dry.f == arm.f
        && dry.p == arm.p
        && dry.l == arm.l
        && dry.t == arm.t
        && dry.samples == arm.samples
        && dry.total_samples == arm.total_samples
        && dry.attack == arm.attack
        && dry.decay == arm.decay
        && dry.asr == arm.asr
        && dry.portamento == arm.portamento
        && dry.reverb == arm.reverb
        && dry.osc_type == arm.osc_type
        && dry.next_l_silent == arm.next_l_silent
        && dry.next_r_silent == arm.next_r_silent
        && dry.filters == arm.filters
        && dry.distortions == arm.distortions
        && same_mods(&dry.modulations, &arm.modulations)
        && dry.placement == arm.placement
        && dry.binaural == arm.binaural
        && dry.initial_phase == arm.initial_phase
        && dry.note_clock_offset == arm.note_clock_offset;
    if !same {
        return false;
    }
    // Gains: silent together, or in one ratio.
    let silent = |g: (f64, f64)| g.0 == 0.0 && g.1 == 0.0;
    if silent(dry.g) || silent(arm.g) {
        return silent(dry.g) && silent(arm.g);
    }
    let (kl, kr) = (arm.g.0 / dry.g.0, arm.g.1 / dry.g.1);
    if !close(kl, kr) {
        return false;
    }
    if dry.gain_scalar != 0.0 && !close(arm.gain_scalar / dry.gain_scalar, kl) {
        return false;
    }
    match k {
        Some(k) => close(*k, kl),
        None => {
            *k = Some(kl);
            true
        }
    }
}

/// Gain terms are stored relative to the op's own gain, so the arm's `k·d /
/// (k·g)` and the dry voice's `d / g` are the same number rounded twice.
fn same_mods(a: &[ModDef], b: &[ModDef]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.target == y.target
                && x.waves == y.waves
                && (x.depth - y.depth).abs() <= 1e-9 * x.depth.abs().max(y.depth.abs()).max(1e-12)
        })
}

/// Fold every `Overlay [Gm 1, Gm k | Room { … }]` into one voice with a send.
///
/// The language spells a send as a parallel copy, which is right — and the
/// renderer used to render the copy: a second voice, oscillator, filters and
/// all, whose only difference was a `Room` at the head of its chain and a
/// gain. Here a voice whose every op has a `Room` at the head of its chain is
/// matched against a voice that is the same in everything but that, and the
/// pair becomes the dry voice carrying a `room_send`: its pre-head signal,
/// times the gain, goes to the room. Half the voices of a sent piece, and
/// bit-for-bit what the two would have summed to.
pub fn fuse_room_sends(voices: &mut Vec<Vec<RenderOp>>) {
    let is_arm = |ops: &[RenderOp]| {
        !ops.is_empty()
            && ops.iter().all(|op| op.effects.first().is_some_and(|f| matches!(f.kind, FxKind::Room(_))))
    };
    let arms: Vec<usize> = (0..voices.len()).filter(|&j| is_arm(&voices[j])).collect();
    if arms.is_empty() {
        return;
    }
    let mut taken = vec![false; voices.len()];
    let mut removed = vec![false; voices.len()];
    for j in arms {
        let found = (0..voices.len()).find(|&i| {
            i != j
                && !taken[i]
                && !removed[i]
                && !is_arm(&voices[i])
                && voices[i].len() == voices[j].len()
                && {
                    let mut k = None;
                    voices[i].iter().zip(&voices[j]).all(|(d, a)| is_send_arm_of(d, a, &mut k)) && k.is_some()
                }
        });
        if let Some(i) = found {
            let mut k = None;
            for (d, a) in voices[i].iter().zip(&voices[j]) {
                is_send_arm_of(d, a, &mut k);
            }
            let gain = k.expect("matched");
            let chain = voices[j][0].effects.clone();
            for op in voices[i].iter_mut() {
                op.room_send = Some(RoomSend { gain, chain: chain.clone() });
            }
            taken[i] = true;
            removed[j] = true;
        }
    }
    let mut idx = 0;
    voices.retain(|_| {
        let keep = !removed[idx];
        idx += 1;
        keep
    });
}

fn create_render_ops(
    voice: usize,
    vec_point_op: &[PointOp],
    basis: &Basis,
    sample_rate: f64,
    pad_end: bool,
    color_map: &mut weresocool_ast::color::ColorMap,
    ctl_ranges: &[(f64, f64)],
) -> Vec<RenderOp> {
    let mut time = Rational64::new(0, 1);
    // Pre-allocate to avoid reallocations
    let capacity = vec_point_op.len() + if pad_end { 1 } else { 0 };
    let mut result: Vec<RenderOp> = Vec::with_capacity(capacity);

    let len = vec_point_op.len();
    for (event, p_op) in vec_point_op.iter().enumerate() {
        let is_last = event == len - 1;
        // If pad_end is true and this is the last op, next should be None
        // so decay envelope applies. Otherwise wrap to first op for looping.
        // Pass reference instead of cloning to avoid 1.3M clones.
        let next_op: Option<&PointOp> = if is_last && pad_end {
            None
        } else {
            let next_e = if is_last { 0 } else { event + 1 };
            Some(&vec_point_op[next_e])
        };
        let mut op = pointop_to_renderop(
            p_op,
            &mut time,
            voice,
            event,
            basis,
            next_op,
            color_map,
            sample_rate,
            ctl_ranges,
        );
        // A REST IS THE RELEASE OF THE NOTE BEFORE IT. The voice renders that
        // note's tail under THIS op, so this op has to be the note's space:
        // its filters, its bus chain, its placement and its modulations, on
        // the note's own clock. Without that a placed note far away released
        // into a bare `Silence` unplaced — no 1/r, so seventeen times louder
        // than it had just been — and with no gain modulation, so a `Gm`
        // triangle that had reached zero snapped back to its base. A burst at
        // the start of every rest, in every lane of a piece. Measured.
        if p_op.is_rest() {
            if let Some(prev) = result.last() {
                carry_release(&mut op, prev);
            }
        }
        result.push(op);
    }

    if pad_end {
        let mut pad = RenderOp::init_silent_with_length_osc_type_reverb_and_filters(
            1.0,
            OscType::None,
            None,
            vec![],
            sample_rate,
        );
        // This pad IS the last note's release, so it belongs in the space the
        // note was in — the same rule as a rest, above. Each field it carries
        // was a measured burst once: the bus chain (a limiter capped a note
        // and then let the note's own tail through at full height), the
        // distortions (a wavefolded note held at a folded 0.13 let the raw
        // `Gm 4` sine through at 0.98 on its first release sample), and now
        // the placement and the note clock.
        if let Some(last) = result.last() {
            carry_release(&mut pad, last);
        }
        // The pad starts where the piece left off, not at t = 0. Every clock
        // that reads `t` — the piece-clock LFOs, and the spatializer's gap
        // detector — would otherwise see the release jump back to the start:
        // a moving placement snapped to where it was at t = 0, and the
        // interaural delay line, seeing a gap, flushed itself into a click
        // on the first sample of every placed note's release. Measured.
        pad.t = r_to_f64(time);
        result.push(pad);
    }

    result
}

#[cfg(test)]
mod phase_tests {
    use super::*;
    use weresocool_synth::Oscillator;

    /// A fresh `Oscillator` starts silent (`offset_past.gain == 0`), so the
    /// first op is a true silence→sound birth and the phase seed fires. Gain
    /// ramps linearly from 0, so sample[0] is 0 regardless of phase — the seed
    /// shows from the next sample on: with `Some(π/2)` the waveform sits near
    /// the sine peak (cos≈1), with `None` it starts near the zero crossing
    /// (sin≈0). Gain ramps are identical, so seeded[1] dominates unseeded[1].
    #[test]
    fn initial_phase_seeds_birth_sample() {
        Settings::init_test();
        let sr = Settings::global().sample_rate;
        let samples = (0.1 * sr) as usize;

        let make_op = |phase: Option<f64>| {
            let mut op = RenderOp::init_fglps(440.0, (1.0, 1.0), 0.1, 0.0, samples);
            op.osc_type = OscType::Sine { pow: None };
            op.initial_phase = phase;
            op
        };

        let render = |phase: Option<f64>| {
            let mut osc = Oscillator::init();
            let op = make_op(phase);
            osc.update(&op, &Offset::default());
            osc.generate(&op, &Offset::default())
        };

        let seeded = render(Some(std::f64::consts::FRAC_PI_2));
        let unseeded = render(None);

        // sample[0] is 0 for both (gain ramp starts at 0); the seed's effect is
        // visible once the ramp lifts off — compare the first non-zero sample.
        assert_eq!(seeded.l_buffer[0], 0.0);
        assert!(
            seeded.l_buffer[1].abs() > unseeded.l_buffer[1].abs() * 5.0,
            "seeded sample[1] {} should dominate unseeded {}",
            seeded.l_buffer[1],
            unseeded.l_buffer[1],
        );
    }
}
