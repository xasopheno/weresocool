//! THE ONE FRONT END of the language: every source-to-source stage that runs
//! before the audio grammar, in the one order they run in.
//!
//! Two hosts read a piece. The audio side (`weresocool::interpretable::
//! preprocess_for_audio`) wants only the text the audio grammar parses; the
//! visual renderer (kintaro) wants that text and everything that was taken
//! out of it on the way. They used to run the stages separately and had to
//! list every def kind in lockstep. A kind one of them had not learned did
//! not degrade: the audio grammar has no rule for the keyword, so the export
//! died on a piece that rendered perfectly. That happened three times.
//!
//! [`Stage::ALL`] is the list, and it is the only one. [`run`] walks it, so a
//! def kind is known to every host or to none.
//!
//! ```text
//! as written
//!   → inline_imports          `use "std/warp"` becomes the text it names
//!   · the host's own stages   DAW layers, the medium library
//!   → run
//!       surface spelling      old spellings refused, `Draw { … }` lowered
//!       templates             parameterized defs become specialized defs
//!       let bindings          `let` preludes inside visual bodies
//!       draw composition      a draw naming a draw is spliced in
//!       colors                `NAME = { Color [ … ] }` becomes `Color [ … ]`
//!       lights, cameras, canvases, texts, warps, draws, surfaces, layers
//!                             each kind parsed and blanked byte for byte
//!       palette               the wrapper removed, its sounds hoisted
//!       layer stubs           every warp and layer name becomes a term
//! ```
//!
//! Nothing here prints. A stage that fails returns a [`FrontEndError`]
//! carrying the report a person reads; showing it is the host's to do.

use crate::camera::ast::CameraDef;
use crate::canvas::ast::CanvasDef;
use crate::dsl_extract::DefError;
use crate::dsl_parse_error::{byte_to_line_col, DslParseError};
use crate::dsl_params::Origin;
use crate::layer::LayerExtract;
use crate::light::ast::LightDef;
use crate::palette::PaletteExtract;
use crate::surface_dsl::preprocess::SurfacePreprocessed;
use crate::text_def::ast::TextDef;
use crate::{
    camera, canvas, color_def, draw, dsl_compose, dsl_imports, dsl_let, dsl_params, draw_warp_ops,
    layer, light, palette, surface_dsl, text_def, warp,
};
use std::path::Path;

/// One step of the front end. The order of [`Stage::ALL`] is the order they
/// run in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// `use "path"` lines replaced by the text they name.
    Imports,
    /// Old spellings refused, then `Draw { … }` and `Warp { … }` read into
    /// the form every later stage takes.
    SurfaceSpelling,
    /// Parameterized defs expanded into specialized defs.
    Templates,
    /// `let` preludes inside visual bodies.
    LetBindings,
    /// A draw that names another draw has it spliced in.
    DrawComposition,
    /// `NAME = { Color [ … ] }` defs and their `| NAME` uses.
    Colors,
    /// `NAME = { Light { … } }`.
    Lights,
    /// `camera NAME = { … }`.
    Cameras,
    /// `canvas NAME = { … }`.
    Canvases,
    /// `NAME = { Text { … } }`.
    Texts,
    /// Warps, with the `| name` routing that goes with them.
    Warps,
    /// Draws, with the `| name` routing that goes with them.
    Draws,
    /// `NAME = { Surface { … } }` and `| surface NAME`.
    Surfaces,
    /// `layer [NAME =] { … }` and `| name` attachments.
    Layers,
    /// The `palette { … }` wrapper.
    Palette,
    /// A term for every warp and layer name, appended.
    LayerStubs,
}

impl Stage {
    /// Every stage, in the order it runs. The one list of what the language
    /// has before the audio grammar.
    pub const ALL: [Stage; 16] = [
        Stage::Imports,
        Stage::SurfaceSpelling,
        Stage::Templates,
        Stage::LetBindings,
        Stage::DrawComposition,
        Stage::Colors,
        Stage::Lights,
        Stage::Cameras,
        Stage::Canvases,
        Stage::Texts,
        Stage::Warps,
        Stage::Draws,
        Stage::Surfaces,
        Stage::Layers,
        Stage::Palette,
        Stage::LayerStubs,
    ];

    /// The keyword of the def kind this stage takes out of the source, when
    /// it takes one out. None of these words may reach the audio grammar.
    pub fn keyword(self) -> Option<&'static str> {
        match self {
            Stage::Colors => Some("color"),
            Stage::Lights => Some("light"),
            Stage::Cameras => Some("camera"),
            Stage::Canvases => Some("canvas"),
            Stage::Texts => Some("text"),
            Stage::Warps => Some("warp"),
            Stage::Draws => Some("draw"),
            Stage::Surfaces => Some("surface"),
            Stage::Layers => Some("layer"),
            Stage::Palette => Some("palette"),
            Stage::Imports
            | Stage::SurfaceSpelling
            | Stage::Templates
            | Stage::LetBindings
            | Stage::DrawComposition
            | Stage::LayerStubs => None,
        }
    }

    /// What a person calls the thing this stage reads, as error messages
    /// have always named it.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Imports => "import",
            Stage::SurfaceSpelling => "spelling",
            Stage::Templates => "parameterized def",
            Stage::LetBindings => "let binding",
            Stage::DrawComposition => "draw composition",
            Stage::Colors => "color def",
            Stage::Lights => "light",
            Stage::Cameras => "camera",
            Stage::Canvases => "canvas",
            Stage::Texts => "text",
            Stage::Warps => "warp",
            Stage::Draws => "draw",
            Stage::Surfaces => "surface",
            Stage::Layers => "layer",
            Stage::Palette => "palette",
            Stage::LayerStubs => "layer stub",
        }
    }
}

/// Why a stage refused a piece.
#[derive(Debug, Clone)]
pub struct FrontEndError {
    /// The stage that refused.
    pub stage: Stage,
    /// The error in one line, as the stage's own error displays.
    pub message: String,
    /// The stage's own error in its debug form. Kept because the renderer's
    /// warp and draw messages have always been worded with it.
    pub detail: String,
    /// The full report for a terminal: the def named, the source lines, a
    /// caret under the place. Ends in a newline. The host prints it to
    /// stderr exactly as it is; `None` when the one-line message is all
    /// there is.
    pub report: Option<String>,
    /// The def the error is inside, when the stage knows.
    pub def_name: Option<String>,
    /// Line and column of the place, counted from one, within the text the
    /// def's own grammar was reading.
    pub line_column: Option<(usize, usize)>,
}

impl FrontEndError {
    fn in_one_line(stage: Stage, message: String) -> Self {
        FrontEndError {
            stage,
            detail: message.clone(),
            message,
            report: None,
            def_name: None,
            line_column: None,
        }
    }

    fn with_report(
        stage: Stage,
        error: &(impl std::fmt::Display + std::fmt::Debug),
        report: String,
        inside: Option<(&str, &DslParseError)>,
    ) -> Self {
        FrontEndError {
            stage,
            message: error.to_string(),
            detail: format!("{error:?}"),
            report: Some(report),
            def_name: inside.map(|(name, _)| name.to_string()),
            line_column: inside.and_then(|(_, parse)| line_and_column(parse)),
        }
    }

    fn of_def(stage: Stage, error: DefError) -> Self {
        let inside = match &error {
            DefError::Parse { name, err, .. } => Some((name.as_str(), err)),
            DefError::UnbalancedBraces { .. } => None,
        };
        Self::with_report(stage, &error, error.rendered(), inside)
    }

    fn of_warp(error: warp::PreprocessError) -> Self {
        let inside = match &error {
            warp::PreprocessError::Parse { name, err } => Some((name.as_str(), err)),
            _ => None,
        };
        Self::with_report(Stage::Warps, &DebugAsDisplay(&error), error.rendered(), inside)
    }

    fn of_draw(error: draw::PreprocessError) -> Self {
        let inside = match &error {
            draw::PreprocessError::Parse { name, err } => Some((name.as_str(), err)),
            draw::PreprocessError::UnbalancedBraces { .. } => None,
        };
        Self::with_report(Stage::Draws, &DebugAsDisplay(&error), error.rendered(), inside)
    }
}

/// The warp and draw errors have a debug form and no display form; their one
/// line is the debug form.
struct DebugAsDisplay<'a, E>(&'a E);

impl<E: std::fmt::Debug> std::fmt::Display for DebugAsDisplay<'_, E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl<E: std::fmt::Debug> std::fmt::Debug for DebugAsDisplay<'_, E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

fn line_and_column(parse: &DslParseError) -> Option<(usize, usize)> {
    let span = parse.byte_span.as_ref()?;
    let source = parse.source.as_deref()?;
    let (line, column) = byte_to_line_col(source, span.start);
    Some((line + 1, column + 1))
}

/// The one line the audio side has always answered with when no report was
/// printed: `import: …`, `layer block failed to parse: …`, and the spelling
/// message bare, because it already says where and what to write.
impl std::fmt::Display for FrontEndError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.stage {
            Stage::SurfaceSpelling => write!(f, "{}", self.message),
            stage if stage.keyword().is_some() && stage != Stage::Colors => {
                write!(f, "{} block failed to parse: {}", stage.label(), self.message)
            }
            stage => write!(f, "{}: {}", stage.label(), self.message),
        }
    }
}

impl std::error::Error for FrontEndError {}

/// What a host wants kept besides the audio source and the parsed defs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Keep the text as it stood between stages ([`StageSources`]). The
    /// renderer reads them (sliders save back to the file by byte offset);
    /// the audio side has no use for them and does not pay for the copies.
    pub keep_stage_sources: bool,
}

impl Options {
    /// For a host that only wants [`FrontEnd::audio_source`].
    pub fn for_audio() -> Self {
        Options { keep_stage_sources: false }
    }

    /// For a host that draws: everything is kept.
    pub fn for_visuals() -> Self {
        Options { keep_stage_sources: true }
    }
}

/// The text of a piece as it stood between stages. Every extraction blanks
/// byte for byte, so offsets into any of these from `expanded` on are
/// offsets into the same text.
#[derive(Debug, Clone, Default)]
pub struct StageSources {
    /// After the surface spelling is lowered and before any rewrite: the
    /// piece as written, in the form the scanners read.
    pub as_written: String,
    /// After templates are expanded; what [`FrontEnd::origin`] maps from.
    pub expanded: String,
    /// With the canvas blocks still in it (lights and cameras are blanked).
    pub before_canvases: String,
    /// With the warps still in it (lights, cameras, canvases and texts are
    /// blanked).
    pub before_warps: String,
}

/// Everything the front end made of a piece.
#[derive(Debug)]
pub struct FrontEnd {
    /// What the audio grammar parses: every def kind of [`Stage::ALL`] gone,
    /// the layer stubs appended.
    pub audio_source: String,
    /// Where each byte of the template-expanded text came from in the text
    /// handed to [`run`].
    pub origin: Origin,
    /// What each `color` name resolved to, in source order.
    pub colors: Vec<(String, Vec<String>)>,
    pub lights: Vec<LightDef>,
    pub cameras: Vec<CameraDef>,
    pub canvases: Vec<CanvasDef>,
    /// `(name, body span)` per canvas, in source order.
    pub canvas_body_spans: Vec<(String, (usize, usize))>,
    pub texts: Vec<TextDef>,
    pub warps: warp::Preprocessed,
    pub draws: draw::Preprocessed,
    pub surfaces: SurfacePreprocessed,
    pub layers: LayerExtract,
    pub palette: PaletteExtract,
    /// The text between stages, when [`Options::keep_stage_sources`] asked.
    pub sources: Option<StageSources>,
}

impl FrontEnd {
    /// Every name the layer stubs stand for: the warps, then the layers, in
    /// source order. Names holding `__` are the front end's own and get no
    /// stub.
    pub fn stubbed_names(&self) -> impl Iterator<Item = &str> {
        self.warps
            .warps
            .iter()
            .chain(self.layers.warp_defs.iter())
            .map(|def| def.name.as_str())
            .filter(|name| !name.contains("__"))
    }
}

/// The first stage: every `use "path"` replaced by the text it names, found
/// from `base_dir`.
///
/// Its own function because a host has stages of its own between this and
/// [`run`] (the DAW's recorded layers, the medium library), and a host
/// whose text is not a file has nothing to import from.
pub fn inline_imports(source: &str, base_dir: &Path) -> Result<String, FrontEndError> {
    dsl_imports::resolve(source, base_dir)
        .map_err(|message| FrontEndError::in_one_line(Stage::Imports, message))
}

/// [`inline_imports`], keeping the way back from the inlined text to the
/// files it was read from: what a host needs to write a number back where it
/// was written.
pub fn inline_imports_mapped(source: &str, base_dir: &Path) -> Result<dsl_imports::Inlined, FrontEndError> {
    dsl_imports::resolve_mapped(source, base_dir)
        .map_err(|message| FrontEndError::in_one_line(Stage::Imports, message))
}

/// Run every stage after [`inline_imports`], in order, once.
pub fn run(source: &str, options: Options) -> Result<FrontEnd, FrontEndError> {
    let mut piece = Piece { text: source.to_string(), options, ..Piece::default() };
    for stage in Stage::ALL {
        piece.pass(stage)?;
    }
    Ok(FrontEnd {
        audio_source: piece.text,
        origin: piece.origin,
        colors: piece.colors,
        lights: piece.lights,
        cameras: piece.cameras,
        canvases: piece.canvases,
        canvas_body_spans: piece.canvas_body_spans,
        texts: piece.texts,
        warps: piece.warps.expect("the warp stage ran"),
        draws: piece.draws.expect("the draw stage ran"),
        surfaces: piece.surfaces.expect("the surface stage ran"),
        layers: piece.layers.expect("the layer stage ran"),
        palette: piece.palette,
        sources: options.keep_stage_sources.then_some(piece.sources),
    })
}

/// A piece part-way through the stages: the text as it stands and what has
/// been taken out of it so far.
#[derive(Default)]
struct Piece {
    text: String,
    options: Options,
    origin: Origin,
    colors: Vec<(String, Vec<String>)>,
    lights: Vec<LightDef>,
    cameras: Vec<CameraDef>,
    canvases: Vec<CanvasDef>,
    canvas_body_spans: Vec<(String, (usize, usize))>,
    texts: Vec<TextDef>,
    warps: Option<warp::Preprocessed>,
    draws: Option<draw::Preprocessed>,
    surfaces: Option<SurfacePreprocessed>,
    layers: Option<LayerExtract>,
    palette: PaletteExtract,
    sources: StageSources,
}

impl Piece {
    /// The text as it stands now, for [`StageSources`]; empty when the host
    /// did not ask for them.
    fn snapshot(&self) -> String {
        if self.options.keep_stage_sources {
            self.text.clone()
        } else {
            String::new()
        }
    }

    /// One stage over the text as it stands.
    ///
    /// ORDER IS LOAD-BEARING. Rewrites come before extractions, so a
    /// template's body is real source before anything reads it: templates
    /// first (a binding may use a template's argument), then bindings, then
    /// composition (each def's bindings are resolved in its own body before
    /// it is spliced into another), then colors (so a `| zorn` never reaches
    /// an extractor looking for a warp). Leaves come before programs:
    /// nothing inside a warp or a draw refers to a light, a camera, a canvas
    /// or a text by keyword, so they go first and every later extractor
    /// stays unaware the words exist.
    ///
    /// Imports are [`inline_imports`], which the host runs before its own
    /// stages; there is nothing left of them to do here.
    fn pass(&mut self, stage: Stage) -> Result<(), FrontEndError> {
        let one_line = |message: String| FrontEndError::in_one_line(stage, message);
        match stage {
            Stage::Imports => {}
            Stage::SurfaceSpelling => {
                draw_warp_ops::check(&self.text).map_err(one_line)?;
                self.text = draw_warp_ops::lower(&self.text);
                self.sources.as_written = self.snapshot();
            }
            Stage::Templates => {
                let (text, origin) = dsl_params::expand_mapped(&self.text).map_err(one_line)?;
                self.text = text;
                self.origin = origin;
                self.sources.expanded = self.snapshot();
            }
            Stage::LetBindings => {
                self.text = dsl_let::expand(&self.text).map_err(one_line)?;
            }
            Stage::DrawComposition => {
                self.text = dsl_compose::expand(&self.text).map_err(one_line)?;
            }
            Stage::Colors => {
                let (text, colors) = color_def::expand_with_table(&self.text)
                    .map_err(|e| one_line(e.to_string()))?;
                self.text = text;
                self.colors = colors;
            }
            Stage::Lights => {
                let found = light::extract_lights(&self.text)
                    .map_err(|e| FrontEndError::of_def(stage, e))?;
                self.text = found.stripped;
                // A light is put on a picture as every def is put on
                // anything: by its name in the pipe. `| sun` is the warp
                // that shades by it, written after the piece's last byte so
                // nothing a person wrote moves. It lies `over` what is behind
                // it, by its cover: a shaded picture is a thing, not a glow.
                for light in found.lights.iter().filter(|l| !l.name.contains("__")) {
                    self.text.push_str(&format!("\nwarp {name} over={{ Scene | Shade {name} }}", name = light.name));
                }
                self.lights = found.lights;
            }
            Stage::Cameras => {
                let found = camera::extract_cameras(&self.text)
                    .map_err(|e| FrontEndError::of_def(stage, e))?;
                self.text = found.stripped;
                self.cameras = found.cameras;
            }
            Stage::Canvases => {
                self.sources.before_canvases = self.snapshot();
                let found = canvas::extract_canvases(&self.text)
                    .map_err(|e| FrontEndError::of_def(stage, e))?;
                self.text = found.stripped;
                self.canvases = found.canvases;
                self.canvas_body_spans = found.body_spans;
            }
            Stage::Texts => {
                let found = text_def::extract_texts(&self.text)
                    .map_err(|e| FrontEndError::of_def(stage, e))?;
                self.text = found.stripped;
                self.texts = found.texts;
            }
            Stage::Warps => {
                self.sources.before_warps = self.snapshot();
                let found = warp::extract_warps(&self.text).map_err(FrontEndError::of_warp)?;
                self.text = found.stripped.clone();
                self.warps = Some(found);
            }
            Stage::Draws => {
                let found = draw::extract_draws(&self.text).map_err(FrontEndError::of_draw)?;
                self.text = found.stripped.clone();
                self.draws = Some(found);
            }
            Stage::Surfaces => {
                let found = surface_dsl::extract_surfaces(&self.text)
                    .map_err(|e| FrontEndError::of_def(stage, e))?;
                self.text = found.stripped.clone();
                self.surfaces = Some(found);
            }
            Stage::Layers => {
                let found = layer::extract_layers(&self.text).map_err(one_line)?;
                self.text = found.stripped.clone();
                self.layers = Some(found);
            }
            Stage::Palette => {
                let found = palette::extract_palette(&self.text);
                self.text = found.stripped.clone();
                self.palette = found;
            }
            Stage::LayerStubs => {
                let warps = self.warps.iter().flat_map(|found| found.warps.iter());
                let layers = self.layers.iter().flat_map(|found| found.warp_defs.iter());
                for def in warps.chain(layers) {
                    if !def.name.contains("__") {
                        self.text
                            .push_str(&format!("\n{} = {{ Layer(\"{}\") }}", def.name, def.name));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A def of the kind `stage` takes out, written the way a piece writes
    /// it. Exhaustive on purpose: a new stage does not compile until someone
    /// says here whether it has a def kind of its own.
    fn a_def_of_the_kind(stage: Stage) -> Option<&'static str> {
        match stage {
            Stage::Colors => Some("zorn = { Color [#ff0000, #00ff00] }"),
            Stage::Lights => Some("sun = { Light { } }"),
            Stage::Cameras => Some("eye = { Camera { } }"),
            Stage::Canvases => Some("sheet = { Canvas { } }"),
            Stage::Texts => Some("word = { Text { \"HI\" } }"),
            Stage::Warps => Some("veil = { Warp { Blur(0.1) } }"),
            Stage::Draws => Some("ring = { Draw { Lm 12 } }"),
            Stage::Surfaces => Some("wall = { Surface { Plane(14, 14, 96) } }"),
            Stage::Layers => Some("behind = { Layer { Raw { color = vec4<f32>(0.0); } } }"),
            Stage::Palette => Some("palette { bell = { Fm 2 } }"),
            Stage::Imports
            | Stage::SurfaceSpelling
            | Stage::Templates
            | Stage::LetBindings
            | Stage::DrawComposition
            | Stage::LayerStubs => None,
        }
    }

    fn has_the_word(text: &str, word: &str) -> bool {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == word)
    }

    fn a_piece_with_a_def_of_every_kind() -> String {
        let mut piece = String::from("{ f: 220, l: 1, g: 1, p: 0 }\n");
        for stage in Stage::ALL {
            if let Some(def) = a_def_of_the_kind(stage) {
                piece.push_str(def);
                piece.push('\n');
            }
        }
        piece.push_str("voice = { Tm 1 | zorn | veil | ring }\nmain = { voice }\n");
        piece
    }

    #[test]
    fn no_def_kind_the_front_end_knows_reaches_the_audio_grammar() {
        let piece = a_piece_with_a_def_of_every_kind();
        let front = run(&piece, Options::for_audio()).expect("the piece is well formed");
        for stage in Stage::ALL {
            assert_eq!(
                stage.keyword().is_some(),
                a_def_of_the_kind(stage).is_some(),
                "{stage:?} names a keyword and this test has no def of its kind, or the reverse"
            );
            let Some(keyword) = stage.keyword() else { continue };
            assert!(
                has_the_word(&draw_warp_ops::lower(&piece), keyword),
                "the test piece has no `{keyword}` def, so it proves nothing about {stage:?}"
            );
            assert!(
                !has_the_word(&front.audio_source, keyword),
                "`{keyword}` is still in the audio source:\n{}",
                front.audio_source
            );
        }
        assert!(!has_the_word(&front.audio_source, "Warp"));
        assert!(!has_the_word(&front.audio_source, "Draw"));
    }

    #[test]
    fn a_brush_reaches_the_audio_grammar_no_more_than_a_draw_does() {
        let with = |block: &str| {
            format!(
                "{{ f: 220, l: 1, g: 1, p: 0 }}\nhalo = {{ {block} {{ Overlay 6 [Xa 0.1 | Rz 0..<1] }} }}\n\
                 main = {{ Seq [Fm 1, Fm 3/2] | {block} {{ let k = 2; Sm k }} | halo | ring(12, 0.1) | mirror() }}\n"
            )
        };
        let brushed = run(&with("Brush"), Options::for_audio()).expect("a Brush is read wherever a Draw is");
        let drawn = run(&with("Draw"), Options::for_audio()).unwrap();
        for word in ["Brush", "Draw", "draw", "Overlay", "Sm"] {
            assert!(!has_the_word(&brushed.audio_source, word), "`{word}` is still in the audio source:\n{}", brushed.audio_source);
        }
        assert!(!brushed.audio_source.contains(crate::draw::ast::ABOUT_NOTE_MARK), "{}", brushed.audio_source);
        let words = |source: &str| source.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(words(&brushed.audio_source), words(&drawn.audio_source), "the two blocks leave the same score behind");
        let seen = run(&with("Brush"), Options::for_visuals()).unwrap();
        assert_eq!(seen.audio_source, brushed.audio_source);
    }

    #[test]
    fn every_host_is_handed_the_same_audio_source() {
        let piece = a_piece_with_a_def_of_every_kind();
        let heard = run(&piece, Options::for_audio()).unwrap();
        let drawn = run(&piece, Options::for_visuals()).unwrap();
        assert_eq!(heard.audio_source, drawn.audio_source);
        assert!(heard.sources.is_none());
        assert!(drawn.sources.is_some());
    }

    #[test]
    fn every_def_that_was_taken_out_is_handed_back_parsed() {
        let front = run(&a_piece_with_a_def_of_every_kind(), Options::for_visuals()).unwrap();
        assert_eq!(front.colors.len(), 1);
        assert_eq!(front.lights.len(), 1);
        assert_eq!(front.cameras.len(), 1);
        assert_eq!(front.canvases.len(), 1);
        assert_eq!(front.texts.len(), 1);
        assert_eq!(front.warps.warps.len(), 2, "the warp, and the light as it is put on a picture");
        assert_eq!(front.draws.draws.len(), 1);
        assert_eq!(front.surfaces.surfaces.len(), 1);
        assert_eq!(front.layers.warp_defs.len(), 1);
        assert_eq!(front.palette.names, ["bell"]);
        assert_eq!(front.stubbed_names().collect::<Vec<_>>(), ["veil", "sun", "behind"]);
        assert!(front.audio_source.ends_with("\nbehind = { Layer(\"behind\") }"));
    }

    #[test]
    fn imports_are_the_first_stage_and_the_rest_follow_in_order() {
        assert_eq!(Stage::ALL[0], Stage::Imports);
        assert_eq!(Stage::ALL[Stage::ALL.len() - 1], Stage::LayerStubs);
        let mut seen = std::collections::HashSet::new();
        assert!(Stage::ALL.iter().all(|stage| seen.insert(*stage)), "a stage is listed twice");
    }

    #[test]
    fn a_def_that_does_not_parse_comes_back_as_a_report_and_nothing_is_printed() {
        let piece = "{ f: 220, l: 1, g: 1, p: 0 }\nsun = { Light { from: [[[ } }\nmain = { Tm 1 }\n";
        let error = run(piece, Options::for_audio()).unwrap_err();
        assert_eq!(error.stage, Stage::Lights);
        assert_eq!(error.def_name.as_deref(), Some("sun"));
        assert!(error.line_column.is_some());
        let report = error.report.expect("a parse error has a report");
        assert!(report.starts_with("[light] inside `light sun = { … }`:\n"));
        assert!(report.ends_with('\n'));
    }

    #[test]
    fn a_rewrite_that_refuses_is_named_by_what_it_rewrites() {
        let piece = "ring = { Draw { let = 3; Lm 12 } }\nmain = { Tm 1 }\n";
        let error = run(piece, Options::for_audio()).unwrap_err();
        assert_eq!(error.stage, Stage::LetBindings);
        assert_eq!(error.to_string(), "let binding: `let` must be followed by a name");
        assert!(error.report.is_none());
    }
}
