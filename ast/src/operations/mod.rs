use crate::{color::ColorMap, Groups, NameSet, OscType, Term, ASR, Distortion, rand_ctx::RandCtx};
use num_rational::{Ratio, Rational64};
use scop::Defs as ScopDefs;
use std::{
    collections::{HashMap, HashSet},
    ops::{Mul, MulAssign},
};
use weresocool_error::Error;
pub mod ext;
mod control_slots;
mod get_length_ratio;
pub mod helpers;
mod normalize;
pub mod steps_by_visit;
pub mod substitute;

pub use ext::{Ext, ExtensionPayload, MidiExt, VisualExt};

#[derive(Debug, Clone, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub struct ColorGrading {
    pub hue: Rational64,
    pub saturation: Rational64,
    pub brightness: Rational64,
    pub vibrance: Rational64,
    pub gamma: Rational64,
}

impl Default for ColorGrading {
    fn default() -> Self {
        ColorGrading {
            hue: Ratio::new(0, 1),
            saturation: Ratio::new(1, 1),
            brightness: Ratio::new(0, 1),
            vibrance: Ratio::new(0, 1),
            gamma: Ratio::new(1, 1),
        }
    }
}

impl ColorGrading {
    /// Check if this ColorGrading is at identity/default values (no transformation)
    pub fn is_identity(&self) -> bool {
        let zero = Ratio::new(0, 1);
        let one = Ratio::new(1, 1);

        self.hue == zero
            && self.saturation == one
            && self.brightness == zero
            && self.vibrance == zero
            && self.gamma == one
    }
}

impl Mul<ColorGrading> for ColorGrading {
    type Output = ColorGrading;

    fn mul(self, other: ColorGrading) -> ColorGrading {
        ColorGrading {
            hue: self.hue + other.hue,
            saturation: self.saturation * other.saturation,
            brightness: self.brightness + other.brightness,
            vibrance: self.vibrance + other.vibrance,
            gamma: self.gamma * other.gamma,
        }
    }
}

/// Span in source code (byte offsets)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Map storing spans for definitions and expressions during parsing
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpanMap {
    /// Spans for named definitions: name -> span of the whole definition
    pub defs: HashMap<String, Span>,
    /// Spans for the init block fields
    pub init_f: Option<Span>,
    pub init_l: Option<Span>,
    pub init_g: Option<Span>,
    pub init_p: Option<Span>,
}

impl SpanMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_def(&mut self, name: String, span: Span) {
        self.defs.insert(name, span);
    }

    pub fn get_def(&self, name: &str) -> Option<Span> {
        self.defs.get(name).copied()
    }

}

/// Named, pre-transcribed recordings resolved by the `Perform("name")` op.
/// Populated by a host (kintaro's DAW) before parsing; each value is a fully
/// normalized recording. In-memory only — never serialized.
pub type RecordingRegistry = HashMap<String, NormalForm>;

#[derive(Clone, Debug, PartialEq)]
pub struct Defs {
    pub ops: ScopDefs<Term>,
    pub colors: ColorMap,
    pub rand_ctx: RandCtx,
    /// Which time around this is: the `Repeat` iteration, the `Seq`/`Overlay`
    /// child ordinal, the `Accum` step — innermost wins. A cell `[a, b, c]`
    /// in a slot steps through its list by it; a draw is fresh per visit.
    /// Outside any of those it is 0. An op with a cell written before a
    /// `Seq`/`Overlay`/`Accum` in a pipe is applied inside it, per child,
    /// so the cell reads the child: see `Op::Compose` in `normalize.rs`.
    pub visit: u64,
    /// A function's value arguments, one frame per call in progress. A
    /// name resolves innermost frame first, then `values`.
    pub value_frames: Vec<std::collections::HashMap<String, crate::effects::Value>>,
    /// Spans captured during parsing for formatting
    pub spans: SpanMap,
    /// Recordings available to `Perform("name")`. Seeded by the host before
    /// parse; consulted during normalization.
    pub recordings: RecordingRegistry,
    /// Names from `Perform("name")` that had no matching recording. Collected
    /// during normalization and read back by the host to pre-arm a DAW track.
    pub pending_performs: HashSet<String>,
    /// Parse-time only: the ops that ride a cell's elements
    /// (`Fm [1, 2 | Gm 1/4]`), by the cell's byte offset, until the slot op
    /// that holds the cell turns it into a `Cycle`.
    pub cell_tails: std::collections::HashMap<usize, Vec<Vec<Term>>>,
    /// The piece's control surface: every knob. See [`crate::control`].
    pub surface: weresocool_shared::Surface,
    /// While a drum block written `Ctl { … }` is being parsed: every
    /// number in it takes a structural knob. See the parser's `drum_number`.
    pub drum_ctl: bool,
    /// While what the piece plays is being worked out: a slice that takes
    /// nothing is a mistake there. A def worked out on its own does not
    /// know yet what it will be on, and may slice past the end of nothing.
    pub playing: bool,
    /// Value defs, `speed = ^2 { max: 4 }` or `bright = 8 + 30 * speed`, by
    /// name in definition order. A value is defined before it is used.
    pub values: Values,
    /// What each def and value mentions, by name: the reference graph the
    /// control surface reads to find what `main` reaches. Filled by the
    /// labeller; an import brings its file's in under its prefix, since
    /// that file's text is not here to be read.
    pub refs: HashMap<String, Vec<String>>,
    /// The header's `l`, in seconds: what makes a `Sample`'s note as long
    /// as its recording.
    pub basis_l: num_rational::Rational64,
}

/// Value defs by name, in definition order.
pub type Values = indexmap::IndexMap<String, crate::effects::Value>;

impl Defs {
    pub fn value_env(&self) -> crate::effects::ValueEnv<'_> {
        crate::effects::ValueEnv { globals: &self.values, frames: &self.value_frames }
    }
}

impl Default for Defs {
    fn default() -> Self {
        // WSC_SEED makes a run reproducible: the same seed gives the same
        // Choose draws, so audio stems and a video render can be printed
        // in separate runs and match. Accepts a u128 or any string (hashed
        // FNV-1a). Unset = fresh entropy per run, as before.
        let random_seed: u128 = match std::env::var("WSC_SEED") {
            Ok(s) => {
                let s = s.trim();
                s.parse::<u128>().unwrap_or_else(|_| {
                    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
                    for b in s.bytes() {
                        h ^= b as u128;
                        h = h.wrapping_mul(0x0000000001000000000000000000013b);
                    }
                    h
                })
            }
            Err(_) => {
                let mut buf = [0u8; 16];
                getrandom::getrandom(&mut buf).expect("Failed to get random bytes");
                u128::from_le_bytes(buf)
            }
        };

        Defs {
            ops: ScopDefs::new(),
            colors: ColorMap::new(),
            rand_ctx: RandCtx::from_u128(random_seed),
            visit: 0,
            value_frames: Vec::new(),
            spans: SpanMap::new(),
            recordings: RecordingRegistry::new(),
            pending_performs: HashSet::new(),
            cell_tails: std::collections::HashMap::new(),
            surface: weresocool_shared::Surface::default(),
            drum_ctl: false,
            playing: false,
            values: indexmap::IndexMap::new(),
            refs: HashMap::new(),
            basis_l: num_rational::Rational64::from_integer(1),
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
/// All operations in the language take a NormalForm as an import and
/// return a NormalForm.
pub struct NormalForm {
    pub operations: Vec<Vec<PointOp>>,
    pub length_ratio: Rational64,
    /// Playback-start marker captured by the `Start` op. `None` (the
    /// default) means "play from the beginning" — the historical
    /// behaviour. `Some(beat_time)` means the renderer should seek the
    /// audio + visual playhead to that position before the first frame.
    ///
    /// Units match `length_ratio`: both are in normalized beat-units
    /// relative to the start of the piece. The fraction
    /// `start_at / length_ratio` is the position in the rendered
    /// timeline, which is what kintaro multiplies against the total
    /// sample count to derive `seek_to_sample` input.
    pub start_at: Option<Rational64>,
}

#[derive(Debug, Clone, Hash, Eq, Ord, PartialEq, PartialOrd)]
pub struct PointOp {
    /// Frequency Multiply
    pub fm: Rational64,
    /// Frequency Add
    pub fa: Rational64,
    /// Pan Multiply
    pub pm: Rational64,
    /// Pan Add
    pub pa: Rational64,
    /// Gain Multiply
    pub g: Rational64,
    /// Length Multiply
    pub l: Rational64,
    /// Attack Length
    pub attack: Rational64,
    /// Decay Length
    pub decay: Rational64,
    /// Attack/Sustain/Release Type
    pub asr: ASR,
    /// Portamento Length
    pub portamento: Rational64,
    /// LEGACY, and dead. The old per-point reverb amount. `Reverb m` now
    /// parses to a bus `EffectDef` on `effects` and nothing sets this; the
    /// synth never read it. Kept only because it is serialised in `RenderOp`
    /// and a removal would be a format change for no audible gain.
    pub reverb: Option<Rational64>,
    /// Oscillator Type
    pub osc_type: OscType,
    /// Set of Names
    pub names: NameSet,
    /// Filters
    pub filters: Vec<crate::effects::VoiceFilter>,
    /// Bodies the note strikes, in series. See `crate::effects::VoiceBody`.
    pub bodies: Vec<crate::effects::VoiceBody>,
    /// The defs this point came through — see [`Groups`]. Not identity.
    pub groups: Groups,
    /// How far behind the world this point hears, in `l`. See `Op::Lag`.
    pub lag: Rational64,
    /// How far into its recording a grain starts reading, in seconds past
    /// the stretch's start. See `Op::From`.
    pub from: Rational64,
    /// The note is played backwards: `Reverse`, which turns a passage
    /// round, turns each note of it round too. Only a note that is a grain
    /// of a recording has an inside to turn. Two turns are none.
    pub backwards: bool,
    /// Distortion effects (wavefolder, etc.)
    pub distortions: Vec<Distortion>,
    /// Bus effects (delay, reverb) in signal order. Unlike everything else on
    /// this struct they are NOT rendered per voice: the renderer routes the
    /// voice's audio through shared instances keyed by this chain. See
    /// `crate::effects`.
    pub effects: Vec<crate::effects::EffectDef>,
    /// The time-varying part of this point's slots: a list of terms, each a
    /// depth times a product of waves, tagged with the slot it belongs to. The
    /// constant part of every slot is the rational field beside it; the slot's
    /// value is `constant + Σ terms`. Composed by [`compose_terms`], which is
    /// the ring product for the multiplicative slots and concatenation for the
    /// additive ones.
    pub modulations: Vec<crate::effects::Term>,
    /// WHERE THE NOTE IS DRAWN. Picture only: nothing here reaches the sound.
    /// Pan and pitch put the note somewhere; `xm ym zm` multiply that about
    /// the canvas centre and `xa ya za` are added. Offsets add, scales
    /// multiply, like `pa` and `pm`.
    pub xa: Rational64,
    pub xm: Rational64,
    pub ya: Rational64,
    pub ym: Rational64,
    pub za: Rational64,
    pub zm: Rational64,
    /// A turn about the vertical, in turns. Adds.
    pub ry: Rational64,
    /// Render the point for a head, where the header's frame puts it. Assign
    /// law: once set, set.
    pub binaural: bool,
    /// Any position op was written, so the picture has a place to read.
    /// Assign law, like `binaural`. `Binaural` implies it.
    pub placed: bool,
    /// Should fade out to nothing
    pub is_out: bool,
    /// The EXTENSION REGISTRY — non-audio payloads riding this point
    /// (kintaro visual extension, MIDI side-channel). See `ext.rs` for the
    /// invariant: nothing in here may parameterize synthesis.
    pub ext: Ext,
    /// Initial oscillator phase in radians, seeded at the voice's birth
    /// (silence→sound). `None` = legacy behavior (phase integrates from 0).
    /// Set programmatically by `from_sound` to preserve analyzer-measured phase;
    /// not expressible in `.socool` source. Composition: outer op wins if set,
    /// else carried through (same rule as `reverb`/`osc_type`).
    pub phase: Option<Rational64>,
}

impl PointOp {
    /// The terms on one slot.
    pub fn terms_for(&self, target: crate::effects::ModTarget) -> Vec<crate::effects::Term> {
        self.modulations.iter().filter(|t| t.target == target).cloned().collect()
    }

    /// Multiply a multiplicative slot's polynomial by the written parameter
    /// (`base`, its Lfo, its knobs). `current` is the slot's constant BEFORE
    /// this op; the caller updates it afterwards.
    pub fn mul_slot(&mut self, target: crate::effects::ModTarget, current: Rational64, m: &crate::effects::ModParam) {
        let mine = self.terms_for(target);
        let theirs = crate::effects::Term::terms_of(target, m);
        if mine.is_empty() && theirs.is_empty() {
            return;
        }
        let product = crate::effects::mul_terms(&mine, current, &theirs, m.base);
        self.modulations.retain(|t| t.target != target);
        self.modulations.extend(product);
    }

    /// Add the written parameter's terms to an additive slot. The constant is
    /// the caller's, added to the slot directly.
    pub fn add_slot(&mut self, target: crate::effects::ModTarget, a: &crate::effects::ModParam) {
        self.modulations.extend(crate::effects::Term::terms_of(target, a));
    }
}

/// The ring product of two points' modulation terms, slot by slot: the
/// multiplicative slots (`Fm`, `Gm`) multiply their polynomials, the additive
/// ones (`Fa`, `Pa`) concatenate.
pub fn compose_terms(a: &PointOp, b: &PointOp) -> Vec<crate::effects::Term> {
    use crate::effects::{mul_terms, ModTarget};
    if a.modulations.is_empty() && b.modulations.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    out.extend(mul_terms(&a.terms_for(ModTarget::Fm), a.fm, &b.terms_for(ModTarget::Fm), b.fm));
    out.extend(mul_terms(&a.terms_for(ModTarget::Gm), a.g, &b.terms_for(ModTarget::Gm), b.g));
    out.extend(a.terms_for(ModTarget::Fa));
    out.extend(b.terms_for(ModTarget::Fa));
    out.extend(a.terms_for(ModTarget::Pa));
    out.extend(b.terms_for(ModTarget::Pa));
    let macros = (0..crate::drum_presets::MACROS.len() as u8).map(ModTarget::Macro);
    for t in [ModTarget::Xa, ModTarget::Ya, ModTarget::Za, ModTarget::Ry, ModTarget::Index, ModTarget::Width].into_iter().chain(macros) {
        out.extend(a.terms_for(t));
        out.extend(b.terms_for(t));
    }
    out
}

impl Default for PointOp {
    fn default() -> Self {
        PointOp {
            fm: Ratio::new(1, 1),
            fa: Ratio::new(0, 1),
            pm: Ratio::new(1, 1),
            pa: Ratio::new(0, 1),
            g: Ratio::new(1, 1),
            l: Ratio::new(1, 1),
            reverb: None,
            attack: Ratio::new(1, 1),
            decay: Ratio::new(1, 1),
            asr: ASR::Long,
            portamento: Ratio::new(1, 1),
            osc_type: OscType::None,
            names: NameSet::new(),
            filters: vec![],
            bodies: vec![],
            groups: Groups::default(),
            lag: Rational64::new(0, 1),
            from: Rational64::new(0, 1),
            backwards: false,
            distortions: vec![],
            effects: vec![],
            modulations: vec![],
            xa: Ratio::new(0, 1),
            xm: Ratio::new(1, 1),
            ya: Ratio::new(0, 1),
            ym: Ratio::new(1, 1),
            za: Ratio::new(0, 1),
            zm: Ratio::new(1, 1),
            ry: Ratio::new(0, 1),
            binaural: false,
            placed: false,
            is_out: false,
            ext: Ext::default(),
            phase: None,
        }
    }
}

pub trait Normalize {
    fn apply_to_normal_form(
        &self,
        normal_form: &mut NormalForm,
        defs: &mut Defs,
    ) -> Result<(), Error>;
}

pub trait GetLengthRatio {
    fn get_length_ratio(
        &self,
        normal_form: &NormalForm,
        defs: &mut Defs,
    ) -> Result<Rational64, Error>;
}

pub trait Substitute {
    fn substitute(&self, normal_form: &mut NormalForm, defs: &mut Defs) -> Result<Term, Error>;
}

impl GetLengthRatio for NormalForm {
    fn get_length_ratio(
        &self,
        _normal_form: &NormalForm,
        _defs: &mut Defs,
    ) -> Result<Rational64, Error> {
        Ok(self.length_ratio)
    }
}

impl Substitute for NormalForm {
    fn substitute(
        &self,
        _normal_form: &mut NormalForm,
        _defs: &mut Defs,
    ) -> Result<Term, Error> {
        Ok(Term::Nf(self.clone()))
    }
}

pub fn union_names(b_tree_set: NameSet, left: &NameSet) -> NameSet {
    let mut result = b_tree_set;
    for val in left.to_vec() {
        result.insert(val.clone());
    }

    result
}

impl Mul<NormalForm> for NormalForm {
    type Output = NormalForm;

    fn mul(self, other: NormalForm) -> NormalForm {
        let mut nf_result = vec![];
        let mut max_lr = Rational64::new(0, 1);
        for other_seq in self.operations.iter() {
            for self_seq in other.operations.iter() {
                for other_point_op in other_seq.iter() {
                    let mut seq_result: Vec<PointOp> = vec![];
                    let mut seq_lr = Rational64::new(0, 1);
                    for self_point_op in self_seq.iter() {
                        seq_lr += self_point_op.l * other_point_op.l;
                        seq_result.push(other_point_op * self_point_op);
                    }

                    if seq_lr > max_lr {
                        max_lr = seq_lr
                    }

                    nf_result.push(seq_result);
                }
            }
        }

        NormalForm {
            operations: nf_result,
            length_ratio: max_lr,
            // Preserve `start_at` from `self` (the LHS, which by
            // convention represents the running NF being modified).
            // If both LHS and RHS carry a marker the LHS wins —
            // matches "last-Start-wins" semantics: the LHS is the
            // already-normalized running NF, so any Start it carries
            // came from an op that's downstream of any Start inside
            // the RHS (which would have been swallowed by composition).
            start_at: self.start_at,
        }
    }
}

impl MulAssign<&NormalForm> for NormalForm {
    fn mul_assign(&mut self, other: &NormalForm) {
        let mut nf_result = vec![];
        let mut max_lr = Rational64::new(0, 1);
        for other_seq in self.operations.iter() {
            for self_seq in other.operations.iter() {
                for other_point_op in other_seq.iter() {
                    let mut seq_result: Vec<PointOp> = vec![];
                    let mut seq_lr = Rational64::new(0, 1);
                    for self_point_op in self_seq.iter() {
                        seq_lr += self_point_op.l * other_point_op.l;
                        seq_result.push(other_point_op * self_point_op);
                    }

                    if seq_lr > max_lr {
                        max_lr = seq_lr
                    }

                    nf_result.push(seq_result);
                }
            }
        }

        *self = NormalForm {
            operations: nf_result,
            length_ratio: max_lr,
            // Same as `Mul`: keep `self`'s start_at (which was the
            // LHS before *= was called). See the Mul impl comment.
            start_at: self.start_at,
        }
    }
}

impl Normalize for NormalForm {
    fn apply_to_normal_form(
        &self,
        input: &mut NormalForm,
        _defs: &mut Defs,
    ) -> Result<(), Error> {
        // A one-point NF is a TRANSFORM (`d = { Gm 1/2 }`, a filter, an
        // effect patch), not material. Apply it to every point in place so
        // the running NF keeps its shape. The general product below turns
        // each op of the input into its own voice — right for stacking
        // material, wrong for a transform: `Seq [...] | d` would play the
        // sequence as a chord. Same-file defs already dodge this by staying
        // `Term::Op` (see `process_op_table`); imported defs arrive as `Nf`
        // and need the same meaning. For a one-point input the two paths
        // agree exactly.
        if let [voice] = self.operations.as_slice() {
            if let [point] = voice.as_slice() {
                input.fmap_mut(|op| *op = &*op * point);
                input.length_ratio *= point.l;
                return Ok(());
            }
        }
        *input *= self;
        Ok(())
    }
}

#[allow(clippy::suspicious_arithmetic_impl)]
impl Mul<PointOp> for PointOp {
    type Output = PointOp;

    fn mul(self, other: PointOp) -> PointOp {
        let names = union_names(self.names.clone(), &other.names);
        // Borrow both BEFORE the literal moves fields out of them.
        let modulations = compose_terms(&self, &other);
        PointOp {
            fm: self.fm * other.fm,
            fa: self.fa + other.fa,
            pm: self.pm * other.pm,
            pa: self.pa + other.pa,
            g: self.g * other.g,
            l: self.l * other.l,
            reverb: if other.reverb.is_none() {
                self.reverb
            } else {
                other.reverb
            },
            osc_type: if other.osc_type.is_none() {
                self.osc_type
            } else {
                other.osc_type
            },
            attack: self.attack * other.attack,
            decay: self.decay * other.decay,
            asr: other.asr,
            portamento: self.portamento * other.portamento,
            names,
            filters: self
                .filters
                .iter()
                .chain(&other.filters)
                .map(|f| f.to_owned())
                .collect(),
            bodies: self
                .bodies
                .iter()
                .chain(&other.bodies)
                .cloned()
                .collect(),
            groups: self.groups.clone().union(&other.groups),
            lag: self.lag + other.lag,
            from: self.from + other.from,
            backwards: self.backwards != other.backwards,
            distortions: self
                .distortions
                .iter()
                .chain(&other.distortions)
                .copied()
                .collect(),
            effects: self
                .effects
                .iter()
                .chain(&other.effects)
                .cloned()
                .collect(),
            modulations: modulations,
            xa: self.xa + other.xa,
            xm: self.xm * other.xm,
            ya: self.ya + other.ya,
            ym: self.ym * other.ym,
            za: self.za + other.za,
            zm: self.zm * other.zm,
            ry: self.ry + other.ry,
            binaural: self.binaural || other.binaural,
            placed: self.placed || other.placed,
            is_out: other.is_out,
            ext: self.ext.compose(&other.ext),
            phase: other.phase.or(self.phase),
        }
    }
}

#[allow(clippy::suspicious_arithmetic_impl)]
impl<'a> Mul<&'a PointOp> for &PointOp {
    type Output = PointOp;

    fn mul(self, other: &'a PointOp) -> PointOp {
        let names = union_names(self.names.clone(), &other.names);
        // Borrow both BEFORE the literal moves fields out of them.
        let modulations = compose_terms(&self, &other);
        PointOp {
            fm: self.fm * other.fm,
            fa: self.fa + other.fa,
            pm: self.pm * other.pm,
            pa: self.pa + other.pa,
            g: self.g * other.g,
            l: self.l * other.l,
            reverb: if other.reverb.is_none() {
                self.reverb
            } else {
                other.reverb
            },
            osc_type: if other.osc_type.is_none() {
                self.osc_type.clone()
            } else {
                other.osc_type.clone()
            },
            attack: self.attack * other.attack,
            decay: self.decay * other.decay,
            asr: other.asr,
            portamento: self.portamento * other.portamento,
            names,
            filters: self
                .filters
                .iter()
                .chain(&other.filters)
                .map(|f| f.to_owned())
                .collect(),
            bodies: self
                .bodies
                .iter()
                .chain(&other.bodies)
                .cloned()
                .collect(),
            groups: self.groups.clone().union(&other.groups),
            lag: self.lag + other.lag,
            from: self.from + other.from,
            backwards: self.backwards != other.backwards,
            distortions: self
                .distortions
                .iter()
                .chain(&other.distortions)
                .copied()
                .collect(),
            effects: self
                .effects
                .iter()
                .chain(&other.effects)
                .cloned()
                .collect(),
            modulations: modulations,
            xa: self.xa + other.xa,
            xm: self.xm * other.xm,
            ya: self.ya + other.ya,
            ym: self.ym * other.ym,
            za: self.za + other.za,
            zm: self.zm * other.zm,
            ry: self.ry + other.ry,
            binaural: self.binaural || other.binaural,
            placed: self.placed || other.placed,
            is_out: other.is_out,
            ext: self.ext.compose(&other.ext),
            phase: other.phase.or(self.phase),
        }
    }
}

#[allow(clippy::suspicious_op_assign_impl)]
impl MulAssign for PointOp {
    fn mul_assign(&mut self, other: PointOp) {
        let names = union_names(self.names.clone(), &other.names);
        // Borrow both BEFORE the literal moves fields out of them.
        let modulations = compose_terms(self, &other);
        *self = PointOp {
            fm: self.fm * other.fm,
            fa: self.fa + other.fa,
            pm: self.pm * other.pm,
            pa: self.pa + other.pa,
            g: self.g * other.g,
            l: self.l * other.l,
            reverb: if other.reverb.is_none() {
                self.reverb
            } else {
                other.reverb
            },
            osc_type: if other.osc_type == OscType::None {
                self.osc_type.clone()
            } else {
                other.osc_type
            },
            attack: self.attack * other.attack,
            decay: self.decay * other.decay,
            asr: other.asr,
            portamento: self.portamento * other.portamento,
            names,
            filters: self
                .filters
                .iter()
                .chain(&other.filters)
                .map(|f| f.to_owned())
                .collect(),
            bodies: self
                .bodies
                .iter()
                .chain(&other.bodies)
                .cloned()
                .collect(),
            groups: self.groups.clone().union(&other.groups),
            lag: self.lag + other.lag,
            from: self.from + other.from,
            backwards: self.backwards != other.backwards,
            distortions: self
                .distortions
                .iter()
                .chain(&other.distortions)
                .copied()
                .collect(),
            effects: self
                .effects
                .iter()
                .chain(&other.effects)
                .cloned()
                .collect(),
            modulations: modulations,
            xa: self.xa + other.xa,
            xm: self.xm * other.xm,
            ya: self.ya + other.ya,
            ym: self.ym * other.ym,
            za: self.za + other.za,
            zm: self.zm * other.zm,
            ry: self.ry + other.ry,
            binaural: self.binaural || other.binaural,
            placed: self.placed || other.placed,
            is_out: other.is_out,
            ext: self.ext.compose(&other.ext),
            phase: other.phase.or(self.phase),
        }
    }
}

impl PointOp {
    pub fn is_silent(&self) -> bool {
        let zero = Rational64::new(0, 1);
        self.fm == zero && self.fa < Rational64::new(20, 1) || self.g == zero
    }

    /// Whether any wave rides this point's gain.
    pub fn has_gain_terms(&self) -> bool {
        self.modulations
            .iter()
            .any(|t| t.target == crate::effects::ModTarget::Gm && *t.depth.numer() != 0)
    }

    /// A rest: silent, and with no wave on its gain. `Gm Lfo { base: 0, … }`
    /// is silent by its written gain and NOT a rest — the wave is its gain.
    pub fn is_rest(&self) -> bool {
        self.is_silent() && !self.has_gain_terms()
    }

    pub fn silence(&mut self) {
        self.fm = Rational64::from_integer(0);
        self.fa = Rational64::from_integer(0);
        self.g = Rational64::from_integer(0);
    }

    pub fn mod_by(&mut self, other: PointOp, l: Rational64) {
        let names = union_names(self.names.clone(), &other.names);
        // Borrow both BEFORE the literal moves fields out of them.
        let modulations = compose_terms(self, &other);
        *self = PointOp {
            fm: self.fm * other.fm,
            fa: self.fa + other.fa,
            pm: self.pm * other.pm,
            pa: self.pa + other.pa,
            g: self.g * other.g,
            l,
            reverb: if other.reverb.is_none() {
                self.reverb
            } else {
                other.reverb
            },
            osc_type: if other.osc_type.is_none() {
                self.osc_type.clone()
            } else {
                other.osc_type
            },
            attack: self.attack * other.attack,
            decay: self.decay * other.decay,
            asr: other.asr,
            portamento: self.portamento * other.portamento,
            names,
            filters: self
                .filters
                .iter()
                .chain(&other.filters)
                .map(|f| f.to_owned())
                .collect(),
            bodies: self
                .bodies
                .iter()
                .chain(&other.bodies)
                .cloned()
                .collect(),
            groups: self.groups.clone().union(&other.groups),
            lag: self.lag + other.lag,
            from: self.from + other.from,
            backwards: self.backwards != other.backwards,
            distortions: self
                .distortions
                .iter()
                .chain(&other.distortions)
                .copied()
                .collect(),
            effects: self
                .effects
                .iter()
                .chain(&other.effects)
                .cloned()
                .collect(),
            modulations: modulations,
            xa: self.xa + other.xa,
            xm: self.xm * other.xm,
            ya: self.ya + other.ya,
            ym: self.ym * other.ym,
            za: self.za + other.za,
            zm: self.zm * other.zm,
            ry: self.ry + other.ry,
            binaural: self.binaural || other.binaural,
            placed: self.placed || other.placed,
            is_out: other.is_out,
            ext: self.ext.compose(&other.ext),
            phase: other.phase.or(self.phase),
        }
    }

    pub fn init() -> PointOp {
        PointOp {
            fm: Ratio::new(1, 1),
            fa: Ratio::new(0, 1),
            pm: Ratio::new(1, 1),
            pa: Ratio::new(0, 1),
            g: Ratio::new(1, 1),
            l: Ratio::new(1, 1),
            ..Default::default()
        }
    }
    pub fn init_silent() -> PointOp {
        PointOp {
            fm: Ratio::new(0, 1),
            fa: Ratio::new(0, 1),
            pm: Ratio::new(1, 1),
            pa: Ratio::new(0, 1),
            g: Ratio::new(0, 1),
            l: Ratio::new(1, 1),
            ..Default::default()
        }
    }

    /// Get transformed color IDs by applying color grading to each color
    /// and inserting the result back into the ColorMap.
    /// This ensures same color + same grading = same ID (deduplication).
    ///
    /// Returns `Cow::Borrowed(&self.colors)` when color grading is identity (the
    /// overwhelmingly common case — including any composition that doesn't use
    /// `ColorGrading`), so we avoid a fresh `Vec<u64>` allocation per PointOp.
    pub fn get_transformed_colors<'a>(&'a self, color_map: &mut ColorMap) -> std::borrow::Cow<'a, [u64]> {
        use crate::color::{apply_color_grading, ColorValue};

        if self.ext.visual.color_grading.is_identity() {
            return std::borrow::Cow::Borrowed(&self.ext.visual.colors);
        }

        let transformed: Vec<u64> = self.ext.visual.colors
            .iter()
            .map(|color_id| {
                // Look up the original color
                let color_value = color_map.get_by_hash(color_id.to_string());

                if let Some(cv) = color_value {
                    // Extract a Color from the ColorValue
                    let color = cv.extract_color();

                    // Apply color grading transformations
                    let transformed = apply_color_grading(&color, &self.ext.visual.color_grading);

                    // Insert back into ColorMap as a ColorSet with single element
                    // This will reuse existing ID if same transformed color exists
                    // Preserve gradient from original ColorValue if it was a ColorSet
                    let gradient = match color_value {
                        Some(ColorValue::ColorSet { gradient, .. }) => *gradient,
                        _ => None,
                    };
                    color_map.insert(ColorValue::ColorSet {
                        colors: vec![transformed],
                        gradient,
                    })
                } else {
                    // If color not found, return original ID
                    *color_id
                }
            })
            .collect();
        std::borrow::Cow::Owned(transformed)
    }

    //        pub fn to_op(&self) -> Op {
    //            let osc_op = match self.osc_type {
    //                OscType::Sine => Op::Sine,
    //                OscType::Square => Op::Square,
    //                OscType::Noise => Op::Noise,
    //            };
    //            Op::Compose {
    //                operations: vec![
    //                    osc_op,
    //                    Op::TransposeM { m: self.fm },
    //                    Op::TransposeA { a: self.fa },
    //                    Op::PanM { m: self.pm },
    //                    Op::PanA { a: self.pa },
    //                    Op::Gain { m: self.g },
    //                    Op::Length { m: self.l },
    //                ],
    //            }
    //        }
}

impl NormalForm {
    /// Creates a NormalForm with a single PointOp in the operations
    /// and sets the appropriate length_ratio.
    pub fn init() -> NormalForm {
        NormalForm {
            operations: vec![vec![PointOp::init()]],
            length_ratio: Ratio::new(1, 1),
            start_at: None,
        }
    }

    /// Creates a NormalForm with empty operations
    /// and set the length_ratio to zero.
    pub fn init_empty() -> NormalForm {
        NormalForm {
            operations: vec![],
            length_ratio: Ratio::new(0, 1),
            start_at: None,
        }
    }

    /// Applys function 'f' to every PointOp in the NormalForm
    pub fn fmap_mut(&mut self, f: impl Fn(&mut PointOp)) {
        for voice in self.operations.iter_mut() {
            for point_op in voice {
                f(point_op)
            }
        }
    }

    /// Applys function 'f' to every PointOp in the NormalForm
    /// with an impl FnMut allows a mutable function to be passed in.
    pub fn fmap_with_state(&self, mut f: impl FnMut(&PointOp)) {
        for voice in self.operations.iter() {
            for point_op in voice {
                f(point_op)
            }
        }
    }

    /// Given a name, solos that name by calling op.silence() on every op
    /// that doesn't have that name in their NameSet.
    pub fn solo_ops_by_name(&mut self, name: &str) {
        self.fmap_mut(|op: &mut PointOp| {
            if !op.names.contains(name) {
                op.silence();
            };
        })
    }

    /// Returns all the names that exist in the NormalForm
    pub fn names(&self) -> HashSet<String> {
        let mut result = HashSet::new();
        self.fmap_with_state(|op| {
            for name in op.names.to_vec() {
                result.insert(name.clone());
            }
        });

        result
    }

    pub fn partition(&self, name: String) -> (NormalForm, NormalForm) {
        let silence = PointOp::init_silent();
        let mut named = NormalForm::init_empty();
        let mut rest = NormalForm::init_empty();

        for seq in self.operations.iter() {
            let elem_with_name = seq.iter().find(|&p_op| p_op.names.contains(&name));

            let mut named_seq = vec![];
            let mut rest_seq = vec![];
            match elem_with_name {
                Some(_) => {
                    for p_op in seq {
                        let mut name_op: PointOp;
                        let mut rest_op: PointOp;
                        if p_op.names.contains(&name) {
                            name_op = p_op.clone();
                            rest_op = p_op.clone() * silence.clone();
                            rest_op.fa = Rational64::new(0, 1);
                            rest_op.pa = Rational64::new(0, 1);
                        } else {
                            name_op = p_op.clone() * silence.clone();
                            name_op.fa = Rational64::new(0, 1);
                            name_op.pa = Rational64::new(0, 1);
                            rest_op = p_op.clone();
                        }

                        named_seq.push(name_op);
                        rest_seq.push(rest_op);
                    }

                    named.operations.push(named_seq);
                    rest.operations.push(rest_seq);
                }
                None => {
                    rest_seq = seq.clone();
                    rest.operations.push(rest_seq);
                }
            }
        }

        named.length_ratio = self.length_ratio;
        rest.length_ratio = self.length_ratio;

        (named, rest)
    }
}

#[cfg(test)]
mod normalize_tests;
