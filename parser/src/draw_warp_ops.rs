//! THE SURFACE: how `Draw` and `Warp` are written, and nothing else.
//!
//! A piece has one kind of def, `name = { … }`, and the operations in it are
//! capitalised, as every operation is. A draw is the operation `Draw { … }`
//! and a warp is the operation `Warp { … }`:
//!
//! ```text
//! ring  = { Draw { Overlay 40 [Xa 0.2 | Rz 0..39/40] } }   -- a named draw
//! air   = { Warp { Prev | Decay 0.93 | Overlay [AsIs, Scene] } }
//! veil  = { Warp over { Scene | Blur 0.4 } }               -- with a blend mode
//! voice = { … | Draw { Sm 0.3 } | ring }                   -- used in a pipe
//! ```
//!
//! A def whose whole body is one `Draw { … }` (or `Warp { … }`) IS that draw:
//! it can be piped onto a voice, used inside another draw, called with
//! arguments. There is no `draw NAME = { … }` form and no lowercase op.
//! Raw shader text takes braces like every other block: `Raw { … }`.
//!
//! `Brush { … }` is written wherever `Draw { … }` is, with the same words:
//! the marks of one note, every move in it about the note. It is lowered to
//! a draw block whose body begins with a mark (`draw{@ … }`), still in the
//! same bytes.
//!
//! Everything behind this file still reads the older spelling, in which a
//! named draw was declared with a keyword. [`lower`] turns the surface into
//! that spelling WITHOUT MOVING A BYTE — same length, same offsets, the same
//! lines — so the tweak panel's save-back spans, error positions and every
//! extractor downstream are untouched. [`check`] is the other half: it
//! refuses the old spellings in what a person wrote, so the language has one
//! way to say this and not two.

use crate::draw::ast::ABOUT_NOTE_MARK;
use crate::dsl_extract::{find_matching_brace, is_ident_byte, is_ident_start, matches_keyword, skip_ws};

/// The two block operations, as written and as the machinery reads them.
const OPS: [(&[u8], &[u8]); 2] = [(b"Draw", b"draw"), (b"Warp", b"warp")];

/// The things a def can BE besides a draw or a warp: `sun = { Light { … } }`.
/// Written as the block word a def holds, read by the machinery as the
/// keyword it used to be declared with.
const KINDS: [(&[u8], &[u8]); 6] = [
    (b"Light", b"light"),
    (b"Surface", b"surface"),
    (b"Text", b"text"),
    (b"Layer", b"layer"),
    (b"Canvas", b"canvas"),
    (b"Camera", b"camera"),
];

/// The one block a piece may hold with no name: `Layer { … }` at the start
/// of a line is what is behind when no named layer is up.
const UNNAMED: (&[u8], &[u8]) = (b"Layer", b"layer");


/// End of a `--` or `//` comment starting at `i`, or `None` if none starts.
fn comment_end(bytes: &[u8], i: usize) -> Option<usize> {
    let two = |a: u8, b: u8| bytes[i] == a && i + 1 < bytes.len() && bytes[i + 1] == b;
    if two(b'-', b'-') || two(b'/', b'/') {
        let mut j = i;
        while j < bytes.len() && bytes[j] != b'\n' {
            j += 1;
        }
        return Some(j);
    }
    None
}

/// The third block operation. `Brush { … }` is a draw whose whole body is
/// about the note, and the machinery reads it as a draw block with
/// [`ABOUT_NOTE_MARK`] at the head of its body.
const BRUSH: &[u8] = b"Brush";

/// If `Brush {` starts at `i`, the offset of its `{`.
fn brush_opens_at(bytes: &[u8], i: usize) -> Option<usize> {
    if !matches_keyword(bytes, i, BRUSH) {
        return None;
    }
    let open = skip_ws(bytes, i + BRUSH.len());
    (open < bytes.len() && bytes[open] == b'{').then_some(open)
}

/// `Brush   {` → `draw{@  `, in the same bytes: the word is one byte longer
/// than `draw`, so the brace moves up against the word and the mark takes
/// the byte the brace left. Whatever stood between the word and its brace
/// (spaces, a newline) follows the mark, so no line moves and the body is
/// where it was.
fn lower_brush_head(out: &mut [u8], at: usize, open: usize) {
    let word_end = at + BRUSH.len();
    out.copy_within(word_end..open, word_end + 1);
    out[at..at + 4].copy_from_slice(b"draw");
    out[at + 4] = b'{';
    out[at + 5] = ABOUT_NOTE_MARK as u8;
}

/// The surface, read into the spelling the rest of the front end takes.
/// Length-preserving and idempotent: text already lowered passes unchanged.
pub fn lower(source: &str) -> String {
    // `Raw { … }` → the tick-delimited literal the warp grammar lexes.
    let source = crate::warp::preprocess::rawify_raw_blocks(source);
    let mut out = source.into_bytes();

    // 1. The operations, wherever they stand: `Draw {` → `draw {`. A warp's
    //    blend mode (`Warp over {`) is left for step 2, which is the only
    //    place it can appear.
    let mut i = 0;
    while i < out.len() {
        if let Some(e) = comment_end(&out, i) {
            i = e;
            continue;
        }
        if let Some(open) = brush_opens_at(&out, i) {
            lower_brush_head(&mut out, i, open);
            i += 4;
            continue;
        }
        let mut hit = false;
        for (cap, low) in OPS {
            if matches_keyword(&out, i, cap) {
                let j = skip_ws(&out, i + cap.len());
                if j < out.len() && out[j] == b'{' {
                    out[i..i + low.len()].copy_from_slice(low);
                    hit = true;
                }
                break;
            }
        }
        i += if hit { 4 } else { 1 };
    }

    // 2. A def that is one block: `name = { draw { … } }` → `draw name={ … }`.
    let mut depth = 0i32;
    let mut i = 0;
    while i < out.len() {
        if let Some(e) = comment_end(&out, i) {
            i = e;
            continue;
        }
        let line_start = i == 0 || out[i - 1] == b'\n';
        if depth == 0 && line_start && is_ident_start(out[i]) {
            if let Some(next) = lower_block_def(&mut out, i) {
                i = next;
                continue;
            }
            if matches_keyword(&out, i, UNNAMED.0) && out.get(skip_ws(&out, i + UNNAMED.0.len())) == Some(&b'{') {
                out[i..i + UNNAMED.1.len()].copy_from_slice(UNNAMED.1);
            }
        }
        match out[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    String::from_utf8(out).expect("lowering writes ASCII over ASCII")
}

/// If a def `NAME[(params)] = { kw [mode] { BODY } }` starts at `at`, rewrite
/// it in place as `kw NAME[(params)] [mode]={ BODY }` and return the offset
/// just past it.
fn lower_block_def(out: &mut [u8], at: usize) -> Option<usize> {
    // NAME, then an optional parameter list
    let mut e = at;
    while e < out.len() && is_ident_byte(out[e]) {
        e += 1;
    }
    if e < out.len() && out[e] == b'(' {
        while e < out.len() && out[e] != b')' && out[e] != b'\n' {
            e += 1;
        }
        if e >= out.len() || out[e] != b')' {
            return None;
        }
        e += 1;
    }
    let name_end = e;
    let eq = skip_ws_inline(out, name_end);
    if eq >= out.len() || out[eq] != b'=' {
        return None;
    }
    let outer_open = skip_ws(out, eq + 1);
    if outer_open >= out.len() || out[outer_open] != b'{' {
        return None;
    }
    let kw_at = skip_ws(out, outer_open + 1);
    let op = OPS
        .into_iter()
        .find(|(cap, low)| matches_keyword(out, kw_at, low) || matches_keyword(out, kw_at, cap));
    let kind = KINDS.into_iter().find(|(cap, _)| matches_keyword(out, kw_at, cap));
    let (cap, low) = op.or(kind)?;
    // an optional blend mode between the word and its brace
    let mut p = skip_ws(out, kw_at + cap.len());
    let mode = if op.is_some() && p < out.len() && is_ident_start(out[p]) {
        let s = p;
        while p < out.len() && is_ident_byte(out[p]) {
            p += 1;
        }
        let m = out[s..p].to_vec();
        p = skip_ws(out, p);
        Some(m)
    } else {
        None
    };
    let inner_open = p;
    if inner_open >= out.len() || out[inner_open] != b'{' {
        return None;
    }
    let inner_close = find_matching_brace(out, inner_open)?;
    let outer_close = skip_ws(out, inner_close + 1);
    // the block must be the WHOLE def: `x = { Draw { … } | Fm 2 }` is a voice
    if outer_close >= out.len() || out[outer_close] != b'}' {
        return None;
    }

    // The header, written from the name's own place: `kw NAME [mode]={`.
    let mut header: Vec<u8> = Vec::new();
    header.extend_from_slice(low);
    header.push(b' ');
    header.extend_from_slice(&out[at..name_end]);
    if let Some(m) = &mode {
        header.push(b' ');
        header.extend_from_slice(m);
    }
    header.extend_from_slice(b"={");
    let region = at..inner_open + 1;
    if header.len() > region.len() {
        return None; // cannot happen: the surface form is never shorter
    }
    // Lines must not move: put back as many newlines as the region held, at
    // its end, so the body starts on the line it started on.
    let newlines = out[region.clone()].iter().filter(|b| **b == b'\n').count();
    let pad = region.len() - header.len();
    if newlines > pad {
        return None; // cannot happen either: every newline was whitespace
    }
    let mut text = header;
    text.extend(std::iter::repeat(b' ').take(pad - newlines));
    text.extend(std::iter::repeat(b'\n').take(newlines));
    out[region].copy_from_slice(&text);
    out[outer_close] = b' ';
    Some(outer_close + 1)
}

/// Past spaces and tabs, staying on the line.
fn skip_ws_inline(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
}

/// Refuse the spellings the surface replaced, in text a person wrote.
/// `Err` is a message naming the line, the column and what to write.
pub fn check(source: &str) -> Result<(), String> {
    let bytes = source.as_bytes();
    let at = |i: usize| {
        let line = bytes[..i].iter().filter(|b| **b == b'\n').count() + 1;
        let col = i - bytes[..i].iter().rposition(|b| *b == b'\n').map_or(0, |p| p + 1) + 1;
        format!("\n  → line {line}, column {col}")
    };
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(e) = comment_end(bytes, i) {
            i = e;
            continue;
        }
        for (cap, low) in OPS {
            if !matches_keyword(bytes, i, low) {
                continue;
            }
            let (cap, low) = (String::from_utf8_lossy(cap), String::from_utf8_lossy(low));
            let j = skip_ws(bytes, i + 4);
            // the lowercase operation
            if j < bytes.len() && bytes[j] == b'{' {
                return Err(format!(
                    "`{low} {{ … }}` is written `{cap} {{ … }}` — operations are capitalised{}",
                    at(i)
                ));
            }
            // the keyword declaration, `draw NAME … = {`, at the top level
            let line_start = i == 0 || bytes[i - 1] == b'\n';
            if depth == 0 && line_start && j < bytes.len() && is_ident_start(bytes[j]) {
                let line_end = bytes[i..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |p| i + p);
                if bytes[i..line_end].contains(&b'=') {
                    let mut e = j;
                    while e < bytes.len() && is_ident_byte(bytes[e]) {
                        e += 1;
                    }
                    let name = String::from_utf8_lossy(&bytes[j..e]);
                    return Err(format!(
                        "`{low} {name} = {{ … }}` is written `{name} = {{ {cap} {{ … }} }}` — \
                         a named {low} is a def holding the `{cap}` operation{}",
                        at(i)
                    ));
                }
            }
        }
        for (cap, low) in KINDS {
            let line_start = i == 0 || bytes[i - 1] == b'\n';
            if depth != 0 || !line_start || !matches_keyword(bytes, i, low) {
                continue;
            }
            let j = skip_ws_inline(bytes, i + low.len());
            if j >= bytes.len() || !is_ident_start(bytes[j]) {
                continue;
            }
            let mut e = j;
            while e < bytes.len() && is_ident_byte(bytes[e]) {
                e += 1;
            }
            let eq = skip_ws_inline(bytes, e);
            if eq < bytes.len() && bytes[eq] == b'=' && bytes.get(skip_ws(bytes, eq + 1)) == Some(&b'{') {
                let (cap, low) = (String::from_utf8_lossy(cap), String::from_utf8_lossy(low));
                let name = String::from_utf8_lossy(&bytes[j..e]);
                return Err(format!(
                    "`{low} {name} = {{ … }}` is written `{name} = {{ {cap} {{ … }} }}` — \
                     a name is a def, and `{cap}` says what it holds{}",
                    at(i)
                ));
            }
        }
        if depth == 0
            && (i == 0 || bytes[i - 1] == b'\n')
            && matches_keyword(bytes, i, UNNAMED.1)
            && bytes.get(skip_ws(bytes, i + UNNAMED.1.len())) == Some(&b'{')
        {
            return Err(format!("`layer {{ … }}` is written `Layer {{ … }}` — operations are capitalised{}", at(i)));
        }
        if depth == 0 && (i == 0 || bytes[i - 1] == b'\n') && matches_keyword(bytes, i, b"color") {
            let j = skip_ws_inline(bytes, i + 5);
            let mut e = j;
            while e < bytes.len() && is_ident_byte(bytes[e]) {
                e += 1;
            }
            let eq = skip_ws_inline(bytes, e);
            if e > j && eq < bytes.len() && bytes[eq] == b'=' {
                let name = String::from_utf8_lossy(&bytes[j..e]);
                return Err(format!(
                    "`color {name} = …` is written `{name} = {{ Color [ … ] }}`, and a palette made \
                     from another `{name} = {{ other | Reverse }}` — a name is a def{}",
                    at(i)
                ));
            }
        }
        if matches_keyword(bytes, i, b"Raw") {
            let j = skip_ws(bytes, i + 3);
            if j < bytes.len() && bytes[j] == b'`' {
                return Err(format!("`Raw` takes braces, as every block does: `Raw {{ … }}`{}", at(j)));
            }
        }
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same_shape(a: &str, b: &str) {
        assert_eq!(a.len(), b.len(), "length moved");
        let nl = |s: &str| s.bytes().enumerate().filter(|(_, c)| *c == b'\n').count();
        assert_eq!(nl(a), nl(b), "line count moved");
    }

    #[test]
    fn a_def_that_is_one_draw_is_a_draw() {
        let src = "ring = { Draw { Sm 2 | Xa 1 } }\n";
        let out = lower(src);
        same_shape(src, &out);
        assert!(out.starts_with("draw ring={"), "{out}");
        assert_eq!(&out[src.find("Sm 2").unwrap()..][..4], "Sm 2", "the body kept its place");
        assert_eq!(out.matches('}').count(), 1, "{out}");
    }

    #[test]
    fn a_body_on_its_own_lines_keeps_its_lines() {
        let src = "rainbow = {\n    Draw {\n        Overlay [a, b]\n    }\n}\nnext = { Fm 1 }\n";
        let out = lower(src);
        same_shape(src, &out);
        let line_of = |s: &str, pat: &str| s[..s.find(pat).unwrap()].matches('\n').count();
        assert_eq!(line_of(src, "Overlay"), line_of(&out, "Overlay"));
        assert_eq!(src.find("Overlay"), out.find("Overlay"));
        assert!(out.contains("draw rainbow={"), "{out}");
        assert!(out.contains("next = { Fm 1 }"));
    }

    #[test]
    fn words_with_arguments_and_warps_with_a_mode() {
        let out = lower("slew(target, rate) = { Draw { Bm target } }\n");
        assert!(out.starts_with("draw slew(target, rate)={"), "{out}");
        let src = "veil = { Warp over { Scene | Blur 0.4 } }\n";
        let out = lower(src);
        same_shape(src, &out);
        assert!(out.starts_with("warp veil over={"), "{out}");
    }

    #[test]
    fn an_operation_in_a_pipe_is_only_recased() {
        let src = "voice = { Fm 1 | Draw { Sm 2 } | Warp { Prev } }\nlead = { Draw { Xa 1 } | Fm 2 }\n";
        let out = lower(src);
        assert_eq!(out, "voice = { Fm 1 | draw { Sm 2 } | warp { Prev } }\nlead = { draw { Xa 1 } | Fm 2 }\n");
    }

    #[test]
    fn a_brush_is_a_draw_block_with_a_mark_at_the_head_of_its_body() {
        let src = "voice = { Fm 1 | Brush { Xm 1/2 } | Brush{Sm 2} | Draw { Xa 1 } }\n";
        let out = lower(src);
        same_shape(src, &out);
        assert_eq!(out, "voice = { Fm 1 | draw{@  Xm 1/2 } | draw{@Sm 2} | draw { Xa 1 } }\n");
        assert_eq!(src.find("Xm 1/2"), out.find("Xm 1/2"), "the body kept its place");
        assert_eq!(lower(&out), out);
    }

    #[test]
    fn a_def_that_is_one_brush_is_a_draw_def_with_the_mark() {
        let src = "ring(n, r) = { Brush { Overlay n [Xa r | Rz 0..<1] } }\n";
        let out = lower(src);
        same_shape(src, &out);
        assert!(out.starts_with("draw ring(n, r)={"), "{out}");
        let body = &out[out.find('{').unwrap() + 1..out.rfind('}').unwrap()];
        assert_eq!(body.trim().strip_prefix(ABOUT_NOTE_MARK).map(str::trim), Some("Overlay n [Xa r | Rz 0..<1]"));
        assert_eq!(src.find("Overlay"), out.find("Overlay"));
        assert_eq!(lower(&out), out);

        let on_its_own_lines = "halo = {\n    Brush\n    {\n        Sm 2\n    }\n}\nnext = { Fm 1 }\n";
        let out = lower(on_its_own_lines);
        same_shape(on_its_own_lines, &out);
        let line_of = |s: &str, pat: &str| s[..s.find(pat).unwrap()].matches('\n').count();
        assert_eq!(line_of(on_its_own_lines, "Sm 2"), line_of(&out, "Sm 2"));
        assert_eq!(on_its_own_lines.find("Sm 2"), out.find("Sm 2"));
        assert!(out.contains("draw halo={") && out.contains('@'), "{out}");
    }

    #[test]
    fn the_word_brush_is_only_read_before_a_brace_and_never_in_a_comment() {
        let src = "-- Brush { not this }\nBrushes = { Fm 1 }\nv = { Fm 1 | Brush }\n";
        assert_eq!(lower(src), src);
        assert!(check("halo = { Brush { Sm 2 } }\nv = { Fm 1 | Brush { Xa 1 } | halo }\n").is_ok());
    }

    #[test]
    fn raw_takes_braces_and_lowering_twice_is_lowering_once() {
        let src = "air = { Warp { Prev | Raw { color = color * 0.5; } } }\n";
        let once = lower(src);
        same_shape(src, &once);
        assert!(once.contains("Raw ` color = color * 0.5; `"), "{once}");
        assert_eq!(lower(&once), once);
    }

    #[test]
    fn the_old_spellings_are_refused_and_comments_are_not_read() {
        assert!(check("ring = { Draw { Sm 2 } }\nv = { Fm 1 | Draw { Xa 1 } | ring }\n").is_ok());
        assert!(check("-- was: draw ring = { Sm 2 }, and | draw { Xa 1 }\nv = { Fm 1 }\n").is_ok());
        let e = check("draw ring = { Sm 2 }\n").unwrap_err();
        assert!(e.contains("line 1") && e.contains("ring = { Draw {"), "{e}");
        let e = check("v = {\n  Fm 1 | draw { Xa 1 }\n}\n").unwrap_err();
        assert!(e.contains("line 2") && e.contains("`Draw { … }`"), "{e}");
        let e = check("a = { Warp { Prev | Raw `x` } }\n").unwrap_err();
        assert!(e.contains("Raw {"), "{e}");
        assert!(check("warp air = { Prev }\n").is_err());
    }

    #[test]
    fn a_def_that_is_one_light_surface_or_text_is_that_thing() {
        for (src, head) in [
            ("sun = { Light { from: (1, 2, 3), color: #fff4e2 } }\n", "light sun={"),
            ("drape = {\n    Surface {\n        Plane(12, 8, 96) | Smooth\n    }\n}\n", "surface drape={"),
            ("title = { Text {\"HELLO\"} }\n", "text title={"),
        ] {
            let out = lower(src);
            same_shape(src, &out);
            assert!(out.contains(head), "{out}");
            assert_eq!(out.matches('}').count(), src.matches('}').count() - 1, "{out}");
            assert_eq!(lower(&out), out);
            assert!(check(src).is_ok());
        }
    }

    #[test]
    fn the_keyword_in_front_of_a_name_is_refused() {
        let said = check("light sun = { from: (1, 2, 3) }\n").unwrap_err();
        assert!(said.contains("sun = { Light { … } }"), "{said}");
        assert!(check("surface drape = { Plane(1, 1, 2) }\n").is_err());
        assert!(check("text title = {\"A\"}\n").is_err());
        assert!(check("light = { Fm 1 }\nvoice = { light | Fm 2 }\n").is_ok(), "a def may be called light");
        assert!(check("layer pulse = { Raw { color = vec4<f32>(0.0); } }\n").is_err());
        assert!(check("layer {\n    Blur 1\n}\n").is_err());
        assert!(check("canvas linen = { ground: #ffffff }\n").is_err());
        assert!(check("color zorn = [#000000]\n").is_err());
        let src = "Layer {\n    Blur 1\n}\npulse = { Layer { Blur 2 } }\n";
        let out = lower(src);
        same_shape(src, &out);
        assert!(out.starts_with("layer {") && out.contains("layer pulse={"), "{out}");
        assert!(check(src).is_ok());
    }
}
