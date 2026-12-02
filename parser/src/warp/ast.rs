//! AST for the warp DSL.
//!
//! A warp is a `|`-piped chain that starts with a source (`Prev` or `Scene`)
//! and runs ops left-to-right. Numeric expressions can reference `Time`.
//! Compositors (`Max`, `Add`, etc.) take a parenthesized sub-pipeline.

// The expression sublanguage is shared across the visual DSLs — see
// `crate::dsl_expr` (DSL_STYLE Law 4). `WarpExpr` is an alias so warp keeps its
// spelling while the AST stays single-source. warp's grammar produces the
// `Lit`/`Time`/`Sin`/`Bin` subset; `warp::promote` injects `UserParam` (a
// literal promoted to a runtime-tweakable uniform slot — codegen emits
// `user_param(slot u)`; the value + source span live in the `SlotTable`).
pub use crate::dsl_expr::{MarkField, BinOp, Expr as WarpExpr, HitRef, MathFn};

/// How a warp's final output joins the composited frame. Declared on the warp
/// definition: `warp shadow multiply = { ... }`. Only meaningful for the LAST
/// warp in a chain (the one whose output reaches the compositor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WarpBlendMode {
    /// Light adds (glows stack). Alpha ignored. The default.
    #[default]
    Additive,
    /// Premultiplied alpha-over: coverage hides what's beneath. Real opacity.
    Over,
    /// Darkens the layers beneath (vignettes, shadows).
    Multiply,
    /// Lightens, softer than additive (no clipping pile-up).
    Screen,
    /// Not laid on the frame at all: this picture is read by name, by the
    /// pass that joins it with the others that came in. Never written in a
    /// piece; `compose` gives it to voices that reach one `Overlay` under a
    /// rule through words of their own.
    ReadByName,
}

impl WarpBlendMode {
    pub fn from_keyword(s: &str) -> Option<Self> {
        match s {
            "additive" | "add" => Some(Self::Additive),
            "over"             => Some(Self::Over),
            "multiply" | "mult"=> Some(Self::Multiply),
            "screen"           => Some(Self::Screen),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Prev,
    Scene,
    /// A NAMED def's image as this pipeline's input — the image face of the
    /// projection law (`Scene(veil)` = tap veil's live output). Resolved to
    /// a (chain, stage) by kintaro's resolve-refs pass; the runtime rebinds
    /// the scene slot every frame. Reads the referenced def's most recent
    /// output; mutual references are legal (one-frame-delayed coupling).
    SceneOf(String),
    /// A file's picture as this pipeline's input: `Image("wall.png")`, or
    /// `Video("rain.mp4")`, which plays on the piece's clock and loops. The
    /// path is as written, read from beside the piece. It fills the canvas,
    /// cropped rather than squeezed. Bound through the slot `Scene(name)` uses.
    Media(String),
    /// The 3D backend (MEDIUM.md's field3d): this def's fields live in a
    /// volume lattice; marks deposit at their true depth; display is a
    /// raymarched projection. The source picks the backend (Law 7).
    Volume,
    /// The 2D fluid backend (RELAX.md): this def's fields (velocity, dye,
    /// pressure) live in a compute-managed 2D lattice; each frame runs a
    /// semi-Lagrangian advection + an N-iteration Jacobi PRESSURE SOLVE
    /// (the `Relax` axis, expressible here because a compute node can loop
    /// N ping-ponged dispatches within one frame) → true divergence-free
    /// flow. The source picks the backend (Law 7); no 2D fragment stage.
    Fluid,
    /// Sine-wave pattern oscillator. `freq` = spatial frequency,
    /// `sync` = temporal scroll, `offset` = phase.
    Osc { freq: WarpExpr, sync: WarpExpr, offset: WarpExpr },
    /// Value noise. `scale` = spatial frequency, `offset` = time-drift speed.
    Noise { scale: WarpExpr, offset: WarpExpr },
    /// Linear gradient with direction `(x, y)` and phase `z`. Same shape
    /// as audio's per-brush `Gradient(x, y, z)` so composers can copy-paste
    /// the spelling across DSLs. `(x, y)` is the 2D direction in UV space;
    /// `z` shifts the gradient's zero-point along that direction.
    Gradient(WarpExpr, WarpExpr, WarpExpr),
}

/// Which channel(s) of the field a **substance verb** (MEDIUM.md M1) targets.
/// The `field2d` backend packs state into one RGBA16F: scalar fields are single
/// channels (`R/G/B/A`), a packed 2D velocity is `Gb`/`Rg`, a color is `Rgb`.
/// A field address for the substance verbs. `r/g/b/a/rg/gb/rgb` live in the
/// visible color buffer; `sx/sy/sz/sw/sxy/szw` live in the STATE texture — a
/// second full-precision feedback target that is never displayed, never
/// alpha-crushed, and needs no `Persist`: four true simulation channels
/// (Gray-Scott u/v, CA cells, height+velocity...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chan {
    R, G, B, A, Rg, Gb, Rgb, Sx, Sy, Sz, Sw, Sxy, Sxyz, Szw,
    /// An unresolved `state {}`-declared field name ("water", "organism").
    /// kintaro's resolve-fields pass rewrites it to a concrete variant
    /// before codegen; surviving to codegen is a bug (warn + treat as R).
    Named(String),
}

/// The velocity / force a substance verb reads: a scalar field's gradient
/// (`grad(height)`, a vec2 pointing uphill), its laplacian (`lap(height)`, a
/// scalar — the restoring force that makes waves oscillate rather than merely
/// spread), or a 2-channel field used directly as a vector (`gb`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldSrc { Grad(Chan), Lap(Chan), Field(Chan) }

/// One op in a pipeline.
/// `ColorGrade`'s keys, each with the value that changes nothing.
pub const COLOR_GRADE_KEYS: &[(&str, f32)] = &[
    ("exposure", 0.0),
    ("contrast", 1.0),
    ("saturation", 1.0),
    ("temperature", 0.0),
    ("tint", 0.0),
    ("shadows", 0.0),
    ("highlights", 0.0),
    ("lift", 0.0),
    ("gamma", 1.0),
    ("gain", 1.0),
    ("c0", 0.0),
    ("c25", 0.25),
    ("c50", 0.5),
    ("c75", 0.75),
    ("c100", 1.0),
    ("r0", 0.0),
    ("r25", 0.25),
    ("r50", 0.5),
    ("r75", 0.75),
    ("r100", 1.0),
    ("g0", 0.0),
    ("g25", 0.25),
    ("g50", 0.5),
    ("g75", 0.75),
    ("g100", 1.0),
    ("b0", 0.0),
    ("b25", 0.25),
    ("b50", 0.5),
    ("b75", 0.75),
    ("b100", 1.0),
    ("shadows_hue", 0.0),
    ("shadows_color", 0.0),
    ("mids_hue", 0.0),
    ("mids_color", 0.0),
    ("highlights_hue", 0.0),
    ("highlights_color", 0.0),
    ("vibrance", 0.0),
    ("hue", 0.0),
    ("vignette", 0.0),
];

#[derive(Debug, Clone, PartialEq)]
pub enum WarpOp {
    // THE MARK'S MOVES, DONE TO THE IMAGE — in the image's own sense.
    /// `Sm k`: the image k times the size, about the centre.
    Scale(WarpExpr),
    /// `Rz t`: the image turned t turns anticlockwise, about the centre.
    Rotate(WarpExpr),
    /// `(dx, dy)` / `Xa` / `Ya`: the image moved, in draw units, y up.
    Scroll(WarpExpr, WarpExpr),
    // UV transforms
    // Color ops
    Decay(WarpExpr),
    /// Soft-knee tonemap: `color = color / (1 + color * K)`. Caps highlights
    /// near `1/K` without clipping — essential for additive feedback chains.
    Knee(WarpExpr),
    /// Intensity / opacity for the additive+blend compositor. Multiplies RGB
    /// by the factor; coverage alpha follows. 1.0 = full, 0.5 = half-bright,
    /// 0.0 = invisible, >1.0 = boost.
    Gain(WarpExpr),
    /// `Am`: how much of this picture there is, colour and cover together.
    /// Under `Overlay Stack` it is how far this layer covers the ones below.
    Cover(WarpExpr),
    /// `Lm 30` on a picture that remembers: how long what is kept lasts.
    /// Colour and cover go together, so paint thins without changing hue.
    Life(WarpExpr),
    Tint(WarpExpr, WarpExpr, WarpExpr),
    /// 9-tap box blur of the current source at the current uv (radius in texels).
    Blur(WarpExpr),
    /// THE COLLAPSE: treat the incoming source as a HEIGHT FIELD (luminance
    /// = elevation) and render it as a lit 3D relief flattened to 2D — the
    /// Lieberman move: form shown as smooth gradient, not as objects.
    /// `height` scales the terrain steepness; `lx`/`ly` aim the light.
    /// RAKING LIGHT — the third face of a `light` def, on the CANVAS.
    ///
    /// `Raking { from: h, light: sun, depth: 0.04 }` reads a channel as a
    /// HEIGHT FIELD, builds the surface normal from its gradient, and lights
    /// it with a light the piece already declared. `Gradient(sun)` lights the
    /// figure, `Shade sun` lights the mark, this lights the paint's surface —
    /// one name, three receivers.
    ///
    /// It is not a new kind of lighting. `grad()` already existed as a
    /// velocity source for the substance verbs and never as an expression;
    /// this is that gradient turned into a normal and handed to the same
    /// half-lambert the marks use. Height is a state channel like any other,
    /// so anything that can write a channel can emboss the surface — a noise,
    /// a mask, a word.
    /// `from` is a state channel; `image` names a def whose IMAGE is read as
    /// the height instead — `Raking { from: Scene(secret), light: sun }`. The
    /// second form is what lets a word be SUNKEN into the surface rather than
    /// painted on it: an image becomes a height field, and the crossing point
    /// between the image world (masks, layers, words) and the field world
    /// (channels, substance verbs) is exactly here.
    Raking { from: Chan, image: Option<String>, light: String, depth: WarpExpr },
    /// `Shade sun`: the picture lit by a named light, its cover read as how
    /// thick it stands. A flat place is left as it was; an edge catches the
    /// light or falls away from it.
    Shade { light: String },

    /// `Relief(height: 4, lx: 0.4, ly: 0.6)`.
    Relief { height: WarpExpr, lx: WarpExpr, ly: WarpExpr, ambient: WarpExpr },
    /// THE CLOTH: composite the incoming field as PIGMENT soaked into a
    /// woven canvas of color (r,g,b). The weave's tooth breaks the paint
    /// coverage (it catches the high threads first) and shows through the
    /// stain; unpainted regions are the bare linen. Multiplicative — the
    /// first light-ground, paint-darkens compositing in the warp.
    /// `Stain(r: 0.93, g: 0.90, b: 0.84, strength: 2.2)`.
    Stain { r: WarpExpr, g: WarpExpr, b: WarpExpr, strength: WarpExpr, opacity: WarpExpr },
    /// A REAL watercolor simulation step, run every frame in the feedback:
    /// the state buffer holds pigment (rgb) and water (alpha). Water
    /// diffuses and dries; pigment rides the water — it migrates toward
    /// the drying edge (edge blooms), bleeds while wet, settles into the
    /// paper's valleys (granulation), and STOPS where dry. Fresh marks
    /// deposit pigment + water, so strokes into wet regions bleed together
    /// and strokes onto dry paper stay crisp. Must live in a Prev-sourced
    /// stage with `| Opaque` (water needs the alpha channel).
    /// All knobs point the intuitive way (bigger = more of the word):
    /// `Watercolor { wetness: 0.9, drying: 0.006, bleed: 2.0,
    ///               deposit: 0.11, lift: 0.005 }`.
    Watercolor {
        wetness: WarpExpr,
        drying: WarpExpr,
        bleed: WarpExpr,
        deposit: WarpExpr,
        lift: WarpExpr,
    },

    // --- Substance verbs (MEDIUM.md M1) — the generic field-simulation core.
    // They read the feedback buffer (Prev) and mutate the working `color` field.
    /// Spread a field to its 5-tap neighbours: `F ← mix(F, avg, rate·gate)`.
    /// `gated` masks the rate by another field's value (0 = frozen, 1 = full) —
    /// e.g. watercolor pigment is mobile only where wet (`gated: a`).
    Diffuse { field: Chan, rate: WarpExpr, gated: Option<Chan> },
    /// Carry a field along a velocity by backward-trace resample:
    /// `F ← mix(F, sample(F, uv − V·amount), blend)`. `V` is a field's `grad`
    /// or a 2-ch field. `blend` (default 1) is how far to move toward the
    /// traced sample: 1 = full transport (wave height), <1 = a gentle pull
    /// (watercolor pigment edge-bloom, which must not teleport).
    Advect { field: Chan, by: FieldSrc, amount: WarpExpr, blend: WarpExpr },
    /// Accumulate a force into a (vec2) field: `F ← F + src·gain`. Pair with
    /// `Advect` for the wave equation (ripples) / buoyancy.
    Force { field: Chan, from: FieldSrc, gain: WarpExpr },
    /// Per-channel fade: `F ← F·(1 − by)`. The channel form `Decay a { by: … }`
    /// (the scalar-arg `Decay 0.95` stays the whole-rgb color op).
    DecayField { field: Chan, by: WarpExpr },
    /// Pointwise write: `F ← expr` (scalar, broadcast across F's components).
    /// The expr may read fields — `Set organism (clamp(organism + food *
    /// organism * organism - 0.11 * organism, 0.0, 1.0))` — which makes
    /// reaction terms, custom gates and init idioms expressible without Raw.
    /// SEQUENTIAL semantics: later ops (and later Sets) see the new value.
    ///
    /// One value is written to every channel of F, and inside it F's own
    /// name reads that channel (`Field("Self")`). Several values are one per
    /// channel, all worked out before any is written.
    Set { field: Chan, value: Vec<WarpExpr> },
    /// Write the composition's marks (Scene) into a field — the one step every
    /// medium needs, previously hand-rolled in Raw. A multi-channel field takes
    /// Scene's matching channels; a single channel takes Scene's luminance
    /// (clamped 0‥1 — water/height/density semantics). `grain` modulates the
    /// deposit by static paper-noise (granulation/tooth, 0 = smooth); `cap`
    /// rescales multi-channel buildup that exceeds it (0 = uncapped).
    Deposit { field: Chan, gain: WarpExpr, grain: WarpExpr, cap: WarpExpr },
    /// Excitable travelling wave in a scalar field: rest (0) cells ignite to 1
    /// when a neighbouring cell holds a front (>0.85); ignited cells decay by
    /// `dry` each frame (the refractory tail) until they return to rest.
    /// Deposit into the field to FIRE a ring from every mark; the front then
    /// travels `step` pixels/frame outward. The medium's heartbeat primitive —
    /// pair with `Diffuse gated`/`Advect by grad`/`Flow gated` so the wave
    /// modulates the painting as it passes. Needs `Persist`.
    Propagate { field: Chan, step: WarpExpr, dry: WarpExpr },
    /// Constant-direction drift (gravity, wind, current): sample the field
    /// upstream by (x, y) uv/frame, optionally gated by another field so only
    /// e.g. WET pigment runs. `Flow rgb gated a { y: 0.005 }` = wet ink weeps
    /// downward.
    Flow { field: Chan, x: WarpExpr, y: WarpExpr, gated: Option<Chan> },
    /// ITERATION (RELAX.md) — the generic "time-within-a-frame" primitive.
    /// Run `body` `steps` times per frame: iteration k reads iteration k−1's
    /// COMPLETE state (full-grid ping-pong between passes), so neighbour-coupled
    /// relaxation (diffusion to equilibrium, Jacobi pressure, distance fronts)
    /// converges in ONE frame instead of crawling ~2 px/frame. `steps` is a
    /// compile-time constant (const-folded to u32; a field-driven count is
    /// illegal — the pass count can't vary per frame). Channels the body does
    /// not write pass through unchanged. At runtime this expands into `steps`
    /// cascaded sub-passes on a scratch ping-pong pair (a relaxation iteration
    /// IS a degenerate extra stage — see RELAX.md).
    Relax { steps: WarpExpr, body: Vec<WarpOp> },
    /// Volume-backend terminal: raymarch the volume into the composite.
    /// `fog` = extinction per unit depth, `gain` = emission scale.
    Raymarch { fog: WarpExpr, gain: WarpExpr },
    /// Terminal marker: store the pipeline's alpha UNTOUCHED as hidden state.
    /// Unlike `Opaque` (alpha = mark presence) or the default epilogue
    /// (alpha = brightness), `Persist` lets a medium keep true internal state
    /// in the alpha channel across frames — cellular-automaton cells,
    /// excitation phase, age. Purely a codegen directive; emits nothing.
    Persist,
    /// A colour pass, as a grading panel does it: `ColorGrade { exposure:
    /// 0, contrast: 1, saturation: 1, … }`. The keys, each with the value
    /// that changes nothing: `exposure` 0 (stops), `contrast` 1,
    /// `saturation` 1, `temperature` 0 and `tint` 0 (warmer, greener),
    /// `shadows` 0 and `highlights` 0 (lift or press each end), `lift` 0,
    /// `gamma` 1, `gain` 1, and the tone curve's five points `c0` 0, `c25`
    /// 0.25, `c50` 0.5, `c75` 0.75, `c100` 1: what brightness each quarter
    /// comes out at. Kept as written, in the order written, since each
    /// number written is a slider that saves back to where it is.
    ColorGrade(Vec<(String, WarpExpr)>),
    /// Bloom: `Bloom { threshold: 0.5, strength: 0.6 }` — adds halo for bright pixels.
    Bloom { threshold: WarpExpr, strength: WarpExpr },
    /// THE DENSITY ACCUMULATOR. `Lay { keep: 0.995, gain: 1.0 }` sums each
    /// frame's marks into the hidden pigment field: colour into `Sxyz`,
    /// coverage into `Sw`. `keep` is what survives to the next frame.
    ///
    /// It has to be the STATE buffer and not the visible one. The visible
    /// buffer's epilogue puts rgb through `k_loop_guard` (tanh, ceiling 6.0)
    /// and alpha through `clamp(0,1)` — two different nonlinearities — so the
    /// instant an accumulating chain saturates, the colour/coverage ratio
    /// comes apart and the tint drifts to white. State is stored verbatim.
    ///
    /// Colour and coverage decay by the SAME factor, which is the point: the
    /// ratio between them IS the pigment's tint, and a wash that dries must
    /// get fainter without changing colour. `cap` bounds the pile and scales
    /// colour with it, for the same reason: the visible buffer had an implicit
    /// ceiling in `k_loop_guard`, and a field with no ceiling at all runs to
    /// whatever the decay rate implies, which puts every calibrated number in
    /// a canvas out of range.
    Lay { keep: WarpExpr, gain: WarpExpr, cap: WarpExpr },
    /// `Paint(linen)` — read the pigment field a `Lay` accumulated and render
    /// it as paint sitting on a named `canvas` def.
    ///
    /// This is where a picture stops being emitted light and becomes a
    /// substance on a ground: Beer-Lambert absorption of the pigment's own
    /// complement, the substrate's weave and tooth, the wet-strike sheen, and
    /// optionally relief and specular return. The name is a `canvas` def;
    /// unknown names fall back to the default ground with a warning.
    Paint(String),
    /// Decouple this chain's coverage from its brightness: alpha = "the
    /// scene has geometry here" instead of the default `max(rgb)`.
    ///
    /// Presence is `max(scene luminance, scene coverage)` — the brush
    /// fragment stores the mark's own coverage in the scene texture's `.a`,
    /// so even a pitch-black stamp registers. A chain containing `Opaque`
    /// skips the `alpha = max(rgb)` epilogue (which would overwrite it).
    ///
    /// This is what makes the `over` / `multiply` blend modes able to
    /// OCCLUDE: a dark silhouette layer (`warp trees over = { ... | Opaque }`)
    /// hides what's beneath it wherever its geometry sits. Without it,
    /// dark = transparent and additive is the only physics.
    Opaque,
    /// Raw WGSL — emitted verbatim at this point in the generated warp
    /// function. The string is inserted directly into the
    /// `fn warp_N(uv_in: vec2<f32>) -> vec4<f32>` body and can read/write
    /// the live `color: vec4<f32>` and `uv: vec2<f32>` locals, plus the
    /// `params.time` / `params.mic` uniforms and prelude helpers
    /// (`k_vnoise`, `k_curl`, `k_palette`, `k_blur9`, `k_bloom`).
    ///
    /// Syntax:  ``Raw `color.rgb = pow(color.rgb, vec3<f32>(0.8));` ``
    ///
    /// Backticks delimit; contents pass through unchanged. Use for
    /// custom per-pixel ops the structured vocabulary doesn't cover.
    Raw(String),
    /// Time-multiplexed sub-pipelines. Each phase runs for its `length`
    /// seconds (interpreted in top-level `l` units). The cycle repeats
    /// indefinitely, gated by `params.time % cycle_length`.
    /// Form: `Seq [pipeline | Lm m, pipeline | Lm n, ...]`. Items default
    /// to `Lm 1` if no explicit length.
    Seq { phases: Vec<SeqPhase> },
    /// `FitLength <name>` — proportionally rescales the *previous* Seq's
    /// phase Lm values so the cycle length equals `length(<name>)`
    /// (looked up at WGSL-emit time via the cross-DSL length env).
    /// Sequence ratio is preserved: `Seq [a | Lm 3, b | Lm 1] |
    /// FitLength thing` (with `length(thing) = 12`) becomes effective
    /// `Lm 9, Lm 3`. A FitLength immediately follows the Seq it
    /// rescales; the rewrite pass consumes the FitLength and updates
    /// the Seq's phases in place. If `<name>` isn't in the env (audio
    /// op unknown), FitLength is silently dropped — the Seq runs with
    /// its as-written Lm values.
    FitLength(String),
    /// Parallel sub-pipelines whose outputs combine additively. Like a
    /// repeated `Add(sub)` but takes a list. Form:
    /// `Overlay [pipeline_a, pipeline_b, ...]`.
    Overlay { rule: OverlayRule, layers: Vec<Vec<WarpOp>> },
    /// Identity / pass-through. `AsIs` in a warp pipeline emits no code —
    /// useful as a slot marker in a Seq: `Seq [AsIs | Lm 3, Fade(...) | Lm 1]`
    /// means "no warp change for 3s, then a fade."
    AsIs,
    /// Kill — sets `color = vec4<f32>(0)` so no contribution. In a Seq,
    /// `None | Lm 1` is a hard cut to black. Subsumes the dedicated
    /// `Clear` op. Source keyword `None`; AST variant `Mute` for parser
    /// hygiene (avoids shadowing `Option::None`).
    Mute,
    // Control flow
    /// Apply the inner sub-pipeline's ops N times to the current uv.
    /// Best with UV-only ops (Scale, Rotate, Fold, Kaleid, Scroll, Swirl).
    Iterate(WarpExpr, Box<WarpPipeline>),
    // Compositors — take another pipeline as arg.
    Max(Box<WarpPipeline>),
    Add(Box<WarpPipeline>),
    /// The product, channel by channel, all four — so coverage multiplies
    /// too. (`Multiply(x | Set A 1)` leaves coverage alone.)
    Multiply(Box<WarpPipeline>),
    /// Hydra-style displacement: run the sub-pipeline to a color, then use
    /// its `rg` channels (centered around 0.5) as per-pixel UV offset
    /// scaled by `amount`. The killer composition primitive — any stream
    /// can warp any other stream.
    Modulate(Box<WarpPipeline>, WarpExpr),
}

/// How the items of an `Overlay` become one picture. The items are layers,
/// all present at once; the rule is what is done where they meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayRule {
    /// Light adds. No order: any arrangement of the list is the same picture.
    Sum,
    /// The product, all four channels: a filter, a mask.
    Mul,
    /// The greater, channel by channel.
    Max,
    /// The lesser, channel by channel.
    Min,
    /// Where they differ: the distance between them.
    Diff,
    /// Light adds, but never past full: `a + b - a·b`.
    Screen,
    /// The list is back to front: each item hides what is behind it by its
    /// coverage.
    Stack,
    /// What came before, only where this item is.
    Mask,
    /// What came before, only where this item is not.
    Cut,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WarpPipeline {
    pub source: Source,
    pub ops: Vec<WarpOp>,
}

impl WarpPipeline {
    /// The picture as it came in, graded, and nothing else:
    /// `Scene | ColorGrade { … }`.
    pub fn only_grades(&self) -> bool {
        matches!(self.source, Source::Scene | Source::SceneOf(_))
            && !self.ops.is_empty()
            && self.ops.iter().all(|op| matches!(op, WarpOp::ColorGrade(_)))
    }
}

/// One phase of a warp `Seq`: a sub-pipeline plus its length in top-level
/// `l` units. Defaults to length 1 if no `| Lm N` is supplied.
///
/// `explicit_length` distinguishes "user wrote `| Lm 1`" (true) from
/// "grammar synthesised the default" (false) — the promote-pass needs
/// this to know whether `length` corresponds to a real numeric token in
/// the source file. Without it, every phase that omits Lm would push a
/// phantom literal into the source-walker's expectation and desync.
#[derive(Debug, Clone, PartialEq)]
pub struct SeqPhase {
    pub ops: Vec<WarpOp>,
    pub length: WarpExpr,
    pub explicit_length: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WarpDef {
    pub name: String,
    /// `fields { water: A, organism: Sy }` — composer-chosen names for
    /// channels. Empty when the block is absent. Names are usable anywhere a
    /// channel selector or a field expression appears in this def.
    ///
    /// THE BLOCK NAMES CHANNELS; IT DOES NOT CHOOSE A BUFFER. The right-hand
    /// side does that, via `chan_var` — `A` is the visible buffer's alpha,
    /// `Sy` is the state texture's y. Spelled `state { … }` this reads as
    /// though the block selects the state buffer, and it does not: of the 36
    /// defs in the corpus that use it, seventeen name only VISIBLE channels.
    /// `fields` is the honest keyword; `state` remains an alias so those
    /// seventeen keep working. The field name here is unchanged because
    /// renaming it would touch every consumer for no behaviour.
    pub state_names: Vec<(String, Chan)>,
    pub pipeline: WarpPipeline,
}

// ---------------------------------------------------------------------------
// THE ONE WALKER
// ---------------------------------------------------------------------------

/// A child of an op: either a whole sub-pipeline (a compositor's operand) or a
/// bare op list (a `Seq` phase, an `Overlay` layer, a `Relax` body).
pub enum Nested<'a> {
    Pipeline(&'a WarpPipeline),
    Ops(&'a [WarpOp]),
}

/// Visit every sub-structure an op contains.
///
/// THIS MATCH IS EXHAUSTIVE ON PURPOSE — no `_` arm. Adding a nesting op used
/// to mean remembering nine hand-synced walkers, of which only four were
/// compiler-enforced; the other five had `_ => {}` and silently did nothing,
/// so a new verb would work everywhere except inside `Iterate`, or be
/// invisible to the stability lint, or `FitLength` would not descend into it.
/// Every one of those bugs is "someone forgot a match arm in a file they were
/// not editing". Now there is one arm to forget, and the compiler catches it.
pub fn for_each_child<'a>(op: &'a WarpOp, f: &mut dyn FnMut(Nested<'a>)) {
    match op {
        WarpOp::Max(sub)
        | WarpOp::Multiply(sub)
        | WarpOp::Add(sub)
        | WarpOp::Modulate(sub, _)
        | WarpOp::Iterate(_, sub) => f(Nested::Pipeline(sub)),
        WarpOp::Overlay { layers, .. } => {
            for l in layers {
                f(Nested::Ops(l));
            }
        }
        WarpOp::Seq { phases } => {
            for p in phases {
                f(Nested::Ops(&p.ops));
            }
        }
        WarpOp::Relax { body, .. } => f(Nested::Ops(body)),

        // Leaves. Listed rather than caught by `_` so a NEW op has to say
        // which it is.
        WarpOp::Scale { .. }
        | WarpOp::Rotate { .. }
        | WarpOp::Scroll { .. }
        | WarpOp::Decay { .. }
        | WarpOp::Knee { .. }
        | WarpOp::Gain { .. }
        | WarpOp::Cover { .. }
        | WarpOp::Life { .. }
        | WarpOp::Tint { .. }
        | WarpOp::Blur { .. }
        | WarpOp::Raking { .. }
        | WarpOp::Shade { .. }
        | WarpOp::Relief { .. }
        | WarpOp::Stain { .. }
        | WarpOp::Watercolor { .. }
        | WarpOp::Diffuse { .. }
        | WarpOp::Advect { .. }
        | WarpOp::Force { .. }
        | WarpOp::DecayField { .. }
        | WarpOp::Set { .. }
        | WarpOp::Deposit { .. }
        | WarpOp::Propagate { .. }
        | WarpOp::Flow { .. }
        | WarpOp::Raymarch { .. }
        | WarpOp::Persist { .. }
        | WarpOp::Bloom { .. }
        | WarpOp::ColorGrade(_)
        | WarpOp::Lay { .. }
        | WarpOp::Paint { .. }
        | WarpOp::Opaque { .. }
        | WarpOp::Raw { .. }
        | WarpOp::FitLength { .. }
        | WarpOp::AsIs { .. }
        | WarpOp::Mute { .. } => {}
    }
}

/// Depth-first over every op in a pipeline, including nested ones.
pub fn visit_ops<'a>(ops: &'a [WarpOp], f: &mut dyn FnMut(&'a WarpOp)) {
    for op in ops {
        f(op);
        for_each_child(op, &mut |child| match child {
            Nested::Pipeline(p) => visit_ops(&p.ops, f),
            Nested::Ops(o) => visit_ops(o, f),
        });
    }
}

/// True if any op in the pipeline (at any depth) satisfies `pred`.
pub fn any_op(ops: &[WarpOp], pred: &mut dyn FnMut(&WarpOp) -> bool) -> bool {
    let mut found = false;
    visit_ops(ops, &mut |op| {
        if pred(op) {
            found = true;
        }
    });
    found
}

/// Mutable twin of [`Nested`].
pub enum NestedMut<'a> {
    Pipeline(&'a mut WarpPipeline),
    Ops(&'a mut Vec<WarpOp>),
}

/// Mutable twin of [`for_each_child`]. Also exhaustive, for the same reason —
/// the rewrite passes (`fit_length`, the resolve passes) forget nesting sites
/// exactly as readily as the read-only ones do.
pub fn for_each_child_mut<'a>(op: &'a mut WarpOp, f: &mut dyn FnMut(NestedMut<'a>)) {
    match op {
        WarpOp::Max(sub)
        | WarpOp::Multiply(sub)
        | WarpOp::Add(sub)
        | WarpOp::Modulate(sub, _)
        | WarpOp::Iterate(_, sub) => f(NestedMut::Pipeline(sub)),
        WarpOp::Overlay { layers, .. } => {
            for l in layers.iter_mut() {
                f(NestedMut::Ops(l));
            }
        }
        WarpOp::Seq { phases } => {
            for p in phases.iter_mut() {
                f(NestedMut::Ops(&mut p.ops));
            }
        }
        WarpOp::Relax { body, .. } => f(NestedMut::Ops(body)),
        WarpOp::Scale { .. }
        | WarpOp::Rotate { .. }
        | WarpOp::Scroll { .. }
        | WarpOp::Decay { .. }
        | WarpOp::Knee { .. }
        | WarpOp::Gain { .. }
        | WarpOp::Cover { .. }
        | WarpOp::Life { .. }
        | WarpOp::Tint { .. }
        | WarpOp::Blur { .. }
        | WarpOp::Raking { .. }
        | WarpOp::Shade { .. }
        | WarpOp::Relief { .. }
        | WarpOp::Stain { .. }
        | WarpOp::Watercolor { .. }
        | WarpOp::Diffuse { .. }
        | WarpOp::Advect { .. }
        | WarpOp::Force { .. }
        | WarpOp::DecayField { .. }
        | WarpOp::Set { .. }
        | WarpOp::Deposit { .. }
        | WarpOp::Propagate { .. }
        | WarpOp::Flow { .. }
        | WarpOp::Raymarch { .. }
        | WarpOp::Persist { .. }
        | WarpOp::Bloom { .. }
        | WarpOp::ColorGrade(_)
        | WarpOp::Lay { .. }
        | WarpOp::Paint { .. }
        | WarpOp::Opaque { .. }
        | WarpOp::Raw { .. }
        | WarpOp::FitLength { .. }
        | WarpOp::AsIs { .. }
        | WarpOp::Mute { .. } => {}
    }
}

// ---------------------------------------------------------------------------
// THE ONE OPERAND WALKER
// ---------------------------------------------------------------------------

/// How an op touches a channel: as the field it WRITES, or as something it
/// READS (a velocity source, a gate, a height field).
///
/// The distinction is not cosmetic. `Advect RGB by grad(height)` writes the
/// VISIBLE buffer and reads the STATE one, and a reader that cannot tell the
/// two positions apart cannot see that the line crosses buffers at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChanRole {
    /// The field this op assigns to. `Diffuse f` reads `f` too — it is
    /// reported as a Write, because same-buffer self-reads are not a fact
    /// anyone needs.
    Write,
    /// A channel this op reads and does not write.
    Read,
}

/// A leaf argument of an op: a channel selector (with its role) or an
/// expression. Sub-pipelines and op lists are NOT operands — those are
/// [`Nested`], and the two walkers are meant to be used together.
pub enum Operand<'a> {
    Chan(&'a Chan, ChanRole),
    Expr(&'a WarpExpr),
}

/// Visit every channel selector and every expression an op holds DIRECTLY
/// (not through a sub-pipeline).
///
/// EXHAUSTIVE, no `_` arm, for the same reason as [`for_each_child`]: the
/// resolve passes and the field table both need "where are the channels in an
/// op", and hand-syncing that answer across files is how `slope(h)` came to
/// silently read a default channel. One arm to forget, and the compiler
/// catches it.
///
/// `Lay` and `Paint` hold no `Chan` and appear here as expressions only —
/// their channels (`Sxyz`/`Sw`) are hardcoded in the emitter, which is a real
/// asymmetry and is documented at the ops themselves.
pub fn for_each_operand<'a>(op: &'a WarpOp, f: &mut dyn FnMut(Operand<'a>)) {
    let e = |x: &'a WarpExpr, f: &mut dyn FnMut(Operand<'a>)| f(Operand::Expr(x));
    let src = |s: &'a FieldSrc, f: &mut dyn FnMut(Operand<'a>)| match s {
        FieldSrc::Grad(c) | FieldSrc::Lap(c) | FieldSrc::Field(c) => {
            f(Operand::Chan(c, ChanRole::Read))
        }
    };
    match op {
        // Single-expression ops.
        WarpOp::Scale(x)
        | WarpOp::Rotate(x)
        | WarpOp::Decay(x)
        | WarpOp::Knee(x)
        | WarpOp::Gain(x)
        | WarpOp::Cover(x)
        | WarpOp::Life(x)
        | WarpOp::Blur(x)
        | WarpOp::Iterate(x, _)
        | WarpOp::Modulate(_, x)
        | WarpOp::Relax { steps: x, .. } => e(x, f),

        WarpOp::Scroll(a, b)
        | WarpOp::Raymarch { fog: a, gain: b }
        | WarpOp::Bloom { threshold: a, strength: b } => {
            e(a, f);
            e(b, f);
        }

        WarpOp::ColorGrade(keys) => {
            for (_, x) in keys {
                e(x, f);
            }
        }

        WarpOp::Tint(a, b, c) | WarpOp::Lay { keep: a, gain: b, cap: c } => {
            e(a, f);
            e(b, f);
            e(c, f);
        }

        WarpOp::Relief { height, lx, ly, ambient } => {
            e(height, f);
            e(lx, f);
            e(ly, f);
            e(ambient, f);
        }
        WarpOp::Stain { r, g, b, strength, opacity } => {
            e(r, f);
            e(g, f);
            e(b, f);
            e(strength, f);
            e(opacity, f);
        }
        WarpOp::Watercolor { wetness, drying, bleed, deposit, lift } => {
            e(wetness, f);
            e(drying, f);
            e(bleed, f);
            e(deposit, f);
            e(lift, f);
        }
        // A phase's OPS are a child; its LENGTH is an operand of the Seq.
        WarpOp::Seq { phases } => {
            for p in phases {
                e(&p.length, f);
            }
        }

        // Channel-bearing ops — the substance verbs and raking light.
        WarpOp::Raking { from, depth, .. } => {
            f(Operand::Chan(from, ChanRole::Read));
            e(depth, f);
        }
        WarpOp::Diffuse { field, rate, gated } => {
            f(Operand::Chan(field, ChanRole::Write));
            if let Some(g) = gated {
                f(Operand::Chan(g, ChanRole::Read));
            }
            e(rate, f);
        }
        WarpOp::Advect { field, by, amount, blend } => {
            f(Operand::Chan(field, ChanRole::Write));
            src(by, f);
            e(amount, f);
            e(blend, f);
        }
        WarpOp::Force { field, from, gain } => {
            f(Operand::Chan(field, ChanRole::Write));
            src(from, f);
            e(gain, f);
        }
        WarpOp::DecayField { field, by } => {
            f(Operand::Chan(field, ChanRole::Write));
            e(by, f);
        }
        WarpOp::Set { field, value } => {
            f(Operand::Chan(field, ChanRole::Write));
            for v in value {
                e(v, f);
            }
        }
        WarpOp::Deposit { field, gain, grain, cap } => {
            f(Operand::Chan(field, ChanRole::Write));
            e(gain, f);
            e(grain, f);
            e(cap, f);
        }
        WarpOp::Propagate { field, step, dry } => {
            f(Operand::Chan(field, ChanRole::Write));
            e(step, f);
            e(dry, f);
        }
        WarpOp::Flow { field, x, y, gated } => {
            f(Operand::Chan(field, ChanRole::Write));
            if let Some(g) = gated {
                f(Operand::Chan(g, ChanRole::Read));
            }
            e(x, f);
            e(y, f);
        }

        // Operand-free. Listed rather than caught by `_` so a NEW op has to
        // say it holds nothing.
        WarpOp::Max(_)
        | WarpOp::Add(_)
        | WarpOp::Multiply(_)
        | WarpOp::Overlay { .. }
        | WarpOp::Paint(_)
        | WarpOp::Persist
        | WarpOp::Shade { .. }
        | WarpOp::Opaque
        | WarpOp::Raw(_)
        | WarpOp::FitLength(_)
        | WarpOp::AsIs
        | WarpOp::Mute => {}
    }
}

/// Mutable twin of [`Operand`].
pub enum OperandMut<'a> {
    Chan(&'a mut Chan, ChanRole),
    Expr(&'a mut WarpExpr),
}

/// Mutable twin of [`for_each_operand`] — what the resolve passes rewrite
/// through. Also exhaustive, same reason.
pub fn for_each_operand_mut<'a>(op: &'a mut WarpOp, f: &mut dyn FnMut(OperandMut<'a>)) {
    fn e<'a>(x: &'a mut WarpExpr, f: &mut dyn FnMut(OperandMut<'a>)) {
        f(OperandMut::Expr(x))
    }
    fn src<'a>(s: &'a mut FieldSrc, f: &mut dyn FnMut(OperandMut<'a>)) {
        match s {
            FieldSrc::Grad(c) | FieldSrc::Lap(c) | FieldSrc::Field(c) => {
                f(OperandMut::Chan(c, ChanRole::Read))
            }
        }
    }
    match op {
        WarpOp::Scale(x)
        | WarpOp::Rotate(x)
        | WarpOp::Decay(x)
        | WarpOp::Knee(x)
        | WarpOp::Gain(x)
        | WarpOp::Cover(x)
        | WarpOp::Life(x)
        | WarpOp::Blur(x)
        | WarpOp::Iterate(x, _)
        | WarpOp::Modulate(_, x)
        | WarpOp::Relax { steps: x, .. } => e(x, f),

        WarpOp::Scroll(a, b)
        | WarpOp::Raymarch { fog: a, gain: b }
        | WarpOp::Bloom { threshold: a, strength: b } => {
            e(a, f);
            e(b, f);
        }

        WarpOp::ColorGrade(keys) => {
            for (_, x) in keys {
                e(x, f);
            }
        }

        WarpOp::Tint(a, b, c) | WarpOp::Lay { keep: a, gain: b, cap: c } => {
            e(a, f);
            e(b, f);
            e(c, f);
        }

        WarpOp::Relief { height, lx, ly, ambient } => {
            e(height, f);
            e(lx, f);
            e(ly, f);
            e(ambient, f);
        }
        WarpOp::Stain { r, g, b, strength, opacity } => {
            e(r, f);
            e(g, f);
            e(b, f);
            e(strength, f);
            e(opacity, f);
        }
        WarpOp::Watercolor { wetness, drying, bleed, deposit, lift } => {
            e(wetness, f);
            e(drying, f);
            e(bleed, f);
            e(deposit, f);
            e(lift, f);
        }
        WarpOp::Seq { phases } => {
            for p in phases.iter_mut() {
                e(&mut p.length, f);
            }
        }

        WarpOp::Raking { from, depth, .. } => {
            f(OperandMut::Chan(from, ChanRole::Read));
            e(depth, f);
        }
        WarpOp::Diffuse { field, rate, gated } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            if let Some(g) = gated {
                f(OperandMut::Chan(g, ChanRole::Read));
            }
            e(rate, f);
        }
        WarpOp::Advect { field, by, amount, blend } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            src(by, f);
            e(amount, f);
            e(blend, f);
        }
        WarpOp::Force { field, from, gain } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            src(from, f);
            e(gain, f);
        }
        WarpOp::DecayField { field, by } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            e(by, f);
        }
        WarpOp::Set { field, value } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            for v in value.iter_mut() {
                e(v, f);
            }
        }
        WarpOp::Deposit { field, gain, grain, cap } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            e(gain, f);
            e(grain, f);
            e(cap, f);
        }
        WarpOp::Propagate { field, step, dry } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            e(step, f);
            e(dry, f);
        }
        WarpOp::Flow { field, x, y, gated } => {
            f(OperandMut::Chan(field, ChanRole::Write));
            if let Some(g) = gated {
                f(OperandMut::Chan(g, ChanRole::Read));
            }
            e(x, f);
            e(y, f);
        }

        WarpOp::Max(_)
        | WarpOp::Add(_)
        | WarpOp::Multiply(_)
        | WarpOp::Overlay { .. }
        | WarpOp::Paint(_)
        | WarpOp::Persist
        | WarpOp::Shade { .. }
        | WarpOp::Opaque
        | WarpOp::Raw(_)
        | WarpOp::FitLength(_)
        | WarpOp::AsIs
        | WarpOp::Mute => {}
    }
}
