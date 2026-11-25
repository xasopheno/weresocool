use crate::generation::{parsed_to_render, RenderReturn, RenderType};
use std::path::PathBuf;
use weresocool_error::Error;
use weresocool_parser::parser::{filename_to_vec_string, language_to_vec_string, parse_file};
use weresocool_shared::{timing_now, timing_print};

pub enum InputType<'a> {
    Filename(&'a str),
    Language(&'a str),
}

pub trait Interpretable {
    fn make(
        &self,
        target: RenderType,
        working_path: Option<PathBuf>,
    ) -> Result<RenderReturn, Error>;
}

impl InputType<'_> {
    /// The file this input is, when it is one. A parse error names it, and
    /// an in-memory snippet has no file to name.
    fn file(&self) -> Option<&str> {
        match self {
            InputType::Filename(filename) => Some(filename),
            InputType::Language(_) => None,
        }
    }
}

/// The whole text of a piece as written, the directory its `use` imports
/// start from, and its path on disk when it has one.
fn read_as_written(input: &InputType) -> Result<(String, PathBuf, Option<PathBuf>), Error> {
    match input {
        InputType::Filename(filename) => {
            let raw = std::fs::read_to_string(filename)
                .map_err(|_| Error::with_msg(format!("File not found: {}", filename)))?;
            let path = PathBuf::from(filename);
            let base = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            Ok((raw, base, Some(path)))
        }
        InputType::Language(language) => Ok((language.to_string(), PathBuf::from("."), None)),
    }
}

impl Interpretable for InputType<'_> {
    /// The front door: [`preprocess_for_audio`], then the audio grammar.
    ///
    /// On plain audio every stage of the front end passes the text through;
    /// on a kintaro composition it inlines `use` imports, injects DAW layers,
    /// expands parameterized defs and strips the visual blocks. The grammar
    /// carries no strippers of its own: this is the one place.
    fn make(
        &self,
        target: RenderType,
        working_path: Option<PathBuf>,
    ) -> Result<RenderReturn, Error> {
        let read_start = timing_now!();
        let (raw, base_dir, socool_path) = read_as_written(self)?;
        timing_print!("[Interpretable] Read file: {:?}", read_start.elapsed());
        weresocool_instrument::plugin_knob_ranges_from_units();
        weresocool_instrument::sample_lengths_from_files();
        if socool_path.is_some() {
            weresocool_instrument::set_plugin_state_dir(&base_dir.canonicalize().unwrap_or_else(|_| base_dir.clone()));
        }

        let audio = preprocess_for_audio(&raw, &base_dir, socool_path.as_deref())?;
        render_audio_lines(
            language_to_vec_string(&audio.source),
            self.file(),
            target,
            working_path,
            audio.recordings,
        )
    }
}

/// Parse and render text the audio grammar can already read, WITHOUT the
/// front end: no imports inlined, no visual blocks stripped, no DAW sidecar
/// loaded. For a host that has run those steps itself (kintaro runs them one
/// by one because it also wants the visual ASTs) and for plain audio text.
///
/// `recordings` are seeded so that `Perform("name")` ops resolve during
/// normalization. Unresolved names are not an error: they come back via
/// `Defs::pending_performs` on the returned
/// `RenderReturn::NfBasisAndTable(_, _, defs)`.
pub fn make_already_preprocessed(
    input: &InputType,
    target: RenderType,
    working_path: Option<PathBuf>,
    recordings: weresocool_ast::RecordingRegistry,
) -> Result<RenderReturn, Error> {
    let lines = match input {
        InputType::Filename(filename) => filename_to_vec_string(filename)?,
        InputType::Language(language) => language_to_vec_string(language),
    };
    render_audio_lines(lines, input.file(), target, working_path, recordings)
}

/// The name hosts know [`make_already_preprocessed`] by.
pub fn make_with_recordings(
    input: &InputType,
    target: RenderType,
    working_path: Option<PathBuf>,
    recordings: weresocool_ast::RecordingRegistry,
) -> Result<RenderReturn, Error> {
    make_already_preprocessed(input, target, working_path, recordings)
}

/// What every door ends in: the audio grammar over `lines`, then the render.
///
/// `file` is the path a parse error points at (`file:line:col`); text with
/// no file is called `Language` and its errors carry no header. The
/// recordings go in as the starting definitions, so they are there when the
/// piece is normalized.
fn render_audio_lines(
    lines: Vec<String>,
    file: Option<&str>,
    target: RenderType,
    working_path: Option<PathBuf>,
    recordings: weresocool_ast::RecordingRegistry,
) -> Result<RenderReturn, Error> {
    let mut seed_defs = weresocool_ast::Defs::default();
    seed_defs.recordings = recordings;

    let parse_start = timing_now!();
    let parsed_composition =
        parse_file(lines, Some(seed_defs), working_path, file.map(str::to_string))?;
    timing_print!("[Interpretable] parse_file: {:?}", parse_start.elapsed());

    let render_start = timing_now!();
    let result = parsed_to_render(file.unwrap_or("Language"), parsed_composition, target);
    timing_print!("[Interpretable] parsed_to_render: {:?}", render_start.elapsed());
    result
}

// ─── kintaro-DSL compositions ───────────────────────────────────────

/// The audio half of a preprocessed kintaro composition: what the socool
/// grammar parses.
pub struct AudioSource {
    /// weresocool-ready source — `use` imports inlined, DAW layers injected,
    /// parameterized defs expanded, all kintaro DSL blocks stripped.
    pub source: String,
    /// Recordings that resolve `Perform("name")` ops during normalization.
    /// Hand to [`make_already_preprocessed`].
    pub recordings: weresocool_ast::RecordingRegistry,
}

/// Append `mediums.socool` from `base_dir`, under the same two rules kintaro's
/// `with_prelude` follows.
///
/// APPENDED, not prepended: a piece's own byte offsets have to stay stable,
/// because the tweak panel writes edits back at recorded spans in the piece
/// file. Templates are position-independent, so the end is as good as the
/// start.
#[cfg(not(target_arch = "wasm32"))]
fn with_medium_library(source: String, base_dir: &std::path::Path) -> String {
    // A piece that imports the library explicitly already has it; appending
    // again gives every template a duplicate twin.
    if source.contains("use \"mediums\"") {
        return source;
    }
    // And rendering the library ITSELF must not append it to itself — keyed on
    // the banner rather than the filename, because it can arrive either way.
    if source.contains("MEDIUMS — the standard library of canvases.") {
        return source;
    }
    match std::fs::read_to_string(base_dir.join("mediums.socool")) {
        Ok(lib) => format!("{source}\n{lib}"),
        Err(_) => source,
    }
}

/// wasm has no filesystem; the browser host supplies the library itself.
#[cfg(target_arch = "wasm32")]
fn with_medium_library(source: String, _base_dir: &std::path::Path) -> String {
    source
}

/// The text the audio grammar parses, made from a piece as written.
///
/// A thin caller of the one front end, `weresocool_parser::front_end`, which
/// owns the list of stages and of def kinds. What is this host's own sits
/// between the front end's two calls:
///
/// ```text
/// raw source
///   → front_end::inline_imports   (`use "std/warp"` → inlined text)
///   → daw::injection_for + apply  (recorded layers → __layer defs + registry)
///   → with_medium_library         (`mediums.socool` from beside the piece)
///   → front_end::run              (every rewrite, every def kind, layer stubs)
/// ```
///
/// `base_dir` anchors `use` imports (usually the composition's directory);
/// `socool_path` enables the `.socool.daw/` sidecar (recorded layers + named
/// recordings) and should be the on-disk path when there is one. Audio-only
/// hosts (the Logic AU plugin) chain this into [`make_already_preprocessed`];
/// kintaro calls the same front end and keeps the visual ASTs it returns.
pub fn preprocess_for_audio(
    raw: &str,
    base_dir: &std::path::Path,
    socool_path: Option<&std::path::Path>,
) -> Result<AudioSource, Error> {
    use weresocool_parser::front_end;

    let source = front_end::inline_imports(raw, base_dir).map_err(shown_to_the_terminal)?;

    #[cfg(not(target_arch = "wasm32"))]
    let (source, recordings) = match socool_path {
        Some(path) => {
            let injection = crate::daw::injection_for(path);
            (
                crate::daw::apply_injection(&source, &injection),
                injection.registry,
            )
        }
        None => (source, weresocool_ast::RecordingRegistry::new()),
    };
    // wasm has no filesystem — no DAW sidecar to load.
    #[cfg(target_arch = "wasm32")]
    let (source, recordings) = {
        let _ = socool_path;
        (source, weresocool_ast::RecordingRegistry::new())
    };

    // THE MEDIUM LIBRARY IS PART OF THE LANGUAGE, so this door has to open it
    // too.
    //
    // Adding the missing extractor kind closed half the gap between this
    // function and kintaro's `visual_front_end`; this is the other half.
    // kintaro opens with `with_prelude`, appending `mediums.socool` so a piece
    // can call `watercolor(…)` or paint on `linen` without saying where either
    // came from. This door did not, and `dsl_params::expand` short-circuits on
    // an empty template map — so the call sailed through to the audio grammar:
    //
    //     weresocool print --wav jdbeck_lib.socool
    //     Parse error: Unexpected Token, line 220, column 22
    //
    // on `| watercolor(0.55, …)`, in a piece that renders perfectly.
    //
    // Read from `base_dir` — the composition's own directory — because the
    // library is a file that ships next to the pieces. kintaro additionally
    // carries an embedded copy for when there is no file; that is kintaro's
    // to own, and a missing library here simply means no prelude, which is
    // exactly what a plain audio piece wants.
    let source = with_medium_library(source, base_dir);

    let front = front_end::run(&source, front_end::Options::for_audio())
        .map_err(shown_to_the_terminal)?;

    Ok(AudioSource {
        source: front.audio_source,
        recordings,
    })
}

/// A front-end error as this door has always answered it: the full report
/// (file, line, column, a caret under the place) printed to stderr, and an
/// error that only has to say which kind of block failed. An error with no
/// report is its own one line.
fn shown_to_the_terminal(error: weresocool_parser::front_end::FrontEndError) -> Error {
    match &error.report {
        Some(report) => {
            eprint!("{report}");
            Error::with_msg(format!(
                "{} block failed to parse (see report above)",
                error.stage.label()
            ))
        }
        None => Error::with_msg(error.to_string()),
    }
}
