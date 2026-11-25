//! Core formatting logic using pretty.rs

/// Indentation size (number of spaces per level)
const INDENT: isize = 4;

use crate::FormatConfig;
use num_rational::Rational64;
use pretty::{Arena, DocAllocator, DocBuilder};
use std::collections::HashSet;
use weresocool_ast::{
    ExtOp,
    FunDef, Op, Term,
    color::{ColorValue, CssOrHex},
    operations::Defs,
};
use weresocool_parser::{Init, ParsedComposition};

/// Context for formatting that carries defs for lookups (colors, wgsl, etc.)
struct FormatContext<'a> {
    defs: &'a Defs,
    /// Original source text (for final output)
    original_source: Option<&'a str>,
    /// Span source (processed, for span lookups - may differ from original if WGSL was processed)
    span_source: Option<&'a str>,
}

/// Append stems syntax to a definition if it's "main" and stems exist
fn append_stems_if_main<'a>(
    arena: &'a Arena<'a>,
    base_doc: DocBuilder<'a, Arena<'a>>,
    name: &str,
    stems: &HashSet<String>,
) -> DocBuilder<'a, Arena<'a>> {
    if name == "main" && !stems.is_empty() {
        let mut stems_vec: Vec<_> = stems.iter().collect();
        stems_vec.sort();
        let stems_str = stems_vec.into_iter().cloned().collect::<Vec<_>>().join(", ");
        base_doc
            .append(arena.text(" -> ["))
            .append(arena.text(stems_str))
            .append(arena.text("]"))
    } else {
        base_doc
    }
}

/// Format a complete parsed composition
pub fn format_composition(parsed: &ParsedComposition, config: &FormatConfig) -> String {
    format_composition_with_source(parsed, "", "", config)
}

/// Format with access to original source for better preservation
/// Comments are preserved through normalize_def_whitespace - no separate extraction needed
pub fn format_composition_with_source(parsed: &ParsedComposition, original_source: &str, span_source: &str, config: &FormatConfig) -> String {
    let arena = Arena::new();
    let doc = format_composition_doc(&arena, parsed, original_source, span_source, config);
    let mut output = String::new();
    doc.render_fmt(config.max_width, &mut output).unwrap();
    output
}

/// Format just an init block
pub fn format_init_block(init: &Init, config: &FormatConfig) -> String {
    let arena = Arena::new();
    let doc = format_init(&arena, init, None);
    let mut output = String::new();
    doc.render_fmt(config.max_width, &mut output).unwrap();
    output
}

fn format_composition_doc<'a>(
    arena: &'a Arena<'a>,
    parsed: &ParsedComposition,
    original_source: &'a str,
    span_source: &'a str,
    _config: &FormatConfig,
) -> DocBuilder<'a, Arena<'a>> {
    let ctx = FormatContext {
        defs: &parsed.defs,
        original_source: if original_source.is_empty() { None } else { Some(original_source) },
        span_source: if span_source.is_empty() { None } else { Some(span_source) },
    };
    let init_doc = format_init(arena, &parsed.init, Some(&parsed.defs.surface));
    // Comments above the header ride along with it.
    let init_doc = match ctx.original_source.and_then(|src| leading_comments(src, src.find('{')?)) {
        Some(c) => arena.text(c).append(arena.hardline()).append(init_doc),
        None => init_doc,
    };

    // Get definitions from global scope
    // (source position, doc): op defs and value defs, emitted in source order.
    let mut defs_docs: Vec<(usize, DocBuilder<'a, Arena<'a>>)> = Vec::new();
    let start_of = |name: &str| parsed.defs.spans.get_def(name).map(|s| s.start).unwrap_or(usize::MAX);
    for (scope_name, scope) in parsed.defs.ops.iter() {
        // Only format global scope definitions
        if scope_name == "global" {
            for (name, term) in scope.iter() {
                // Try to use span-based source preservation first
                // Use span_source for lookups (it matches the spans), but original_source for content
                if let (Some(orig_src), Some(span_src)) = (ctx.original_source, ctx.span_source) {
                    if let Some(span) = parsed.defs.spans.get_def(name) {
                        if span.end <= span_src.len() {
                            // Find corresponding position in original source
                            // For now, use original source directly since we need the WGSL content
                            // This works because definition names are the same in both sources
                            if let Some(orig_span) = find_def_in_source(orig_src, name) {
                                let def_text = crate::modernize::modernize(&orig_src[orig_span.0..orig_span.1]);
                                let normalized = normalize_def_whitespace(&def_text);
                                // The comment block just above a def belongs to it.
                                let normalized = match leading_comments(orig_src, orig_span.0) {
                                    Some(c) => format!("{c}\n{normalized}"),
                                    None => normalized,
                                };
                                let base_doc = arena.text(normalized);
                                // Append stems from parsed data (not from source string)
                                let def_doc = append_stems_if_main(arena, base_doc, name, &parsed.defs.ops.stems);
                                defs_docs.push((start_of(name), def_doc));
                                continue;
                            }
                        }
                    }
                }

                // Fallback to AST-based formatting
                let def_doc = match term {
                    Term::FunDef(fun) => format_fundef(arena, &ctx, fun),
                    _ => {
                        let term_doc = format_term(arena, &ctx, term);
                        let base_doc = arena
                            .text(name.clone())
                            .append(arena.text(" = "))
                            .append(term_doc);
                        append_stems_if_main(arena, base_doc, name, &parsed.defs.ops.stems)
                    }
                };
                defs_docs.push((start_of(name), def_doc));
            }
        }
    }

    // Value defs: `speed = ^2 { max: 4 }`. Kept as written; a value's knobs
    // and arithmetic are not reconstructed from the polynomial.
    for name in parsed.defs.values.keys() {
        let doc = match (ctx.span_source, parsed.defs.spans.get_def(name)) {
            (Some(src), Some(span)) if span.end <= src.len() => {
                let text = normalize_def_whitespace(&src[span.start..span.end]);
                arena.text(match leading_comments(src, span.start) {
                    Some(c) => format!("{c}\n{text}"),
                    None => text,
                })
            }
            _ => {
                let v = &parsed.defs.values[name];
                arena.text(format!("{} = ", name)).append(format_rational(arena, &v.constant))
            }
        };
        defs_docs.push((start_of(name), doc));
    }
    // Comment blocks that belong to nothing — a note between defs, a
    // file's description under its header — are kept where they were.
    if let Some(src) = ctx.span_source {
        let spans: Vec<(usize, usize)> = parsed.defs.spans.defs.values().map(|s| (s.start, s.end)).collect();
        for (at, text) in orphan_comment_blocks(src, &spans) {
            defs_docs.push((at, arena.text(text)));
        }
    }
    defs_docs.sort_by_key(|(at, _)| *at);

    // Build final document: init block, then definitions separated by blank lines
    let mut result = init_doc;
    for (_, def) in defs_docs {
        result = result
            .append(arena.hardline())
            .append(arena.hardline())
            .append(def);
    }
    result.append(arena.hardline())
}

/// Every run of comment lines that is not glued to the line below it (those
/// belong to that def and print with it) and does not sit inside a def:
/// `(byte offset, text)`.
fn orphan_comment_blocks(src: &str, spans: &[(usize, usize)]) -> Vec<(usize, String)> {
    let is_comment = |l: &str| {
        let t = l.trim();
        t.starts_with("--") || t.starts_with("//")
    };
    let mut out = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    let mut run_start = 0usize;
    let mut offset = 0usize;
    let lines: Vec<&str> = src.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        if is_comment(line) {
            if run.is_empty() {
                run_start = offset;
            }
            run.push(line.trim());
        } else if !run.is_empty() {
            let glued = !line.trim().is_empty();
            let inside = spans.iter().any(|(a, b)| run_start >= *a && run_start < *b);
            if !glued && !inside {
                out.push((run_start, run.join("\n")));
            }
            run.clear();
        }
        offset += line.len() + 1;
        let _ = i;
    }
    if !run.is_empty() {
        let inside = spans.iter().any(|(a, b)| run_start >= *a && run_start < *b);
        if !inside {
            out.push((run_start, run.join("\n")));
        }
    }
    out
}

/// The comment lines directly above the line `start` is on, with no blank
/// line between them and it: what a composer wrote about the thing below.
fn leading_comments(src: &str, start: usize) -> Option<String> {
    let start = start.min(src.len());
    let line_start = src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut lines: Vec<&str> = Vec::new();
    let mut end = line_start;
    while end > 0 {
        let prev_start = src[..end - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = src[prev_start..end - 1].trim();
        if line.starts_with("--") || line.starts_with("//") {
            lines.push(line);
            end = prev_start;
        } else {
            break;
        }
    }
    if lines.is_empty() {
        return None;
    }
    lines.reverse();
    Some(lines.join("\n"))
}

/// Normalize whitespace in a definition while preserving tokens
pub(crate) fn normalize_def_whitespace(def: &str) -> String {
    let mut result = String::new();
    let mut chars = def.chars().peekable();
    let mut indent_level: usize = 0;
    let mut at_line_start = true;
    let mut in_string = false;
    let mut in_comment = false;
    let mut prev_was_space = false;
    // Spaces the current line was written with, before its first token.
    let mut leading: usize = 0;
    let mut parens: Vec<bool> = Vec::new();

    while let Some(ch) = chars.next() {
        // Handle comments: -- or // style
        if !in_string && !in_comment && (ch == '-' || ch == '/') && chars.peek() == Some(&ch) {
            if at_line_start {
                // A comment keeps the indent it was written with when that is
                // deeper: commented-out code stays nested.
                let level = (indent_level * INDENT as usize).max(leading);
                result.push_str(&" ".repeat(level));
                at_line_start = false;
            }
            result.push(ch);
            result.push(chars.next().unwrap());
            in_comment = true;
            prev_was_space = false;
            continue;
        }

        // Inside a comment - pass through everything until newline
        if in_comment {
            if ch == '\n' {
                in_comment = false;
                while result.ends_with(' ') {
                    result.pop();
                }
                result.push('\n');
                at_line_start = true;
                leading = 0;
                prev_was_space = false;
            } else {
                result.push(ch);
            }
            continue;
        }

        // Track string state
        if ch == '"' && !in_string {
            in_string = true;
            if at_line_start {
                add_indent(&mut result, indent_level);
                at_line_start = false;
            }
            result.push(ch);
            prev_was_space = false;
            continue;
        } else if ch == '"' && in_string {
            in_string = false;
            result.push(ch);
            prev_was_space = false;
            continue;
        }

        if in_string {
            result.push(ch);
            continue;
        }

        match ch {
            '{' => {
                if at_line_start {
                    add_indent(&mut result, indent_level);
                }
                result.push(ch);
                indent_level += 1;
                at_line_start = false;
                prev_was_space = false;

                skip_whitespace_except_newline(&mut chars);
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    result.push('\n');
                    at_line_start = true;
                    leading = 0;
                } else if chars.peek().is_some() {
                    result.push(' ');
                }
            }
            '}' => {
                indent_level = indent_level.saturating_sub(1);
                if at_line_start && result.ends_with("\n\n") {
                    result.pop();
                }
                if at_line_start {
                    add_indent(&mut result, indent_level);
                } else if !prev_was_space && !result.ends_with('\n') {
                    result.push(' ');
                }
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
            }
            '[' => {
                if at_line_start {
                    add_indent(&mut result, indent_level);
                }
                result.push(ch);
                indent_level += 1;
                at_line_start = false;
                prev_was_space = false;

                skip_whitespace_except_newline(&mut chars);
                if chars.peek() == Some(&'\n') {
                    let remaining: String = chars.clone().collect();
                    if should_collapse_bracket(&remaining) {
                        chars.next();
                        while chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        skip_whitespace_except_newline(&mut chars);
                    } else {
                        chars.next();
                        while chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        result.push('\n');
                        at_line_start = true;
                        leading = 0;
                    }
                }
            }
            '(' => {
                if at_line_start {
                    add_indent(&mut result, indent_level);
                }
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
                skip_whitespace_except_newline(&mut chars);
                let opens_block = chars.peek() == Some(&'\n');
                parens.push(opens_block);
                if opens_block {
                    indent_level += 1;
                    while chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    result.push('\n');
                    at_line_start = true;
                    leading = 0;
                }
            }
            ')' => {
                if parens.pop() == Some(true) {
                    indent_level = indent_level.saturating_sub(1);
                }
                if at_line_start {
                    add_indent(&mut result, indent_level);
                } else {
                    while result.ends_with(' ') {
                        result.pop();
                    }
                }
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
            }
            ']' => {
                indent_level = indent_level.saturating_sub(1);
                if at_line_start && result.ends_with("\n\n") {
                    result.pop();
                }
                if at_line_start {
                    add_indent(&mut result, indent_level);
                } else {
                    while result.ends_with(' ') {
                        result.pop();
                    }
                }
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
            }
            '\n' => {
                while result.ends_with(' ') {
                    result.pop();
                }
                // One blank line inside a block is kept (it groups); more
                // are one.
                if !result.ends_with("\n\n") {
                    result.push('\n');
                }
                at_line_start = true;
                leading = 0;
                prev_was_space = false;
            }
            ' ' | '\t' => {
                if at_line_start {
                    leading += if ch == '\t' { INDENT as usize } else { 1 };
                } else if !prev_was_space && !result.ends_with('\n') {
                    result.push(' ');
                    prev_was_space = true;
                }
            }
            '|' => {
                if at_line_start {
                    add_indent(&mut result, indent_level);
                } else if !result.ends_with(' ') && !result.ends_with('\n') {
                    result.push(' ');
                }
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
                skip_whitespace_except_newline(&mut chars);
                if chars.peek() != Some(&'\n') && chars.peek().is_some() {
                    result.push(' ');
                    prev_was_space = true;
                }
            }
            ',' => {
                result.push(ch);
                at_line_start = false;
                prev_was_space = false;
                skip_whitespace_except_newline(&mut chars);
                if chars.peek() != Some(&'\n') && chars.peek().is_some() {
                    result.push(' ');
                    prev_was_space = true;
                }
            }
            _ => {
                if at_line_start {
                    add_indent(&mut result, indent_level);
                    at_line_start = false;
                }
                result.push(ch);
                prev_was_space = false;
            }
        }
    }

    while result.ends_with(' ') || result.ends_with('\n') {
        result.pop();
    }

    result
}

fn add_indent(result: &mut String, level: usize) {
    for _ in 0..(level * INDENT as usize) {
        result.push(' ');
    }
}

fn skip_whitespace_except_newline(chars: &mut std::iter::Peekable<std::str::Chars>) {
    while let Some(&ch) = chars.peek() {
        if ch == ' ' || ch == '\t' {
            chars.next();
        } else {
            break;
        }
    }
}

/// Check if content after '[' should be collapsed onto the same line.
/// Pattern: "[\n  content]" where ] is on same line as content -> "[content]"
/// We want to collapse when there's one newline followed by content ending with ]
fn should_collapse_bracket(remaining: &str) -> bool {
    // remaining starts after '[', should be "\n  content...]..."

    // Skip the initial newline and whitespace
    let after_newline = remaining.trim_start_matches(|c| c == '\n' || c == ' ' || c == '\t');

    // Find where this line ends (next newline or end)
    let line_end = after_newline.find('\n').unwrap_or(after_newline.len());
    let first_line = &after_newline[..line_end];

    // Check if this line contains the closing ] at depth 0
    let mut depth = 0;
    for ch in first_line.chars() {
        match ch {
            '[' | '{' => depth += 1,
            ']' => {
                if depth == 0 {
                    // Found closing ] on this line - should collapse
                    return true;
                }
                depth -= 1;
            }
            '}' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ => {}
        }
    }

    false
}

/// Find a definition by name in the source, returning (start, end) positions
/// True if `pos` begins a statement: only whitespace before it on its
/// line, and the line is not a comment. A def's name inside a comment
/// (`--   kit.kick([…])`) or at the end of another name (`sidekick = {`)
/// is not the def.
fn statement_starts_at(source: &str, pos: usize) -> bool {
    let line_start = source[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before = &source[line_start..pos];
    if !before.trim().is_empty() {
        return false;
    }
    let rest = source[pos..].trim_start();
    !(rest.starts_with("--") || rest.starts_with("//"))
}

fn find_def_in_source(source: &str, name: &str) -> Option<(usize, usize)> {
    // Look for patterns like "name = {" or "name(args) = {", at a line's start.
    let pattern_simple = format!("{} = {{", name);
    let pattern_func = format!("{}(", name);

    let first = |pat: &str| source.match_indices(pat).map(|(i, _)| i).find(|&i| statement_starts_at(source, i));
    let start = first(&pattern_simple).or_else(|| first(&pattern_func))?;

    // Find the opening brace after the name
    let after_name = &source[start..];
    let brace_offset = after_name.find('{')?;
    let brace_pos = start + brace_offset;

    // Find matching closing brace
    let mut depth = 1;
    let mut pos = brace_pos + 1;
    let bytes = source.as_bytes();
    let mut in_string = false;

    while pos < bytes.len() && depth > 0 {
        let ch = bytes[pos];

        // Handle strings (simplified)
        if ch == b'"' {
            in_string = !in_string;
        }

        if !in_string {
            if ch == b'{' {
                depth += 1;
            } else if ch == b'}' {
                depth -= 1;
            }
        }

        pos += 1;
    }

    if depth == 0 {
        Some((start, pos))
    } else {
        None
    }
}

fn format_init<'a>(arena: &'a Arena<'a>, init: &Init, surface: Option<&weresocool_ast::control::Surface>) -> DocBuilder<'a, Arena<'a>> {
    // { f: 311.127, l: 1, g: 1/1, p: 0 }
    let f_doc = arena
        .text("f: ")
        .append(format_rational(arena, &init.f));
    let l_doc = arena
        .text("l: ")
        .append(format_rational(arena, &init.l));
    let g_doc = arena
        .text("g: ")
        .append(format_rational(arena, &init.g));
    let p_doc = arena
        .text("p: ")
        .append(format_rational(arena, &init.p));

    let mut docs = vec![f_doc, l_doc, g_doc, p_doc];
    // The listener's frame, kept through a reformat when it was written.
    // The visual basis too (`w`, `h`, `d`): a reformat that dropped them
    // would silently hand the frame back to the render resolution.
    for (name, v) in [("x: ", init.x), ("y: ", init.y), ("z: ", init.z), ("w: ", init.w), ("h: ", init.h), ("d: ", init.d)] {
        if let Some(r) = v {
            docs.push(arena.text(name).append(format_rational(arena, &r)));
        }
    }
    if let Some((x, y, z)) = init.light {
        docs.push(
            arena
                .text("light: (")
                .append(format_rational(arena, &x))
                .append(arena.text(", "))
                .append(format_rational(arena, &y))
                .append(arena.text(", "))
                .append(format_rational(arena, &z))
                .append(arena.text(")")),
        );
    }
    let base_fields = arena.intersperse(docs, arena.text(",").append(arena.space()));

    // Add background_color if present
    let fields = if let Some(ref bg_color) = init.background_color {
        let bg_doc = arena
            .text("background_color: ")
            .append(format_background_color(arena, bg_color));
        base_fields
            .append(arena.text(","))
            .append(arena.space())
            .append(bg_doc)
    } else {
        base_fields
    };

    // Keep the piece's seed through a reformat — dropping it would silently
    // turn a pinned composition back into a random one.
    let fields = if let Some(seed) = init.rand_seed {
        // A seed on a knob prints as its knob: `rand_seed: ^19 { max: 99 }`.
        let knob = surface.and_then(|s| s.controls.iter().find(|c| c.group == "header" && c.path.op == "rand_seed"));
        let seed_doc = match knob {
            Some(c) => format_knob(arena, surface.unwrap(), c.slot, &Rational64::from_integer(seed as i64)),
            None => arena.text(seed.to_string()),
        };
        fields
            .append(arena.text(","))
            .append(arena.space())
            .append(arena.text("rand_seed: "))
            .append(seed_doc)
    } else {
        fields
    };

    arena
        .text("{ ")
        .append(fields)
        .append(arena.text(" }"))
}

/// Format background_color value (just the color name, not wrapped in Color [...])
fn format_background_color<'a>(
    arena: &'a Arena<'a>,
    color: &ColorValue,
) -> DocBuilder<'a, Arena<'a>> {
    match color {
        ColorValue::Color(css_or_hex) => {
            let name = match css_or_hex {
                CssOrHex::Css(name) => name.clone(),
                CssOrHex::Hex(hex) => hex.clone(),
            };
            arena.text(name)
        }
        ColorValue::ColorSet { colors, .. } => {
            // For color sets, just use the first color as hex
            if let Some(c) = colors.first() {
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    (c.r * 255.0).round() as u8,
                    (c.g * 255.0).round() as u8,
                    (c.b * 255.0).round() as u8
                );
                arena.text(hex)
            } else {
                arena.text("black")
            }
        }
    }
}

fn format_rational<'a>(arena: &'a Arena<'a>, r: &Rational64) -> DocBuilder<'a, Arena<'a>> {
    let denom = *r.denom();
    let numer = *r.numer();

    if denom == 1 {
        // Integer
        arena.text(numer.to_string())
    } else if looks_like_float(numer, denom) {
        // Looks like it was originally a float - format as decimal
        let decimal_places = (denom as f64).log10() as usize;
        let value = numer as f64 / denom as f64;
        arena.text(format!("{:.prec$}", value, prec = decimal_places))
    } else {
        // Fraction
        arena.text(format!("{}/{}", numer, denom))
    }
}

/// Heuristic to detect if a rational was originally written as a float.
/// A float-originated rational has:
/// - Denominator that is a power of 10
/// - Numerator that is NOT evenly divisible by a simple factor that would make it "pretty"
///
/// For example:
/// - 91/10 (from 9.1) → true (91 doesn't reduce to a nice fraction with denom 10)
/// - 9/10 (from writing 9/10) → false (this looks like an intentional fraction)
/// - 5/10 → false (reduces to 1/2, so user would have written 1/2)
fn looks_like_float(numer: i64, denom: i64) -> bool {
    if !is_power_of_10(denom) {
        return false;
    }

    // If the fraction would reduce to a simpler form, it's probably intentional
    // Check if gcd(numer, denom) > 1 - if so, the fraction would have been reduced
    // Since Rational64 auto-reduces, if we're here with denom as power of 10,
    // it means gcd(numer, denom) == 1

    // Special case: very small denominators like 10 could be intentional fractions
    // like 9/10, 7/10, 3/10. These are common musical ratios.
    // But 91/10, 127/10 are almost certainly from floats.

    // Heuristic: if |numer| > denom, it was probably a float
    // Because 9/10, 3/10, 1/10 are common fractions, but 91/10, 311/10 are floats
    numer.abs() > denom
}

/// Check if n is a power of 10
fn is_power_of_10(n: i64) -> bool {
    if n <= 0 {
        return false;
    }
    let mut x = n;
    while x > 1 {
        if x % 10 != 0 {
            return false;
        }
        x /= 10;
    }
    x == 1
}

fn format_term<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, term: &Term) -> DocBuilder<'a, Arena<'a>> {
    match term {
        Term::Op(op) => format_op(arena, ctx, op),
        Term::Nf(_) => arena.text("<NormalForm>"), // NormalForms shouldn't appear in source
        Term::FunDef(fun) => format_fundef(arena, ctx, fun),
    }
}

fn format_fundef<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, fun: &FunDef) -> DocBuilder<'a, Arena<'a>> {
    // name(arg1, arg2) = { ... }
    let args = arena.intersperse(
        fun.vars.iter().map(|v| arena.text(v.clone())),
        arena.text(", "),
    );
    let body = format_term(arena, ctx, &fun.term);

    // Check if body is simple (single op) or complex
    let is_simple = matches!(&*fun.term, Term::Op(Op::Id(_)) | Term::Op(Op::AsIs));

    if is_simple {
        // Simple body: f(a) = { a }
        arena
            .text(fun.name.clone())
            .append(arena.text("("))
            .append(args)
            .append(arena.text(") = { "))
            .append(body)
            .append(arena.text(" }"))
    } else {
        // Complex body: wrap in braces with proper nesting
        arena
            .text(fun.name.clone())
            .append(arena.text("("))
            .append(args)
            .append(arena.text(") = {"))
            .append(arena.line().append(body).nest(2).group())
            .append(arena.line())
            .append(arena.text("}"))
            .group()
    }
}

fn format_op<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, op: &Op) -> DocBuilder<'a, Arena<'a>> {
    match op {
        // Simple ops
        Op::AsIs => arena.text("AsIs"),
        Op::Start => arena.text("Start"),
        Op::Mute => arena.text("None"),
        Op::Out => arena.text("Out"),
        Op::Reverse => arena.text("Reverse"),
        Op::FInvert => arena.text("Invert"),
        Op::Noise => arena.text("Noise"),
        Op::Saw => arena.text("Saw"),
        Op::Kick { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Kick", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.body { v.push(("body", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.pitch_decay { v.push(("pitch_decay", val)); }
            if let Some(ref val) = p.pitch_range { v.push(("pitch_range", val)); }
            if let Some(ref val) = p.amp_decay { v.push(("amp_decay", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.hump { v.push(("hump", val)); }
            if let Some(ref val) = p.shell { v.push(("shell", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.click_amount { v.push(("click_amount", val)); }
            if let Some(ref val) = p.click_freq { v.push(("click_freq", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Snare { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Snare", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.wires { v.push(("wires", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.shell_decay { v.push(("shell_decay", val)); }
            if let Some(ref val) = p.wire_decay { v.push(("wire_decay", val)); }
            if let Some(ref val) = p.wire_mix { v.push(("wire_mix", val)); }
            if let Some(ref val) = p.shell_tune { v.push(("shell_tune", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.shell_pitch_decay { v.push(("shell_pitch_decay", val)); }
            if let Some(ref val) = p.shell_pitch_range { v.push(("shell_pitch_range", val)); }
            if let Some(ref val) = p.head_damping_ratio { v.push(("head_damping_ratio", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.crack { v.push(("crack", val)); }
            if let Some(ref val) = p.crack_freq { v.push(("crack_freq", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::HiHat { open, params } => {
            let name = if *open { "OpenHat" } else { "HiHat" };
            format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), name, params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
                let mut v = vec![];
                // Spectrum macros
                if let Some(ref val) = p.attack { v.push(("attack", val)); }
                if let Some(ref val) = p.metal { v.push(("metal", val)); }
                if let Some(ref val) = p.length { v.push(("length", val)); }
                // Specific overrides
                if let Some(ref val) = p.tune { v.push(("tune", val)); }
                if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
                if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
                if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
                if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
                if let Some(ref val) = p.ping_amount { v.push(("ping_amount", val)); }
                if let Some(ref val) = p.pitch_drop { v.push(("pitch_drop", val)); }
                if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
                v
            }))
        }
        Op::Clap { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Clap", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.spread { v.push(("spread", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Rimshot { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Rimshot", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Tom { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Tom", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.body { v.push(("body", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.pitch_decay { v.push(("pitch_decay", val)); }
            if let Some(ref val) = p.pitch_range { v.push(("pitch_range", val)); }
            if let Some(ref val) = p.amp_decay { v.push(("amp_decay", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.shell { v.push(("shell", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Ride { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Ride", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.metal { v.push(("metal", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
            if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.bell_amount { v.push(("bell_amount", val)); }
            if let Some(ref val) = p.wash { v.push(("wash", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Crash { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Crash", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.metal { v.push(("metal", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
            if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.swell { v.push(("swell", val)); }
            if let Some(ref val) = p.wash { v.push(("wash", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Shaker { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Shaker", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay { v.push(("decay", val)); }
            if let Some(ref val) = p.density { v.push(("density", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.jingle { v.push(("jingle", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Cowbell { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Cowbell", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay { v.push(("decay", val)); }
            if let Some(ref val) = p.ratio { v.push(("ratio", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),

        // Identifiers
        Op::Id(name) => arena.text(name.clone()),
        Op::Tag(name) => arena.text(format!("#{}", name)),
        Op::Keeper(name) => arena.text(format!("${}", name)),

        // Sine, Triangle, Square with optional parameters
        Op::Sine { pow } => format_osc_op(arena, "Sine", pow),
        Op::Triangle { pow } => format_osc_op(arena, "Tri", pow),
        Op::Square { width } => match width {
            // The width is a slot like any other, so it prints like one.
            Some(w) => arena.text("Square ").append(format_mod_param(arena, &ctx.defs.surface, w)),
            None => arena.text("Square"),
        },

        // Single rational parameter ops
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::TransposeM { m } => format_mod_op(arena, &ctx.defs.surface, "Fm", m),
        Op::TransposeA { a } => format_mod_op(arena, &ctx.defs.surface, "Fa", a),
        Op::PanM { m } => format_const_op(arena, ctx, "Pm", m),
        Op::PanA { a } => format_mod_op(arena, &ctx.defs.surface, "Pa", a),
        Op::Gain { m } => format_mod_op(arena, &ctx.defs.surface, "Gm", m),
        Op::Length { m } => format_const_op(arena, ctx, "Lm", m),
        Op::Lag { m } => format_const_op(arena, ctx, "Lag", m),
        Op::Silence { m } => format_const_op(arena, ctx, "Silence", m),
        Op::Portamento { m } => format_single_rational_op(arena, "Portamento", m),
        Op::Key { key } => format_single_rational_op(arena, "Key", key),
        Op::Ext(ExtOp::Fade { m }) => format_single_rational_op(arena, "Fade", m),
        Op::Ext(ExtOp::Layer { name }) => arena.text(format!("Layer(\"{}\")", name)),
        Op::Ext(ExtOp::Attach { name }) => arena.text(format!("Attach(\"{}\")", name)),
        Op::Ext(ExtOp::LayerSm { m }) => format_single_rational_op(arena, "LayerS", m),
        Op::Ext(ExtOp::LayerXa { a }) => format_single_rational_op(arena, "LayerX", a),
        Op::Ext(ExtOp::LayerYa { a }) => format_single_rational_op(arena, "LayerY", a),
        Op::Ext(ExtOp::LayerRz { a }) => format_single_rational_op(arena, "LayerR", a),
        Op::Xa { a } => format_mod_op(arena, &ctx.defs.surface, "Xa", a),
        Op::Ya { a } => format_mod_op(arena, &ctx.defs.surface, "Ya", a),
        Op::Za { a } => format_mod_op(arena, &ctx.defs.surface, "Za", a),
        Op::Xm { m } => format_const_op(arena, ctx, "Xm", m),
        Op::Ym { m } => format_const_op(arena, ctx, "Ym", m),
        Op::Zm { m } => format_const_op(arena, ctx, "Zm", m),
        Op::Ry { a } => format_mod_op(arena, &ctx.defs.surface, "Ry", a),
        Op::Binaural => arena.text("Binaural"),

        Op::Reverb { params } => format_effect_op(arena, &ctx.defs.surface, "Reverb", {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.decay { v.push(("decay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.predelay { v.push(("predelay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.low { v.push(("low", FxPrint::Mod(p))); }
            if let Some(ref p) = params.high { v.push(("high", FxPrint::Mod(p))); }
            if let Some(ref p) = params.width { v.push(("width", FxPrint::Mod(p))); }
            if let Some(ref p) = params.freeze { v.push(("freeze", FxPrint::Mod(p))); }
            if let Some(ref p) = params.shimmer { v.push(("shimmer", FxPrint::Mod(p))); }
            v
        }),
        Op::Delay { params } => format_effect_op(arena, &ctx.defs.surface, "Delay", {
            let mut v = vec![];
            if let Some(ref p) = params.time { v.push(("time", FxPrint::Mod(p))); }
            if let Some(ref p) = params.feedback { v.push(("feedback", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.cross { v.push(("cross", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Filter { params } => format_effect_op(arena, &ctx.defs.surface, "Filter", {
            let mut v = vec![];
            if let Some(ref p) = params.cutoff { v.push(("cutoff", FxPrint::Mod(p))); }
            if let Some(ref p) = params.res { v.push(("res", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(m) = params.mode {
                v.push(("mode", FxPrint::Word(m.name())));
            }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Drive { params } => format_effect_op(arena, &ctx.defs.surface, "Drive", {
            let mut v = vec![];
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.out { v.push(("out", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Ring { params } => format_effect_op(arena, &ctx.defs.surface, "Ring", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.depth { v.push(("depth", FxPrint::Mod(p))); }
            v
        }),
        Op::Comb { params } => format_effect_op(arena, &ctx.defs.surface, "Comb", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.feedback { v.push(("feedback", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Resonator { params } => format_effect_op(arena, &ctx.defs.surface, "Resonator", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.modes { v.push(("modes", FxPrint::Mod(p))); }
            if let Some(ref p) = params.decay { v.push(("decay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.bright { v.push(("bright", FxPrint::Mod(p))); }
            if let Some(ref p) = params.spread { v.push(("spread", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            if let Some(m) = params.ratios {
                v.push(("ratios", FxPrint::Word(m.name())));
            }
            if let Some(ref p) = params.strike { v.push(("strike", FxPrint::Mod(p))); }
            v
        }),
        Op::Loop { chain, params } => {
            let inner = format_term_list(arena, ctx, chain);
            let mut v = vec![];
            if let Some(ref p) = params.time { v.push(("time", FxPrint::Mod(p))); }
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            let head = arena.text("Loop ").append(inner);
            if v.is_empty() {
                head
            } else {
                head.append(format_effect_op(arena, &ctx.defs.surface, "", v))
            }
        }
        Op::Crush { params } => format_effect_op(arena, &ctx.defs.surface, "Crush", {
            let mut v = vec![];
            if let Some(ref p) = params.bits { v.push(("bits", FxPrint::Mod(p))); }
            if let Some(ref p) = params.rate { v.push(("rate", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            v
        }),
        // Legacy `At { … }` prints as the ops it parses to. `z` was absolute,
        // so it comes out as an offset from the reference distance of 1.
        Op::At { placement } => {
            let mut parts = vec![];
            if let Some(ref x) = placement.x { parts.push(format_mod_op(arena, &ctx.defs.surface, "Xa", x)); }
            if let Some(ref y) = placement.y { parts.push(format_mod_op(arena, &ctx.defs.surface, "Ya", y)); }
            if let Some(ref z) = placement.z {
                let mut shifted = z.clone();
                shifted.base -= Rational64::new(1, 1);
                parts.push(format_mod_op(arena, &ctx.defs.surface, "Za", &shifted));
            }
            parts.push(arena.text("Binaural"));
            arena.intersperse(parts, arena.text(" | "))
        }
        Op::Room { params } => format_effect_op(arena, &ctx.defs.surface, "Room", {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            v
        }),
        Op::Plugin { params } => format_effect_op(arena, &ctx.defs.surface, weresocool_ast::effects::intern(&plugin_head(&params.name)), {
            let mut v = vec![];
            if let Some(ref s) = params.state { v.push(("state", FxPrint::Str(s))); }
            if let Some(ref p) = params.key { v.push(("key", FxPrint::Mod(p))); }
            if let Some(ref p) = params.bend { v.push(("bend", FxPrint::Mod(p))); }
            if let Some(ref p) = params.level { v.push(("level", FxPrint::Mod(p))); }
            for (key, p) in &params.params { v.push((weresocool_ast::effects::intern(key), FxPrint::Mod(p))); }
            v
        }),
        Op::Limit { params } => format_effect_op(arena, &ctx.defs.surface, "Limit", {
            let mut v = vec![];
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.ceiling { v.push(("ceiling", FxPrint::Mod(p))); }
            if let Some(ref p) = params.release { v.push(("release", FxPrint::Mod(p))); }
            if let Some(ref p) = params.lookahead { v.push(("lookahead", FxPrint::Mod(p))); }
            v
        }),
        Op::Grain { params } => format_effect_op(arena, &ctx.defs.surface, "Grain", {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.density { v.push(("density", FxPrint::Mod(p))); }
            if let Some(ref p) = params.pitch { v.push(("pitch", FxPrint::Mod(p))); }
            if let Some(ref p) = params.spray { v.push(("spray", FxPrint::Mod(p))); }
            if let Some(ref p) = params.freeze { v.push(("freeze", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            v
        }),

        // AD envelope
        Op::AD { attack, decay, asr } => {
            // The grammar reads `AD(a, d, 2)` for a long release, any
            // other number for a short one.
            let asr_num = match asr {
                weresocool_ast::ASR::Short => "1",
                weresocool_ast::ASR::Long => "2",
            };
            arena
                .text("AD(")
                .append(format_rational(arena, attack))
                .append(arena.text(", "))
                .append(format_rational(arena, decay))
                .append(arena.text(", "))
                .append(arena.text(asr_num))
                .append(arena.text(")"))
        }

        // Collections
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::Sequence { operations } => {
            // Check if this is a Repeat (all AsIs)
            let all_asis = operations.iter().all(|op| matches!(op, Term::Op(Op::AsIs)));
            if all_asis && !operations.is_empty() {
                arena
                    .text("Repeat ")
                    .append(arena.text(operations.len().to_string()))
            } else {
                format_collection(arena, ctx, "Seq", operations)
            }
        }
        Op::Overlay { operations } => format_collection(arena, ctx, "Overlay", operations),
        Op::Choose { operations } => format_collection(arena, ctx, "Choose", operations),

        // Compose (pipe chains)
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::Compose { operations } => format_compose(arena, ctx, operations),

        // Repeat
        Op::Repeat { operations, count } => {
            // Check if it's a single AsIs (meaning "repeat previous in pipe")
            let is_single_asis = operations.len() == 1
                && matches!(&operations[0], Term::Op(Op::AsIs));

            if is_single_asis {
                // Just output "Repeat N" - used in pipe context
                arena
                    .text("Repeat ")
                    .append(arena.text(count.to_string()))
            } else if operations.len() == 1 {
                // Single operation: format as { op | Repeat N }
                let op_doc = format_term(arena, ctx, &operations[0]);
                arena
                    .text("{")
                    .append(arena.line())
                    .append(op_doc)
                    .append(arena.line())
                    .append(arena.text("| Repeat "))
                    .append(arena.text(count.to_string()))
                    .append(arena.line())
                    .append(arena.text("}"))
                    .nest(2)
                    .group()
            } else {
                // Multiple operations: format as pipe chain ending with Repeat N
                // NO braces here - let the outer Compose handle braces
                let formatted: Vec<_> = operations.iter().map(|t| format_term(arena, ctx, t)).collect();
                let sep = arena.line().append(arena.text("| "));
                let inner = arena.intersperse(formatted, sep);

                // Add Repeat at the end
                inner
                    .append(arena.line())
                    .append(arena.text("| Repeat "))
                    .append(arena.text(count.to_string()))
            }
        }

        Op::ValueArg(v) => format_full_value(arena, &ctx.defs.surface, v),
        Op::Cycle { operations } => arena.text("Cycle ").append(format_term_list(arena, ctx, operations)),

        Op::Accum { operations, count } => {
            let word = match count {
                Some(n) => format!("Accum {n} "),
                None => "Accum ".to_string(),
            };
            arena.text(word).append(format_term_list(arena, ctx, operations))
        }

        // ModulateBy
        Op::ModulateBy { operations, output } => {
            let inner = format_term_list(arena, ctx, operations);
            let base = arena.text("ModBy ").append(inner);
            if let Some(out) = output {
                let out_doc = format_term_list(arena, ctx, out);
                base.append(arena.text(" -> ")).append(out_doc)
            } else {
                base
            }
        }

        // Function call
        Op::FunctionCall { name, args } => {
            let args_doc = arena.intersperse(
                args.iter().map(|t| format_term(arena, ctx, t)),
                arena.text(", "),
            );
            arena
                .text(name.clone())
                .append(arena.text("("))
                .append(args_doc)
                .append(arena.text(")"))
        }

        // Lambda
        Op::Lambda { input_name, term, .. } => {
            let body = format_term(arena, ctx, term);
            if let Some(name) = input_name {
                arena
                    .text("|")
                    .append(arena.text(name.clone()))
                    .append(arena.text("| "))
                    .append(body)
            } else {
                arena.text("|| ").append(body)
            }
        }

        // Filters
        Op::VoiceFilter { filter } => format_voice_filter(arena, &ctx.defs.surface, filter),
        Op::Body { body } => format_voice_body(arena, &ctx.defs.surface, body),

        // never written by hand (the front end adds it to the parsed copy)
        Op::Ext(ExtOp::Brush(id)) => arena.text(format!("__Brush {}", id)),
        // Color operations - lookup from defs
        Op::Ext(ExtOp::Color(id)) => {
            if let Some(color) = ctx.defs.colors.get_by_hash(id.to_string()) {
                format_color_value(arena, color)
            } else {
                arena.text(format!("Color {}", id))
            }
        }
        Op::Ext(ExtOp::Hue { value }) => format_single_rational_op(arena, "Hue", value),
        Op::Ext(ExtOp::Saturation { value }) => format_single_rational_op(arena, "Saturation", value),
        Op::Ext(ExtOp::Brightness { value }) => format_single_rational_op(arena, "Brightness", value),
        Op::Ext(ExtOp::Vibrance { value }) => format_single_rational_op(arena, "Vibrance", value),
        Op::Ext(ExtOp::Gamma { value }) => format_single_rational_op(arena, "Gamma", value),
        Op::Ext(ExtOp::ColorBlend { color_id, amount }) => {
            arena
                .text("ColorBlend ")
                .append(arena.text(color_id.to_string()))
                .append(arena.text(", "))
                .append(format_rational(arena, amount))
        }
        Op::Ext(ExtOp::ColorAdd { color_id }) => {
            arena.text("ColorAdd ").append(arena.text(color_id.to_string()))
        }
        Op::Ext(ExtOp::ColorGradient { x, y, z }) => {
            arena.text(format!("Gradient({}, {}, {})", x, y, z))
        }
        Op::Ext(ExtOp::ColorMix { amount }) => {
            format_single_rational_op(arena, "Mix", amount)
        }
        Op::Ext(ExtOp::FitVis { axis, a, b }) => {
            let kw = match axis { 0 => "FitX", 1 => "FitY", _ => "FitZ" };
            arena.text(format!("{} {} {}", kw, a, b))
        }

        // MIDI
        Op::Ext(ExtOp::Midi { channels }) => {
            let chs = channels.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ");
            arena.text(format!("Midi [{}]", chs))
        }

        // FM Oscillator
        Op::FmOsc2 { ratio, index, feedback } => {
            let mut parts = vec![arena.text("ratio: ").append(format_rational(arena, ratio)), arena.text("index: ").append(format_mod_param(arena, &ctx.defs.surface, index))];
            if *feedback.numer() != 0 {
                parts.push(arena.text("feedback: ").append(format_rational(arena, feedback)));
            }
            arena.text("FmOsc { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
        }
        Op::FnWave { src } => arena.text(format!("Fn `{src}`")),
        Op::Strike { hard } => {
            if *hard == Rational64::new(1, 2) {
                arena.text("Strike")
            } else {
                arena.text("Strike { hard: ").append(format_rational(arena, hard)).append(arena.text(" }"))
            }
        }
        Op::Bow { pressure, velocity } => {
            let half = Rational64::new(1, 2);
            let mut parts = vec![];
            if *pressure != half {
                parts.push(arena.text("pressure: ").append(format_rational(arena, pressure)));
            }
            if *velocity != half {
                parts.push(arena.text("velocity: ").append(format_rational(arena, velocity)));
            }
            if parts.is_empty() {
                arena.text("Bow")
            } else {
                arena.text("Bow { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
            }
        }
        Op::TableWave { points } => {
            let items: Vec<_> = points.iter().map(|r| format_rational(arena, r)).collect();
            arena.text("Table [").append(arena.intersperse(items, arena.text(", "))).append(arena.text("]"))
        }
        Op::FMOsc { defs } => {
            let defs_str = defs
                .iter()
                .map(|d| format!("({}, {})", d.fm, d.depth))
                .collect::<Vec<_>>()
                .join(", ");
            arena.text(format!("FMOsc [{}]", defs_str))
        }

        // Distortion effects - use function call syntax
        Op::Wavefolder { threshold, stages, input_gain, output_gain } => {
            arena.text(format!(
                "Wavefolder({}, {}, {}, {})",
                threshold, stages, input_gain, output_gain
            ))
        }
        Op::SoftClip { threshold, input_gain, output_gain } => {
            arena.text(format!(
                "SoftClip({}, {}, {})",
                threshold, input_gain, output_gain
            ))
        }
        Op::Overdrive { input_gain, output_gain } => {
            arena.text(format!(
                "Overdrive({}, {})",
                input_gain, output_gain
            ))
        }
        Op::Bitcrusher { bits, input_gain, output_gain } => {
            arena.text(format!(
                "Bitcrusher({}, {}, {})",
                bits, input_gain, output_gain
            ))
        }
        Op::Tanh { input_gain, output_gain } => {
            arena.text(format!(
                "Tanh({}, {})",
                input_gain, output_gain
            ))
        }

        // CSV ops
        Op::CSV1d { path, scale } => {
            if let Some(s) = scale {
                arena.text(format!("Csv1d({}) {}", s, path))
            } else {
                arena.text(format!("Csv1d {}", path))
            }
        }
        Op::CSV2d { path, scales } => {
            let axes: Vec<String> = scales
                .iter()
                .map(|s| {
                    let axis = match s.axis {
                        weresocool_ast::Axis::F => "f",
                        weresocool_ast::Axis::G => "g",
                        weresocool_ast::Axis::L => "l",
                        weresocool_ast::Axis::P => "p",
                    };
                    format!("{axis}: {}", s.value)
                })
                .collect();
            arena.text(format!("Csv2d({}) {}", axes.join(", "), path))
        }
        Op::FromSound { path, voices, fps } => arena.text(format!("FromSound({}, {}) {}", voices, fps, path)),
        Op::FromSoundYin { path, fps } => arena.text(format!("FromSoundYin({}) {}", fps, path)),
        Op::Perform { name } => arena.text(format!("Perform(\"{}\")", name)),
        Op::Video { file } => arena.text(format!("Video(\"{}\")", file)),
        Op::Sample { params } => {
            let mut doc = arena.text(format!("Sample(\"{}\")", params.file));
            let one = Some(Rational64::from_integer(1));
            let (fine, formant, hit) = (if params.fine { &one } else { &None }, if params.formant { &one } else { &None }, if params.hit { &one } else { &None });
            let keys: Vec<_> = [("from", &params.from), ("to", &params.to), ("fine", fine), ("formant", formant), ("hit", hit)].into_iter().filter_map(|(k, v)| v.as_ref().map(|v| (k, v))).collect();
            if !keys.is_empty() {
                doc = doc.append(arena.text(" { "));
                for (i, (key, value)) in keys.into_iter().enumerate() {
                    if i > 0 {
                        doc = doc.append(arena.text(", "));
                    }
                    doc = doc.append(arena.text(format!("{key}: "))).append(format_rational(arena, value));
                }
                doc = doc.append(arena.text(" }"));
            }
            doc
        }

        // WithLengthRatioOf
        // Note: When this appears in a Compose, the `main` content is already
        // formatted as a preceding element in the pipe chain (due to how
        // handle_fit_length_recursively works), so we just output "FitLength X"
        Op::WithLengthRatioOf { main: _, with_length_of } => {
            let length_of_doc = format_term(arena, ctx, with_length_of);
            arena.text("FitLength ").append(length_of_doc)
        }

        // Focus
        Op::Focus { name, main, op_to_apply } => {
            let main_doc = format_term(arena, ctx, main);
            let op_doc = format_term(arena, ctx, op_to_apply);
            arena
                .text("Focus ")
                .append(arena.text(name.clone()))
                .append(arena.text(" "))
                .append(main_doc)
                .append(arena.text(" "))
                .append(op_doc)
        }

    }
}

/// `Lm 2`, or `Lm [1, 1/2]` when the number is a cell or a draw.
fn format_const_op<'a>(
    arena: &'a Arena<'a>,
    ctx: &FormatContext,
    name: &'static str,
    m: &weresocool_ast::Const,
) -> DocBuilder<'a, Arena<'a>> {
    match m {
        weresocool_ast::Const::Fixed(r) => format_single_rational_op(arena, name, r),
        weresocool_ast::Const::Later(v) => arena.text(name).append(arena.text(" ")).append(format_full_value(arena, &ctx.defs.surface, v)),
    }
}

/// A value with what it does not know yet: `[1, 3/2, 2]`, `Rr(-1..1)`,
/// `Rc(1, 2)`, or the sum of such things scaled.
fn format_full_value<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    v: &weresocool_ast::Value,
) -> DocBuilder<'a, Arena<'a>> {
    use weresocool_ast::LaterKind;
    let one = Rational64::new(1, 1);
    let later = |l: &weresocool_ast::Later| -> DocBuilder<'a, Arena<'a>> {
        match &l.kind {
            LaterKind::Name(n) => arena.text(n.clone()),
            LaterKind::Cycle(items) => {
                let docs: Vec<_> = items.iter().map(|i| format_full_value(arena, surface, i)).collect();
                arena.text("[").append(arena.intersperse(docs, arena.text(", "))).append(arena.text("]"))
            }
            LaterKind::Range(lo, hi) => arena.text("Rr(").append(format_full_value(arena, surface, lo)).append(arena.text("..")).append(format_full_value(arena, surface, hi)).append(arena.text(")")),
            LaterKind::Choice(cs) => {
                let docs: Vec<_> = cs.iter().map(|c| format_rational(arena, c)).collect();
                arena.text("Rc(").append(arena.intersperse(docs, arena.text(", "))).append(arena.text(")"))
            }
        }
    };
    let plain_is_zero = *v.constant.numer() == 0 && v.knobs.is_empty();
    if plain_is_zero && v.later.len() == 1 && v.later[0].coef == weresocool_ast::Value::constant(one) {
        return later(&v.later[0]);
    }
    let mut parts = vec![];
    if !plain_is_zero || v.later.is_empty() {
        parts.push(format_value(arena, surface, &v.constant, &v.knobs));
    }
    for l in &v.later {
        let term = if l.coef == weresocool_ast::Value::constant(one) {
            later(l)
        } else {
            format_full_value(arena, surface, &l.coef).append(arena.text(" * ")).append(later(l))
        };
        parts.push(term);
    }
    arena.intersperse(parts, arena.text(" + "))
}

fn format_single_rational_op<'a>(
    arena: &'a Arena<'a>,
    name: &'static str,
    value: &Rational64,
) -> DocBuilder<'a, Arena<'a>> {
    arena
        .text(name)
        .append(arena.text(" "))
        .append(format_rational(arena, value))
}

fn format_drum_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    waves: Option<&weresocool_ast::DrumWaves>,
    name: &'a str,
    preset: Option<&str>,
    params: Option<Vec<(&'a str, &Rational64)>>,
) -> DocBuilder<'a, Arena<'a>> {
    // `Kick`, `Kick 808`, `Kick { ... }`, or `Kick 808 { ... }`. A params
    // struct that only carries a preset must print WITHOUT braces so the
    // output round-trips through the parser unchanged.
    let head = match preset {
        Some(p) => arena.text(name).append(arena.text(" ")).append(arena.text(p.to_string())),
        None => arena.text(name),
    };
    // An argument written as a name, a cell, a draw or a wave prints as
    // written; its number field is unset.
    let written: Vec<_> = waves.map(|w| w.0.iter().collect()).unwrap_or_default();
    match params {
        Some(params) if !params.is_empty() || !written.is_empty() => {
            let mut param_docs: Vec<_> = params
                .into_iter()
                .map(|(pname, val)| {
                    arena
                        .text(pname)
                        .append(arena.text(": "))
                        .append(format_rational(arena, val))
                })
                .collect();
            for a in written {
                param_docs.push(arena.text(a.key.clone()).append(arena.text(": ")).append(format_full_value(arena, surface, &a.value)));
            }
            let inner = arena.intersperse(param_docs, arena.text(", "));
            head.append(arena.text(" { "))
                .append(inner)
                .append(arena.text(" }"))
        }
        _ => head,
    }
}

/// `Delay`, or `Delay { time: 3/8 ~ Lfo { rate: 1/4, depth: 1/16 }, mix: 1/2 }`.
/// Only keys that were written are printed, so output round-trips.
enum FxPrint<'p> {
    Mod(&'p weresocool_ast::ModParam),
    Word(&'static str),
    Str(&'p str),
}

fn format_effect_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    name: &'static str,
    params: Vec<(&'static str, FxPrint<'_>)>,
) -> DocBuilder<'a, Arena<'a>> {
    if params.is_empty() {
        return arena.text(name);
    }
    let docs: Vec<_> = params
        .into_iter()
        .map(|(key, p)| {
            let value = match p {
                FxPrint::Mod(m) => format_mod_param(arena, surface, m),
                FxPrint::Word(w) => arena.text(w),
                FxPrint::Str(s) => arena.text(format!("\"{s}\"")),
            };
            arena.text(key).append(arena.text(": ")).append(value)
        })
        .collect();
    arena
        .text(name)
        .append(arena.text(" { "))
        .append(arena.intersperse(docs, arena.text(", ")))
        .append(arena.text(" }"))
}

/// `Plugin(terra)` where the unit's name can be written bare, and
/// `Plugin("Pro-L 2")` where it cannot.
fn plugin_head(name: &str) -> String {
    let mut chars = name.chars();
    let bare = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if bare { format!("Plugin({name})") } else { format!("Plugin(\"{name}\")") }
}

/// `Fm 3/2`, or `Fm Lfo { base: 3/2, … }`: a core op whose argument may vary.
fn format_mod_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    name: &'static str,
    p: &weresocool_ast::ModParam,
) -> DocBuilder<'a, Arena<'a>> {
    arena.text(name).append(arena.text(" ")).append(format_mod_param(arena, surface, p))
}

/// A value with knobs. One plain knob prints as `^2`, or `^2 { min: 0, max:
/// 4 }` with what was written (the formatter's parse allocated it; the
/// surface holds its keys, NaN = unwritten). Anything else — a named value,
/// arithmetic — prints as its number: the source text is kept for every def
/// the formatter can find, so this is the fallback only.
fn format_value<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    constant: &Rational64,
    knobs: &[weresocool_ast::KnobTerm],
) -> DocBuilder<'a, Arena<'a>> {
    let one = Rational64::new(1, 1);
    match knobs {
        [k] if k.coef == one && k.slots.len() == 1 && k.slots[0].1 == *constant => format_knob(arena, surface, k.slots[0].0, constant),
        _ => format_rational(arena, constant),
    }
}

fn format_knob<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    slot: u32,
    value: &Rational64,
) -> DocBuilder<'a, Arena<'a>> {
    if let Some(name) = weresocool_ast::control::mic_slot_name(slot) {
        return arena.text(name);
    }
    let mut parts = vec![];
    if let Some(c) = surface.controls.get(slot as usize) {
        let num = |v: f64| arena.text(weresocool_ast::control::rational_text(v, None));
        if !c.id.is_empty() {
            parts.push(arena.text(format!("name: \"{}\"", c.id)));
        }
        if c.min.is_finite() {
            parts.push(arena.text("min: ").append(num(c.min)));
        }
        if c.max.is_finite() {
            parts.push(arena.text("max: ").append(num(c.max)));
        }
        if let Some(step) = c.step {
            parts.push(arena.text("step: ").append(num(step)));
        }
        match c.style {
            weresocool_ast::control::CtlStyle::Slider => {}
            weresocool_ast::control::CtlStyle::Knob => parts.push(arena.text("style: Knob")),
            weresocool_ast::control::CtlStyle::Toggle => parts.push(arena.text("style: Toggle")),
        }
        match c.scale {
            Some(weresocool_ast::control::CtlScale::Log) => parts.push(arena.text("scale: Log")),
            Some(weresocool_ast::control::CtlScale::Linear) => parts.push(arena.text("scale: Linear")),
            None => {}
        }
    }
    let head = arena.text("^").append(format_rational(arena, value));
    if parts.is_empty() {
        return head;
    }
    head.append(arena.text(" { ")).append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
}

fn format_mod_param<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    p: &weresocool_ast::ModParam,
) -> DocBuilder<'a, Arena<'a>> {
    let base = if p.later.is_empty() {
        format_value(arena, surface, &p.base, &p.knobs)
    } else {
        format_full_value(arena, surface, &weresocool_ast::Value { constant: p.base, knobs: p.knobs.clone(), later: p.later.clone() })
    };
    let Some(lfo) = &p.lfo else { return base };
    // A shape with nothing written around it prints as itself. See the
    // grammar's `BareShape`: one cycle per `l`, its own numbers as the
    // value, and the clock each shape is for.
    if is_bare_shape(p, lfo) {
        use weresocool_ast::LfoShape;
        let points = |name: &'static str, pts: &[Rational64]| {
            let items: Vec<_> = pts.iter().map(|v| format_rational(arena, v)).collect();
            arena
                .text(name)
                .append(arena.text(" ["))
                .append(arena.intersperse(items, arena.text(", ")))
                .append(arena.text("]"))
        };
        return match &lfo.shape {
            LfoShape::Env(pts) => points("Env", pts),
            LfoShape::Table(pts) => points("Table", pts),
            LfoShape::Steps(pts) => points("Steps", pts),
            LfoShape::Fn(src) => arena.text("Fn `").append(arena.text(src.clone())).append(arena.text("`")),
            _ => unreachable!("is_bare_shape allows only the data shapes"),
        };
    }
    // `Lfo { base: …, … }`, not `… ~ Lfo { … }`. A modulated parameter is an
    // ordinary block like everything else; the old infix spelling still parses
    // but nothing prints it any more. A zero base is left out, the same way an
    // unwritten `phase` or a `Sine` shape is.
    let mut parts = vec![];
    if *p.base.numer() != 0 || !p.knobs.is_empty() || !p.later.is_empty() {
        parts.push(arena.text("base: ").append(base));
    }
    let knob_or = |knobs: &[weresocool_ast::KnobTerm], v: &Rational64| format_value(arena, surface, v, knobs);
    parts.push(arena.text("rate: ").append(knob_or(&lfo.ctl.rate, &lfo.rate)));
    parts.push(arena.text("depth: ").append(knob_or(&lfo.ctl.depth, &lfo.depth)));
    let points = |name: &'static str, pts: &[Rational64]| {
        let items: Vec<_> = pts.iter().map(|r| format_rational(arena, r)).collect();
        arena
            .text("shape: ")
            .append(arena.text(name))
            .append(arena.text(" ["))
            .append(arena.intersperse(items, arena.text(", ")))
            .append(arena.text("]"))
    };
    match &lfo.shape {
        weresocool_ast::LfoShape::Sine => {}
        weresocool_ast::LfoShape::Triangle => parts.push(arena.text("shape: Tri")),
        weresocool_ast::LfoShape::Saw => parts.push(arena.text("shape: Saw")),
        weresocool_ast::LfoShape::Square => parts.push(arena.text("shape: Square")),
        weresocool_ast::LfoShape::SampleHold => parts.push(arena.text("shape: Sh")),
        weresocool_ast::LfoShape::Walk => parts.push(arena.text("shape: Walk")),
        weresocool_ast::LfoShape::Env(p) => parts.push(points("Env", p)),
        weresocool_ast::LfoShape::Table(p) => parts.push(points("Table", p)),
        weresocool_ast::LfoShape::Steps(p) => parts.push(points("Steps", p)),
        weresocool_ast::LfoShape::Fn(src) => {
            parts.push(arena.text("shape: Fn `").append(arena.text(src.clone())).append(arena.text("`")))
        }
        // A knob is never a written shape; it rides a term, not an Lfo.
        weresocool_ast::LfoShape::Ctl { .. } => {}
    }
    if *lfo.phase.numer() != 0 || !lfo.ctl.phase.is_empty() {
        parts.push(arena.text("phase: ").append(knob_or(&lfo.ctl.phase, &lfo.phase)));
    }
    if lfo.clock == weresocool_ast::LfoClock::Note {
        parts.push(arena.text("clock: Note"));
    }
    arena
        .text("Lfo { ")
        .append(arena.intersperse(parts, arena.text(", ")))
        .append(arena.text(" }"))
}

fn format_osc_op<'a>(
    arena: &'a Arena<'a>,
    name: &'static str,
    param: &Option<Rational64>,
) -> DocBuilder<'a, Arena<'a>> {
    if let Some(val) = param {
        arena
            .text(name)
            .append(arena.text(" "))
            .append(format_rational(arena, val))
    } else {
        arena.text(name)
    }
}

fn format_voice_filter<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    f: &weresocool_ast::effects::VoiceFilter,
) -> DocBuilder<'a, Arena<'a>> {
    let unit = weresocool_ast::ModParam::constant(Rational64::new(1, 1));
    let doc = arena
        .text(f.mode.name())
        .append(arena.text(" { cutoff: "))
        .append(format_mod_param(arena, surface, &f.cutoff))
        .append(arena.text(", q: "))
        .append(format_mod_param(arena, surface, &f.q));
    let doc = if f.gain == unit { doc } else { doc.append(arena.text(", gain: ")).append(format_mod_param(arena, surface, &f.gain)) };
    doc.append(arena.text(" }"))
}

/// `Body { … }` with only the keys that differ from the defaults; bare
/// `Body` when none do.
fn format_voice_body<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    b: &weresocool_ast::VoiceBody,
) -> DocBuilder<'a, Arena<'a>> {
    let d = weresocool_ast::VoiceBody::default();
    let mut parts: Vec<DocBuilder<'a, Arena<'a>>> = vec![];
    for (key, v, dv) in [("fm", &b.fm, &d.fm), ("modes", &b.modes, &d.modes), ("decay", &b.decay, &d.decay), ("bright", &b.bright, &d.bright), ("spread", &b.spread, &d.spread), ("mix", &b.mix, &d.mix), ("drive", &b.drive, &d.drive), ("strike", &b.strike, &d.strike)] {
        if v != dv {
            parts.push(arena.text(key).append(arena.text(": ")).append(format_mod_param(arena, surface, v)));
        }
    }
    if b.shape != d.shape {
        let w = match b.shape {
            weresocool_ast::DriveShape::Tanh => "Tanh",
            weresocool_ast::DriveShape::Fold => "Fold",
            weresocool_ast::DriveShape::Clip => "Clip",
        };
        parts.push(arena.text("shape: ").append(arena.text(w)));
    }
    if b.ratios != d.ratios {
        parts.push(arena.text("ratios: ").append(arena.text(b.ratios.name())));
    }
    if parts.is_empty() {
        return arena.text("Body");
    }
    arena.text("Body { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
}

fn format_collection<'a>(
    arena: &'a Arena<'a>,
    ctx: &FormatContext,
    name: &'static str,
    items: &[Term],
) -> DocBuilder<'a, Arena<'a>> {
    let inner = format_term_list(arena, ctx, items);

    // Smart grouping: try to fit on one line, otherwise break
    arena
        .text(name)
        .append(arena.text(" "))
        .append(inner)
}

/// Format overtone overlay using the O[...] notation with (f, a, g, p) tuples


fn format_term_list<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, items: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if items.is_empty() {
        return arena.text("[]");
    }

    // Format items for use inside collection brackets - no extra braces around pipe chains
    let formatted_items: Vec<_> = items.iter().map(|t| format_term_in_collection(arena, ctx, t)).collect();

    // Check if any item is complex (contains pipe chains, nested collections, etc.)
    let has_complex_item = items.iter().any(|t| is_complex_term(t));

    // For 3+ items with complex content, force multiple lines
    if items.len() >= 3 && has_complex_item {
        let sep = arena.text(",").append(arena.hardline());
        let inner = arena.intersperse(formatted_items, sep);

        arena
            .text("[")
            .append(arena.hardline().append(inner).nest(2))
            .append(arena.hardline())
            .append(arena.text("]"))
    } else {
        // Use smart line breaking - will break if doesn't fit
        let sep = arena.text(",").append(arena.line());
        let inner = arena.intersperse(formatted_items, sep);

        arena
            .text("[")
            .append(arena.line_().append(inner).nest(2).group())
            .append(arena.line_())
            .append(arena.text("]"))
            .group()
    }
}

/// Format a term that appears inside a collection (Overlay, Seq, Choose brackets).
/// Pipe chains should NOT be wrapped in braces here - the brackets provide the grouping.
fn format_term_in_collection<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, term: &Term) -> DocBuilder<'a, Arena<'a>> {
    match term {
        Term::Op(Op::Compose { operations }) => {
            // Format compose WITHOUT braces when inside a collection
            format_compose_inner(arena, ctx, operations)
        }
        _ => format_term(arena, ctx, term),
    }
}

/// Check if a term is complex enough to warrant line breaking
fn is_complex_term(term: &Term) -> bool {
    match term {
        Term::Op(op) => match op {
            // Pipe chains are complex
            Op::Compose { operations, .. } if operations.len() > 1 => true,
            // Nested collections are complex
            Op::Sequence { operations, .. } if operations.len() > 2 => true,
            Op::Overlay { operations, .. } if operations.len() > 2 => true,
            Op::Choose { operations } if operations.len() > 2 => true,
            Op::Repeat { operations, .. } if operations.len() > 1 => true,
            Op::ModulateBy { .. } => true,
            Op::Lambda { .. } => true,
            _ => false,
        },
        _ => false,
    }
}

fn format_compose<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, operations: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if operations.is_empty() {
        return arena.nil();
    }

    // NOTE: Braced overtone syntax detection will be handled in Phase 4 using FormatTree

    if operations.len() == 1 {
        return format_term(arena, ctx, &operations[0]);
    }

    // Format with braces: { first | second | third }
    let inner = format_compose_inner(arena, ctx, operations);

    arena
        .text("{")
        .append(arena.line().append(inner).nest(2).group())
        .append(arena.line())
        .append(arena.text("}"))
        .group()
}

/// Format a compose chain WITHOUT braces - just the pipe-separated items.
/// Used when formatting inside collections where brackets provide grouping.
fn format_compose_inner<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, operations: &[Term]) -> DocBuilder<'a, Arena<'a>> {
    if operations.is_empty() {
        return arena.nil();
    }

    // NOTE: Braced overtone syntax detection will be handled in Phase 4 using FormatTree

    if operations.len() == 1 {
        return format_term(arena, ctx, &operations[0]);
    }

    // Format as: first | second | third (no braces)
    let formatted: Vec<_> = operations.iter().map(|t| format_term(arena, ctx, t)).collect();

    // Separator: pipe with spaces
    let sep = arena.text(" | ");

    arena.intersperse(formatted, sep)
}

/// Extract overtone values (fm, fa, g, p) from a Compose's operations

fn format_color_value<'a>(arena: &'a Arena<'a>, color: &ColorValue) -> DocBuilder<'a, Arena<'a>> {
    match color {
        ColorValue::Color(css_or_hex) => {
            let name = match css_or_hex {
                CssOrHex::Css(name) => name.clone(),
                CssOrHex::Hex(hex) => hex.clone(),
            };
            arena.text(format!("Color [{}]", name))
        }
        ColorValue::ColorSet { colors, gradient } => {
            let color_part = if colors.len() == 1 {
                // Single color - format as hex
                let c = &colors[0];
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    (c.r * 255.0).round() as u8,
                    (c.g * 255.0).round() as u8,
                    (c.b * 255.0).round() as u8
                );
                format!("Color [{}]", hex)
            } else {
                // Multiple colors - format as list
                let color_strs: Vec<String> = colors.iter().map(|c| {
                    format!(
                        "#{:02x}{:02x}{:02x}",
                        (c.r * 255.0).round() as u8,
                        (c.g * 255.0).round() as u8,
                        (c.b * 255.0).round() as u8
                    )
                }).collect();
                format!("Color [{}]", color_strs.join(", "))
            };

            // Add gradient if present
            if let Some((gx, gy, gz)) = gradient {
                arena.text(format!("{} | Gradient({}, {}, {})", color_part, gx, gy, gz))
            } else {
                arena.text(color_part)
            }
        }
    }
}


/// A `ModParam` that is exactly a shape written on its own.
fn is_bare_shape(p: &weresocool_ast::ModParam, lfo: &weresocool_ast::Lfo) -> bool {
    use weresocool_ast::{LfoClock, LfoShape};
    let one = Rational64::new(1, 1);
    let zero = Rational64::new(0, 1);
    let data = matches!(lfo.shape, LfoShape::Env(_) | LfoShape::Table(_) | LfoShape::Steps(_) | LfoShape::Fn(_));
    let want = if matches!(lfo.shape, LfoShape::Env(_)) { LfoClock::Note } else { LfoClock::Piece };
    data
        && lfo.clock == want
        && lfo.rate == one
        && lfo.depth == one
        && lfo.phase == zero
        && lfo.ctl.is_empty()
        && p.base == zero
        && p.knobs.is_empty()
        && p.later.is_empty()
}
