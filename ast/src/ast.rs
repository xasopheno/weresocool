use crate::datagen::Scale;
use crate::Term;
use num_rational::Rational64;
pub use crate::drums::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Hash, Ord, PartialOrd, Eq)]
pub struct MidiTarget {
    /// Zero-based MIDI channel (0..15)
    pub channel: u8,
}

#[derive(Debug, Clone, PartialEq, Hash)]
pub struct FunDef {
    pub name: String,
    pub vars: Vec<String>,
    pub term: Box<Term>,
}

#[derive(Clone, PartialEq, Debug, Hash)]
pub enum Op {
    /// Extension ops (visual + midi) — see `ExtOp`.
    Ext(ExtOp),
    AsIs,
    /// Positional playback-start marker. Source keyword: `Start`.
    /// During normalization the handler does
    /// `input.start_at = Some(input.length_ratio)` — capturing the
    /// cumulative beat-time at the moment the marker appears in the
    /// op chain. Multiple `Start` markers overwrite each other, so
    /// the LAST one in the chain wins (i.e. the composer can move
    /// `| Start` around to change the playback start). No-op for
    /// length: `get_length_ratio` returns `1/1` (multiplicative
    /// identity), so `Start` doesn't lengthen the piece.
    Start,
    /// Kill — silence (semantic alias for `Gm 0` that also works in
    /// visual DSL contexts where `Gm` is meaningless). In ModBy/Seq
    /// chains, `None | Lm 3` means "no contribution for 3 base units."
    /// Source-level keyword: `None`. AST variant is `Mute` to avoid
    /// shadowing `Option::None` in the lalrpop-generated parser.
    Mute,
    Out,
    Id(String),
    Tag(String),
    /// Marker for Slice keepers - $name syntax
    Keeper(String),
    /// `Take 3`: the first three of what is to the left, in lengths. A
    /// note that crosses the end is cut there, and a recording on it plays
    /// the part that is left.
    Take {
        m: crate::effects::Const,
    },
    /// `Skip 2`: what is to the left without its first two. `Skip 2 | Take
    /// 1` is from two to three; written `Slice 2..3`.
    Skip {
        m: crate::effects::Const,
    },
    /// `Slice [0..1, 2..3 | Fm 3]`: what is to the left, once through each
    /// of these, one after another. Each is a slice and what is done to it.
    Slice {
        operations: Vec<Term>,
    },
    //
    //
    CSV1d {
        path: String,
        scale: Option<Rational64>,
    },
    CSV2d {
        path: String,
        scales: Vec<Scale>,
    },
    FromSound {
        path: String,
        voices: usize,
        fps: usize,
    },
    FromSoundYin {
        path: String,
        fps: usize,
    },
    /// Perform a named, pre-transcribed recording from the DAW recordings
    /// registry (see `Defs::recordings`). Resolves at normalization time:
    /// a hit applies the recording's NormalForm (like an inline `Id`); a
    /// miss is NOT an error — it renders silent and the name is collected
    /// in `Defs::pending_performs` so a host (kintaro) can pre-arm it.
    /// Source syntax: `Perform("name")`.
    Perform {
        name: String,
    },
    //
    FMOsc {
        defs: Vec<FmOscDef>,
    },
    /// `FmOsc { ratio: 2, index: Lfo { … }, feedback: 1/4 }`: two operators
    /// and feedback. The index is a slot (`ModTarget::Index`), so it takes
    /// an envelope, a knob, a cell.
    FmOsc2 {
        ratio: Rational64,
        index: crate::effects::ModParam,
        feedback: Rational64,
    },
    /// `Fn \`sin(tau * x) + sin(3 * tau * x) / 3\``: a waveform as a function
    /// of the phase `x` (0..1), with `t` seconds and `k` cycles.
    FnWave {
        src: String,
    },
    /// `Table [0, 1, 0, -1]`: one cycle of a waveform, interpolated.
    TableWave {
        points: Vec<Rational64>,
    },
    /// `Strike { hard: 1/2 }`: a mallet — one pulse at the note's start,
    /// `hard` 0 a slow thump, 1 a click of noise. An exciter for a `Body`.
    Strike {
        hard: Rational64,
    },
    /// `Bow { pressure: 1/2, velocity: 1/2 }`: stick-slip at the note's
    /// pitch, `pressure` the grit, `velocity` the level and how fast it
    /// speaks. An exciter for a `Body`.
    Bow {
        pressure: Rational64,
        velocity: Rational64,
    },
    /// `Lowpass { cutoff: 30, q: 1 }`, `Highpass { … }`, `Bandpass { … }`.
    VoiceFilter {
        filter: crate::effects::VoiceFilter,
    },
    /// A modal body the note strikes — see `crate::effects::VoiceBody`.
    Body {
        body: crate::effects::VoiceBody,
    },
    //
    FunctionCall {
        name: String,
        args: Vec<Term>,
    },
    Lambda {
        input_name: Option<String>,
        term: Box<Term>,
        scope: String,
    },
    //
    Noise,
    Saw,
    Sine {
        pow: Option<Rational64>,
    },
    Triangle {
        pow: Option<Rational64>,
    },
    Square {
        /// The written width. A wave on it rides `ModTarget::Width`.
        width: Option<crate::effects::ModParam>,
    },
    /// Kick drum - low frequency with pitch envelope
    Kick { params: Option<KickParams> },
    /// Snare drum - pitched component + noise burst
    Snare { params: Option<SnareParams> },
    /// Hi-hat (closed or open)
    HiHat { open: bool, params: Option<HiHatParams> },
    /// Clap - noise burst train + resonant tail
    Clap { params: Option<ClapParams> },
    /// Rimshot - short inharmonic resonator tock
    Rimshot { params: Option<RimshotParams> },
    /// Tom - pitched membrane, no wires
    Tom { params: Option<TomParams> },
    /// Ride cymbal - stick ping + bell + long wash
    Ride { params: Option<RideParams> },
    /// Crash cymbal - swelling broadband wash
    Crash { params: Option<CrashParams> },
    /// Shaker - dense granular particle noise
    Shaker { params: Option<ShakerParams> },
    /// Cowbell - two inharmonic square partials through a bandpass
    Cowbell { params: Option<CowbellParams> },

    #[allow(clippy::upper_case_acronyms)]
    AD {
        attack: Rational64,
        decay: Rational64,
        asr: ASR,
    },
    Portamento {
        m: Rational64,
    },
    /// Pin the notes to one MIDI key of the `Plugin` already on the chain:
    /// `terra | Key 36`.
    Key {
        key: Rational64,
    },
    //
    Reverse,
    FInvert,
    //
    Silence {
        m: crate::effects::Const,
    },
    TransposeM {
        m: crate::effects::ModParam,
    },
    TransposeA {
        a: crate::effects::ModParam,
    },
    PanM {
        m: crate::effects::Const,
    },
    PanA {
        a: crate::effects::ModParam,
    },
    Gain {
        m: crate::effects::ModParam,
    },
    Length {
        m: crate::effects::Const,
    },
    /// `Lag 1`: the point hears the world one `l` behind — the mic, every
    /// knob, every wave on the piece clock — so a voice on `Mic.f | Lag 1`
    /// plays what was played a beat ago. Additive: `Lag 1 | Lag 2` is 3.
    Lag {
        m: crate::effects::Const,
    },
    /// `From 1/2`, in a grain pattern: the grain starts reading half a
    /// second further into its recording than the stretch's own `from`,
    /// coming round at the stretch's end. On grains cut from what passes
    /// through, it reads from that long ago. Additive.
    From {
        m: crate::effects::Const,
    },
    /// Bus reverb — see `crate::effects`. `Reverb 1` is sugar for
    /// `Reverb { mix: 1 }`.
    Reverb {
        params: crate::effects::ReverbParams,
    },
    /// Bus feedback delay — see `crate::effects`.
    Delay {
        params: crate::effects::DelayParams,
    },
    /// Bus state-variable filter with drive — see `crate::effects`.
    Filter {
        params: crate::effects::FilterParams,
    },
    /// Bus waveshaper — see `crate::effects`.
    Drive {
        params: crate::effects::DriveParams,
    },
    /// Bus ring modulator — see `crate::effects`.
    Ring {
        params: crate::effects::RingParams,
    },
    /// Bus comb resonator tuned to `fm × f` — see `crate::effects`.
    Comb {
        params: crate::effects::CombParams,
    },
    /// Bus bit/rate crusher — see `crate::effects`.
    Crush {
        params: crate::effects::CrushParams,
    },
    /// Granular stage — see `crate::effects::GrainParams`. `pattern` is
    /// what is written in the square brackets: the grains, as notes.
    Grain {
        params: crate::effects::GrainParams,
        pattern: Option<Box<Term>>,
    },
    /// Bus brick-wall limiter — see `crate::effects`.
    Limit {
        params: crate::effects::LimitParams,
    },
    /// A hosted instrument or effect on the bus — see `crate::effects::PluginParams`.
    Plugin {
        params: crate::effects::PluginParams,
    },
    /// `Video("rain.mp4")`: a rest as long as a film. It is what a piece
    /// is fitted to so that it ends when the film does:
    /// `main = { piece | FitLength film }` with `film = { Video("rain.mp4") }`.
    Video {
        file: String,
    },
    /// A recording as the note's sound: see `crate::effects::SampleParams`.
    Sample {
        params: crate::effects::SampleParams,
    },
    /// Bus modal resonator — see `crate::effects`.
    Resonator {
        params: crate::effects::ResonatorParams,
    },
    /// A loop around a chain of bus stages, run a sample at a time — see
    /// `crate::effects::LoopParams`. `chain` holds the stages as written.
    Loop {
        chain: Vec<Term>,
        params: crate::effects::LoopParams,
    },
    /// LEGACY placement sugar — see `crate::effects::Placement`.
    At {
        placement: crate::effects::Placement,
    },
    /// Position: offset slots with the pan law, `x = xa × xm + basis.x`.
    /// `Xa`/`Ya`/`Za` add and take an `Lfo`; `Xm`/`Ym`/`Zm` scale.
    Xa { a: crate::effects::ModParam },
    Ya { a: crate::effects::ModParam },
    Za { a: crate::effects::ModParam },
    Xm { m: crate::effects::Const },
    Ym { m: crate::effects::Const },
    Zm { m: crate::effects::Const },
    /// A turn about the vertical, in turns, added. `Ry 1/4` takes dead ahead
    /// to the right. Rotation is about the listener; the point is evaluated
    /// as `R(ry) · (offset ⊙ scale) + basis`, so it commutes with `Xa` on
    /// the pipe even though rotation and translation do not in geometry.
    Ry { a: crate::effects::ModParam },
    /// Render this point's position for a head: interaural delay, shadow,
    /// pinna notch, distance. Explicit, because the reference position is
    /// not an identity and kintaro wants `Xa` with no ears at all.
    Binaural,
    /// The one shared space every `At`'s `room` send feeds.
    Room {
        params: crate::effects::RoomParams,
    },
    Wavefolder {
        threshold: Rational64,
        stages: i64,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    SoftClip {
        threshold: Rational64,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Overdrive {
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Bitcrusher {
        bits: i64,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Tanh {
        input_gain: Rational64,
        output_gain: Rational64,
    },
    //
    Sequence {
        operations: Vec<Term>,
    },
    Overlay {
        operations: Vec<Term>,
    },
    Compose {
        operations: Vec<Term>,
    },
    ModulateBy {
        operations: Vec<Term>,
        /// Optional output mapping for reordering/transforming keepers
        /// e.g., ModBy [$a, $b] -> [b, a | Fm 2]
        output: Option<Vec<Term>>,
    },
    Choose {
        operations: Vec<Term>,
    },
    /// `Cycle [a, b, c]`: `Choose` by the visit instead of the dice — element
    /// `visit mod n`. `Fm [1, 3/2, 2 | Gm 1/4]` is sugar for `Cycle [Fm 1,
    /// Fm 3/2, Fm 2 | Gm 1/4]`.
    Cycle {
        operations: Vec<Term>,
    },
    Repeat {
        operations: Vec<Term>,
        count: i64,
    },
    /// `Accum [a, b, c]` is `Seq [a, a | b, a | b | c]`; `Accum n [ … ]`
    /// takes n steps, cycling the list. Like `Seq` it distributes over what
    /// is before it. Each step is a visit, so a cell or a draw inside picks
    /// one value per step, and the steps compound.
    Accum {
        operations: Vec<Term>,
        count: Option<usize>,
    },
    /// A value passed to a function: `phrase([1, 3/2, 2])`, `corner(1/24)`.
    /// Only ever an argument; it binds the parameter as a value.
    ValueArg(crate::effects::Value),
    //
    //
    WithLengthRatioOf {
        main: Option<Box<Term>>,
        with_length_of: Box<Term>,
    },

    Focus {
        name: String,
        main: Box<Term>,
        op_to_apply: Box<Term>,
    },
}

/// EXTENSION OPS — every op that writes the point's `Ext` registry (kintaro
/// visual extension + the MIDI side-channel), grouped so the core `Op` enum
/// stays the sounds language. One delegating arm in normalize
/// (`ext::normalize_ext_op`) owns all of their normalization; none of them
/// affect length (`get_length_ratio` = 1) or synthesis.
#[derive(Clone, PartialEq, Debug, Hash)]
pub enum ExtOp {
    Color(u64),
    /// The brush a def with a `Warp` gives to notes that reach it with NO
    /// colour: written by the front end, never by hand. A `Color` anywhere
    /// on the note wins over it, and of two the inner one stays.
    Brush(u64),
    /// Visual crossfade length as a RATIO of the l-basis (synthesis-inert;
    /// consumed by the kintaro backdrop layer). Composes multiplicatively
    /// like Lm/Fm: `| Fade 1/2 | Fade 1/2` == `Fade 1/4`.
    Fade {
        m: Rational64,
    },
    /// A VISUAL LAYER CLIP as a first-class term: normalizes to a single
    /// point with the `layer` payload set (l=1 unit, g=1 → full opacity)
    /// and NO audio payload. All structural ops (Seq/Overlay/Lm/FitLength/
    /// Gm/Fade) compose over it exactly like a note — because it is one.
    Layer {
        name: String,
    },
    /// ATTACH a layer to sounding notes: the notes keep their audio and
    /// additionally DRIVE the named layer's visibility while they sound.
    /// `bd | pulse` is sugar for stamping this onto bd's points; the
    /// switching timeline is read straight off the NormalForm. The dual of
    /// `Layer` (clip = silent point IS the layer; attach = sounding point
    /// drives the layer).
    Attach {
        name: String,
    },
    /// LAYER PLACEMENT (term level, the transform family on layers):
    /// `Sm` scale (multiplies), `Xa`/`Ya` offset in screen fractions
    /// (adds), `Rz` rotation in turns (adds). Photoshop/Premiere position
    /// + scale, through normalization — schedulable per clip via Seq.
    LayerSm { m: Rational64 },
    LayerXa { a: Rational64 },
    LayerYa { a: Rational64 },
    LayerRz { a: Rational64 },
    /// Annotate ops to be sent to MIDI channels
    Midi {
        channels: Vec<u8>,
    },
    Hue {
        value: Rational64,
    },
    Saturation {
        value: Rational64,
    },
    Brightness {
        value: Rational64,
    },
    Vibrance {
        value: Rational64,
    },
    Gamma {
        value: Rational64,
    },
    ColorBlend {
        color_id: u64,
        amount: Rational64,
    },
    ColorAdd {
        color_id: u64,
    },
    ColorGradient {
        x: Rational64,
        y: Rational64,
        z: Rational64,
    },
    /// Visual layout: map this op's measured note-anchor extent on one
    /// axis onto the world-space band `[a, b]`. `axis` is 0=x, 1=y, 2=z.
    /// Sound-inert; consumed by kintaro. `FitX -1 1`, `FitY -9/10 1/10`,
    /// `FitZ -1/2 -1/2`.
    FitVis {
        axis: usize,
        a: Rational64,
        b: Rational64,
    },
    ColorMix {
        amount: Rational64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Hash, Ord, PartialOrd, Eq)]
pub struct FmOscDef {
    pub fm: Rational64,
    pub depth: Rational64,
}

/// Parameters for Kick drum synthesis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Hash, Ord, PartialOrd, Eq)]
/// Oscillator Type
pub enum OscType {
    None,
    Sine { pow: Option<Rational64> },
    Triangle { pow: Option<Rational64> },
    Square { width: Option<Rational64> },
    Noise,
    Saw,
    Fm { defs: Vec<FmOscDef> },
    /// Two operators and feedback; `index` is the written constant, the
    /// moving part rides the voice's modulations as `ModTarget::Index`.
    Fm2 { ratio: Rational64, index: Rational64, feedback: Rational64 },
    /// A waveform as a function of the phase.
    Fn { src: String },
    /// One cycle of points, interpolated.
    Table { points: Vec<Rational64> },
    /// A mallet: one pulse at the note's start.
    Strike { hard: Rational64 },
    /// Stick-slip at the note's pitch.
    Bow { pressure: Rational64, velocity: Rational64 },
    /// Kick drum - low sine with pitch envelope
    Kick { params: Option<KickParams> },
    /// Snare drum - pitched sine + noise burst
    Snare { params: Option<SnareParams> },
    /// Hi-hat - noise with metallic shimmer
    HiHat { open: bool, params: Option<HiHatParams> },
    /// Clap - noise burst train + resonant tail
    Clap { params: Option<ClapParams> },
    /// Rimshot - short inharmonic resonator tock
    Rimshot { params: Option<RimshotParams> },
    /// Tom - struck membrane, no wires
    Tom { params: Option<TomParams> },
    /// Ride cymbal - stick ping + bell partials + wash
    Ride { params: Option<RideParams> },
    /// Crash cymbal - swelling broadband wash
    Crash { params: Option<CrashParams> },
    /// Shaker - granular particle noise (also tambourine/maraca/cabasa)
    Shaker { params: Option<ShakerParams> },
    /// Cowbell - two inharmonic partials through a bandpass
    Cowbell { params: Option<CowbellParams> },
}

impl OscType {
    pub fn is_none(&self) -> bool {
        matches!(self, OscType::None)
    }

    pub fn is_some(&self) -> bool {
        !matches!(self, OscType::None)
    }

    /// Drum oscillators are one-shot, self-enveloping instruments — the
    /// renderer gives them different note-on/fade semantics than sustained
    /// tones (no outer attack ramp, persistent note clock, no crossfade
    /// between drum types).
    pub fn is_drum(&self) -> bool {
        matches!(
            self,
            OscType::Kick { .. }
                | OscType::Snare { .. }
                | OscType::HiHat { .. }
                | OscType::Clap { .. }
                | OscType::Rimshot { .. }
                | OscType::Tom { .. }
                | OscType::Ride { .. }
                | OscType::Crash { .. }
                | OscType::Shaker { .. }
                | OscType::Cowbell { .. }
        )
    }
}

#[allow(clippy::upper_case_acronyms)]
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize, Ord, PartialOrd, Hash, Eq)]
/// Attack/Sustain/Release Type
pub enum ASR {
    Short,
    Long,
}

/// Distortion effect type - stackable, applied after oscillator before filters
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize, Ord, PartialOrd, Hash, Eq)]
pub enum Distortion {
    Wavefolder {
        threshold: Rational64,
        stages: u8,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    SoftClip {
        threshold: Rational64,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Overdrive {
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Bitcrusher {
        bits: u8,
        input_gain: Rational64,
        output_gain: Rational64,
    },
    Tanh {
        input_gain: Rational64,
        output_gain: Rational64,
    },
}
