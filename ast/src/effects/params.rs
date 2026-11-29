use crate::effect_block::effect_block;
use crate::modulation::*;
use crate::placement::Placement;
use crate::rand_ctx::RandCtx;
use crate::value::*;
use num_rational::Rational64;
use serde::{Deserialize, Serialize};

effect_block!(DelayParams, "Delay", DELAY_KEYS, [time, feedback, mix, damp, cross, drive, shape]);
effect_block!(ReverbParams, "Reverb", REVERB_KEYS, [size, damp, mix, decay, predelay, low, high, width, freeze, shimmer]);
effect_block!(RoomParams, "Room", ROOM_KEYS, [size, damp]);
effect_block!(FilterParams, "Filter", FILTER_KEYS, [cutoff, res, drive, mode, gain, shape]);
effect_block!(DriveParams, "Drive", DRIVE_KEYS, [gain, out, shape]);
effect_block!(RingParams, "Ring", RING_KEYS, [fm, depth]);
effect_block!(CombParams, "Comb", COMB_KEYS, [fm, feedback, damp, mix, drive, shape]);
effect_block!(ResonatorParams, "Resonator", RESONATOR_KEYS, [fm, modes, decay, bright, spread, mix, drive, shape, ratios, strike]);
effect_block!(CrushParams, "Crush", CRUSH_KEYS, [bits, rate, mix]);
effect_block!(GrainParams, "Grain", GRAIN_KEYS, [size, density, pitch, spray, freeze, mix, scan, attack, sync]);
effect_block!(LimitParams, "Limit", LIMIT_KEYS, [gain, ceiling, release, lookahead]);
effect_block!(LoopParams, "Loop", LOOP_KEYS, [time, fm, gain, damp, drive, shape, mix]);
effect_block!(Placement, "At", AT_KEYS, [x, y, z]);

impl ResolveLater for PluginParams {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        let mut out = self.clone();
        if let Some(p) = &self.key { out.key = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.bend { out.bend = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.level { out.level = Some(p.resolve(env, ctx, visit)?); }
        for (i, (_, p)) in self.params.iter().enumerate() {
            out.params[i].1 = p.resolve(env, ctx, visit)?;
        }
        Ok(out)
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.key, &self.bend, &self.level].iter().any(|p| p.as_ref().is_some_and(|p| p.steps_by_visit(env)))
            || self.params.iter().any(|(_, p)| p.steps_by_visit(env))
    }
}

/// A name that lives as long as the program: a plugin's parameter keys are
/// only known when the piece is read, and a knob's site holds a `&'static str`.
pub fn intern(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<std::collections::BTreeSet<&'static str>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    match names.get(name) {
        Some(known) => known,
        None => {
            let kept: &'static str = Box::leak(name.to_string().into_boxed_str());
            names.insert(kept);
            kept
        }
    }
}
impl ResolveLater for VoiceBody {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        Ok(VoiceBody {
            fm: self.fm.resolve(env, ctx, visit)?,
            modes: self.modes.resolve(env, ctx, visit)?,
            decay: self.decay.resolve(env, ctx, visit)?,
            bright: self.bright.resolve(env, ctx, visit)?,
            spread: self.spread.resolve(env, ctx, visit)?,
            mix: self.mix.resolve(env, ctx, visit)?,
            drive: self.drive.resolve(env, ctx, visit)?,
            shape: self.shape,
            ratios: self.ratios,
            strike: self.strike.resolve(env, ctx, visit)?,
        })
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.fm, &self.modes, &self.decay, &self.bright, &self.spread, &self.mix, &self.drive, &self.strike].iter().any(|p| p.steps_by_visit(env))
    }
}

impl ResolveLater for VoiceFilter {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        Ok(VoiceFilter { mode: self.mode, cutoff: self.cutoff.resolve(env, ctx, visit)?, q: self.q.resolve(env, ctx, visit)?, gain: self.gain.resolve(env, ctx, visit)? })
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.cutoff, &self.q, &self.gain].iter().any(|p| p.steps_by_visit(env))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum FilterMode {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
    /// A notch at the cutoff, `q` its width.
    Notch,
    /// A bell at the cutoff: `gain` up or down, `q` its width.
    Peak,
    /// Everything below the cutoff by `gain`.
    Lowshelf,
    /// Everything above the cutoff by `gain`.
    Highshelf,
    /// The transistor ladder: four one-poles with a saturator at every
    /// stage and the output fed back. Bus only; lowpass only.
    Ladder,
}

impl FilterMode {
    pub fn name(&self) -> &'static str {
        match self {
            FilterMode::Lowpass => "Lowpass",
            FilterMode::Bandpass => "Bandpass",
            FilterMode::Highpass => "Highpass",
            FilterMode::Notch => "Notch",
            FilterMode::Peak => "Peak",
            FilterMode::Lowshelf => "Lowshelf",
            FilterMode::Highshelf => "Highshelf",
            FilterMode::Ladder => "Ladder",
        }
    }

    pub fn from_name(w: &str) -> Option<Self> {
        Some(match w {
            "Lowpass" => FilterMode::Lowpass,
            "Bandpass" => FilterMode::Bandpass,
            "Highpass" => FilterMode::Highpass,
            "Notch" => FilterMode::Notch,
            "Peak" => FilterMode::Peak,
            "Lowshelf" => FilterMode::Lowshelf,
            "Highshelf" => FilterMode::Highshelf,
            "Ladder" => FilterMode::Ladder,
            _ => return None,
        })
    }

    pub const NAMES: &'static [&'static str] = &["Lowpass", "Bandpass", "Highpass", "Notch", "Peak", "Lowshelf", "Highshelf", "Ladder"];
}

/// Where a body's modes sit: `Free` is `k^spread`; the rest are measured
/// tables, stretched by `spread`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum ModeSet {
    #[default]
    Free,
    Bar,
    Marimba,
    Bell,
    Drum,
}

impl ModeSet {
    pub const NAMES: &'static [&'static str] = &["Free", "Bar", "Marimba", "Bell", "Drum"];
    pub fn name(&self) -> &'static str {
        match self {
            ModeSet::Free => "Free",
            ModeSet::Bar => "Bar",
            ModeSet::Marimba => "Marimba",
            ModeSet::Bell => "Bell",
            ModeSet::Drum => "Drum",
        }
    }
    pub fn from_name(w: &str) -> Option<Self> {
        Some(match w {
            "Free" => ModeSet::Free,
            "Bar" => ModeSet::Bar,
            "Marimba" => ModeSet::Marimba,
            "Bell" => ModeSet::Bell,
            "Drum" => ModeSet::Drum,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum DriveShape {
    #[default]
    Tanh,
    Fold,
    Clip,
}

/// A filter inside the voice: `Lowpass { cutoff: 30, q: 1 }`. A processor in
/// the fixed order oscillator → distortion → filters → placement. `cutoff` is
/// a ratio of the point's `f`, `q` is the resonance; both take an `Lfo`, and
/// as the point's own parameters they take every shape and either clock.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct VoiceFilter {
    pub mode: FilterMode,
    pub cutoff: ModParam,
    pub q: ModParam,
    /// `Peak` and the shelves: an amplitude ratio, 2 is +6 dB. 1 elsewhere.
    #[serde(default = "unit_gain")]
    pub gain: ModParam,
}

fn unit_gain() -> ModParam {
    ModParam::constant(Rational64::new(1, 1))
}

// A filter without a written gain hashes as it did before `gain` existed.
impl std::hash::Hash for VoiceFilter {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.mode.hash(state);
        self.cutoff.hash(state);
        self.q.hash(state);
        if self.gain != unit_gain() {
            self.gain.hash(state);
        }
    }
}

pub const VOICE_FILTER_KEYS: &[&str] = &["cutoff", "q", "gain"];

/// A body inside the voice: `Body { modes: 12, decay: 3/2, spread: 3/2 }`.
/// A modal bank the note strikes, whose modes sit at the NOTE's frequency
/// times `fm` and follow it as it glides; when the note changes the old
/// bank keeps ringing while a fresh one takes the new pitch. Every key is
/// filled at parse, so the struct is always whole.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct VoiceBody {
    /// The first mode as a ratio of the note's frequency.
    pub fm: ModParam,
    pub modes: ModParam,
    /// 60 dB time of the first mode, in `l` units.
    pub decay: ModParam,
    pub bright: ModParam,
    pub spread: ModParam,
    pub mix: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    /// Where the modes sit; `spread` stretches a table.
    #[serde(default)]
    pub ratios: ModeSet,
    /// Where the note strikes it, 0..1 along the thing; 0 weights nothing.
    #[serde(default = "zero_param")]
    pub strike: ModParam,
}

fn zero_param() -> ModParam {
    ModParam::constant(r(0, 1))
}

impl Default for VoiceBody {
    /// `fm 1, modes 12, decay 1, bright 3/4, spread 1, mix 1/2, drive 1, Tanh`.
    fn default() -> Self {
        VoiceBody {
            fm: ModParam::constant(r(1, 1)),
            modes: ModParam::constant(r(12, 1)),
            decay: ModParam::constant(r(1, 1)),
            bright: ModParam::constant(r(3, 4)),
            spread: ModParam::constant(r(1, 1)),
            mix: ModParam::constant(r(1, 2)),
            drive: ModParam::constant(r(1, 1)),
            shape: DriveShape::Tanh,
            ratios: ModeSet::Free,
            strike: zero_param(),
        }
    }
}

pub const VOICE_BODY_KEYS: &[&str] = &["fm", "modes", "decay", "bright", "spread", "mix", "drive", "shape", "ratios", "strike"];

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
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
    /// A `tanh` in the feedback path; 0 (unwritten) bypasses it. Driven,
    /// `feedback` may pass 1.
    #[serde(default)]
    pub drive: Option<ModParam>,
    /// What the drive saturates with.
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for DelayParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.time.hash(state);
        self.feedback.hash(state);
        self.mix.hash(state);
        self.damp.hash(state);
        self.cross.hash(state);
        if self.drive.is_some() {
            self.drive.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct ReverbParams {
    /// The room 0..1: where the walls are.
    pub size: Option<ModParam>,
    /// Tail darkening 0..1.
    pub damp: Option<ModParam>,
    /// Wet/dry 0..1.
    pub mix: Option<ModParam>,
    /// Tail feedback 0..1, 1 forever. Unwritten, it follows `size`.
    #[serde(default)]
    pub decay: Option<ModParam>,
    /// Predelay in `l`. Unwritten, it follows `size`.
    #[serde(default)]
    pub predelay: Option<ModParam>,
    /// Cut the lows out of the tail, 0..1.
    #[serde(default)]
    pub low: Option<ModParam>,
    /// Dull the tail, 0..1, beyond `damp`.
    #[serde(default)]
    pub high: Option<ModParam>,
    /// Stereo width of the tail, 0 mono .. 1 as the plate makes it.
    #[serde(default)]
    pub width: Option<ModParam>,
    /// Above 1/2 the tank holds what it has.
    #[serde(default)]
    pub freeze: Option<ModParam>,
    /// Octave-up feedback into the tank, 0..1.
    #[serde(default)]
    pub shimmer: Option<ModParam>,
}

// The three original keys hash as they always did; the rest only when written.
impl std::hash::Hash for ReverbParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.size.hash(state);
        self.damp.hash(state);
        self.mix.hash(state);
        for k in [&self.decay, &self.predelay, &self.low, &self.high, &self.width, &self.freeze, &self.shimmer] {
            if k.is_some() {
                k.hash(state);
            }
        }
    }
}

/// `Filter { cutoff: 4 ~ Lfo { … }, res: 3/4, drive: 2, mode: Lowpass }`
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct FilterParams {
    /// Cutoff as a ratio of `f`, like `Lowpass`.
    pub cutoff: Option<ModParam>,
    /// Resonance 0..1; past 1 it rings on its own.
    pub res: Option<ModParam>,
    /// Input drive; 0 bypasses the saturator.
    pub drive: Option<ModParam>,
    pub mode: Option<FilterMode>,
    /// `Peak` and the shelves: an amplitude ratio.
    #[serde(default)]
    pub gain: Option<ModParam>,
    /// What `drive` saturates with.
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for FilterParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.cutoff.hash(state);
        self.res.hash(state);
        self.drive.hash(state);
        self.mode.hash(state);
        if self.gain.is_some() {
            self.gain.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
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

/// `Comb { fm: 1, feedback: 19/20, damp: 1/2, mix: 1/2, drive: 1 }` — a
/// resonator tuned to `fm × f`. Driven, `feedback` may pass 1 and the
/// string sustains.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CombParams {
    pub fm: Option<ModParam>,
    pub feedback: Option<ModParam>,
    pub damp: Option<ModParam>,
    pub mix: Option<ModParam>,
    #[serde(default)]
    pub drive: Option<ModParam>,
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for CombParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.fm.hash(state);
        self.feedback.hash(state);
        self.damp.hash(state);
        self.mix.hash(state);
        if self.drive.is_some() {
            self.drive.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
}

/// `Crush { bits: 6, rate: 8, mix: 1 }` — `rate` is a sample-hold rate as a ratio of `f`; 0 is off.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CrushParams {
    pub bits: Option<ModParam>,
    pub rate: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// Grains: short pieces of a sound, each a note.
///
/// `thing | Grain [ pattern ] { … }` is the grains of whatever is to its
/// left. When that is a recording, `Sample("take.wav") { from: 76, to: 79 }
/// | Grain [ … ]`, each note is a cloud of grains cut from that stretch of
/// it, for as long as the note lasts: tuned by the note's frequency (`Fm 1`
/// is the recording as it is) and following the note as it slides, bends,
/// swells and fades. When it is anything else, the grains are cut from the
/// last four seconds of it.
///
/// The pattern is the grains, written as notes and played round and round:
/// see [`GrainStep`]. With none, there is one plain grain. Everything about
/// a grain is said there, and what is left to chance is said there too, as
/// it is anywhere: `Fm Rr 0.98..1.02`, `From Rr 0..1/4`, `Pa Rr -1..1`,
/// `Choose [AsIs, Reverse]`, `Lm Rr 1/2..3/2`. It is drawn again each time the
/// pattern comes round.
///
/// A grain reads its pitch, level and side, and where its slice starts, as
/// it starts: a knob on one of those is turned live, and an `Lfo` on one
/// moves the cloud over time (`Fm (1 + off * spread)`, `Pa Lfo { … }`,
/// `Slice (place)..(place + 1)`). Its length is written out when the piece
/// loads, so a knob there reloads it.
///
/// The keys are what is left, which is the cloud's and not a grain's:
///
/// - `density`: how many times as fast the pattern is played (1; with no
///   pattern, 8 grains to an `l`).
/// - `sync: 1`: the pattern comes round once in each cycle of the note, in
///   place of `density`. The pitch is then how often the grains come, and
///   they are not retuned by the note.
/// - `size`: how long a grain is, in steps (2), so a grain overlaps the
///   next by the same share whatever the tempo.
/// - `attack`: where in a grain it is loudest. 1/2 swells and fades
///   evenly; near 0 is struck.
/// - `scan`, of a recording: how fast the cloud moves on through the
///   stretch (1 its own speed; 0 holds still), coming round at its end.
///
/// The recording's `formant: 1` re-pitches the stretch for each note with
/// its formants kept, so a cello an octave up is still a cello.
///
/// How loud, and beside what, is said as for any sound: `Gm`, and `Overlay
/// [AsIs, Grain [ … ] | Gm 1/2]`.
///
/// The plain `Grain { size, density, pitch, spray, freeze, mix }`, with no
/// recording and no pattern, is the older stage on the bus: `size` and
/// `spray` in `l`, `pitch` a rate, `freeze` holding the buffer, `mix` wet
/// against dry.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct GrainParams {
    pub size: Option<ModParam>,
    pub density: Option<ModParam>,
    pub pitch: Option<ModParam>,
    pub spray: Option<ModParam>,
    pub freeze: Option<ModParam>,
    pub mix: Option<ModParam>,
    #[serde(default)]
    pub scan: Option<ModParam>,
    #[serde(default)]
    pub attack: Option<ModParam>,
    #[serde(default)]
    pub sync: Option<ModParam>,
    /// The recording the grains are cut from, the stretch of it and
    /// whether its formants are kept: taken from the `Sample` to the left.
    /// Not keys.
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub from: Option<ModParam>,
    #[serde(default)]
    pub to: Option<ModParam>,
    #[serde(default)]
    pub formant: Option<ModParam>,
    /// The grains as written in the square brackets, normalized: a line of
    /// grains for each voice of the pattern, and all of that once for each
    /// time the pattern comes round, since what it draws at random it
    /// draws again each time. Empty when none was written.
    #[serde(default)]
    pub rounds: Vec<Vec<Vec<GrainStep>>>,
    /// The share of its note this cloud is, when the note was cut into
    /// pieces (`ModBy` cuts a note at each of its steps): from 0 to 1. A
    /// piece goes on from where the note had got to, so the pieces are one
    /// pass. Not written in a piece.
    #[serde(default)]
    pub part: Option<(Rational64, Rational64)>,
}

/// One grain of a written pattern: `Grain [Seq [Fm 1, Fm 3/2 | Lm 2]]`. The
/// pattern is played round and round for as long as the note lasts, a
/// grain starting at each of its notes. `l` is how long until the next one
/// (`Lm 2` waits twice as long, and the grain is twice as long); `fm` tunes
/// the grain, `g` is its level, `pan` its side. `at` is how many seconds
/// into its recording's stretch the grain is cut, when the note is a slice
/// of a recording. A silent note in the pattern is a rest.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct GrainStep {
    pub l: Rational64,
    pub fm: Rational64,
    pub g: Rational64,
    pub pan: Rational64,
    #[serde(default)]
    pub at: Rational64,
    /// For a grain of what passes through: how far back it is cut, in
    /// lengths (`Lag`).
    #[serde(default)]
    pub ago: Rational64,
    /// Played backwards (`Reverse`).
    #[serde(default)]
    pub back: bool,
    /// What of `fm`, `g` and `pan` is still moving when the grain starts:
    /// a knob or a wave in the pattern, read then and not written out.
    #[serde(default)]
    pub moves: Vec<Term>,
    /// The same for `at`, in seconds.
    #[serde(default)]
    pub at_moves: Vec<Term>,
    /// The grain is as long as its note: a slice with no end.
    #[serde(default)]
    pub on: bool,
}

/// `Resonator { fm: 1, modes: 12, decay: 1, bright: 3/4, spread: 1, mix: 1/2 }`
/// — a modal resonator: `modes` two-pole resonators at `fm × f × k^spread`,
/// the first falling 60 dB in `decay` (in `l` units), each `bright` as loud
/// as the one below it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct ResonatorParams {
    pub fm: Option<ModParam>,
    pub modes: Option<ModParam>,
    pub decay: Option<ModParam>,
    pub bright: Option<ModParam>,
    pub spread: Option<ModParam>,
    pub mix: Option<ModParam>,
    pub drive: Option<ModParam>,
    pub shape: Option<DriveShape>,
    pub ratios: Option<ModeSet>,
    pub strike: Option<ModParam>,
}

/// `Loop [Filter { … }, Drive { … }] { fm: 1, gain: 1, damp: 1/3 }` — a loop
/// around a chain, run a sample at a time. `time` in `l` units or `fm` a
/// pitch (one period; wins). `chain` holds the stages inside, already
/// normalized.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct LoopParams {
    pub chain: Vec<EffectDef>,
    pub time: Option<ModParam>,
    pub fm: Option<ModParam>,
    pub gain: Option<ModParam>,
    pub damp: Option<ModParam>,
    pub drive: Option<ModParam>,
    pub shape: Option<DriveShape>,
    pub mix: Option<ModParam>,
}

impl LoopParams {
    /// `gain 1/2, damp 1/3, drive 1, mix 1`; `time`/`fm` stay unwritten (a
    /// one-sample loop) unless given.
    pub fn resolved(&self) -> ResolvedLoop {
        ResolvedLoop {
            chain: self.chain.clone(),
            time: self.time.clone(),
            fm: self.fm.clone(),
            gain: or_default(&self.gain, 1, 2),
            damp: or_default(&self.damp, 1, 3),
            drive: or_default(&self.drive, 1, 1),
            shape: self.shape.unwrap_or_default(),
            mix: or_default(&self.mix, 1, 1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedLoop {
    pub chain: Vec<EffectDef>,
    pub time: Option<ModParam>,
    pub fm: Option<ModParam>,
    pub gain: ModParam,
    pub damp: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    pub mix: ModParam,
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

/// `Plugin { name: "Neutone Terra", state: "kit", key: 36 }` — somebody
/// else's instrument or effect on the bus: an Audio Unit, found by `name`.
///
/// An instrument plays the notes routed into it (their own sound is
/// replaced); an effect processes their audio. `state` is a saved setting
/// beside the piece (`kit.aupreset`), made with `kintaro plugin`. `key` pins
/// the notes written here to one MIDI key (a drum pad); without it a note is
/// the nearest key bent to its exact pitch, `bend` being the unit's bend
/// range in semitones (2 unless told; 0 sends none). `gain` scales what
/// comes back.
///
/// Any other key is one of the unit's OWN parameters, by its name in lower
/// case with `_` for everything that is not a letter or a digit (`Pad 1 X`
/// is `pad_1_x`), in the unit's own range; `kintaro plugin "name"` lists
/// them. They take what any bus key takes: a knob, an Lfo.
///
/// One unit per `name` and `state`: places in the piece that differ only in
/// `key` or in the parameters they set play the same unit.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct PluginParams {
    pub name: String,
    pub state: Option<String>,
    pub key: Option<ModParam>,
    pub bend: Option<ModParam>,
    /// The stage's own output level. Not `gain`: units have one of their own.
    pub level: Option<ModParam>,
    /// The unit's own parameters, as written, in the order written.
    #[serde(default)]
    pub params: Vec<(String, ModParam)>,
}

/// `Sample("take.wav")`: a recording as the note's sound. The file is read
/// from beside the piece.
///
/// The note becomes as long as the recording, so on its own it plays
/// through once at the pitch it was recorded at. From there length and
/// pitch are the note's, and independent: `Lm 2` plays it twice as slowly
/// at the same pitch, `Fm 2` an octave up at the same length, `FitLength
/// bar` fits it to a bar. `from` and `to`, in seconds, take a part of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct SampleParams {
    pub file: String,
    pub from: Option<Rational64>,
    pub to: Option<Rational64>,
    /// The share of that this note plays, when the note was cut out of a
    /// longer one (`ModBy` cuts a note at each of its steps): from 0 to 1.
    /// Not written in a piece.
    #[serde(default)]
    pub part: Option<(Rational64, Rational64)>,
    /// `fine: 1`: stretch with Rubber Band's finer engine, when it is
    /// installed, in place of the built-in one.
    #[serde(default)]
    pub fine: bool,
    /// `formant: 1`: a shift in pitch leaves the formants where they were,
    /// so a voice moved up or down is still that voice.
    #[serde(default)]
    pub formant: bool,
    /// `hit: 1`: a sound struck by the note, as a drum is. The note keeps
    /// its own length, the recording plays at its own speed from where the
    /// note starts and rings to its end, and `Fm` tunes it as tape does,
    /// higher being shorter.
    #[serde(default)]
    pub hit: bool,
    /// How far a slice of this is still moved by a knob or a wave, as a
    /// share of the stretch: a grain's pattern reads it as each grain
    /// starts. Not written in a piece.
    /// `stretch: 1`: the note stretches the recording to its own length
    /// and shifts it to its own pitch, each without the other. `fine` and
    /// `formant` are ways of stretching and say so too.
    ///
    /// Without it the recording is a sound, as `Saw` is: a note plays it
    /// as tape, from where its slice starts for as long as the note lasts.
    /// `Fm` is the speed of the tape, higher being faster, and `Lm` is how
    /// long it plays.
    #[serde(default)]
    pub stretch: bool,
    /// How much of a `tape` note, in lengths, was played by the pieces cut
    /// from it before this one. Not written in a piece.
    #[serde(default)]
    pub gone: Rational64,
    #[serde(default)]
    pub moved: Vec<Term>,
    /// A slice with no end, in a grain's pattern (`Slice 76..`): the grain
    /// is cut from there on for as long as its note lasts. Not written in
    /// a piece.
    #[serde(default)]
    pub on: bool,
}

impl SampleParams {
    /// Played as tape: nothing here asks for it to be stretched, or to be
    /// struck and left to ring.
    pub fn tape(&self) -> bool {
        !(self.stretch || self.fine || self.formant || self.hit)
    }

    /// The note this is on was cut: it keeps `from..to` of what it played.
    pub fn keep(&mut self, from: Rational64, to: Rational64) {
        let (a, b) = self.part.unwrap_or((Rational64::from_integer(0), Rational64::from_integer(1)));
        self.part = Some((a + (b - a) * from, a + (b - a) * to));
    }
}

/// How long a recording is, in seconds, by the path written in the piece.
/// The synth, which reads audio files, gives this to the language.
pub type SecondsOf = fn(&str) -> Result<f64, String>;

static SECONDS_OF: std::sync::RwLock<Option<SecondsOf>> = std::sync::RwLock::new(None);

pub fn set_sample_seconds(read: SecondsOf) {
    if let Ok(mut slot) = SECONDS_OF.write() {
        *slot = Some(read);
    }
}

impl SampleParams {
    /// The seconds of the recording this plays: `from` to `to`, or all of
    /// it. `None` when nothing here can read audio files.
    pub fn seconds(&self) -> Result<Option<f64>, String> {
        if self.hit {
            return Ok(None);
        }
        let Some(read) = SECONDS_OF.read().ok().and_then(|slot| *slot) else { return Ok(None) };
        let whole = read(&self.file).map_err(|why| format!("Sample(\"{}\"): {why}", self.file))?;
        let f = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
        let from = self.from.map(f).unwrap_or(0.0).clamp(0.0, whole);
        let to = self.to.map(f).unwrap_or(whole).clamp(0.0, whole);
        if to <= from {
            return Err(format!("Sample(\"{}\"): nothing between {from} and {to} seconds; the recording is {whole:.3} seconds long", self.file));
        }
        Ok(Some(to - from))
    }
}

/// How long the recording a piece names is, in seconds: what a knob on
/// `from` or `to` can reach. `None` when nothing here can read it.
pub fn recording_seconds(file: &str) -> Option<f64> {
    let read = SECONDS_OF.read().ok().and_then(|slot| *slot)?;
    read(file).ok()
}

static FILM_SECONDS_OF: std::sync::RwLock<Option<SecondsOf>> = std::sync::RwLock::new(None);

/// How long a film is, in seconds, by the path written in the piece. The
/// host that shows films gives this to the language.
pub fn set_film_seconds(read: SecondsOf) {
    if let Ok(mut slot) = FILM_SECONDS_OF.write() {
        *slot = Some(read);
    }
}

/// The length of the film a piece names, or `None` when nothing here can
/// read films.
pub fn film_seconds(file: &str) -> Result<Option<f64>, String> {
    let Some(read) = FILM_SECONDS_OF.read().ok().and_then(|slot| *slot) else { return Ok(None) };
    read(file).map(Some).map_err(|why| format!("Video(\"{file}\"): {why}"))
}

pub const PLUGIN_KEYS: &[&str] = &["name", "state", "key", "bend", "level"];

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
            drive: or_default(&self.drive, 0, 1),
            shape: self.shape.unwrap_or_default(),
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
            decay: self.decay.clone(),
            predelay: self.predelay.clone(),
            low: or_default(&self.low, 0, 1),
            high: or_default(&self.high, 0, 1),
            width: or_default(&self.width, 1, 1),
            freeze: or_default(&self.freeze, 0, 1),
            shimmer: or_default(&self.shimmer, 0, 1),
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
            gain: or_default(&self.gain, 1, 1),
            shape: self.shape.unwrap_or_default(),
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
            drive: or_default(&self.drive, 0, 1),
            shape: self.shape.unwrap_or_default(),
        }
    }
}

impl ResonatorParams {
    /// `fm 1, modes 12, decay 1, bright 3/4, spread 1, mix 1/2`.
    pub fn resolved(&self) -> ResolvedResonator {
        ResolvedResonator {
            fm: or_default(&self.fm, 1, 1),
            modes: or_default(&self.modes, 12, 1),
            decay: or_default(&self.decay, 1, 1),
            bright: or_default(&self.bright, 3, 4),
            spread: or_default(&self.spread, 1, 1),
            mix: or_default(&self.mix, 1, 2),
            drive: or_default(&self.drive, 1, 1),
            shape: self.shape.unwrap_or_default(),
            ratios: self.ratios.unwrap_or_default(),
            strike: or_default(&self.strike, 0, 1),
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
    /// `size 1/8, density 8, pitch 1, spray 0, freeze 0, mix 1/2, scan 1,
    /// attack 1/2, sync 0`.
    pub fn resolved(&self) -> ResolvedGrain {
        ResolvedGrain {
            size: or_default(&self.size, 1, 8),
            density: or_default(&self.density, 8, 1),
            pitch: or_default(&self.pitch, 1, 1),
            spray: or_default(&self.spray, 0, 1),
            freeze: or_default(&self.freeze, 0, 1),
            mix: or_default(&self.mix, 1, 2),
            scan: or_default(&self.scan, 1, 1),
            attack: or_default(&self.attack, 1, 2),
            sync: or_default(&self.sync, 0, 1),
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
    pub drive: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedResonator {
    pub fm: ModParam,
    pub modes: ModParam,
    pub decay: ModParam,
    pub bright: ModParam,
    pub spread: ModParam,
    pub mix: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    pub ratios: ModeSet,
    pub strike: ModParam,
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
    pub scan: ModParam,
    pub attack: ModParam,
    pub sync: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedFilter {
    pub cutoff: ModParam,
    pub res: ModParam,
    pub drive: ModParam,
    pub mode: FilterMode,
    pub gain: ModParam,
    pub shape: DriveShape,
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
    pub drive: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedReverb {
    pub size: ModParam,
    pub damp: ModParam,
    pub mix: ModParam,
    pub decay: Option<ModParam>,
    pub predelay: Option<ModParam>,
    pub low: ModParam,
    pub high: ModParam,
    pub width: ModParam,
    pub freeze: ModParam,
    pub shimmer: ModParam,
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
    Resonator(ResonatorParams),
    Loop(LoopParams),
    Plugin(PluginParams),
    Sample(SampleParams),
}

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

impl RoomParams {
    pub fn resolved(&self) -> (ModParam, ModParam) {
        let half = || ModParam::constant(Rational64::new(1, 2));
        (
            self.size.clone().unwrap_or_else(|| ModParam::constant(Rational64::new(3, 4))),
            self.damp.clone().unwrap_or_else(half),
        )
    }
}
