lalrpop_mod!(pub socool);
use crate::error_handling::{handle_parse_error, ExtractedParseError};
use crate::imports::{get_filepath_and_import_name, is_import};
use colored::*;
use num_rational::Rational64;
use path_clean::PathClean;
use weresocool_ast::color::ColorValue;
use weresocool_ast::control::CtlOpts;
use weresocool_ast::effects::Value;
use weresocool_ast::{Defs, NormalForm, Normalize, Op, Span, Term};
use std::fs::File;
use std::io::prelude::*;
use std::io::BufReader;
use std::path::PathBuf;
use weresocool_error::{ColorError, Error, ParseError};
use weresocool_shared::{timing_now, timing_print};
use regex;

/// Tracks offset adjustments when WGSL blocks are replaced with tokens.
/// Used to map error positions back to the original source.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    /// Sorted list of (processed_pos, cumulative_delta)
    /// where cumulative_delta = original_pos - processed_pos at that point
    adjustments: Vec<(usize, isize)>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self { adjustments: vec![] }
    }

    /// Record a replacement: original text of `original_len` was replaced with text of `replacement_len`
    /// at position `processed_pos` in the processed string.
    pub fn add_replacement(&mut self, processed_pos: usize, original_len: usize, replacement_len: usize) {
        let delta = (original_len as isize) - (replacement_len as isize);
        let prev_delta = self.adjustments.last().map(|(_, d)| *d).unwrap_or(0);
        self.adjustments.push((processed_pos, prev_delta + delta));
    }

    /// Convert a position in the processed string back to the original source position.
    pub fn to_original(&self, processed_pos: usize) -> usize {
        let delta = self.adjustments
            .iter()
            .take_while(|(pos, _)| *pos <= processed_pos)
            .last()
            .map(|(_, d)| *d)
            .unwrap_or(0);
        (processed_pos as isize + delta) as usize
    }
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
                op.apply_to_normal_form(&mut nf, &mut defs)?;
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

// Extract WGSL code blocks from source code and replace with IDs
// If skip_validation is true, validation will be skipped (used in tests)
// If quiet is true, error display is suppressed (used in formatter)
// Returns the processed string and a SourceMap for error position mapping
// Fails fast on the first WGSL validation error
/// Strip kintaro's `warp` extensions so vanilla weresocool can parse a file
/// that uses them. Removes:
///   - top-level `warp NAME = { ... }` blocks (collects names along the way)
///   - inline `| warp { ... }` blocks within def bodies
///   - `| <name>` chain ops where `<name>` is one of the collected warp names
///
/// Replaces removed regions with spaces so byte offsets in any downstream
/// error messages still point to roughly the right place. Pure stripping —
/// the audio interpretation is unaffected because warps never produce sound.
pub fn strip_warp_extensions(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out: Vec<u8> = src.as_bytes().to_vec();

    // Pass 1: find `warp NAME = { ... }` blocks. Collect names + blank them out.
    let mut warp_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut i = 0;
    while i < bytes.len() {
        // Word-boundary check before `warp` keyword.
        let at_boundary = i == 0 || !is_socool_ident_byte(bytes[i - 1]);
        if at_boundary && i + 4 <= bytes.len() && &bytes[i..i + 4] == b"warp" {
            let after_kw = i + 4;
            if after_kw < bytes.len() && !is_socool_ident_byte(bytes[after_kw]) {
                // Eat whitespace, then read NAME.
                let mut j = after_kw;
                while j < bytes.len() && (bytes[j] as char).is_whitespace() { j += 1; }
                let name_start = j;
                while j < bytes.len() && is_socool_ident_byte(bytes[j]) { j += 1; }
                if j > name_start {
                    let name = std::str::from_utf8(&bytes[name_start..j]).unwrap().to_string();
                    // Optional blend-mode keyword between NAME and `=`
                    // (kintaro's `warp shadow multiply = { ... }` form).
                    let mut k = j;
                    while k < bytes.len() && (bytes[k] as char).is_whitespace() { k += 1; }
                    let mode_start = k;
                    let mut mode_end = k;
                    while mode_end < bytes.len() && is_socool_ident_byte(bytes[mode_end]) { mode_end += 1; }
                    if mode_end > mode_start {
                        let word = std::str::from_utf8(&bytes[mode_start..mode_end]).unwrap();
                        if matches!(word, "additive" | "add" | "over" | "multiply" | "mult" | "screen") {
                            k = mode_end;
                        }
                    }
                    // Eat whitespace, expect `=`, then `{`.
                    while k < bytes.len() && (bytes[k] as char).is_whitespace() { k += 1; }
                    if k < bytes.len() && bytes[k] == b'=' {
                        k += 1;
                        while k < bytes.len() && (bytes[k] as char).is_whitespace() { k += 1; }
                        if k < bytes.len() && bytes[k] == b'{' {
                            if let Some(close) = find_matching_brace(bytes, k) {
                                warp_names.insert(name);
                                blank_range(&mut out, i, close + 1);
                                i = close + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 2: find `| warp { ... }` inline blocks (anywhere in source).
    let bytes2 = out.clone();
    let mut i = 0;
    while i < bytes2.len() {
        if bytes2[i] == b'|' {
            let mut j = i + 1;
            while j < bytes2.len() && matches!(bytes2[j], b' ' | b'\t') { j += 1; }
            if j + 4 <= bytes2.len() && &bytes2[j..j + 4] == b"warp" {
                let after_kw = j + 4;
                if after_kw >= bytes2.len() || !is_socool_ident_byte(bytes2[after_kw]) {
                    let mut k = after_kw;
                    while k < bytes2.len() && matches!(bytes2[k], b' ' | b'\t') { k += 1; }
                    if k < bytes2.len() && bytes2[k] == b'{' {
                        if let Some(close) = find_matching_brace(&bytes2, k) {
                            blank_range(&mut out, i, close + 1);
                            i = close + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 3: find `| <warpname>` chain refs and blank them.
    if !warp_names.is_empty() {
        let bytes3 = out.clone();
        let mut i = 0;
        while i < bytes3.len() {
            if bytes3[i] == b'|' {
                let mut j = i + 1;
                while j < bytes3.len() && matches!(bytes3[j], b' ' | b'\t') { j += 1; }
                let name_start = j;
                while j < bytes3.len() && is_socool_ident_byte(bytes3[j]) { j += 1; }
                if j > name_start {
                    let candidate = std::str::from_utf8(&bytes3[name_start..j]).unwrap();
                    if warp_names.contains(candidate) {
                        blank_range(&mut out, i, j);
                        i = j;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

/// Strip kintaro's `draw` extensions so vanilla weresocool can parse a file
/// that uses them. Same pattern as `strip_warp_extensions` above — find the
/// three syntactic forms (`draw NAME = { … }`, `| draw { … }`, `| <draw>`)
/// and blank them in-place, preserving newlines so error spans stay aligned.
pub fn strip_draw_extensions(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out: Vec<u8> = src.as_bytes().to_vec();

    // Pass 1: `draw NAME = { … }` top-level blocks.
    let mut draw_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut i = 0;
    while i < bytes.len() {
        let at_boundary = i == 0 || !is_socool_ident_byte(bytes[i - 1]);
        if at_boundary && i + 4 <= bytes.len() && &bytes[i..i + 4] == b"draw" {
            let after_kw = i + 4;
            if after_kw < bytes.len() && !is_socool_ident_byte(bytes[after_kw]) {
                let mut j = after_kw;
                while j < bytes.len() && (bytes[j] as char).is_whitespace() { j += 1; }
                let name_start = j;
                while j < bytes.len() && is_socool_ident_byte(bytes[j]) { j += 1; }
                if j > name_start {
                    let name = std::str::from_utf8(&bytes[name_start..j]).unwrap().to_string();
                    let mut k = j;
                    while k < bytes.len() && (bytes[k] as char).is_whitespace() { k += 1; }
                    if k < bytes.len() && bytes[k] == b'=' {
                        k += 1;
                        while k < bytes.len() && (bytes[k] as char).is_whitespace() { k += 1; }
                        if k < bytes.len() && bytes[k] == b'{' {
                            if let Some(close) = find_matching_brace(bytes, k) {
                                draw_names.insert(name);
                                blank_range(&mut out, i, close + 1);
                                i = close + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 2: `| draw { … }` inline blocks.
    let bytes2 = out.clone();
    let mut i = 0;
    while i < bytes2.len() {
        if bytes2[i] == b'|' {
            let mut j = i + 1;
            while j < bytes2.len() && matches!(bytes2[j], b' ' | b'\t') { j += 1; }
            if j + 4 <= bytes2.len() && &bytes2[j..j + 4] == b"draw" {
                let after_kw = j + 4;
                if after_kw >= bytes2.len() || !is_socool_ident_byte(bytes2[after_kw]) {
                    let mut k = after_kw;
                    while k < bytes2.len() && matches!(bytes2[k], b' ' | b'\t') { k += 1; }
                    if k < bytes2.len() && bytes2[k] == b'{' {
                        if let Some(close) = find_matching_brace(&bytes2, k) {
                            blank_range(&mut out, i, close + 1);
                            i = close + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 3: `| draw <name>` named chain refs, AND bare `| <name>` refs
    // where <name> is a known draw def (the form compositions actually
    // write: `bd = { ... | circles }`). Vanilla weresocool must drop both
    // so the audio parses; kintaro re-derives the routing itself.
    if !draw_names.is_empty() {
        let bytes3 = out.clone();
        let mut i = 0;
        while i < bytes3.len() {
            if bytes3[i] == b'|' {
                let mut j = i + 1;
                while j < bytes3.len() && matches!(bytes3[j], b' ' | b'\t') { j += 1; }
                // Optional `draw` keyword before the name.
                let mut k = j;
                if k + 4 <= bytes3.len()
                    && &bytes3[k..k + 4] == b"draw"
                    && (k + 4 == bytes3.len() || !is_socool_ident_byte(bytes3[k + 4]))
                {
                    k += 4;
                    while k < bytes3.len() && matches!(bytes3[k], b' ' | b'\t') { k += 1; }
                }
                let name_start = k;
                while k < bytes3.len() && is_socool_ident_byte(bytes3[k]) { k += 1; }
                if k > name_start {
                    let candidate = std::str::from_utf8(&bytes3[name_start..k]).unwrap();
                    if draw_names.contains(candidate) {
                        blank_range(&mut out, i, k);
                        i = k;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

fn is_socool_ident_byte(b: u8) -> bool {
    (b as char).is_ascii_alphanumeric() || b == b'_'
}

fn find_matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    debug_assert_eq!(bytes[open], b'{');
    let mut depth = 1i32;
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => { depth -= 1; if depth == 0 { return Some(i); } }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Replace a byte range with spaces (preserving newlines) so positions in
/// the rest of the source don't shift — error spans remain correct.
fn blank_range(out: &mut [u8], start: usize, end: usize) {
    for b in &mut out[start..end] {
        if *b != b'\n' && *b != b'\r' {
            *b = b' ';
        }
    }
}

pub fn process_wgsl_blocks(composition: &str, defs: &mut Defs, skip_validation: bool, quiet: bool) -> Result<(String, SourceMap), Error> {
    let mut result = String::new();
    let mut source_map = SourceMap::new();

    // Extract WGSL blocks with regex pattern that's flexible with whitespace
    // This pattern matches:
    // 1. WGSL keyword (case-insensitive) followed by optional whitespace and an opening brace
    // 2. The content inside (including any nested braces)
    // 3. The closing brace
    // The (?:\{[^{}]*\}[^{}]*)* part handles nested braces like if-else blocks
    let regex_pattern = r"(?i)wgsl\s*\{([^{}]*(?:\{[^{}]*\}[^{}]*)*)\}";
    let re = regex::Regex::new(regex_pattern).unwrap();

    let mut last_end = 0;
    let mut processed_pos = 0;

    // Find all WGSL blocks and replace them with tokens
    for cap in re.captures_iter(composition) {
        let full_match = cap.get(0).unwrap();
        let wgsl_capture = cap.get(1).unwrap().as_str();
        let raw_wgsl_code = wgsl_capture.trim();

        // Copy text before this match
        let before_match = &composition[last_end..full_match.start()];
        result.push_str(before_match);
        processed_pos += before_match.len();

        // Compile DSL syntax to WGSL (if any DSL commands are present)
        let wgsl_content_start = cap.get(1).unwrap().start();
        let block_start_line = count_lines_before(composition, wgsl_content_start);

        let wgsl_code = match crate::wgsl_dsl::compile_dsl_to_wgsl(raw_wgsl_code) {
            Ok(compiled) => compiled,
            Err(e) => {
                // Calculate the actual line in original source
                let actual_line = block_start_line + e.line;

                // Calculate the correct column in the original source
                // The DSL column is relative to the line in raw_wgsl_code (which has first line trimmed)
                // We need to find the actual indentation in the original composition
                let lines: Vec<&str> = composition.split('\n').collect();
                let actual_column = if actual_line < lines.len() {
                    let orig_line = lines[actual_line];
                    let orig_leading_ws = orig_line.len() - orig_line.trim_start().len();

                    // For line 1 of the block, raw_wgsl_code has no leading whitespace
                    // For other lines, raw_wgsl_code preserves the indentation
                    if e.line == 1 {
                        // First line: DSL column is relative to trimmed content
                        // Need to add back the original indentation
                        orig_leading_ws + e.column
                    } else {
                        // Other lines: DSL already accounts for leading_ws in the line
                        e.column
                    }
                } else {
                    e.column
                };

                // Print colored error output
                e.display_colored(composition, actual_line, actual_column, quiet);

                return Err(ParseError {
                    message: e.message.clone(),
                    line: actual_line,
                    column: actual_column,
                }
                .into_error());
            }
        };

        // Validate the WGSL code (unless skipped for tests)
        // Fail fast: return immediately on first error
        if !skip_validation {
            // Calculate the line number where this WGSL block's content starts
            // (the line after "wgsl {")
            let wgsl_content_start = cap.get(1).unwrap().start();
            let block_start_line = count_lines_before(composition, wgsl_content_start);

            if let Err(e) = weresocool_ast::wgsl::validate_wgsl_with_position(
                &wgsl_code,
                block_start_line,
                composition,
            ) {
                // Print colored error output
                e.display_colored(composition, quiet);

                return Err(ParseError {
                    message: format!("WGSL error: {}", e.message),
                    line: e.line,
                    column: e.column,
                }
                .into_error());
            }
        }

        // Insert the compiled WGSL code and get its ID
        // Store both compiled (for runtime) and original (for formatting)
        let id = defs.wgsl.insert(wgsl_code.to_string(), raw_wgsl_code.to_string());

        // Replace the WGSL block with a token the parser can recognize
        // Using @WGSL@ prefix to clearly distinguish from regular identifiers
        let token = format!("@WGSL@{}", id);
        result.push_str(&token);

        // Record the adjustment: original length vs token length
        let original_len = full_match.end() - full_match.start();
        source_map.add_replacement(processed_pos, original_len, token.len());

        processed_pos += token.len();
        last_end = full_match.end();
    }

    // Copy remaining text after last match
    result.push_str(&composition[last_end..]);

    Ok((result, source_map))
}

// For backwards compatibility with existing code
// This wrapper calls the new function with skip_validation=false, quiet=false
pub fn process_wgsl_blocks_with_validation(composition: &str, defs: &mut Defs) -> Result<(String, SourceMap), Error> {
    process_wgsl_blocks(composition, defs, false, false)
}

/// Result from parsing for formatting - includes source for span extraction
#[derive(Clone, Debug)]
pub struct FormatParseResult {
    pub composition: ParsedComposition,
    /// Original source (with WGSL blocks intact)
    pub source: String,
    /// Processed source (WGSL replaced with @WGSL@N tokens) - spans match this
    pub processed_source: Option<String>,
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
///
/// IMPORTANT: For formatting, we use the processed source (with WGSL tokens replaced)
/// because that's what the parser sees and generates spans for. The original WGSL
/// content is stored in defs.wgsl and can be looked up by ID.
pub fn parse_for_format(
    vec_string: Vec<String>,
) -> Result<FormatParseResult, Error> {
    parse_for_format_inner(vec_string, true)  // quiet=true for formatter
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

    // Process WGSL blocks - extract them and replace with IDs
    // We use the PROCESSED source for spans because that's what the parser operates on
    // skip_validation=true for formatting (we just want to format, not validate WGSL)
    let (processed_composition, source_map) = process_wgsl_blocks(&composition, &mut defs, true, quiet)?;

    let init = socool::SoCoolParser::new().parse(&mut defs, &processed_composition);
    match init {
        Ok(init) => {
            // Don't process to NormalForm - keep raw AST
            // Just copy WGSL and colors
            let mut result_defs = defs.clone();

            if let Some(background_color) = init.background_color.clone() {
                result_defs.colors.insert_by_name("background_color".to_string(), background_color);
            }

            Ok(FormatParseResult {
                composition: ParsedComposition { init, defs: result_defs },
                // Return ORIGINAL source - we'll need to map spans or fall back to AST formatting
                // when spans don't match (e.g., when WGSL processing changed positions)
                source: composition,
                // Also return processed source for span-accurate lookups
                processed_source: Some(processed_composition),
                // Preserve import statements for formatting
                imports: imports_needed,
            })
        }
        Err(error) => {
            if !quiet {
                eprintln!("\n");
            }

            if let lalrpop_util::ParseError::User { error: err_str } = &error {
                // Drum preset error (format: "location:preset:message").
                // Must be checked before the color shape — both start with
                // a numeric location.
                if let Some((line, column, msg)) = extract_preset_error(err_str, &composition, &source_map) {
                    if !quiet {
                        weresocool_error::ErrorDisplay {
                            source: &composition,
                            line,
                            column,
                            label: &msg,
                            use_cyan: false,
                            ..Default::default()
                        }.display(false);
                    }
                    return Err(ParseError { message: msg, line, column }.into_error());
                }

                // Color error (format: "location:colorname").
                if let Some((loc_str, bad_color)) = err_str.split_once(':') {
                    if let Ok(loc) = loc_str.parse::<usize>() {
                        let start = source_map.to_original(loc);
                        // Calculate line and column from position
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

                        // Display error. No source_name here — this path
                        // is reached from the formatter as well, where
                        // we don't have one and don't render anyway.
                        if !quiet {
                            weresocool_error::ErrorDisplay {
                                source: &composition,
                                line,
                                column,
                                label: &format!("Invalid color '{}'", bad_color),
                                use_cyan: false,
                                ..Default::default()
                            }.display(false);
                        }

                        return Err(ColorError {
                            color: bad_color.to_string(),
                            line,
                            column,
                        }
                        .into_error());
                    }
                }
            }

            // Extract everything we want to show (location + expected
            // list + actual token) BEFORE handing off — the old code
            // here used `error.map_location` (which consumes the error)
            // just to get the location, throwing the rest away. Now we
            // pattern-match by ref and keep all of it.
            let extracted = ExtractedParseError::from_lalrpop(&error, &processed_composition);
            let (line, column) = handle_parse_error(&extracted, &composition, &source_map, None, quiet);

            Err(ParseError {
                message: "Unexpected Token".to_string(),
                line,
                column,
            }
            .into_error())
        }
    }
}

pub fn parse_file(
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

    // NOTE: warp/draw stripping no longer happens here. The kintaro-DSL
    // front end (`weresocool::interpretable::preprocess_for_audio`) is the
    // ONE place visual blocks are extracted — every host runs it before
    // parse_file (Interpretable::make does it automatically). The old
    // strip_warp_extensions/strip_draw_extensions byte-scanners remain
    // exported for external callers but are no longer part of parsing.

    // Process WGSL blocks - extract them and replace with IDs
    // This validates each WGSL block and fails fast on the first error
    // quiet=false to show errors during actual parsing
    let wgsl_start = timing_now!();
    let (processed_composition, source_map) = process_wgsl_blocks(&composition, &mut defs, false, false)?;
    timing_print!("[parse_file] process_wgsl_blocks: {:?}", wgsl_start.elapsed());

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

        // Merge WGSL blocks from imported files
        for (id, code) in &parsed_composition.defs.wgsl.map {
            defs.wgsl.map.insert(*id, code.clone());
        }
        // Update next_id to ensure subsequent imports get unique IDs
        defs.wgsl.update_next_id(parsed_composition.defs.wgsl.next_id());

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
        // `motion.drift`. A value that reads another of the file's own is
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
    let init = socool::SoCoolParser::new().parse(&mut defs, &processed_composition);
    timing_print!("[parse_file] SoCoolParser::parse: {:?}", parse_start.elapsed());

    match init {
        Ok(init) => {
            let labeled = weresocool_ast::control::label(&mut defs, &processed_composition)
                .map_err(|e| (e.at, e.msg))
                .and_then(|()| check_value_names(&defs))
                .and_then(|()| match defs.cell_tails.keys().min() {
                    Some(at) => Err((*at, "an op in a cell rides a slot: write the cell on `Fm`, `Gm`, `Lm`, … directly, not in a value def or an argument".to_string())),
                    None => Ok(()),
                });
            if let Err((at, msg)) = labeled {
                let e = weresocool_ast::control::CtlError::new(at, msg);
                let (line, column) = line_col(&composition, &source_map, e.at);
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

            // Ensure WGSL blocks and colors are preserved in the final result
            result_defs.wgsl = defs.wgsl.clone();
            result_defs.colors = defs.colors.clone();

            if let Some(background_color) = init.background_color.clone() {
                result_defs.colors.insert_by_name("background_color".to_string(), background_color);
            }

            Ok(ParsedComposition { init, defs: result_defs })
        }
        Err(error) => {
            eprintln!("\n");

            if let lalrpop_util::ParseError::User { error: err_str } = &error {
                // Drum preset error (format: "location:preset:message") —
                // checked before the color shape.
                if let Some((line, column, msg)) = extract_preset_error(err_str, &composition, &source_map) {
                    weresocool_error::ErrorDisplay {
                        source: &composition,
                        line,
                        column,
                        label: &msg,
                        use_cyan: false,
                        file: source_name.clone(),
                        ..Default::default()
                    }.display(false);
                    return Err(ParseError { message: msg, line, column }.into_error());
                }

                // Color error (format: "location:colorname").
                if let Some((loc_str, bad_color)) = err_str.split_once(':') {
                    if let Ok(loc) = loc_str.parse::<usize>() {
                        let start = source_map.to_original(loc);
                        // Calculate line and column from position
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

                        // Display error
                        weresocool_error::ErrorDisplay {
                            source: &composition,
                            line,
                            column,
                            label: &format!("Invalid color '{}'", bad_color),
                            use_cyan: false,
                            file: source_name.clone(),
                            ..Default::default()
                        }.display(false);

                        return Err(ColorError {
                            color: bad_color.to_string(),
                            line,
                            column,
                        }
                        .into_error());
                    }
                }
            }

            // See the formatter site above: pattern-match the lalrpop
            // error by ref so the expected/actual-token info survives
            // into the display.
            let extracted = ExtractedParseError::from_lalrpop(&error, &processed_composition);
            let (line, column) = handle_parse_error(
                &extracted,
                &composition,
                &source_map,
                source_name.as_deref(),
                false,
            );

            Err(ParseError {
                message: "Unexpected Token".to_string(),
                line,
                column,
            }
            .into_error())
        }
    }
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

/// Validate a drum preset name at parse time. Generic over the lexer token
/// type so the lalrpop action's `?` can convert the error directly. Unknown
/// names get an error listing the available presets — much better UX than
/// a silent fallback (typos should never quietly change the sound).
/// One `key: value` inside `Lfo { … }` — a value (with its span), a shape
/// name, or a clock.
#[derive(Debug, Clone, PartialEq)]
pub enum LfoArg {
    /// A value, with its span when it is a plain number.
    Val(weresocool_ast::Value, Option<Span>),
    Shape(weresocool_ast::LfoShape),
    Clock(weresocool_ast::LfoClock),
}

/// A `Fn` is checked for syntax at parse with every value name stood in
/// by `0`; the names themselves are looked up when the piece is
/// normalized (see `check_value_names` for whether they exist).
pub fn validate_fn<T>(location: usize, src: &str) -> Result<(), lalrpop_util::ParseError<usize, T, String>> {
    let mut stand_in = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    const KEEP: &[&str] = &["x", "t", "k", "pi", "tau", "e"];
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &src[start..i];
            let is_call = src[i..].trim_start().starts_with('(');
            if KEEP.contains(&name) || is_call {
                stand_in.push_str(name);
            } else {
                stand_in.push_str("(0)");
            }
        } else {
            stand_in.push(c);
            i += 1;
        }
    }
    if let Err((at, msg)) = weresocool_ast::fn_expr::parse(&stand_in) {
        return param_error(location, format!("Fn `{}`: {} (at offset {})", src, msg, at));
    }
    Ok(())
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

/// `a / b`: by a plain number only.
pub fn value_div<T>(location: usize, a: weresocool_ast::Value, b: weresocool_ast::Value) -> Result<weresocool_ast::Value, lalrpop_util::ParseError<usize, T, String>> {
    if !b.is_constant() {
        return param_error(location, "a value divides by a number, not by a knob".to_string());
    }
    if *b.constant.numer() == 0 {
        return param_error(location, "division by zero".to_string());
    }
    Ok(a.div(b.constant))
}

/// Where a parameter's numbers are, so a block-level `Ctl` can knob them:
/// the bare value's span, or its Lfo's key spans.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModSpans {
    pub value: Option<Span>,
    pub lfo: LfoSpans,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LfoSpans {
    pub base: Option<Span>,
    pub rate: Option<Span>,
    pub depth: Option<Span>,
    pub phase: Option<Span>,
}

/// One `key: value` inside a knob's `{ … }`.
#[derive(Debug, Clone, PartialEq)]
pub enum CtlArg {
    Num(Rational64, Span),
    Str(String),
    Style(weresocool_ast::control::CtlStyle),
    Scale(weresocool_ast::control::CtlScale),
}

/// `^value { name, min, max, step, style, scale }`.
pub fn ctl_decl<T>(
    location: usize,
    value: Rational64,
    value_span: Span,
    kv: Vec<(String, CtlArg)>,
) -> Result<CtlOpts, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::control::CTL_KEYS;
    let mut o = CtlOpts { value, value_span: Some(value_span), ..Default::default() };
    let mut seen: Vec<String> = Vec::new();
    for (name, v) in kv {
        if seen.contains(&name) {
            return param_error(location, format!("knob key `{name}` given twice"));
        }
        seen.push(name.clone());
        let want_num = |v: &CtlArg| -> Result<Rational64, lalrpop_util::ParseError<usize, T, String>> {
            match v {
                CtlArg::Num(r, _) => Ok(*r),
                _ => param_error(location, format!("knob `{name}` wants a number")),
            }
        };
        match name.as_str() {
            "name" => match v {
                CtlArg::Str(s) => o.name = Some(s),
                _ => return param_error(location, "knob `name` wants a string: `name: \"pad\"`".to_string()),
            },
            "min" => o.min = Some(want_num(&v)?),
            "max" => o.max = Some(want_num(&v)?),
            "step" => o.step = Some(want_num(&v)?),
            "style" => match v {
                CtlArg::Style(st) => o.style = Some(st),
                _ => return param_error(location, "knob `style` is Slider, Knob or Toggle".to_string()),
            },
            "scale" => match v {
                CtlArg::Scale(sc) => o.scale = Some(sc),
                _ => return param_error(location, "knob `scale` is Log or Linear".to_string()),
            },
            _ => return param_error(location, format!("unknown knob key `{name}` — keys: {}", CTL_KEYS.join(", "))),
        }
    }
    if let (Some(lo), Some(hi)) = (o.min, o.max) {
        if lo > hi {
            return param_error(location, format!("knob min {lo} is above max {hi}"));
        }
    }
    Ok(o)
}

/// Take a slot for a knob. Its def, path and defaults are filled by
/// `control::label` once the def is known; until then the unwritten range
/// is NaN.
pub fn alloc_ctl<T>(
    surface: &mut weresocool_shared::Surface,
    location: usize,
    decl: &CtlOpts,
) -> Result<u32, lalrpop_util::ParseError<usize, T, String>> {
    let f = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
    let control = weresocool_shared::Control {
        slot: 0,
        id: decl.name.clone().unwrap_or_default(),
        label: decl.name.clone().unwrap_or_default(),
        group: String::new(),
        path: Default::default(),
        init: f(decl.value),
        min: decl.min.map(f).unwrap_or(f64::NAN),
        max: decl.max.map(f).unwrap_or(f64::NAN),
        step: decl.step.map(f),
        style: decl.style.unwrap_or_default(),
        scale: decl.scale,
        unit: String::new(),
        span: decl.value_span.map(|s| (s.start, s.end)),
        text: None,
        def_offset: None,
        file: None,
        structural: false,
        used: true,
        moves: None,
        band: None,
        source: None,
        picks: None,
        choices: None,
    };
    surface.alloc(control).map_err(|m| lalrpop_util::ParseError::User { error: format!("{location}:param:{m}") })
}

/// The slots a value's knobs live in.
pub fn knob_slots(v: &Value) -> Vec<u32> {
    v.knobs.iter().flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect()
}

/// A number that cannot vary in time, with a knob in it: the knob is
/// structural (turning it rewrites the source), named for `op`, and the
/// value is what was written — a knob term is zero at its written number.
/// A cell or a draw in it stays, to resolve at the visit.
pub fn structural(defs: &mut Defs, op: &str, group: Option<&str>, mut v: Value) -> Value {
    let slots = v.fold_knobs();
    if !slots.is_empty() {
        defs.surface.mark_structural(&slots, op, None, group);
    }
    v
}

/// A drum's argument: a number read at parse, so a knob on it is
/// structural — turning it writes the number back and the piece reloads,
/// which is how a drum is tuned: from where it was to where it sounds
/// right. `Kick 808 Ctl { … }` (`defs.drum_ctl`) puts one on every
/// number written; `attack: ^1/2` puts one on that number.
pub fn drum_number<T>(
    defs: &mut Defs,
    location: usize,
    op: &str,
    name: String,
    mut v: Value,
    span: Span,
) -> Result<(String, Rational64, Option<u32>, Option<weresocool_ast::DrumArg>), lalrpop_util::ParseError<usize, T, String>> {
    // A name, a cell, a draw or a wave is kept as written: it is resolved at
    // each visit, where a cell steps, a draw rolls, and a macro's wave
    // becomes a term the voice reads at each hit (`normalize::drum_visit`).
    if !v.later.is_empty() || v.has_waves() {
        // A knob written inside it (`tone: ^1/2 + motion.drift`) is the
        // centre the motion moves around: named for its drum and key like
        // any drum knob, so the surface shows it. It stays in the value,
        // where the voice reads it with the rest.
        let slots = v.knob_slots();
        if !slots.is_empty() {
            defs.surface.name_slots(&slots, op, Some(&name), None);
            // What it moves on, for the surface: an imported name
            // (`motion.flicker`) if there is one, else the first name.
            let names: Vec<String> = v.names().into_iter().map(|(n, _)| n).collect();
            let moves = names.iter().find(|n| n.contains('.')).or(names.first()).cloned();
            for &s in &slots {
                if let Some(c) = defs.surface.controls.get_mut(s as usize) {
                    c.moves = moves.clone();
                }
            }
        }
        return Ok((name.clone(), Rational64::new(0, 1), None, Some(weresocool_ast::DrumArg { key: name, value: v, around: None, pick: None })));
    }
    let mut slots = v.fold_knobs();
    if slots.is_empty() && defs.drum_ctl {
        let decl = CtlOpts { value: v.constant, value_span: Some(span), ..Default::default() };
        slots.push(alloc_ctl(&mut defs.surface, location, &decl)?);
    }
    // A macro is read at each note's start, so its knob is an ordinary
    // live one; everything under it is read at parse and rewrites the
    // source when it is turned.
    let live = weresocool_ast::drum_presets::is_macro(op, &name);
    if !slots.is_empty() {
        if live {
            defs.surface.name_slots(&slots, op, Some(&name), None);
        } else {
            defs.surface.mark_structural(&slots, op, Some(&name), None);
        }
    }
    let r = v
        .resolve(&defs.value_env(), &defs.rand_ctx, 0)
        .map(|r| r.constant)
        .map_err(|m| lalrpop_util::ParseError::User { error: format!("{}:param:{} (this number is read at parse: define it above)", location, m) })?;
    Ok((name, r, if live { slots.first().copied() } else { None }, None))
}

/// `tone: ^1/2 ~ beat 1/3`: a drum's macro moving around a centre, on a
/// source, by a depth (see `weresocool_ast::DrumArg`). Both numbers are
/// knobs, written or not — the centre is where it sits and the depth is how
/// far either side it goes, which a host draws as a band on the centre's
/// knob — and the macro is read at each hit.
#[allow(clippy::too_many_arguments)]
pub fn drum_around<T>(
    defs: &mut Defs,
    location: usize,
    op: &str,
    name: String,
    mut v: Value,
    span: Span,
    source: String,
    source_span: Span,
    mut depth: Value,
    depth_span: Span,
) -> Result<(String, Rational64, Option<u32>, Option<weresocool_ast::DrumArg>), lalrpop_util::ParseError<usize, T, String>> {
    if !weresocool_ast::drum_presets::is_macro(op, &name) {
        return param_error(location, format!("`{name}` is read once when the piece is built and cannot move; a drum's macros can"));
    }
    if !weresocool_ast::DRUM_SOURCES.contains(&source.as_str()) {
        return param_error(location, format!("`{source}` is not something a drum can move on — {}", weresocool_ast::DRUM_SOURCES.join(", ")));
    }
    if !v.later.is_empty() || v.has_waves() || !depth.later.is_empty() || depth.has_waves() {
        return param_error(location, format!("`{name}: centre ~ {source} depth` takes a number (or a knob) for the centre and the depth"));
    }
    let knob = |defs: &mut Defs, v: &mut Value, span: Span, min: Option<Rational64>, max: Option<Rational64>| -> Result<u32, lalrpop_util::ParseError<usize, T, String>> {
        if let Some(s) = v.knob_slots().first() {
            return Ok(*s);
        }
        let decl = CtlOpts { value: v.constant, value_span: Some(span), min, max, ..Default::default() };
        let s = alloc_ctl(&mut defs.surface, location, &decl)?;
        *v = Value::knob(s, v.constant);
        Ok(s)
    };
    let (zero, one) = (Some(Rational64::new(0, 1)), Some(Rational64::new(1, 1)));
    let centre = knob(defs, &mut v, span, None, None)?;
    let reach = knob(defs, &mut depth, depth_span, zero, one)?;
    defs.surface.name_slots(&[centre, reach], op, Some(&name), None);
    if let Some(c) = defs.surface.controls.get_mut(reach as usize) {
        c.path.lfo_key = Some(weresocool_shared::CtlKey::Depth);
    }
    // The source is a knob too, whose values are the sources' names: the
    // UI turns it live, and a save writes the word back.
    let k = weresocool_ast::DRUM_SOURCES.iter().position(|w| *w == source).unwrap_or(0) as i64;
    let last = weresocool_ast::DRUM_SOURCES.len() as i64 - 1;
    let decl = CtlOpts {
        value: Rational64::from(k),
        value_span: Some(source_span),
        min: Some(Rational64::from(0)),
        max: Some(Rational64::from(last)),
        step: Some(Rational64::from(1)),
        ..Default::default()
    };
    let pick = alloc_ctl(&mut defs.surface, location, &decl)?;
    defs.surface.name_slots(&[pick], op, Some(&name), None);
    if let Some(c) = defs.surface.controls.get_mut(pick as usize) {
        c.path.lfo_key = Some(weresocool_shared::CtlKey::Source);
        c.choices = Some(weresocool_ast::DRUM_SOURCES.iter().map(|w| w.to_string()).collect());
    }
    if let Some(c) = defs.surface.controls.get_mut(centre as usize) {
        c.band = Some(reach);
        c.source = Some(source.clone());
        c.picks = Some(pick);
    }
    let pick = Value::knob(pick, Rational64::from(k));
    Ok((name.clone(), Rational64::new(0, 1), None, Some(weresocool_ast::DrumArg { key: name, value: v, around: Some((source, depth)), pick: Some(pick) })))
}

/// A block's arguments, with a knob on every number in them when `all`
/// (`Delay Ctl { … }`); otherwise just the arguments, spans dropped. On a
/// bus stage (`bus`) an Lfo's rate, depth and phase take no knob yet, so
/// only its base is knobbed there.
pub fn knob_all<T>(
    surface: &mut weresocool_shared::Surface,
    location: usize,
    all: bool,
    bus: bool,
    kv: Vec<(String, EffectVal, ModSpans)>,
) -> Result<Vec<(String, EffectVal)>, lalrpop_util::ParseError<usize, T, String>> {
    let mut out = Vec::with_capacity(kv.len());
    for (name, value, spans) in kv {
        let value = match value {
            EffectVal::Mod(mut m) if all => {
                let knob = |surface: &mut weresocool_shared::Surface, v: Rational64, sp: Option<Span>| -> Result<Option<u32>, lalrpop_util::ParseError<usize, T, String>> {
                    match sp {
                        Some(sp) => Ok(Some(alloc_ctl(surface, location, &CtlOpts { value: v, value_span: Some(sp), ..Default::default() })?)),
                        None => Ok(None),
                    }
                };
                let term = |slot: Option<u32>, v: Rational64| slot.map(|s| vec![weresocool_ast::KnobTerm::one(s, v)]).unwrap_or_default();
                match &mut m.lfo {
                    None => {
                        if m.knobs.is_empty() {
                            m.knobs = term(knob(surface, m.base, spans.value)?, m.base);
                        }
                    }
                    Some(l) => {
                        if m.knobs.is_empty() {
                            m.knobs = term(knob(surface, m.base, spans.lfo.base)?, m.base);
                        }
                        if !bus {
                            if l.ctl.rate.is_empty() {
                                l.ctl.rate = term(knob(surface, l.rate, spans.lfo.rate)?, l.rate);
                            }
                            if l.ctl.depth.is_empty() {
                                l.ctl.depth = term(knob(surface, l.depth, spans.lfo.depth)?, l.depth);
                            }
                            if l.ctl.phase.is_empty() {
                                l.ctl.phase = term(knob(surface, l.phase, spans.lfo.phase)?, l.phase);
                            }
                        }
                    }
                }
                EffectVal::Mod(m)
            }
            other => other,
        };
        out.push((name, value));
    }
    Ok(out)
}

fn param_error<T, V>(location: usize, msg: String) -> Result<V, lalrpop_util::ParseError<usize, T, String>> {
    // `location:param:` marker — rendered with line/column like the drum
    // preset errors (see `extract_preset_error`).
    Err(lalrpop_util::ParseError::User {
        error: format!("{}:param:{}", location, msg),
    })
}

/// One `key: value` inside an effect block — a (modulatable) number, or a
/// word such as `Bandpass` or `Fold`.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectVal {
    Mod(weresocool_ast::ModParam),
    Word(&'static str),
    /// `from: "sub"`: a name in quotes.
    Str(String),
}

fn take_params<T>(
    location: usize,
    op: &str,
    keys: &[&str],
    kv: Vec<(String, EffectVal)>,
) -> Result<Vec<Option<EffectVal>>, lalrpop_util::ParseError<usize, T, String>> {
    let mut out: Vec<Option<EffectVal>> = vec![None; keys.len()];
    for (name, value) in kv {
        let Some(i) = keys.iter().position(|k| *k == name) else {
            return param_error(
                location,
                format!("unknown {} key `{}` — keys: {}", op, name, keys.join(", ")),
            );
        };
        if out[i].is_some() {
            return param_error(location, format!("{} key `{}` given twice", op, name));
        }
        out[i] = Some(value);
    }
    Ok(out)
}

fn num<T>(
    location: usize,
    op: &str,
    key: &str,
    v: Option<EffectVal>,
) -> Result<Option<weresocool_ast::ModParam>, lalrpop_util::ParseError<usize, T, String>> {
    match v {
        Some(EffectVal::Mod(m)) => Ok(Some(m)),
        Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", op, key, w)),
        Some(EffectVal::Str(w)) => param_error(location, format!("{} `{}` wants a number, not `\"{}\"`", op, key, w)),
        None => Ok(None),
    }
}

fn word<T>(
    location: usize,
    op: &str,
    key: &str,
    v: Option<EffectVal>,
    allowed: &[&str],
) -> Result<Option<&'static str>, lalrpop_util::ParseError<usize, T, String>> {
    match v {
        Some(EffectVal::Word(w)) if allowed.contains(&w) => Ok(Some(w)),
        Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` is one of {}, not `{}`", op, key, allowed.join(", "), w)),
        Some(EffectVal::Mod(_)) => param_error(location, format!("{} `{}` is one of {}, not a number", op, key, allowed.join(", "))),
        Some(EffectVal::Str(w)) => param_error(location, format!("{} `{}` is one of {}, not `\"{}\"`", op, key, allowed.join(", "), w)),
        None => Ok(None),
    }
}

pub fn delay_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::DelayParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Delay", weresocool_ast::effects::DELAY_KEYS, kv)?;
    Ok(weresocool_ast::DelayParams {
        time: num(location, "Delay", "time", v[0].take())?,
        feedback: num(location, "Delay", "feedback", v[1].take())?,
        mix: num(location, "Delay", "mix", v[2].take())?,
        damp: num(location, "Delay", "damp", v[3].take())?,
        cross: num(location, "Delay", "cross", v[4].take())?,
        drive: num(location, "Delay", "drive", v[5].take())?,
        shape: shape_word(location, "Delay", v[6].take())?,
    })
}

/// A cell whose elements carry ops, taken from `defs.cell_tails` when the
/// value is that cell alone: `[v0, v1 | ops, …]`.
fn take_cell_tails(defs: &mut Defs, v: &Value) -> Option<(Vec<Value>, Vec<Vec<Term>>)> {
    if *v.constant.numer() != 0 || !v.knobs.is_empty() || v.later.len() != 1 {
        return None;
    }
    let l = &v.later[0];
    let weresocool_ast::LaterKind::Cycle(elems) = &l.kind else { return None };
    if l.coef != Value::constant(Rational64::new(1, 1)) {
        return None;
    }
    let tails = defs.cell_tails.remove(&l.at)?;
    Some((elems.clone(), tails))
}

/// A slot op on a value: the op, or — when the value is a cell with ops on
/// its elements — a `Cycle` of the op on each element with its ops after.
pub fn slot_cell(defs: &mut Defs, m: weresocool_ast::ModParam, make: &dyn Fn(weresocool_ast::ModParam) -> Op) -> Term {
    let v = Value { constant: m.base, knobs: m.knobs.clone(), later: m.later.clone() };
    if m.lfo.is_none() {
        if let Some((elems, tails)) = take_cell_tails(defs, &v) {
            let operations = elems
                .into_iter()
                .zip(tails)
                .map(|(e, tail)| {
                    let mut ops = vec![Term::Op(make(weresocool_ast::ModParam::from_value(&e)))];
                    ops.extend(tail);
                    // The tail is a pipe of its own: `Repeat` and `FitLength`
                    // in it bind what came before them in the element.
                    Term::Op(Op::Compose { operations: handle_fit_length_recursively(handle_prefix_binders(ops)) })
                })
                .collect();
            return Term::Op(Op::Cycle { operations });
        }
    }
    Term::Op(make(m))
}

/// The same for a constant position (`Lm [1, 1/2 | Gm 0]`).
pub fn const_cell(defs: &mut Defs, op: &str, v: Value, make: &dyn Fn(weresocool_ast::effects::Const) -> Op) -> Term {
    if let Some((elems, tails)) = take_cell_tails(defs, &v) {
        let operations = elems
            .into_iter()
            .zip(tails)
            .map(|(e, tail)| {
                let e = structural(defs, op, None, e);
                let mut ops = vec![Term::Op(make(weresocool_ast::effects::Const::from_value(e)))];
                ops.extend(tail);
                Term::Op(Op::Compose { operations: handle_fit_length_recursively(handle_prefix_binders(ops)) })
            })
            .collect();
        return Term::Op(Op::Cycle { operations });
    }
    let v = structural(defs, op, None, v);
    Term::Op(make(weresocool_ast::effects::Const::from_value(v)))
}

/// `FmOsc { ratio, index, feedback }`: `ratio` and `feedback` are constants,
/// `index` is a slot and takes anything a slot takes.
pub fn fm_osc_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
    surface: &mut weresocool_shared::Surface,
) -> Result<Term, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "FmOsc", &["ratio", "index", "feedback"], kv)?;
    // `ratio` and `feedback` are numbers; a knob on one (`FmOsc Ctl { … }`)
    // is structural, like a knob on a length.
    let mut constant = |key: &str, v: Option<EffectVal>, default: Rational64| -> Result<Rational64, lalrpop_util::ParseError<usize, T, String>> {
        match v {
            None => Ok(default),
            Some(EffectVal::Mod(m)) if m.lfo.is_none() && m.later.is_empty() => {
                let slots: Vec<u32> = m.knobs.iter().flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect();
                if !slots.is_empty() {
                    surface.mark_structural(&slots, "FmOsc", None, None);
                }
                Ok(m.base)
            }
            Some(EffectVal::Mod(_)) => param_error(location, format!("FmOsc `{key}` is a number; `index` is the one that moves")),
            Some(EffectVal::Word(w)) => param_error(location, format!("FmOsc `{key}` wants a number, not `{w}`")),
            Some(EffectVal::Str(w)) => param_error(location, format!("FmOsc `{key}` wants a number, not `\"{w}\"`")),
        }
    };
    let ratio = constant("ratio", v[0].take(), Rational64::new(1, 1))?;
    let index = match v[1].take() {
        Some(EffectVal::Mod(m)) => m,
        Some(EffectVal::Word(w)) => return param_error(location, format!("FmOsc `index` wants a number, not `{w}`")),
        Some(EffectVal::Str(w)) => return param_error(location, format!("FmOsc `index` wants a number, not `\"{w}\"`")),
        None => weresocool_ast::ModParam::constant(Rational64::new(1, 1)),
    };
    let feedback = constant("feedback", v[2].take(), Rational64::new(0, 1))?;
    Ok(Term::Op(Op::FmOsc2 { ratio, index, feedback }))
}

pub fn reverb_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::ReverbParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Reverb", weresocool_ast::effects::REVERB_KEYS, kv)?;
    Ok(weresocool_ast::ReverbParams {
        size: num(location, "Reverb", "size", v[0].take())?,
        damp: num(location, "Reverb", "damp", v[1].take())?,
        mix: num(location, "Reverb", "mix", v[2].take())?,
        decay: num(location, "Reverb", "decay", v[3].take())?,
        predelay: num(location, "Reverb", "predelay", v[4].take())?,
        low: num(location, "Reverb", "low", v[5].take())?,
        high: num(location, "Reverb", "high", v[6].take())?,
        width: num(location, "Reverb", "width", v[7].take())?,
        freeze: num(location, "Reverb", "freeze", v[8].take())?,
        shimmer: num(location, "Reverb", "shimmer", v[9].take())?,
    })
}

pub fn filter_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::FilterParams, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::FilterMode;
    let mut v = take_params(location, "Filter", weresocool_ast::effects::FILTER_KEYS, kv)?;
    let mode = word(location, "Filter", "mode", v[3].take(), FilterMode::NAMES)?.and_then(FilterMode::from_name);
    Ok(weresocool_ast::FilterParams {
        cutoff: num(location, "Filter", "cutoff", v[0].take())?,
        res: num(location, "Filter", "res", v[1].take())?,
        drive: num(location, "Filter", "drive", v[2].take())?,
        mode,
        gain: num(location, "Filter", "gain", v[4].take())?,
        shape: shape_word(location, "Filter", v[5].take())?,
    })
}

/// `Lowpass { cutoff: 30, q: 1 }` and its siblings. A voice filter belongs to
/// the point, so its parameters take every shape and either clock.
pub fn voice_filter_params<T>(
    location: usize,
    mode: weresocool_ast::FilterMode,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::effects::VoiceFilter, lalrpop_util::ParseError<usize, T, String>> {
    let name = mode.name();
    let mut v = take_params(location, name, weresocool_ast::effects::VOICE_FILTER_KEYS, kv)?;
    let point_num = |key: &str, v: Option<EffectVal>| match v {
        Some(EffectVal::Mod(m)) => Ok(Some(m)),
        Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", name, key, w)),
        Some(EffectVal::Str(w)) => param_error(location, format!("{} `{}` wants a number, not `\"{}\"`", name, key, w)),
        None => Ok(None),
    };
    let cutoff = point_num("cutoff", v[0].take())?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:{} needs `cutoff` (a ratio of f)", location, name),
    })?;
    let q = point_num("q", v[1].take())?.unwrap_or_else(|| weresocool_ast::ModParam::constant(Rational64::new(1, 1)));
    let gain = point_num("gain", v[2].take())?.unwrap_or_else(|| weresocool_ast::ModParam::constant(Rational64::new(1, 1)));
    Ok(weresocool_ast::effects::VoiceFilter { mode, cutoff, q, gain })
}

/// `Strike { hard: 1/2 }`, `Bow { pressure: 1/2, velocity: 1/2 }`: plain
/// numbers, in key order, `None` where unwritten.
pub fn exciter_params<T>(
    location: usize,
    op: &str,
    keys: &[&str],
    kv: Vec<(String, EffectVal)>,
) -> Result<Vec<Option<Rational64>>, lalrpop_util::ParseError<usize, T, String>> {
    let v = take_params(location, op, keys, kv)?;
    v.into_iter()
        .zip(keys)
        .map(|(v, key)| match v {
            Some(EffectVal::Mod(m)) if m.lfo.is_none() && m.knobs.is_empty() && m.later.is_empty() => Ok(Some(m.base)),
            Some(EffectVal::Mod(_)) => param_error(location, format!("{} `{}` is a number: the note is its clock, so no Lfo, knob or cell here yet", op, key)),
            Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", op, key, w)),
            Some(EffectVal::Str(w)) => param_error(location, format!("{} `{}` wants a number, not `\"{}\"`", op, key, w)),
            None => Ok(None),
        })
        .collect()
}

/// `shape: Tanh | Fold | Clip` on anything with a drive.
fn shape_word<T>(
    location: usize,
    op: &str,
    v: Option<EffectVal>,
) -> Result<Option<weresocool_ast::DriveShape>, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::DriveShape;
    Ok(word(location, op, "shape", v, &["Tanh", "Fold", "Clip"])?.map(|w| match w {
        "Fold" => DriveShape::Fold,
        "Clip" => DriveShape::Clip,
        _ => DriveShape::Tanh,
    }))
}

/// `Body { fm: 1, modes: 12, decay: 3/2, bright: 3/4, spread: 3/2, mix: 1/2, drive: 1, shape: Tanh }`.
/// A body belongs to the point, so its parameters take every shape and
/// either clock. Unwritten keys take the defaults.
pub fn voice_body_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::VoiceBody, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Body", weresocool_ast::effects::VOICE_BODY_KEYS, kv)?;
    let d = weresocool_ast::VoiceBody::default();
    let point_num = |key: &str, v: Option<EffectVal>, or: weresocool_ast::ModParam| match v {
        Some(EffectVal::Mod(m)) => Ok(m),
        Some(EffectVal::Word(w)) => param_error(location, format!("Body `{}` wants a number, not `{}`", key, w)),
        Some(EffectVal::Str(w)) => param_error(location, format!("Body `{}` wants a number, not `\"{}\"`", key, w)),
        None => Ok(or),
    };
    Ok(weresocool_ast::VoiceBody {
        fm: point_num("fm", v[0].take(), d.fm)?,
        modes: point_num("modes", v[1].take(), d.modes)?,
        decay: point_num("decay", v[2].take(), d.decay)?,
        bright: point_num("bright", v[3].take(), d.bright)?,
        spread: point_num("spread", v[4].take(), d.spread)?,
        mix: point_num("mix", v[5].take(), d.mix)?,
        drive: point_num("drive", v[6].take(), d.drive)?,
        shape: shape_word(location, "Body", v[7].take())?.unwrap_or_default(),
        ratios: ratios_word(location, "Body", v[8].take())?.unwrap_or_default(),
        strike: point_num("strike", v[9].take(), d.strike)?,
    })
}

/// `ratios: Free | Bar | Marimba | Bell | Drum` on a body.
fn ratios_word<T>(
    location: usize,
    op: &str,
    v: Option<EffectVal>,
) -> Result<Option<weresocool_ast::ModeSet>, lalrpop_util::ParseError<usize, T, String>> {
    Ok(word(location, op, "ratios", v, weresocool_ast::ModeSet::NAMES)?.and_then(weresocool_ast::ModeSet::from_name))
}

pub fn drive_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::DriveParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Drive", weresocool_ast::effects::DRIVE_KEYS, kv)?;
    let shape = shape_word(location, "Drive", v[2].take())?;
    Ok(weresocool_ast::DriveParams {
        gain: num(location, "Drive", "gain", v[0].take())?,
        out: num(location, "Drive", "out", v[1].take())?,
        shape,
    })
}

pub fn ring_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::RingParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Ring", weresocool_ast::effects::RING_KEYS, kv)?;
    Ok(weresocool_ast::RingParams {
        fm: num(location, "Ring", "fm", v[0].take())?,
        depth: num(location, "Ring", "depth", v[1].take())?,
    })
}

pub fn comb_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::CombParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Comb", weresocool_ast::effects::COMB_KEYS, kv)?;
    Ok(weresocool_ast::CombParams {
        fm: num(location, "Comb", "fm", v[0].take())?,
        feedback: num(location, "Comb", "feedback", v[1].take())?,
        damp: num(location, "Comb", "damp", v[2].take())?,
        mix: num(location, "Comb", "mix", v[3].take())?,
        drive: num(location, "Comb", "drive", v[4].take())?,
        shape: shape_word(location, "Comb", v[5].take())?,
    })
}

pub fn resonator_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::ResonatorParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Resonator", weresocool_ast::effects::RESONATOR_KEYS, kv)?;
    Ok(weresocool_ast::ResonatorParams {
        fm: num(location, "Resonator", "fm", v[0].take())?,
        modes: num(location, "Resonator", "modes", v[1].take())?,
        decay: num(location, "Resonator", "decay", v[2].take())?,
        bright: num(location, "Resonator", "bright", v[3].take())?,
        spread: num(location, "Resonator", "spread", v[4].take())?,
        mix: num(location, "Resonator", "mix", v[5].take())?,
        drive: num(location, "Resonator", "drive", v[6].take())?,
        shape: shape_word(location, "Resonator", v[7].take())?,
        ratios: ratios_word(location, "Resonator", v[8].take())?,
        strike: num(location, "Resonator", "strike", v[9].take())?,
    })
}

pub fn loop_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::LoopParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Loop", weresocool_ast::effects::LOOP_KEYS, kv)?;
    Ok(weresocool_ast::LoopParams {
        chain: Vec::new(),
        time: num(location, "Loop", "time", v[0].take())?,
        fm: num(location, "Loop", "fm", v[1].take())?,
        gain: num(location, "Loop", "gain", v[2].take())?,
        damp: num(location, "Loop", "damp", v[3].take())?,
        drive: num(location, "Loop", "drive", v[4].take())?,
        shape: shape_word(location, "Loop", v[5].take())?,
        mix: num(location, "Loop", "mix", v[6].take())?,
    })
}

pub fn crush_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::CrushParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Crush", weresocool_ast::effects::CRUSH_KEYS, kv)?;
    Ok(weresocool_ast::CrushParams {
        bits: num(location, "Crush", "bits", v[0].take())?,
        rate: num(location, "Crush", "rate", v[1].take())?,
        mix: num(location, "Crush", "mix", v[2].take())?,
    })
}

pub fn grain_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::GrainParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Grain", weresocool_ast::effects::GRAIN_KEYS, kv)?;
    Ok(weresocool_ast::GrainParams {
        size: num(location, "Grain", "size", v[0].take())?,
        density: num(location, "Grain", "density", v[1].take())?,
        pitch: num(location, "Grain", "pitch", v[2].take())?,
        spray: num(location, "Grain", "spray", v[3].take())?,
        freeze: num(location, "Grain", "freeze", v[4].take())?,
        mix: num(location, "Grain", "mix", v[5].take())?,
    })
}

pub fn limit_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::LimitParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Limit", weresocool_ast::effects::LIMIT_KEYS, kv)?;
    Ok(weresocool_ast::LimitParams {
        gain: num(location, "Limit", "gain", v[0].take())?,
        ceiling: num(location, "Limit", "ceiling", v[1].take())?,
        release: num(location, "Limit", "release", v[2].take())?,
        lookahead: num(location, "Limit", "lookahead", v[3].take())?,
    })
}

/// Legacy. `Mod { on: Fm, rate: 1/4, depth: 1/16 [, shape, phase] }` is
/// `Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }`, and parses to exactly that op,
/// so the two render bit-for-bit alike. `Fa` and `Pa` are additive and get a
/// base of 0; `Fm` and `Gm` multiply and get 1.
pub fn mod_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::Op, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::{LfoClock, LfoShape, ModParam, Op};
    let mut v = take_params(location, "Mod", weresocool_ast::effects::MOD_KEYS, kv)?;

    let on = word(location, "Mod", "on", v[0].take(), &["Fm", "Fa", "Gm", "Pa"])?;
    let Some(on) = on else {
        return param_error(location, "Mod needs `on` — one of Fm, Fa, Gm, Pa".to_string());
    };
    let rate = num(location, "Mod", "rate", v[1].take())?;
    let depth = num(location, "Mod", "depth", v[2].take())?;
    let Some(rate) = rate else {
        return param_error(location, "Mod needs `rate` (cycles per l)".to_string());
    };
    let Some(depth) = depth else {
        return param_error(location, "Mod needs `depth`".to_string());
    };
    let shape = match word(
        location,
        "Mod",
        "shape",
        v[3].take(),
        &["Sine", "Tri", "Saw", "Square", "Sh", "Walk"],
    )? {
        Some("Tri") => LfoShape::Triangle,
        Some("Saw") => LfoShape::Saw,
        Some("Square") => LfoShape::Square,
        Some("Sh") => LfoShape::SampleHold,
        Some("Walk") => LfoShape::Walk,
        _ => LfoShape::Sine,
    };
    let phase = num(location, "Mod", "phase", v[4].take())?;
    let lfo = weresocool_ast::Lfo {
        rate: rate.base,
        depth: depth.base,
        shape,
        phase: phase.map_or_else(|| Rational64::new(0, 1), |p| p.base),
        clock: LfoClock::Piece,
        ctl: Default::default(),
    };
    let one = Rational64::new(1, 1);
    let zero = Rational64::new(0, 1);
    Ok(match on {
        "Fa" => Op::TransposeA { a: ModParam { base: zero, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        "Gm" => Op::Gain { m: ModParam { base: one, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        "Pa" => Op::PanA { a: ModParam { base: zero, lfo: Some(lfo), knobs: vec![], later: vec![] } },
        _ => Op::TransposeM { m: ModParam { base: one, lfo: Some(lfo), knobs: vec![], later: vec![] } },
    })
}

/// `Lfo { rate, depth [, shape, phase] }`. `rate` and `depth` are required:
/// an LFO with neither is a typo, not a modulation.
/// `Lfo { base: 3/4, rate: 1/4, depth: 1/16 }` — a whole modulated parameter.
///
/// `base` is the value being wobbled. It lives on the `ModParam` rather than on
/// the `Lfo`, but it is written inside the block so that a modulated parameter
/// is an ordinary `Name { key: value }` like everything else in the language
/// instead of needing an infix operator nothing else uses. Omitted, it is 0.
pub fn lfo_def<T>(
    location: usize,
    all: bool,
    kv: Vec<(String, LfoArg)>,
    surface: &mut weresocool_shared::Surface,
    _values: &weresocool_ast::Values,
) -> Result<(Rational64, weresocool_ast::Lfo, Vec<weresocool_ast::KnobTerm>, LfoSpans, Vec<weresocool_ast::Later>), lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::effects::LFO_KEYS;
    let mut base = None;
    let mut rate = None;
    let mut depth = None;
    let mut shape = None;
    let mut phase = None;
    let mut clock = None;
    for (name, value) in kv {
        let slot: &mut Option<LfoArg> = match name.as_str() {
            "base" => &mut base,
            "rate" => &mut rate,
            "depth" => &mut depth,
            "shape" => &mut shape,
            "phase" => &mut phase,
            "clock" => &mut clock,
            _ => {
                return param_error(
                    location,
                    format!("unknown Lfo key `{}` — keys: {}", name, LFO_KEYS.join(", ")),
                )
            }
        };
        if slot.is_some() {
            return param_error(location, format!("Lfo key `{}` given twice", name));
        }
        *slot = Some(value);
    }
    // Each numeric key: its constant part, its knob part, and where its
    // number is. Under `Lfo Ctl { }` a plain number becomes a knob.
    let mut spans = LfoSpans::default();
    let val = |name: &str, v: Option<LfoArg>, surface: &mut weresocool_shared::Surface, span_out: &mut Option<Span>| -> Result<Option<(Rational64, Vec<weresocool_ast::KnobTerm>, Vec<weresocool_ast::Later>)>, lalrpop_util::ParseError<usize, T, String>> {
        match v {
            Some(LfoArg::Val(v, sp)) if v.has_waves() => {
                let _ = sp;
                return Err(lalrpop_util::ParseError::User { error: format!("{}:param:Lfo `{}` cannot ride a wave; a value with an Lfo in it goes on the parameter, not on an Lfo's key", location, name) });
            }
            Some(LfoArg::Val(v, sp)) => {
                if let Some(sp) = sp {
                    *span_out = Some(sp);
                    if all {
                        let slot = alloc_ctl(surface, location, &CtlOpts { value: v.constant, value_span: Some(sp), ..Default::default() })?;
                        return Ok(Some((v.constant, vec![weresocool_ast::KnobTerm::one(slot, v.constant)], Vec::new())));
                    }
                }
                Ok(Some((v.constant, v.knobs, v.later)))
            }
            Some(LfoArg::Shape(_)) | Some(LfoArg::Clock(_)) => param_error(location, format!("Lfo `{}` wants a number", name)),
            None => Ok(None),
        }
    };
    let (rate, rate_knobs, rate_later) = val("rate", rate, surface, &mut spans.rate)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `rate` (cycles per l)", location),
    })?;
    let (depth, depth_knobs, depth_later) = val("depth", depth, surface, &mut spans.depth)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `depth`", location),
    })?;
    let (phase, phase_knobs, phase_later) = val("phase", phase, surface, &mut spans.phase)?.unwrap_or_else(|| (Rational64::new(0, 1), Vec::new(), Vec::new()));
    let shape = match shape {
        // A value named inside a `Fn` is read live, as its knobs.
        Some(LfoArg::Shape(weresocool_ast::LfoShape::Fn(src))) => {
            validate_fn(location, &src)?;
            weresocool_ast::LfoShape::Fn(src)
        }
        Some(LfoArg::Shape(s)) => s,
        Some(_) => {
            return param_error(location, "Lfo `shape` is Sine, Tri, Saw, Square, Sh, Walk, Env [ … ], Table [ … ], Steps [ … ] or Fn `…`".to_string())
        }
        None => weresocool_ast::LfoShape::Sine,
    };
    match &shape {
        weresocool_ast::LfoShape::Env(p) | weresocool_ast::LfoShape::Table(p) | weresocool_ast::LfoShape::Steps(p) if p.is_empty() => {
            return param_error(location, "Lfo shape needs at least one point".to_string())
        }
        _ => {}
    }
    let clock = match clock {
        Some(LfoArg::Clock(c)) => c,
        Some(_) => return param_error(location, "Lfo `clock` is Piece or Note".to_string()),
        None => weresocool_ast::LfoClock::Piece,
    };
    let (base, base_knobs, base_later) = val("base", base, surface, &mut spans.base)?.unwrap_or_else(|| (Rational64::new(0, 1), Vec::new(), Vec::new()));
    let ctl = weresocool_ast::LfoCtl { rate: rate_knobs, depth: depth_knobs, phase: phase_knobs, rate_later, depth_later, phase_later };
    Ok((base, weresocool_ast::Lfo { rate, depth, shape, phase, clock, ctl }, base_knobs, spans, base_later))
}

pub fn validate_drum_preset<T>(
    location: usize,
    drum: &str,
    preset: &str,
    available: &[&str],
) -> Result<(), lalrpop_util::ParseError<usize, T, String>> {
    if available.contains(&preset) {
        Ok(())
    } else {
        // `location:preset:` marker — the error sites in this file key on
        // it to render a preset-specific message (the bare `location:msg`
        // shape is claimed by the color-error path).
        Err(lalrpop_util::ParseError::User {
            error: format!(
                "{}:preset:unknown {} preset `{}` — available: {}",
                location,
                drum,
                preset,
                available.join(", ")
            ),
        })
    }
}

/// Drum preset errors arrive as `location:preset:message` (see
/// `validate_drum_preset`). Returns `(line, column, message)` when the
/// User error is preset-shaped, mapping the location through the source
/// map exactly like the color-error path does.
fn extract_preset_error(
    err_str: &str,
    composition: &str,
    source_map: &SourceMap,
) -> Option<(usize, usize, String)> {
    let (loc_str, rest) = err_str.split_once(':')?;
    let msg = rest
        .strip_prefix("preset:")
        .or_else(|| rest.strip_prefix("param:"))?;
    let loc = loc_str.parse::<usize>().ok()?;
    let (line, column) = line_col(composition, source_map, loc);
    Some((line, column, msg.to_string()))
}

/// Line and column of a processed-text offset, in the composition.
fn line_col(composition: &str, source_map: &SourceMap, loc: usize) -> (usize, usize) {
    let start = source_map.to_original(loc);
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

pub fn handle_fit_length_recursively(terms: Vec<Term>) -> Vec<Term> {
    let mut result = vec![];
    let mut i = 0;

    for term in terms.iter() {
        if i == 0 {
            result.push(term.to_owned());
        } else {
            match term {
                Term::Op(op) => match op {
                    Op::WithLengthRatioOf { with_length_of, .. } => {
                        let op1 = Term::Op(Op::Compose {
                            operations: result[0..i].into_iter().cloned().collect(),
                        });
                        result = vec![Term::Op(Op::Compose {
                            operations: vec![
                                op1.to_owned(),
                                Term::Op(Op::WithLengthRatioOf {
                                    with_length_of: with_length_of.clone(),
                                    main: Some(Box::new(op1)),
                                }),
                            ],
                        })];
                        i = 0;
                    }
                    _ => result.push(term.to_owned()),
                },
                _ => result.push(term.to_owned()),
            }
        }
        i += 1;
    }

    result
}

/// `Repeat n` binds everything to its left in the pipe: the grammar parses
/// it with empty operations, and this pass moves the prefix inside —
/// `a | b | Repeat 2 | c` is `[Repeat{[a, b]}, c]`. At the head of a pipe
/// there is nothing to bind and the op keeps its empty list, which repeats
/// the input itself. (`Accum` is not a binder: its steps are written inside
/// its brackets, and it distributes over the prefix like `Seq`.)
pub fn handle_prefix_binders(terms: Vec<Term>) -> Vec<Term> {
    let mut result: Vec<Term> = vec![];
    for term in terms {
        match term {
            Term::Op(Op::Repeat { operations, count }) if operations.is_empty() && !result.is_empty() => {
                let prefix = std::mem::take(&mut result);
                result.push(Term::Op(Op::Repeat { operations: prefix, count }));
            }
            other => result.push(other),
        }
    }
    result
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

/// `At { x: 1/2, y: 0, z: 2 }` — a place in the room. Every key is optional
/// and every one takes `~ Lfo { … }`, because a position that moves is far
/// easier to hear than one that stands still. Omitted: `x` and `y` are 0 and
/// `z` is 1, the reference distance dead ahead.
pub fn at_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::Placement, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "At", weresocool_ast::effects::AT_KEYS, kv)?;
    Ok(weresocool_ast::Placement {
        x: num(location, "At", "x", v[0].take())?,
        y: num(location, "At", "y", v[1].take())?,
        z: num(location, "At", "z", v[2].take())?,
    })
}

/// `Room { size: 3/4, damp: 1/2 }` — a stage: the space the listener is in.
pub fn room_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::RoomParams, lalrpop_util::ParseError<usize, T, String>> {
    let mut v = take_params(location, "Room", weresocool_ast::effects::ROOM_KEYS, kv)?;
    Ok(weresocool_ast::RoomParams {
        size: num(location, "Room", "size", v[0].take())?,
        damp: num(location, "Room", "damp", v[1].take())?,
    })
}
