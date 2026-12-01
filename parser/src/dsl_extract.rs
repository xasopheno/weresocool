//! Shared byte-scanning primitives for the visual-DSL preprocessors
//! (warp / draw / surface). Each `extract_*` pass strips `NAME = { … }` blocks
//! and `| ref` clauses from .socool source before the audio engine sees it;
//! these helpers are the common lexer-level machinery they all used to carry
//! as byte-identical private copies. Keeping one copy here is what stops the
//! three from drifting apart (e.g. the bare-vs-keyword ref handling).
//!
//! `reaches` (BFS over the def graph) stays per-DSL for now — it's coupled to
//! each module's local `DefInfo` shape.

use crate::dsl_parse_error::DslParseError;
use std::collections::HashSet;

/// Is `b` a valid first byte of an identifier?
pub(crate) fn is_ident_start(b: u8) -> bool {
    (b as char).is_ascii_alphabetic() || b == b'_'
}

/// Is `b` a valid non-first byte of an identifier?
pub fn is_ident_byte(b: u8) -> bool {
    (b as char).is_ascii_alphanumeric() || b == b'_'
}

/// Is `b` part of a word where a dot joins a name to its field (`Mic.f`,
/// `voice.gain`)? The DAW and the palette ask this when they look for a
/// name standing alone: `thing` in `Mic.thing` or `thing.f` is not it.
pub fn is_dotted_ident_byte(b: u8) -> bool {
    is_ident_byte(b) || b == b'.'
}

/// Does the keyword `kw` sit at byte offset `i` with identifier word
/// boundaries on both sides (so `warp` matches but `warped` doesn't)?
pub(crate) fn matches_keyword(bytes: &[u8], i: usize, kw: &[u8]) -> bool {
    if i + kw.len() > bytes.len() { return false; }
    if &bytes[i..i + kw.len()] != kw { return false; }
    if i > 0 && is_ident_byte(bytes[i - 1]) { return false; }
    let after = i + kw.len();
    if after < bytes.len() && is_ident_byte(bytes[after]) { return false; }
    true
}

/// Advance past ASCII whitespace, returning the next non-space offset.
pub(crate) fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] as char).is_whitespace() { i += 1; }
    i
}

/// Given the offset of an opening `opener`, the offset of the `closer` that
/// balances it, or `None` if it never closes. Every byte is counted: this
/// does not know a comment or a string from code, and no caller wants it to.
fn find_matching(bytes: &[u8], open: usize, opener: u8, closer: u8) -> Option<usize> {
    debug_assert_eq!(bytes[open], opener);
    let mut depth = 1usize;
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == opener {
            depth += 1;
        } else if bytes[i] == closer {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// The def a host writes beside a piece to measure its loop: `main` again,
/// with the slot its recorded layers sit in left empty.
pub const LOOP_LENGTH_COPY: &str = "__daw_len";

/// The def a host writes beside a piece for its live monitor: `main` again,
/// with the monitor in the slot.
pub const MONITOR_COPY: &str = "__monitor_main";

/// The def whose body `def` repeats, when `def` is one a host writes beside
/// a piece ([`LOOP_LENGTH_COPY`], [`MONITOR_COPY`]).
///
/// A copy is there for its length or its sound. A visual clause in it is
/// the clause of the def it repeats, written once: the extractors give it
/// that def's names, so a note through the copy carries the tags it would
/// carry through the original, and they count it no second time. It adds
/// no warp to a chain, makes no brush, and defines no draw of its own.
pub fn repeats_the_body_of(def: &str) -> Option<&'static str> {
    matches!(def, LOOP_LENGTH_COPY | MONITOR_COPY).then_some("main")
}

/// The names a copy's clauses go by: those of the def it repeats, when that
/// def has been read and has as many clauses. `None` for any other def.
pub fn names_a_copy_borrows(
    def: &str,
    clauses: usize,
    names_for_def: &std::collections::HashMap<String, Vec<String>>,
) -> Option<Vec<String>> {
    repeats_the_body_of(def)
        .and_then(|original| names_for_def.get(original))
        .filter(|names| names.len() == clauses)
        .cloned()
}

/// Where each body copy in `source` sits, as `(open brace, close brace)`.
pub fn spans_of_body_copies(source: &str) -> Vec<(usize, usize)> {
    let bytes = source.as_bytes();
    [LOOP_LENGTH_COPY, MONITOR_COPY]
        .iter()
        .filter_map(|name| {
            let written = format!("\n{name} = {{");
            let open = source.find(&written)? + written.len() - 1;
            find_matching_brace(bytes, open).map(|close| (open, close))
        })
        .collect()
}

/// Given the offset of an opening `{`, the offset of its matching `}`.
pub fn find_matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    find_matching(bytes, open, b'{', b'}')
}

/// Given the offset of an opening `(`, the offset of its matching `)`.
pub(crate) fn find_matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
    find_matching(bytes, open, b'(', b')')
}

/// One reference clause found in a def body by [`scan_def_body`].
pub(crate) enum RefTag {
    /// `| name` (bare) or `| kw name` (keyword) → a named def reference.
    Named(String),
    /// `| kw { … }` → an inline anonymous block. `body` is the inner text
    /// (between the braces); `open`/`close` are the brace byte offsets in the
    /// scanned body, for callers that need a span (warp tweak slots).
    Inline { body: String, open: usize, close: usize },
}

/// Output of [`scan_def_body`]: the body with all DSL clauses elided, the
/// ordered tags found, and whether a `Color [...]` clause was present (the
/// brush-index gate).
pub(crate) struct ScanOut {
    pub stripped: String,
    pub tags: Vec<RefTag>,
    pub has_color: bool,
    /// Where each tag's `|` sits in the scanned body, parallel to `tags`.
    pub tag_pos: Vec<usize>,
    /// Where each tag WAS in `stripped` (the clause is elided there), parallel
    /// to `tags` — so a caller can write something back in its place.
    pub tag_out_pos: Vec<usize>,
    /// Where each `Color` clause sits in the scanned body, in order. Every
    /// one is its own brush, so a clause that follows only SOME of them (a
    /// `| warp { … }` inside one item of a `Seq [ … ]`) must know which.
    pub color_pos: Vec<usize>,
}

/// Which `Color` clauses a clause written at `at` applies to: the ones in
/// the same list item, or — when that item holds none — in the nearest
/// enclosing item that does, out to the whole body. Returns indices into
/// `color_pos`.
///
/// A clause in a pipe acts on what flows through that point. Inside
/// `Seq [a | Color […], b | Color […] | warp { … }]` that is `b` alone, not
/// both, and not whichever colour happens to be written first.
pub(crate) fn colors_in_scope(body: &str, at: usize, color_pos: &[usize]) -> Vec<usize> {
    let bytes = body.as_bytes();
    // Every `[ … ]` item span, found in one pass: (start, end) of each item,
    // innermost last for any position inside it.
    let mut spans: Vec<(usize, usize)> = vec![(0, bytes.len())];
    let mut stack: Vec<(u8, usize)> = Vec::new(); // (bracket, start of the current item)
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if (c == b'-' && bytes.get(i + 1) == Some(&b'-')) || (c == b'/' && bytes.get(i + 1) == Some(&b'/')) {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        match c {
            b'[' | b'(' | b'{' => stack.push((c, i + 1)),
            b']' | b')' | b'}' => {
                if let Some((open, start)) = stack.pop() {
                    if open == b'[' { spans.push((start, i)); }
                }
            }
            // a comma separates items only directly inside `[ … ]` — not in
            // a point literal `{ 3/2, 2, 1, 1/2 }` or a call's arguments
            b',' | b';' => {
                if let Some(top) = stack.last_mut() {
                    if top.0 == b'[' {
                        spans.push((top.1, i));
                        top.1 = i + 1;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    // Narrowest span holding `at` that also holds a colour.
    let mut holding: Vec<(usize, usize)> = spans.into_iter().filter(|(a, b)| *a <= at && at < *b).collect();
    holding.sort_by_key(|(a, b)| b - a);
    for (a, b) in holding {
        let hit: Vec<usize> = color_pos.iter().enumerate().filter(|(_, p)| **p >= a && **p < b).map(|(k, _)| k).collect();
        if !hit.is_empty() {
            return hit;
        }
    }
    Vec::new()
}

/// Scan one def body for visual-DSL clauses, eliding them from the returned
/// `stripped` source. Recognizes — uniformly across warp/draw/surface — three
/// reference forms (this is the single rule that ends the bare-vs-keyword
/// drift the three preprocessors used to have):
///   * bare      `| name`        (name ∈ `known`)
///   * keyword   `| kw name`     (name ∈ `known`)
///   * inline    `| kw { … }`    (only when `allow_inline`)
///
/// Everything else — including `Color`, which it counts but copies through —
/// passes verbatim. Line comments (`--`, `//`) are copied without clause
/// detection so a `| name` inside a comment is never mistaken for a ref.
pub(crate) fn scan_def_body(
    body: &str,
    keyword: &[u8],
    known: &HashSet<String>,
    allow_inline: bool,
) -> ScanOut {
    let bytes = body.as_bytes();
    let kw_len = keyword.len();
    let mut out = String::with_capacity(body.len());
    let mut tags: Vec<RefTag> = Vec::new();
    let mut tag_pos: Vec<usize> = Vec::new();
    let mut tag_out_pos: Vec<usize> = Vec::new();
    let mut color_pos: Vec<usize> = Vec::new();
    let mut has_color = false;
    let mut i = 0usize;
    // Last byte of code seen so far (comments and whitespace not counted).
    let mut prev_code: Option<u8> = None;

    while i < bytes.len() {
        // Copy line comments verbatim (no clause detection inside them).
        if (bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-')
            || (bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/')
        {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(bytes[i] as char);
                i += 1;
            }
            continue;
        }

        if bytes[i] == b'|' {
            let j = skip_ws(bytes, i + 1);
            // `| ColorGrade` or `| ColorGrade { … }` in a pipe is a colour
            // pass over what flows through there: the warp
            // `Scene | ColorGrade { … }`, without the wrapping written.
            if allow_inline && keyword == b"warp" && matches_keyword(bytes, j, b"ColorGrade") {
                let mut end = j + b"ColorGrade".len();
                let after = skip_ws(bytes, end);
                if after < bytes.len() && bytes[after] == b'{' {
                    if let Some(close) = find_matching_brace(bytes, after) {
                        end = close + 1;
                    }
                }
                tag_pos.push(i);
                tag_out_pos.push(out.len());
                // `Scene | ` is as long as the eight bytes before the word
                // would be, so the inner range starts at the word itself.
                tags.push(RefTag::Inline { body: format!("Scene | {}", &body[j..end]), open: j - 1, close: end });
                for p in i..end {
                    if bytes[p] == b'\n' { out.push('\n'); }
                }
                i = end;
                prev_code = Some(b'}');
                while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') { i += 1; }
                continue;
            }
            if matches_keyword(bytes, j, keyword) {
                let after = skip_ws(bytes, j + kw_len);
                // (a) inline `| kw { … }`
                if allow_inline && after < bytes.len() && bytes[after] == b'{' {
                    if let Some(close) = find_matching_brace(bytes, after) {
                        let (inner, lifted) = lift_colors(&body[after + 1..close], keyword);
                        for c in &lifted {
                            has_color = true;
                            color_pos.push(i);
                            out.push_str("| ");
                            out.push_str(c);
                            out.push(' ');
                        }
                        if !inner.trim().is_empty() || lifted.is_empty() {
                            tag_pos.push(i);
                            tag_out_pos.push(out.len());
                            tags.push(RefTag::Inline {
                                body: inner,
                                open: after,
                                close,
                            });
                        }
                        // Preserve newlines so downstream parse errors keep
                        // their line numbers.
                        for p in i..close + 1 {
                            if bytes[p] == b'\n' { out.push('\n'); }
                        }
                        i = close + 1;
                        prev_code = Some(b'}');
                        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') { i += 1; }
                        continue;
                    }
                }
                // (b) keyword `| kw name`
                let mut k = after;
                while k < bytes.len() && is_ident_byte(bytes[k]) { k += 1; }
                if k > after && known.contains(&body[after..k]) {
                    tag_pos.push(i);
                    tag_out_pos.push(out.len());
                    tags.push(RefTag::Named(body[after..k].to_string()));
                    i = k;
                    prev_code = Some(b'}');
                    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') { i += 1; }
                    continue;
                }
            } else {
                // (c) bare `| name`
                let mut k = j;
                while k < bytes.len() && is_ident_byte(bytes[k]) { k += 1; }
                if k > j && known.contains(&body[j..k]) {
                    tag_pos.push(i);
                    tag_out_pos.push(out.len());
                    tags.push(RefTag::Named(body[j..k].to_string()));
                    i = k;
                    prev_code = Some(b'}');
                    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') { i += 1; }
                    continue;
                }
            }
        }

        // (d) a clause with nothing before it: `Seq [draw { Xa -1 }, …]`.
        // An inline block standing where a term goes is that block applied to
        // the notes as they are, so it is read as `AsIs | kw { … }` — the
        // `AsIs` is written here and the tag lands after it like any other.
        // (`prev_code` is the last byte of CODE: a comment after the item
        // before — `Draw { … },   -- the line` — is not what precedes this.)
        if allow_inline && matches_keyword(bytes, i, keyword)
            && matches!(prev_code, None | Some(b'[') | Some(b',') | Some(b'('))
        {
            let after = skip_ws(bytes, i + kw_len);
            if after < bytes.len() && bytes[after] == b'{' {
                if let Some(close) = find_matching_brace(bytes, after) {
                    out.push_str("AsIs ");
                    let (inner, lifted) = lift_colors(&body[after + 1..close], keyword);
                    for c in &lifted {
                        has_color = true;
                        color_pos.push(i);
                        out.push_str("| ");
                        out.push_str(c);
                        out.push(' ');
                    }
                    if !inner.trim().is_empty() || lifted.is_empty() {
                        tag_pos.push(i);
                        tag_out_pos.push(out.len());
                        tags.push(RefTag::Inline {
                            body: inner,
                            open: after,
                            close,
                        });
                    }
                    for p in i..close + 1 {
                        if bytes[p] == b'\n' { out.push('\n'); }
                    }
                    i = close + 1;
                    prev_code = Some(b'}');
                    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') { i += 1; }
                    continue;
                }
            }
        }

        if matches_keyword(bytes, i, b"Color") {
            has_color = true;
            color_pos.push(i);
            out.push_str("Color");
            i += 5;
            prev_code = Some(b'r');
            continue;
        }
        if !bytes[i].is_ascii_whitespace() {
            prev_code = Some(bytes[i]);
        }
        out.push(bytes[i] as char);
        i += 1;
    }

    ScanOut { stripped: out, tags, has_color, tag_pos, tag_out_pos, color_pos }
}

/// `Color [ … ]` written at the top of a `Draw { … }` chain is the voice's
/// palette, the same clause as `| Color [ … ]` before the draw. Returns the
/// block with each such clause (and one pipe beside it) blanked to spaces —
/// same length, newlines kept, so spans into the block hold — and the clauses
/// themselves, for the caller to write into the score where the block stood.
///
/// Only for `draw`, and only at the top of the chain: inside a bracket a
/// colour would be per mark, which a palette (one per brush) cannot say yet.
pub(crate) fn lift_colors(inner: &str, keyword: &[u8]) -> (String, Vec<String>) {
    if keyword != b"draw" {
        return (inner.to_string(), Vec::new());
    }
    let bytes = inner.as_bytes();
    let mut out: Vec<u8> = bytes.to_vec();
    let mut lifted = Vec::new();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        if (bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-')
            || (bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/')
        {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        match bytes[i] {
            b'[' | b'(' | b'{' => depth += 1,
            b']' | b')' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && matches_keyword(bytes, i, b"Color") {
            let open = skip_ws(bytes, i + 5);
            if open < bytes.len() && bytes[open] == b'[' {
                if let Some(rel) = inner[open..].find(']') {
                    let mut close = open + rel;
                    // `Color [ … ] | Gradient(x, y, z)` is one thing in every
                    // piece: the palette and the way it runs. The pair moves
                    // together, so the same two words mean the same picture
                    // inside the draw as before it. (A `Gradient` standing
                    // anywhere else in the draw is the draw's own.)
                    let bar = skip_ws(bytes, close + 1);
                    if bar < bytes.len() && bytes[bar] == b'|' {
                        let g = skip_ws(bytes, bar + 1);
                        if matches_keyword(bytes, g, b"Gradient") {
                            let paren = skip_ws(bytes, g + 8);
                            if paren < bytes.len() && bytes[paren] == b'(' {
                                if let Some(r) = inner[paren..].find(')') {
                                    close = paren + r;
                                }
                            }
                        }
                    }
                    lifted.push(inner[i..=close].split_whitespace().collect::<Vec<_>>().join(" "));
                    // one pipe goes with it: the one after, else the one before
                    let mut from = i;
                    let mut to = close + 1;
                    let next = skip_ws(bytes, to);
                    if next < bytes.len() && bytes[next] == b'|' {
                        to = next + 1;
                    } else if let Some(prev) = bytes[..i].iter().rposition(|b| !b.is_ascii_whitespace()) {
                        if bytes[prev] == b'|' { from = prev; }
                    }
                    for b in &mut out[from..to] {
                        if *b != b'\n' { *b = b' '; }
                    }
                    i = close + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    (String::from_utf8(out).unwrap_or_else(|_| inner.to_string()), lifted)
}

/// Scan `body` for bare identifier tokens that name a known def (`def_names`),
/// skipping `--` and `//` line comments. Used to build the def-reference graph
/// for reachability routing.
///
/// A name after `FitLength` gives its length and none of its notes, so it is
/// not a part of the def that names it: what is done to this def's picture is
/// not done to that one's.
pub(crate) fn collect_refs(body: &str, def_names: &HashSet<String>) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut refs = Vec::new();
    let mut i = 0;
    let mut only_a_length = false;
    while i < bytes.len() {
        if bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) { i += 1; }
            let tok = &body[start..i];
            if def_names.contains(tok) && !only_a_length {
                refs.push(tok.to_string());
            }
            only_a_length = tok == "FitLength";
            continue;
        }
        i += 1;
    }
    refs
}

// ---------------------------------------------------------------------------
// THE ONE BLOCK SCANNER
// ---------------------------------------------------------------------------
//
// Every def kind in the language has the same shape — `KEYWORD name [tail] =
// { body }` — and until now every one of them carried its own byte-identical
// copy of the scan that finds it. Eight kinds, eight scanners, and they
// drifted: `warp` and `canvas` learned to skip comments (a commented-out def
// was still being compiled and applied), `light`, `text` and `draw` did not,
// so a commented-out `light` went on lighting the scene. That bug was written
// once and copied five times.
//
// One scanner. Each DSL supplies its keyword and its body parser.

/// One `KEYWORD name [tail] = { body }` block.
#[derive(Debug, Clone)]
pub struct DefBlock {
    pub name: String,
    /// Whatever sits between the name and the `=`. Almost always empty; it is
    /// where `warp shadow multiply = { … }` keeps its blend mode.
    pub tail: String,
    pub body: String,
    /// Byte range of the body WITHIN THE BRACES, in the original source. The
    /// warp promote-pass scopes its literal scan with this, so it must be the
    /// original offsets and not the blanked copy's.
    pub body_span: (usize, usize),
}

/// A block whose `{` never closed. Byte offset of the block start.
#[derive(Debug, Clone, Copy)]
pub struct UnbalancedBraces(pub usize);

/// Find every `KEYWORD name [tail] = { body }` in `source`.
///
/// Returns the source with each block replaced BYTE-FOR-BYTE by spaces
/// (newlines kept), plus the blocks in source order. Byte alignment is not a
/// nicety: the promote-pass walks the source text in parallel with the AST and
/// panics on desync.
///
/// Line comments are copied through WITHOUT being scanned. Prose talks about
/// code — the medium library documents its own idiom as `warp paint = { … }` —
/// and a comment-blind scan turns documentation into a def. It also means
/// commenting a def out is how you switch it off, which is the first thing
/// anyone tries.
pub fn scan_def_blocks(
    source: &str,
    keyword: &str,
) -> Result<(String, Vec<DefBlock>), UnbalancedBraces> {
    let bytes = source.as_bytes();
    let kw = keyword.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        // `--` and `//` to end of line, verbatim, unscanned.
        if (bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-')
            || (bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/')
        {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(bytes[i]);
                i += 1;
            }
            continue;
        }
        // A def's header opens its line. The same word further along a line
        // is a name: `warp canvas over = {` is a warp called `canvas`.
        let opens_its_line = bytes[..i].iter().rev().take_while(|b| **b != b'\n').all(|b| *b == b' ' || *b == b'\t');
        if !matches_keyword(bytes, i, kw) || !opens_its_line {
            out.push(bytes[i]);
            i += 1;
            continue;
        }

        let block_start = i;
        let mut j = skip_ws(bytes, i + kw.len());
        let name_start = j;
        while j < bytes.len() && is_ident_byte(bytes[j]) {
            j += 1;
        }
        if j == name_start {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let name = source[name_start..j].to_string();

        // Anything between the name and `=` is the tail. Bail out on the
        // characters that mean this was never a def header, so an audio line
        // that merely starts with the keyword survives untouched.
        let tail_start = skip_ws(bytes, j);
        let mut k = tail_start;
        while k < bytes.len()
            && bytes[k] != b'='
            && bytes[k] != b'\n'
            && bytes[k] != b'{'
            && bytes[k] != b'|'
            && bytes[k] != b'('
        {
            k += 1;
        }
        if k >= bytes.len() || bytes[k] != b'=' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let tail = source[tail_start..k].trim().to_string();

        let brace = skip_ws(bytes, k + 1);
        if brace >= bytes.len() || bytes[brace] != b'{' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let body_start = brace + 1;
        let body_end = find_matching_brace(bytes, brace)
            .ok_or(UnbalancedBraces(block_start))?;

        blocks.push(DefBlock {
            name,
            tail,
            body: source[body_start..body_end].to_string(),
            body_span: (body_start, body_end),
        });

        let block_end = body_end + 1;
        for p in block_start..block_end {
            out.push(if bytes[p] == b'\n' { b'\n' } else { b' ' });
        }
        i = block_end;
    }

    Ok((
        String::from_utf8(out).expect("block scanner preserves UTF-8"),
        blocks,
    ))
}

/// Every def of one kind in a source, parsed, and the source without them.
#[derive(Debug)]
pub struct Extracted<T> {
    /// The source with every `KEYWORD name = { … }` block blanked byte for
    /// byte (newlines kept), so offsets into it are offsets into the file.
    pub stripped: String,
    /// What each block parsed to, in source order.
    pub items: Vec<T>,
    /// `(name, byte range of the body within its braces)` in the ORIGINAL
    /// source, in source order, parallel to `items`. A list and not a map
    /// because a name can be written twice (a piece and the library appended
    /// to it), and which one wins is the caller's rule.
    pub body_spans: Vec<(String, (usize, usize))>,
}

/// Why the defs of one kind could not be taken out of a source.
#[derive(Debug)]
pub enum DefError {
    /// A block whose `{` never closed; `start` is the byte the block begins at.
    UnbalancedBraces { keyword: &'static str, start: usize },
    /// A block whose body its own grammar refused.
    Parse { keyword: &'static str, name: String, err: DslParseError },
}

impl DefError {
    /// Print [`Self::rendered`] to stderr. `quiet` prints nothing.
    pub fn display(&self, quiet: bool) {
        if quiet {
            return;
        }
        eprint!("{}", self.rendered());
    }

    /// The error for a person, as text ending in a newline: a parse error
    /// with its source context, a structural one as a single line.
    pub fn rendered(&self) -> String {
        match self {
            DefError::Parse { keyword, name, err } => {
                format!("[{keyword}] inside `{keyword} {name} = {{ … }}`:\n{}", err.rendered())
            }
            DefError::UnbalancedBraces { keyword, start } => {
                format!("[{keyword}] unbalanced braces starting at byte {start}\n")
            }
        }
    }
}

impl std::fmt::Display for DefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DefError::Parse { keyword, name, err } => write!(f, "{keyword} `{name}`: {err}"),
            DefError::UnbalancedBraces { start, .. } => {
                write!(f, "unbalanced braces starting at byte {start}")
            }
        }
    }
}

impl std::error::Error for DefError {}

/// Take every `KEYWORD name [tail] = { body }` out of `source` and parse each
/// with `parse`, the one thing that differs between def kinds.
///
/// The scan is [`scan_def_blocks`], so comments are prose and the blanking is
/// byte for byte. The first block that does not parse ends the pass, named.
pub fn extract_defs<T>(
    source: &str,
    keyword: &'static str,
    mut parse: impl FnMut(&DefBlock) -> Result<T, DslParseError>,
) -> Result<Extracted<T>, DefError> {
    let (stripped, blocks) = scan_def_blocks(source, keyword)
        .map_err(|unbalanced| DefError::UnbalancedBraces { keyword, start: unbalanced.0 })?;
    let mut items = Vec::with_capacity(blocks.len());
    let mut body_spans = Vec::with_capacity(blocks.len());
    for block in &blocks {
        let item = parse(block).map_err(|err| DefError::Parse {
            keyword,
            name: block.name.clone(),
            err,
        })?;
        items.push(item);
        body_spans.push((block.name.clone(), block.body_span));
    }
    Ok(Extracted { stripped, items, body_spans })
}

#[cfg(test)]
mod extract_defs_tests {
    use super::*;

    #[test]
    fn a_def_named_only_for_its_length_is_not_a_part() {
        let names: HashSet<String> = ["cello", "beat"].iter().map(|n| n.to_string()).collect();
        assert_eq!(collect_refs("beat | FitLength cello", &names), vec!["beat".to_string()]);
        assert_eq!(collect_refs("cello | FitLength beat | cello", &names), vec!["cello".to_string(), "cello".to_string()]);
    }

    fn words(block: &DefBlock) -> Result<Vec<String>, DslParseError> {
        if block.body.contains('!') {
            return Err(DslParseError::new("word", "a word cannot shout"));
        }
        Ok(block.body.split_whitespace().map(str::to_string).collect())
    }

    #[test]
    fn a_def_named_with_another_kinds_word_is_not_that_kind() {
        let src = "warp word over = { Scene }\nword b = { three }";
        let found = extract_defs(src, "word", words).unwrap();
        assert_eq!(found.items, vec![vec!["three"]]);
        assert!(found.stripped.contains("warp word over = { Scene }"));
    }

    #[test]
    fn every_block_is_parsed_and_blanked_in_source_order() {
        let src = "word a = { one two }\nx = { Fm 1 }\nword b = { three }";
        let found = extract_defs(src, "word", words).unwrap();
        assert_eq!(found.items, vec![vec!["one", "two"], vec!["three"]]);
        assert_eq!(found.stripped.len(), src.len());
        assert!(found.stripped.contains("x = { Fm 1 }"));
        assert!(!found.stripped.contains("word"));
        let names: Vec<&str> = found.body_spans.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        let (from, to) = found.body_spans[1].1;
        assert_eq!(&src[from..to], " three ");
    }

    #[test]
    fn a_block_that_does_not_parse_is_named_with_its_keyword() {
        let err = extract_defs("word a = { ok }\nword b = { no! }", "word", words).unwrap_err();
        match &err {
            DefError::Parse { keyword, name, .. } => {
                assert_eq!((*keyword, name.as_str()), ("word", "b"));
            }
            other => panic!("expected a parse error, got {other:?}"),
        }
        assert!(err.to_string().starts_with("word `b`: "), "{err}");
    }

    #[test]
    fn an_unclosed_block_reports_where_it_starts() {
        let err = extract_defs("x = { Fm 1 }\nword a = { one", "word", words).unwrap_err();
        assert!(matches!(err, DefError::UnbalancedBraces { keyword: "word", start: 13 }));
        assert_eq!(err.to_string(), "unbalanced braces starting at byte 13");
    }
}

#[cfg(test)]
mod scan_def_blocks_tests {
    use super::*;

    #[test]
    fn finds_a_def_and_blanks_it_byte_for_byte() {
        let src = "light sun = { gain: 1.0 }\nx = { Fm 1 }";
        let (stripped, defs) = scan_def_blocks(src, "light").unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "sun");
        assert_eq!(defs[0].body.trim(), "gain: 1.0");
        assert_eq!(stripped.len(), src.len());
        assert!(stripped.contains("x = { Fm 1 }"));
        assert!(!stripped.contains("sun"));
    }

    #[test]
    fn a_commented_def_is_prose() {
        // The bug this scanner exists to kill: a commented-out light went on
        // lighting the scene, and a commented-out draw was still compiled.
        let src = "-- light sun = { gain: 1.0 }\n-- draw ghost = { AsIs }\nx = { Fm 1 }";
        for kw in ["light", "draw"] {
            let (stripped, defs) = scan_def_blocks(src, kw).unwrap();
            assert!(defs.is_empty(), "{kw} found a def inside a comment");
            assert_eq!(stripped, src);
        }
    }

    #[test]
    fn captures_the_header_tail() {
        let (_, defs) = scan_def_blocks("warp shadow multiply = { Scene }", "warp").unwrap();
        assert_eq!(defs[0].name, "shadow");
        assert_eq!(defs[0].tail, "multiply");
    }

    #[test]
    fn a_def_merely_starting_with_the_keyword_is_left_alone() {
        for src in ["lighthouse = { Fm 1 }", "canvassing = { Fm 1 }"] {
            let (stripped, defs) = scan_def_blocks(src, "light").unwrap();
            assert!(defs.is_empty());
            assert_eq!(stripped, src);
        }
    }

    #[test]
    fn body_span_indexes_the_original_source() {
        let src = "zzz\nlight sun = { gain: 1.0 }";
        let (_, defs) = scan_def_blocks(src, "light").unwrap();
        let (a, b) = defs[0].body_span;
        assert_eq!(&src[a..b], " gain: 1.0 ");
    }

    #[test]
    fn nested_braces_close_at_the_right_one() {
        let src = "canvas c = { absorb: { density: 9 }, tooth: 0.2 }\nx = { Fm 1 }";
        let (_, defs) = scan_def_blocks(src, "canvas").unwrap();
        assert_eq!(defs[0].body.trim(), "absorb: { density: 9 }, tooth: 0.2");
    }

    #[test]
    fn unbalanced_braces_report_the_block_start() {
        let err = scan_def_blocks("light sun = { gain: 1.0", "light").unwrap_err();
        assert_eq!(err.0, 0);
    }
}

#[cfg(test)]
mod lift_color_tests {
    use super::*;

    #[test]
    fn a_colour_at_the_top_of_a_draw_is_the_voices_palette() {
        let (inner, lifted) = lift_colors(" Sm 2 | Color [red, blue] | Vm 1 ", b"draw");
        assert_eq!(lifted, vec!["Color [red, blue]".to_string()]);
        assert_eq!(inner.len(), " Sm 2 | Color [red, blue] | Vm 1 ".len());
        assert_eq!(inner.split_whitespace().collect::<Vec<_>>().join(" "), "Sm 2 | Vm 1");
        // last in the chain: the pipe before it goes
        let (inner, lifted) = lift_colors(" Sm 2 | Color [red] ", b"draw");
        assert_eq!(lifted.len(), 1);
        assert_eq!(inner.trim(), "Sm 2");
        // the gradient written straight after it goes with it
        let (inner, lifted) = lift_colors(" Color [red] | Gradient(0, 1, 0) | Sm 2 ", b"draw");
        assert_eq!(lifted, vec!["Color [red] | Gradient(0, 1, 0)".to_string()]);
        assert_eq!(inner.trim(), "Sm 2");
        // in a bracket it is left for the draw parser to refuse
        let (inner, lifted) = lift_colors(" Overlay 3 [Color [red]] ", b"draw");
        assert!(lifted.is_empty());
        assert!(inner.contains("Color"));
        // a warp block is not touched
        assert!(lift_colors(" Color [red] ", b"warp").1.is_empty());
    }

    #[test]
    fn the_score_gets_the_colour_where_the_draw_stood() {
        let known = HashSet::new();
        let scan = scan_def_body("Fm 1 | draw { Color [red] | Sm 2 } | Gm 1/2", b"draw", &known, true);
        assert!(scan.has_color);
        assert_eq!(scan.tags.len(), 1);
        assert_eq!(scan.stripped.split_whitespace().collect::<Vec<_>>().join(" "), "Fm 1 | Color [red] | Gm 1/2");
        // a comment after the item before does not hide the comma
        let scan = scan_def_body("Overlay [\n draw { Xa 1 },   -- the line\n draw { Xa 2 },\n]", b"draw", &known, true);
        assert_eq!(scan.tags.len(), 2);
        // a draw that is only a colour is only a colour
        let scan = scan_def_body("Fm 1 | draw { Color [red] }", b"draw", &known, true);
        assert!(scan.tags.is_empty());
    }
}
