//! Reading a piece: the file and its imports in, a parsed composition or
//! a reported error out.
use crate::error_handling::{handle_parse_error, ExtractedParseError};
use crate::imports::{get_filepath_and_import_name, is_import};
use colored::*;
use num_rational::Rational64;
use path_clean::PathClean;
use weresocool_ast::color::ColorValue;
use weresocool_ast::{Defs, NormalForm, Normalize, Term};
use std::fs::File;
use std::io::prelude::*;
use std::io::BufReader;
use std::path::PathBuf;
use weresocool_error::{ColorError, Error, ParseError};
use weresocool_shared::{timing_now, timing_print};
use regex;
use super::socool;

/// How much stack the grammar is given. Its generated parser keeps every
/// rule's locals in one frame and recurses once per nesting of a piece: an
/// unoptimised build runs out of a test thread's two megabytes on a short
/// piece, and every rule added to the grammar makes the frame larger.
const ROOM_TO_RECURSE: usize = 64 << 20;

/// Run a whole reading of a piece on a stack of its own, on the same thread, so what the
/// thread holds (its thread-locals) is still there. Normalising a deeply
/// nested piece recurses the same way, so a test on a small thread may wrap
/// that in this too.
pub fn with_room_to_recurse<T>(parse: impl FnOnce() -> T) -> T {
    stacker::grow(ROOM_TO_RECURSE, parse)
}

/// What the grammar alone says about a piece that does not parse.
pub type GrammarError<'input> =
    lalrpop_util::ParseError<usize, lalrpop_util::lexer::Token<'input>, String>;

/// Read a score through the grammar alone, with room to recurse: no imports,
/// no presets, no colour pass. Tests that look at what the grammar builds
/// call this, because a test thread's own stack does not hold the grammar's
/// frames in an unoptimised build.
pub fn parse_score_with_room<'input>(
    defs: &mut Defs,
    source: &'input str,
) -> Result<Init, GrammarError<'input>> {
    with_room_to_recurse(|| socool::SoCoolParser::new().parse(defs, source))
}

#[derive(Clone, PartialEq, Debug)]
pub struct Init {
    pub f: Rational64,
    pub l: Rational64,
    pub g: Rational64,
    pub p: Rational64,
    /// The listener's frame: where an unplaced point sits. Absent → (0, 0, 1).
    pub x: Option<Rational64>,
    pub y: Option<Rational64>,
    pub z: Option<Rational64>,
    pub background_color: Option<ColorValue>,
    /// THE VISUAL BASIS — half-width and half-height of the frame, in the
    /// same spirit as `f`, `l`, `g` and `p` are the audio basis. A piece that
    /// declares `w: 16/9, h: 1` is saying where its edges are, so a visual
    /// op can name a PLACE: `Xa(1)` is the right edge, whatever the render
    /// resolution happens to be.
    ///
    /// Optional, and absent in every piece written before it existed — when
    /// it is absent the renderer keeps deriving the frame from resolution,
    /// exactly as it always has.
    pub w: Option<Rational64>,
    pub h: Option<Rational64>,
    /// Depth half-extent. This is a 3D space — marks travel in z (`Za`,
    /// `Direction`, the volume backend raymarches through it) — so the frame
    /// has three dimensions, not two.
    pub d: Option<Rational64>,
    /// WHERE THE LIGHT COMES FROM, as a direction in the same world the
    /// frame describes.
    ///
    /// A painting has one light and everything else is value. This is that
    /// light: any visual op that ramps along a direction and is not told
    /// which direction takes this one, so a piece can say `Gradient` and
    /// mean "lit the way this composition is lit". Absent → straight down
    /// the y axis, light from above, which is what every painting
    /// convention assumes unless told otherwise.
    pub light: Option<(Rational64, Rational64, Rational64)>,
    /// THE PIECE'S OWN SEED — `rand_seed: 42` in the header pins every
    /// `Choose` draw, so separate renders of the same file (audio stems,
    /// video) make the same decisions. Absent → fresh entropy per run: an
    /// unseeded piece stays truly random. The `WSC_SEED` env var, when
    /// set, overrides this, for auditioning seeds without editing the file.
    pub rand_seed: Option<u128>,
}

/// One optional header term. They are independent and order-free, so the
/// grammar collects them and the `Init` is folded together afterwards.
#[derive(Clone, PartialEq, Debug)]
pub enum HeaderTerm {
    X(Rational64),
    Y(Rational64),
    Z(Rational64),
    Bg(ColorValue),
    W(Rational64),
    H(Rational64),
    D(Rational64),
    Light(Rational64, Rational64, Rational64),
    Seed(u128),
}

#[derive(Clone, PartialEq, Debug)]
pub struct ParsedComposition {
    pub init: Init,
    pub defs: Defs,
}

fn process_op_table(mut defs: &mut Defs) -> Result<Defs, Error> {
    let mut result: Defs = Defs::default();
    result.colors = defs.colors.clone();

    let total_start = timing_now!();
    let mut op_count = 0;
    let mut nf_count = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let mut slowest_op: Option<(String, std::time::Duration)> = None;

    // Collect all (scope_name, name, term) tuples first to avoid borrow issues
    let entries: Vec<(String, String, Term)> = defs.ops.clone()
        .iter()
        .flat_map(|(scope_name, scope)| {
            scope.iter().map(move |(name, term)| {
                (scope_name.clone(), name.clone(), term.clone())
            })
        })
        .collect();

    for (scope_name, name, term) in entries {
        let op_start = timing_now!();
        match term {
            Term::Nf(nf) => {
                result.ops.insert(&scope_name, &name, Term::Nf(nf.to_owned()));
                nf_count += 1;
            }
            Term::Op(op) => {
                let mut nf = NormalForm::init();
                defs.playing = name == "main";
                let worked_out = op.apply_to_normal_form(&mut nf, &mut defs);
                defs.playing = false;
                worked_out?;
                // `From` is a grain's word. A def may hold it, to be used in
                // a pattern; a note the piece plays may not.
                let is_a_grain = |point: &weresocool_ast::PointOp| point.effects.iter().any(|e| matches!(e, weresocool_ast::EffectDef::Grain(g) if g.file.is_some() && g.rounds.is_empty()));
                if name == "main" && nf.operations.iter().flatten().any(|point| *point.from.numer() != 0 && !is_a_grain(point)) {
                    return Err(Error::with_msg("`From` is where a grain reads its recording: on a note that is a grain, Fm 1 | From 1/2 | Sample(\"take.wav\") | Grain, or in a grain's pattern, Grain [From Rr 0..1/2]. Where any other note reads its recording is Sample's own `from`"));
                }
                // Slowest-op tracking uses `elapsed` directly (not via timing_print!),
                // so it must be cfg-gated — std::time isn't available on wasm32.
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let elapsed = op_start.elapsed();
                    if elapsed > std::time::Duration::from_millis(100) {
                        timing_print!("[process_op_table] Op '{}' took {:?}", name, elapsed);
                    }
                    if slowest_op.as_ref().map_or(true, |(_, d)| elapsed > *d) {
                        slowest_op = Some((name.clone(), elapsed));
                    }
                }
                // The normalized form goes into `result` (what downstream
                // consumers read) but NOT back into `defs`.
                //
                // Writing it back memoized the def — and changed what the
                // language means. A def resolved to `Term::Nf` is applied by
                // `NormalForm * NormalForm`, which turns each op of the
                // running NF into its own VOICE. Every voice starts at zero,
                // so `Seq [...] | some_def` collapsed a sequence into a
                // stack: `Seq` of six ops then `| d` where `d = { Gm 1/2 }`
                // played 2 seconds of six simultaneous voices (clipping)
                // instead of 7 seconds of six successive ones. Inlining the
                // same `Gm 1/2` was correct, so naming a thing changed how it
                // sounded. Defs stay `Term::Op` here and are applied as
                // operations, which is what `Op::Id` has always meant.
                result.ops.insert(&scope_name, &name, Term::Nf(nf));
                op_count += 1;
            }
            Term::FunDef(fun) => {
                result.ops.insert(&scope_name, &name, Term::FunDef(fun.to_owned()));
            }
        };
    }

    timing_print!("[process_op_table] Total: {:?} ({} ops, {} pre-normalized)", total_start.elapsed(), op_count, nf_count);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((name, duration)) = slowest_op {
        timing_print!("[process_op_table] Slowest op: '{}' took {:?}", name, duration);
    }

    result.ops.stems = defs.ops.stems.to_owned();
    // Carry the recordings registry forward and surface any unresolved
    // `Perform("name")` names collected during normalization so the host
    // (kintaro's DAW) can pre-arm tracks for them.
    result.recordings = defs.recordings.clone();
    result.pending_performs = defs.pending_performs.clone();
    result.surface = defs.surface.clone();
    result.values = defs.values.clone();
    result.spans = defs.spans.clone();
    result.refs = defs.refs.clone();

    Ok(result)
}
pub fn read_file(filename: &str) -> Result<File, Error> {
    let f = File::open(filename);
    match f {
        Ok(f) => return Ok(f),
        _ => {
            println!(
                "{} {}\n",
                "\n        File not found:".red().bold(),
                filename.red().bold()
            );

            return Err(Error::with_msg(format!("File not found: {}", filename)));
        }
    };
}

pub fn filename_to_vec_string(filename: &str) -> Result<Vec<String>, Error> {
    let file = read_file(filename)?;
    let reader = BufReader::new(&file);
    Ok(reader
        .lines()
        .map(|line| line)
        .collect::<Result<Vec<_>, _>>()?)
}

pub fn language_to_vec_string(language: &str) -> Vec<String> {
    language.split('\n').map(|l| l.to_string()).collect()
}

/// Helper to count lines (1-based) before a given byte offset
/// Note: composition is built with a leading \n for each line, so newline count equals original line number
fn count_lines_before(text: &str, offset: usize) -> usize {
    text[..offset].chars().filter(|&c| c == '\n').count()
}

/// `wgsl { }` HAS LEFT THE LANGUAGE. What a mark does over its life is said
/// in a draw, with the same words. This only looks for a block still written
/// and says what to write instead; the source goes through unchanged. (A
/// block inside a comment is only text.)
pub fn reject_wgsl_blocks(composition: &str) -> Result<(), Error> {
    let re = regex::Regex::new(r"(?i)\bwgsl\s*\{").unwrap();
    for m in re.find_iter(composition) {
        let line_start = composition[..m.start()].rfind('\n').map_or(0, |i| i + 1);
        let before = &composition[line_start..m.start()];
        if before.contains("--") || before.contains("//") {
            continue;
        }
        return Err(ParseError {
            message: "`wgsl { … }` is gone — write `Draw { … }`. The words are the same, piped: \
                      `| Draw { Sm 0.3 | Vm 1/8 | Direction(0, 1, 0) | slew(0.2, 4) }`. \
                      `Time` is `Age` (0 to 1 over the mark's life), `Bm Slew(t, r)` is `slew(t, r)`, \
                      `Die` is `Lm` or `die(at)`."
                .to_string(),
            line: count_lines_before(composition, m.start()) + 1,
            column: m.start() - line_start + 1,
        }
        .into_error());
    }
    Ok(())
}

/// Result from parsing for formatting - includes source for span extraction
#[derive(Clone, Debug)]
pub struct FormatParseResult {
    pub composition: ParsedComposition,
    /// The source the spans index into
    pub source: String,
    /// Import statements from the source file
    pub imports: Vec<String>,
}

/// Parse source code to raw AST without evaluating to NormalForm.
/// This is useful for formatting where we want to preserve the source structure.
pub fn parse_to_raw_ast(
    vec_string: Vec<String>,
) -> Result<ParsedComposition, Error> {
    parse_for_format(vec_string).map(|r| r.composition)
}

/// Parse source code for formatting - returns AST plus original source.
/// The source can be used to extract original text via spans.
pub fn parse_for_format(
    vec_string: Vec<String>,
) -> Result<FormatParseResult, Error> {
    with_room_to_recurse(|| parse_for_format_inner(vec_string, true))
}

fn parse_for_format_inner(
    vec_string: Vec<String>,
    quiet: bool,
) -> Result<FormatParseResult, Error> {
    let mut defs: Defs = Default::default();

    let (imports_needed, composition) = handle_whitespace_and_imports(vec_string)?;

    // For formatting, we skip imports and just parse the current file
    if !imports_needed.is_empty() {
        // TODO: Handle imports for formatting
    }

    reject_wgsl_blocks(&composition)?;

    let init = socool::SoCoolParser::new().parse(&mut defs, &composition);
    match init {
        Ok(init) => {
            // Don't process to NormalForm - keep raw AST
            let mut result_defs = defs.clone();

            if let Some(background_color) = init.background_color.clone() {
                result_defs.colors.insert_by_name("background_color".to_string(), background_color);
            }

            Ok(FormatParseResult {
                composition: ParsedComposition { init, defs: result_defs },
                source: composition,
                // Preserve import statements for formatting
                imports: imports_needed,
            })
        }
        Err(error) => Err(report_grammar_error(&error, &composition, None, quiet)),
    }
}

pub fn parse_file(
    vec_string: Vec<String>,
    prev_defs: Option<Defs>,
    working_path: Option<PathBuf>,
    source_name: Option<String>,
) -> Result<ParsedComposition, Error> {
    with_room_to_recurse(|| parse_file_with_room(vec_string, prev_defs, working_path, source_name))
}

fn parse_file_with_room(
    vec_string: Vec<String>,
    prev_defs: Option<Defs>,
    working_path: Option<PathBuf>,
    source_name: Option<String>,
) -> Result<ParsedComposition, Error> {
    let mut defs: Defs = if let Some(defs) = prev_defs {
        defs
    } else {
        Default::default()
    };

    let ws_start = timing_now!();
    let (imports_needed, composition) = handle_whitespace_and_imports(vec_string)?;
    timing_print!("[parse_file] handle_whitespace_and_imports: {:?}", ws_start.elapsed());

    // NOTE: warp/draw stripping does not happen here. The kintaro-DSL
    // front end (`weresocool::interpretable::preprocess_for_audio`) is the
    // ONE place visual blocks are extracted — every host runs it before
    // parse_file (Interpretable::make does it automatically).
    reject_wgsl_blocks(&composition)?;

    for import in imports_needed {
        let (mut filepath, import_name) = get_filepath_and_import_name(import);
        if let Some(mut wd) = working_path.clone() {
            wd.push(filepath);
            filepath = wd.clean().display().to_string();
        }
        // dbg!(&filepath);
        let vec_string = filename_to_vec_string(&filepath.to_string())?;
        let parsed_composition = parse_file(
            vec_string,
            Some(defs.clone()),
            working_path.clone(),
            Some(filepath.to_string()),
        )?;

        // Merge colors from imported files
        for (name, value) in parsed_composition.defs.colors.map.iter() {
            defs.colors.map.insert(name.clone(), value.clone());
        }
        // Update next_id to ensure subsequent imports get unique IDs
        defs.colors.update_next_id(parsed_composition.defs.colors.next_id());

        for (scope_name, scope) in parsed_composition.defs.ops.iter() {
            for (n, term) in scope {
                let mut name = import_name.clone();
                name.push('.');
                name.push_str(n);
                defs.ops.insert(scope_name, name, term.clone());
            }
        }

        // The import's named values, under its name as its defs are:
        // `kit.swing`. A value that reads another of the file's own is
        // renamed with it, so it still finds it.
        let own: Vec<String> = parsed_composition
            .defs
            .values
            .keys()
            .filter(|k| !defs.values.contains_key(k.as_str()))
            .cloned()
            .collect();
        for n in &own {
            let Some(v) = parsed_composition.defs.values.get(n) else { continue };
            let mut v = v.clone();
            v.rename(&|x: &str| own.iter().any(|o| o == x).then(|| format!("{import_name}.{x}")));
            defs.values.insert(format!("{import_name}.{n}"), v);
        }

        // The import's reference graph, under its name: what its defs
        // reach in its own text, which is not here to be read. Its keys
        // that were already ours came from an earlier import, prefixed.
        let own_refs: Vec<String> = parsed_composition.defs.refs.keys().filter(|k| !defs.refs.contains_key(k.as_str())).cloned().collect();
        let prefixed = |x: &str| if own_refs.iter().any(|o| o == x) { format!("{import_name}.{x}") } else { x.to_string() };
        for k in &own_refs {
            let out: Vec<String> = parsed_composition.defs.refs[k].iter().map(|r| prefixed(r)).collect();
            defs.refs.insert(prefixed(k), out);
        }

        // The import's knobs: it parsed with our surface as its start, so
        // its slots continue ours. They cannot be saved from here — the
        // literal is in the other file.
        let before = defs.surface.controls.len();
        defs.surface = parsed_composition.defs.surface.clone();
        for c in defs.surface.controls.iter_mut().skip(before) {
            c.file = Some(filepath.clone());
            c.group = format!("{}.{}", import_name, c.group);
            // Its names are its own, like its defs and values: two files
            // that each have a `speed` knob do not collide.
            if !c.id.is_empty() {
                c.id = format!("{}.{}", import_name, c.id);
            }
        }
    }

    let parse_start = timing_now!();
    let init = socool::SoCoolParser::new().parse(&mut defs, &composition);
    timing_print!("[parse_file] SoCoolParser::parse: {:?}", parse_start.elapsed());

    match init {
        Ok(init) => {
            let labeled = weresocool_ast::control::label(&mut defs, &composition)
                .map_err(|e| (e.at, e.msg))
                .and_then(|()| check_value_names(&defs))
                .and_then(|()| match defs.cell_tails.keys().min() {
                    Some(at) => Err((*at, "an op in a cell rides a slot: write the cell on `Fm`, `Gm`, `Lm`, … directly, not in a value def or an argument".to_string())),
                    None => Ok(()),
                });
            if let Err((at, msg)) = labeled {
                let e = weresocool_ast::control::CtlError::new(at, msg);
                let (line, column) = line_col(&composition, e.at);
                weresocool_error::ErrorDisplay {
                    source: &composition,
                    line,
                    column,
                    label: &e.msg,
                    use_cyan: false,
                    file: source_name.clone(),
                    ..Default::default()
                }.display(false);
                return Err(ParseError { message: e.msg, line, column }.into_error());
            }
            let op_table_start = timing_now!();
            let mut result_defs = process_op_table(&mut defs)?;
            timing_print!("[parse_file] process_op_table: {:?}", op_table_start.elapsed());

            // Ensure colors are preserved in the final result
            result_defs.colors = defs.colors.clone();

            if let Some(background_color) = init.background_color.clone() {
                result_defs.colors.insert_by_name("background_color".to_string(), background_color);
            }

            Ok(ParsedComposition { init, defs: result_defs })
        }
        Err(error) => Err(report_grammar_error(&error, &composition, source_name.as_deref(), false)),
    }
}

/// Say what the grammar refused, on stderr unless `quiet`, and return it as
/// the error the caller hands on. Every door into the grammar ends here.
///
/// The grammar's own actions report through one string, so what it holds is
/// tried in this order:
///
/// 1. a drum preset error, written `location:preset:message`. First, because
///    it and a colour error both begin with a numeric location;
/// 2. a colour error, written `location:colourname`;
/// 3. anything else is a token the grammar did not expect, shown with what
///    it did expect and what it found.
///
/// `source_name` is the file the text came from, when there is one to name.
fn report_grammar_error(
    error: &GrammarError<'_>,
    composition: &str,
    source_name: Option<&str>,
    quiet: bool,
) -> Error {
    if !quiet {
        eprintln!("\n");
    }
    let show = |line: usize, column: usize, label: &str| {
        if !quiet {
            weresocool_error::ErrorDisplay {
                source: composition,
                line,
                column,
                label,
                use_cyan: false,
                file: source_name.map(str::to_string),
                ..Default::default()
            }
            .display(false);
        }
    };

    if let lalrpop_util::ParseError::User { error: written } = error {
        if let Some((line, column, message)) = extract_preset_error(written, composition) {
            show(line, column, &message);
            return ParseError { message, line, column }.into_error();
        }
        if let Some((location, bad_color)) = written.split_once(':') {
            if let Ok(nth_char) = location.parse::<usize>() {
                let (line, column) = line_and_column_of_nth_char(composition, nth_char);
                show(line, column, &format!("Invalid color '{bad_color}'"));
                return ColorError { color: bad_color.to_string(), line, column }.into_error();
            }
        }
    }

    let extracted = ExtractedParseError::from_lalrpop(error, composition);
    let (line, column) = handle_parse_error(&extracted, composition, source_name, quiet);
    ParseError { message: "Unexpected Token".to_string(), line, column }.into_error()
}

/// Line and column (both from zero) of the `nth_char` character of `text`,
/// counting characters and not bytes, as the colour error always has.
fn line_and_column_of_nth_char(text: &str, nth_char: usize) -> (usize, usize) {
    let (mut line, mut column) = (0usize, 0usize);
    for c in text.chars().take(nth_char) {
        if c == '\n' {
            line += 1;
            column = 0;
        } else {
            column += 1;
        }
    }
    (line, column)
}

fn handle_whitespace_and_imports(lines: Vec<String>) -> Result<(Vec<String>, String), Error> {
    let mut composition = String::new();
    let mut imports_needed: Vec<String> = vec![];
    let mut first_content = true;

    for line in lines.into_iter() {
        let l = line;
        let copy_l = l.trim_start();

        if is_import(copy_l.to_string()) {
            imports_needed.push(copy_l.to_owned());
            // Add newline placeholder for import lines (but not before first content)
            if !first_content {
                composition.push_str("\n");
            }
        } else {
            // Don't add newline before the first line of content
            if !first_content {
                composition.push_str("\n");
            }
            composition.push_str(&l);
            first_content = false;
        }
    }

    Ok((imports_needed, composition))
}

/// Every name a value position reads must be a value the piece defines,
/// or a parameter of the function it is written in. Checked after the
/// whole file is parsed, so order does not matter; reported at the name.
pub fn check_value_names(defs: &Defs) -> Result<(), (usize, String)> {
    use weresocool_ast::control::visit_values;
    let globals: Vec<String> = defs.values.keys().cloned().collect();
    let check = |name: &str, at: usize, allowed: &[String]| -> Result<(), (usize, String)> {
        if allowed.iter().any(|a| a == name) {
            return Ok(());
        }
        let near = weresocool_error::nearest_names(name, allowed.iter());
        let hint = if near.is_empty() { String::new() } else { format!(" — did you mean {}?", near.join(", ")) };
        Err((at, format!("`{name}` is not a value{hint}")))
    };
    for v in defs.values.values() {
        for (n, at) in v.names() {
            check(&n, at, &globals)?;
        }
    }
    let names: Vec<String> = defs
        .ops
        .iter()
        .filter(|(scope, _)| scope.as_str() == "global")
        .flat_map(|(_, scope)| scope.keys().cloned())
        .collect();
    for name in names {
        let Some(term) = defs.ops.get(&name) else { continue };
        let (body, allowed): (&Term, Vec<String>) = match term {
            Term::FunDef(fun) => (&fun.term, globals.iter().cloned().chain(fun.vars.iter().cloned()).collect()),
            t => (t, globals.clone()),
        };
        let def_at = defs.spans.get_def(&name).map(|s| s.start).unwrap_or(0);
        let mut found: Vec<(String, usize)> = Vec::new();
        visit_values(body, &mut |site| match site {
            weresocool_ast::control::ValueSite::Value(v) => found.extend(v.names()),
            weresocool_ast::control::ValueSite::Param(p) => {
                found.extend(p.names());
                if let Some(weresocool_ast::LfoShape::Fn(src)) = p.lfo.as_ref().map(|l| &l.shape) {
                    found.extend(weresocool_ast::effects::fn_value_names(src).into_iter().map(|n| (n, def_at)));
                }
            }
        });
        for (n, at) in found {
            check(&n, at, &allowed)?;
        }
    }
    Ok(())
}

/// Drum preset errors arrive as `location:preset:message` (see
/// `validate_drum_preset`). Returns `(line, column, message)` when the
/// User error is preset-shaped, mapping the location through the source
/// map exactly like the color-error path does.
fn extract_preset_error(
    err_str: &str,
    composition: &str,
) -> Option<(usize, usize, String)> {
    let (loc_str, rest) = err_str.split_once(':')?;
    let msg = rest
        .strip_prefix("preset:")
        .or_else(|| rest.strip_prefix("param:"))?;
    let loc = loc_str.parse::<usize>().ok()?;
    let (line, column) = line_col(composition, loc);
    Some((line, column, msg.to_string()))
}

/// Line and column of an offset in the composition.
fn line_col(composition: &str, start: usize) -> (usize, usize) {
    let mut line: usize = 0;
    let mut column: usize = 0;
    for (n_c, c) in composition.chars().enumerate() {
        if n_c >= start {
            break;
        }
        if c == '\n' {
            line += 1;
            column = 0;
        } else {
            column += 1;
        }
    }
    (line, column)
}

mod tests {
    #[test]
    fn filename_and_language_to_vec_string() {
        use super::*;
        let filename = "./working.socool";
        let mut language = "".to_string();
        let f = File::open(filename).expect("couldn't open ./working.socool");
        let file = BufReader::new(&f);
        file.lines().for_each(|line| {
            let l = line.expect("Could not parse line");
            language.push_str(&l);
            language.push_str("\n");
        });

        let from_filename = filename_to_vec_string(filename).unwrap();
        let from_language = language_to_vec_string(language.as_str());

        for (a, b) in from_filename.iter().zip(&from_language) {
            assert_eq!(a, b);
        }
    }
}
