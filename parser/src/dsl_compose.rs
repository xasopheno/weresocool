//! Draw composition — naming a piece of a pipeline and reusing it.
//!
//! A source→source transform run after `dsl_params` and `dsl_let`. Inside a
//! `draw` body, a bare reference to another `draw` def splices that def's
//! text in, exactly as a concatenative language does: a definition IS a
//! sequence of operations, and its name stands for that sequence.
//!
//! ```text
//! draw thicken = { Overlay 3 [Xa 0.02] }     -- a fragment of ops
//! draw shaft   = { Overlay 12 [Ya 0..0.3] }
//! draw tower   = { shaft | thicken }           -- composition
//! ```
//!
//! becomes `draw tower = { Overlay 12 [Ya 0..0.3] | Overlay 3 [Xa 0.02] }`.
//!
//! Every draw is a function from a figure to a figure, so any def can follow
//! any other — splicing text does the right thing.
//!
//! SCOPE — this is the important rule. References are expanded ONLY inside
//! `draw` bodies. A voice routing itself at a draw (`melody | tower`) is a
//! ROUTING reference, not composition, and must survive untouched; so must a
//! bare name inside a `warp` body, where it already means `Scene(name)` (the
//! image face). Composition is a draw-side idea only.

use std::collections::HashMap;

use crate::dsl_extract::{find_matching_brace, is_ident_byte, is_ident_start, matches_keyword, skip_ws};

/// Bounds fan-out so a cycle reports instead of hanging.
const MAX_PASSES: usize = 64;

/// Splice every draw-to-draw reference. No-op when a source has fewer than
/// two draw defs (nothing can refer to anything).
pub fn expand(source: &str) -> Result<String, String> {
    let mut src = source.to_string();
    for _ in 0..MAX_PASSES {
        let defs = collect_draw_defs(&src);
        if defs.is_empty() {
            return Ok(src);
        }
        match expand_once(&src, &defs)? {
            Some(next) => src = next,
            None => return Ok(carry_colors_to_uses(&src)),
        }
    }
    Err("draw composition exceeded depth — a def referring to itself?".into())
}

/// Start of a draw block at `i`: `draw NAME = {` or an inline `draw {`.
/// Returns (name if it is a def, offset of `{`, offset of the matching `}`).
fn draw_block_at(source: &str, i: usize) -> Option<(Option<&str>, usize, usize)> {
    let bytes = source.as_bytes();
    let at_boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
    if !(at_boundary && matches_keyword(bytes, i, b"draw")) {
        return None;
    }
    let j = skip_ws(bytes, i + 4);
    if j < bytes.len() && bytes[j] == b'{' {
        return find_matching_brace(bytes, j).map(|c| (None, j, c));
    }
    if j >= bytes.len() || !is_ident_start(bytes[j]) {
        return None;
    }
    let mut k = j + 1;
    while k < bytes.len() && is_ident_byte(bytes[k]) {
        k += 1;
    }
    let eq = skip_ws(bytes, k);
    if eq >= bytes.len() || bytes[eq] != b'=' {
        return None;
    }
    let brace = find_byte_from(bytes, eq + 1, b'{')?;
    if !source[eq + 1..brace].trim().is_empty() {
        return None;
    }
    find_matching_brace(bytes, brace).map(|c| (Some(&source[j..k]), brace, c))
}

/// A `Color [ … ]` at the top of a NAMED draw is the palette of whatever
/// voice wears that draw. A palette is a thing of the voice, so it is carried
/// to each place the draw is used: `| ring` becomes `| Color [ … ] | ring`,
/// and the def keeps only its shape. (In an inline `Draw { … }` the block
/// scanner does the same job where the block stands.)
fn carry_colors_to_uses(source: &str) -> String {
    let bytes = source.as_bytes();
    // 1. take the colour out of each named draw that has one
    let mut src: Vec<u8> = bytes.to_vec();
    let mut colours: HashMap<String, String> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        match draw_block_at(source, i) {
            Some((Some(name), open, close)) => {
                let (inner, lifted) = crate::dsl_extract::lift_colors(&source[open + 1..close], b"draw");
                if !lifted.is_empty() {
                    src[open + 1..close].copy_from_slice(inner.as_bytes());
                    colours.insert(name.to_string(), lifted.join(" | "));
                }
                i = close + 1;
            }
            Some((None, _, close)) => i = close + 1,
            None => i += 1,
        }
    }
    if colours.is_empty() {
        return source.to_string();
    }
    let source = String::from_utf8(src).unwrap_or_else(|_| source.to_string());
    let bytes = source.as_bytes();

    // 2. write it before each use on a voice (never inside a draw block)
    let mut out = String::with_capacity(source.len() + 64);
    let mut copied = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        if let Some((_, _, close)) = draw_block_at(&source, i) {
            i = close + 1;
            continue;
        }
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + 1;
            while k < bytes.len() && is_ident_byte(bytes[k]) { k += 1; }
            if let Some(colour) = colours.get(&source[i..k]) {
                let piped = bytes[..i].iter().rposition(|b| !b.is_ascii_whitespace()).map_or(false, |p| bytes[p] == b'|');
                let next = skip_ws(bytes, k);
                let plain = next >= bytes.len() || !matches!(bytes[next], b'(' | b'=' | b':');
                if piped && plain {
                    out.push_str(&source[copied..i]);
                    out.push_str(colour);
                    out.push_str(" | ");
                    copied = i;
                }
            }
            i = k;
        } else {
            i += 1;
        }
    }
    out.push_str(&source[copied..]);
    out
}

/// name → (body text, span of the whole `draw name = { … }`).
fn collect_draw_defs(source: &str) -> HashMap<String, String> {
    let bytes = source.as_bytes();
    let mut defs = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let at_boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
        if !(at_boundary && matches_keyword(bytes, i, b"draw")) {
            i += 1;
            continue;
        }
        let j = skip_ws(bytes, i + 4);
        if j >= bytes.len() || !is_ident_start(bytes[j]) {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < bytes.len() && is_ident_byte(bytes[k]) {
            k += 1;
        }
        let eq = skip_ws(bytes, k);
        if eq >= bytes.len() || bytes[eq] != b'=' {
            i += 1;
            continue;
        }
        let Some(brace) = find_byte_from(bytes, eq + 1, b'{') else { i += 1; continue };
        if !source[eq + 1..brace].trim().is_empty() {
            i += 1;
            continue;
        }
        let Some(close) = find_matching_brace(bytes, brace) else { i += 1; continue };
        defs.insert(source[j..k].to_string(), text_a_name_stands_for(&source[brace + 1..close]));
        i = close + 1;
    }
    defs
}

/// The ops a def's name is replaced by where another draw body uses it. A
/// def written with `Brush { … }` leaves its mark behind: spliced, its words
/// are inside the block that named it and are read by that block's rule.
fn text_a_name_stands_for(body: &str) -> String {
    crate::draw::ast::without_about_note_mark(body).0.trim().to_string()
}

/// One substitution pass over every draw body. `None` when nothing changed.
fn expand_once(source: &str, defs: &HashMap<String, String>) -> Result<Option<String>, String> {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut copied = 0usize;
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let at_boundary = i == 0 || !is_ident_byte(bytes[i - 1]);
        if !(at_boundary && matches_keyword(bytes, i, b"draw")) {
            i += 1;
            continue;
        }
        let j = skip_ws(bytes, i + 4);
        // An inline block — `| draw { … }` on a voice — is a draw body too:
        // a shape's name means the same thing in it as in a named draw.
        if j < bytes.len() && bytes[j] == b'{' {
            let Some(close) = find_matching_brace(bytes, j) else { i += 1; continue };
            if let Some(spliced) = splice(&source[j + 1..close], defs, "")? {
                out.push_str(&source[copied..j + 1]);
                out.push_str(&spliced);
                copied = close;
                changed = true;
            }
            i = close + 1;
            continue;
        }
        if j >= bytes.len() || !is_ident_start(bytes[j]) {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < bytes.len() && is_ident_byte(bytes[k]) {
            k += 1;
        }
        let self_name = &source[j..k];
        let eq = skip_ws(bytes, k);
        if eq >= bytes.len() || bytes[eq] != b'=' {
            i += 1;
            continue;
        }
        let Some(brace) = find_byte_from(bytes, eq + 1, b'{') else { i += 1; continue };
        let Some(close) = find_matching_brace(bytes, brace) else { i += 1; continue };

        let body = &source[brace + 1..close];
        let spliced = splice(body, defs, self_name)?;
        if let Some(spliced) = spliced {
            out.push_str(&source[copied..brace + 1]);
            out.push_str(&spliced);
            copied = close;
            changed = true;
        }
        i = close + 1;
    }

    if !changed {
        return Ok(None);
    }
    out.push_str(&source[copied..]);
    Ok(Some(out))
}

/// Replace bare draw names in one body with those defs' text. `None` when the
/// body holds no references.
fn splice(body: &str, defs: &HashMap<String, String>, self_name: &str) -> Result<Option<String>, String> {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;
    let mut i = 0usize;
    let mut hit = false;

    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Raw is WGSL — a name in there is not a draw reference.
        if matches_keyword(bytes, i, b"Raw") {
            let after = skip_ws(bytes, i + 3);
            if after < bytes.len() && bytes[after] == b'{' {
                if let Some(c) = find_matching_brace(bytes, after) {
                    i = c + 1;
                    continue;
                }
            }
        }
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + 1;
            while k < bytes.len() && is_ident_byte(bytes[k]) {
                k += 1;
            }
            let name = &body[i..k];
            let is_key = k < bytes.len() && bytes[k] == b':';
            let is_field = i > 0 && bytes[i - 1] == b'.' && !(i > 1 && bytes[i - 2] == b'.');
            // `name(` is a call, not a bare reference (params already ran).
            let is_call = {
                let p = skip_ws(bytes, k);
                p < bytes.len() && bytes[p] == b'('
            };
            if !is_key && !is_field && !is_call {
                if name == self_name && defs.contains_key(name) {
                    return Err(format!("draw `{name}` refers to itself"));
                }
                if let Some(text) = defs.get(name) {
                    out.push_str(&body[last..i]);
                    out.push_str(text);
                    last = k;
                    hit = true;
                }
            }
            i = k;
        } else {
            i += 1;
        }
    }

    if !hit {
        return Ok(None);
    }
    out.push_str(&body[last..]);
    Ok(Some(out))
}

fn find_byte_from(bytes: &[u8], from: usize, b: u8) -> Option<usize> {
    (from..bytes.len()).find(|&i| bytes[i] == b)
}

fn is_line_comment(bytes: &[u8], i: usize) -> bool {
    i + 1 < bytes.len()
        && ((bytes[i] == b'/' && bytes[i + 1] == b'/') || (bytes[i] == b'-' && bytes[i + 1] == b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_name_works_in_an_inline_draw() {
        let src = "draw ring = { Overlay 24 [Xa 0.2 | Rz 0..23/24] }\nmain = { Fm 1 | draw { Xa 1 | ring } }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("| draw { Xa 1 | Overlay 24 [Xa 0.2 | Rz 0..23/24] }"), "{out}");
    }

    #[test]
    fn a_named_draws_colour_goes_to_each_voice_that_wears_it() {
        let src = "draw ring = { Color [red, blue] | Overlay 24 [Xa 0.2] }\na = { Fm 1 | ring }\nb = { Fm 2 | Gm 1/2 | ring }\n";
        let out = expand(src).unwrap();
        assert!(!out.lines().next().unwrap().contains("Color"), "{out}");
        assert!(out.contains("a = { Fm 1 | Color [red, blue] | ring }"), "{out}");
        assert!(out.contains("b = { Fm 2 | Gm 1/2 | Color [red, blue] | ring }"), "{out}");
        assert_eq!(out.lines().count(), src.lines().count());
    }

    #[test]
    fn head_position_composes() {
        let src = "draw shaft = { Overlay 12 [Ya 0..0.3] }\ndraw tower = { shaft | Overlay 3 [Xa 0.02] }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("draw tower = { Overlay 12 [Ya 0..0.3] | Overlay 3"), "{out}");
    }

    #[test]
    fn stage_position_composes() {
        let src = "draw thicken = { Overlay 3 [Xa 0.02] }\ndraw tower = { Ya 0.1 | thicken }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("draw tower = { Ya 0.1 | Overlay 3 [Xa 0.02] }"), "{out}");
    }

    #[test]
    fn chains_transitively() {
        let src = "draw a = { Xa 0.1 }\ndraw b = { a | Ya 0.01 }\ndraw c = { b | Xm -1 }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("draw c = { Xa 0.1 | Ya 0.01 | Xm -1 }"), "{out}");
    }

    #[test]
    fn routing_references_are_untouched() {
        // `| tower` in an AUDIO def is routing, not composition.
        let src = "draw tower = { AsIs }\nmain = {\n    Seq [Fm 1]\n    | tower\n}\n";
        let out = expand(src).unwrap();
        assert!(out.contains("| tower\n"), "routing must survive: {out}");
    }

    #[test]
    fn warp_bodies_are_untouched() {
        // a bare name in a warp already means Scene(name)
        let src = "draw veil = { AsIs }\nwarp w = { Scene | Multiply(veil) }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("Multiply(veil)"), "{out}");
    }

    #[test]
    fn self_reference_errors() {
        let src = "draw a = { AsIs }\ndraw loop = { loop | Ya 0.01 }\n";
        assert!(expand(src).is_err());
    }

    #[test]
    fn single_def_is_noop() {
        let src = "draw a = { Ya 0.01 }\n";
        assert_eq!(expand(src).unwrap(), src);
    }
}
