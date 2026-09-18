lalrpop_mod!(pub socool);
use crate::error_handling::{handle_parse_error, ExtractedParseError};
use crate::imports::{get_filepath_and_import_name, is_import};
use colored::*;
use num_rational::Rational64;
use path_clean::PathClean;
use weresocool_ast::color::ColorValue;
use weresocool_ast::{Defs, NormalForm, Normalize, Op, Term};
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
            // Lists and generators are STRUCTURAL, like FunDef — consumers
            // need the term itself, not its flattened result: `*gen` must
            // re-generate (seeded) per use, and named lists are indexed
            // (`list @ [1, 2]`). Memoizing them to Nf broke both ("Using
            // non-generator as generator" / list-index mocks). Pass through —
            // EXCEPT the render roots (`main`, `expect`), which downstream
            // code consumes as Nf.
            Term::Lop(lop) => {
                if name == "main" || name == "expect" {
                    let mut nf = NormalForm::init();
                    lop.apply_to_normal_form(&mut nf, &mut defs)?;
                    defs.ops.insert(&scope_name, &name, Term::Nf(nf.clone()));
                    result.ops.insert(&scope_name, &name, Term::Nf(nf));
                } else {
                    result.ops.insert(&scope_name, &name, Term::Lop(lop.to_owned()));
                }
            }
            Term::Gen(generator) => {
                if name == "main" || name == "expect" {
                    let mut nf = NormalForm::init();
                    generator.apply_to_normal_form(&mut nf, &mut defs)?;
                    defs.ops.insert(&scope_name, &name, Term::Nf(nf.clone()));
                    result.ops.insert(&scope_name, &name, Term::Nf(nf));
                } else {
                    result.ops.insert(&scope_name, &name, Term::Gen(generator.to_owned()));
                }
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
    }

    let parse_start = timing_now!();
    let init = socool::SoCoolParser::new().parse(&mut defs, &processed_composition);
    timing_print!("[parse_file] SoCoolParser::parse: {:?}", parse_start.elapsed());

    match init {
        Ok(init) => {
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
/// One `key: value` inside `Lfo { … }` — a number, or a shape name.
#[derive(Debug, Clone, PartialEq)]
pub enum LfoArg {
    Num(Rational64),
    Shape(weresocool_ast::LfoShape),
    Clock(weresocool_ast::LfoClock),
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
        Some(EffectVal::Mod(m)) => {
            if m.lfo.as_ref().is_some_and(|l| l.clock == weresocool_ast::LfoClock::Note) {
                return param_error(
                    location,
                    format!("{} `{}`: a bus effect has no note, so its Lfo reads the piece clock — `clock: Note` belongs on Fm, Fa, Gm or Pa", op, key),
                );
            }
            if m.lfo.as_ref().is_some_and(|l| !l.shape.is_builtin()) {
                return param_error(
                    location,
                    format!("{} `{}`: a bus stage's Lfo is Sine, Tri, Saw, Square, Sh or Walk — Env, Table, Steps and Fn belong on the point's own slots (Fm, Gm, Pa, Xa, Ya, Za, Ry)", op, key),
                );
            }
            Ok(Some(m))
        }
        Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", op, key, w)),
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
    })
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
    })
}

pub fn filter_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::FilterParams, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::FilterMode;
    let mut v = take_params(location, "Filter", weresocool_ast::effects::FILTER_KEYS, kv)?;
    let mode = word(location, "Filter", "mode", v[3].take(), &["Lowpass", "Bandpass", "Highpass"])?.map(|w| match w {
        "Bandpass" => FilterMode::Bandpass,
        "Highpass" => FilterMode::Highpass,
        _ => FilterMode::Lowpass,
    });
    Ok(weresocool_ast::FilterParams {
        cutoff: num(location, "Filter", "cutoff", v[0].take())?,
        res: num(location, "Filter", "res", v[1].take())?,
        drive: num(location, "Filter", "drive", v[2].take())?,
        mode,
    })
}

/// `Lowpass { cutoff: 30, q: 1 }` and its siblings. A voice filter belongs to
/// the point, so its parameters take every shape and either clock.
pub fn voice_filter_params<T>(
    location: usize,
    mode: weresocool_ast::FilterMode,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::effects::VoiceFilter, lalrpop_util::ParseError<usize, T, String>> {
    let name = match mode {
        weresocool_ast::FilterMode::Lowpass => "Lowpass",
        weresocool_ast::FilterMode::Highpass => "Highpass",
        weresocool_ast::FilterMode::Bandpass => "Bandpass",
    };
    let mut v = take_params(location, name, weresocool_ast::effects::VOICE_FILTER_KEYS, kv)?;
    let point_num = |key: &str, v: Option<EffectVal>| match v {
        Some(EffectVal::Mod(m)) => Ok(Some(m)),
        Some(EffectVal::Word(w)) => param_error(location, format!("{} `{}` wants a number, not `{}`", name, key, w)),
        None => Ok(None),
    };
    let cutoff = point_num("cutoff", v[0].take())?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:{} needs `cutoff` (a ratio of f)", location, name),
    })?;
    let q = point_num("q", v[1].take())?.unwrap_or_else(|| weresocool_ast::ModParam::constant(Rational64::new(1, 1)));
    Ok(weresocool_ast::effects::VoiceFilter { mode, cutoff, q })
}

pub fn drive_params<T>(
    location: usize,
    kv: Vec<(String, EffectVal)>,
) -> Result<weresocool_ast::DriveParams, lalrpop_util::ParseError<usize, T, String>> {
    use weresocool_ast::DriveShape;
    let mut v = take_params(location, "Drive", weresocool_ast::effects::DRIVE_KEYS, kv)?;
    let shape = word(location, "Drive", "shape", v[2].take(), &["Tanh", "Fold", "Clip"])?.map(|w| match w {
        "Fold" => DriveShape::Fold,
        "Clip" => DriveShape::Clip,
        _ => DriveShape::Tanh,
    });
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
    };
    let one = Rational64::new(1, 1);
    let zero = Rational64::new(0, 1);
    Ok(match on {
        "Fa" => Op::TransposeA { a: ModParam { base: zero, lfo: Some(lfo) } },
        "Gm" => Op::Gain { m: ModParam { base: one, lfo: Some(lfo) } },
        "Pa" => Op::PanA { a: ModParam { base: zero, lfo: Some(lfo) } },
        _ => Op::TransposeM { m: ModParam { base: one, lfo: Some(lfo) } },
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
    kv: Vec<(String, LfoArg)>,
) -> Result<(Rational64, weresocool_ast::Lfo), lalrpop_util::ParseError<usize, T, String>> {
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
    let num = |name: &str, v: Option<LfoArg>| match v {
        Some(LfoArg::Num(r)) => Ok(Some(r)),
        Some(LfoArg::Shape(_)) | Some(LfoArg::Clock(_)) => {
            param_error(location, format!("Lfo `{}` wants a number", name))
        }
        None => Ok(None),
    };
    let rate = num("rate", rate)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `rate` (cycles per l)", location),
    })?;
    let depth = num("depth", depth)?.ok_or_else(|| lalrpop_util::ParseError::User {
        error: format!("{}:param:Lfo needs `depth`", location),
    })?;
    let phase = num("phase", phase)?.unwrap_or_else(|| Rational64::new(0, 1));
    let shape = match shape {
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
        weresocool_ast::LfoShape::Fn(src) => {
            if let Err((at, msg)) = weresocool_ast::fn_expr::parse(src) {
                return param_error(location, format!("Fn `{}`: {} (at offset {})", src, msg, at));
            }
        }
        _ => {}
    }
    let clock = match clock {
        Some(LfoArg::Clock(c)) => c,
        Some(_) => return param_error(location, "Lfo `clock` is Piece or Note".to_string()),
        None => weresocool_ast::LfoClock::Piece,
    };
    let base = num("base", base)?.unwrap_or_else(|| Rational64::new(0, 1));
    Ok((base, weresocool_ast::Lfo { rate, depth, shape, phase, clock }))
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
    Some((line, column, msg.to_string()))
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

pub fn handle_repeat_recursively(terms: Vec<Term>) -> Vec<Term> {
    let mut result = vec![];
    let mut i = 0;

    for term in terms.iter() {
        match term {
            Term::Op(Op::Sequence { operations, .. }) => {
                // Check if this Sequence is all AsIs operations (i.e., a Repeat)
                let all_asis = operations.iter().all(|op| {
                    matches!(op, Term::Op(Op::AsIs))
                });

                if all_asis && !operations.is_empty() && i > 0 {
                    // This is a Repeat! Take all previous operations and wrap them
                    let count = operations.len() as i64;
                    let ops_to_repeat = result.drain(0..i).collect();

                    result.push(Term::Op(Op::Repeat {
                        operations: ops_to_repeat,
                        count,
                    }));

                    // Reset index since we collapsed everything into a Repeat
                    i = 1;
                } else {
                    // Normal Sequence, just add it
                    result.push(term.to_owned());
                    i += 1;
                }
            }
            _ => {
                result.push(term.to_owned());
                i += 1;
            }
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
