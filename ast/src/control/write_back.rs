//! "Save to source": the knobs' values written into the piece at the bytes
//! they came from, and nothing else touched.

use super::{rational_text, CtlError};
use weresocool_shared::Surface;

/// Where `name =` begins in `source`, at the start of a line (after
/// indentation) — an op def or a value def. None if it is not there once.
pub fn find_def(source: &str, name: &str) -> Option<usize> {
    let mut found = None;
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(rest) = trimmed.strip_prefix(name) {
            let rest = rest.trim_start();
            if rest.strip_prefix('=').is_some_and(|r| !r.starts_with('=')) {
                if found.is_some() {
                    return None;
                }
                found = Some(at + indent);
            }
        }
        at += line.len();
    }
    found
}

/// `source` (the FILE, not the text the grammar saw) with every control
/// whose current value differs from its init rewritten in place. `values`
/// is indexed by slot. Each literal is found by its def's header plus its
/// offset within the def, and must still read what it did when the surface
/// was built — otherwise the file moved under the knob, and this refuses
/// rather than write a number somewhere else.
pub fn write_back(source: &str, surface: &Surface, values: &[f64]) -> Result<String, CtlError> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for c in &surface.controls {
        if c.file.is_some() {
            continue;
        }
        let (Some(text), Some(off)) = (&c.text, c.def_offset) else { continue };
        let Some(&v) = values.get(c.slot as usize) else { continue };
        if v == c.init {
            continue;
        }
        let def = c.path.def.as_str();
        // A header knob (`rand_seed: ^19`) is anchored at the file's opening brace.
        let def_start = if def.is_empty() { source.find('{') } else { find_def(source, def) };
        let Some(def_start) = def_start else {
            return Err(CtlError::new(0, format!("`{}`: cannot find `{def} = {{` once in the file; not saving", c.id)));
        };
        let start = def_start + off;
        let end = start + text.len();
        // The bytes must read the literal, and the literal must be whole:
        // `2` at the front of `22` is not the `2` the knob was wired to.
        let in_number = |ch: Option<char>| ch.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '/' || ch == '.');
        let before = source[..start.min(source.len())].chars().next_back();
        let after = source.get(end..).and_then(|s| s.chars().next());
        if source.get(start..end) != Some(text.as_str()) || in_number(before) || in_number(after) {
            return Err(CtlError::new(start, format!("`{}`: the source changed under this knob (expected `{text}` at byte {start} of `{def}`); reload before saving", c.id)));
        }
        edits.push((start, end, rational_text(v, c.step)));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = source.to_string();
    for (start, end, text) in edits {
        out.replace_range(start..end, &text);
    }
    Ok(out)
}

/// Where a drum's motions live, as a piece imports them.
pub const MOTION_LIB: &str = "lib/drums/motion.socool";

pub use weresocool_shared::MOTIONS;

/// `source` with the drum argument this knob sits in rewritten to move on
/// `motion` (one of [`MOTIONS`]) by `amount`, or to hold still at the knob
/// for `None`: `tone: ^1/2 + (motion.flicker - 1/2) * 1/2`. The knob stays
/// the centre and keeps its number. The argument runs from the knob to the
/// next `,` or `}` outside brackets. The motion library is imported when
/// the piece does not already; a piece with a `movement` value (the styles'
/// master `motion` knob) has the new motion scaled by it too.
pub fn set_motion(source: &str, c: &weresocool_shared::Control, motion: Option<&str>, amount: f64) -> Result<String, CtlError> {
    if c.file.is_some() {
        return Err(CtlError::new(0, format!("`{}` is in an imported file; move it there", c.id)));
    }
    let (Some(text), Some(off)) = (&c.text, c.def_offset) else {
        return Err(CtlError::new(0, format!("`{}` has no place in the source to write", c.id)));
    };
    let def = c.path.def.as_str();
    let Some(def_start) = find_def(source, def) else {
        return Err(CtlError::new(0, format!("`{}`: cannot find `{def} = {{` once in the file", c.id)));
    };
    let start = def_start + off;
    let end = start + text.len();
    if source.get(start..end) != Some(text.as_str()) {
        return Err(CtlError::new(start, format!("`{}`: the source changed under this knob; reload first", c.id)));
    }
    let arg_start = if source[..start].ends_with('^') { start - 1 } else { start };
    let mut depth = 0i32;
    let mut arg_end = source.len();
    for (i, ch) in source[end..].char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' => depth -= 1,
            '}' if depth == 0 => {
                arg_end = end + i;
                break;
            }
            '}' => depth -= 1,
            ',' if depth == 0 => {
                arg_end = end + i;
                break;
            }
            _ => {}
        }
    }
    let arg_end = start.max(end + source[end..arg_end].trim_end().len());
    let centre = format!("^{}", source[start..end].trim());
    let scaled_by_movement = source.lines().any(|l| l.trim_start().starts_with("movement ="));
    let new = match motion {
        None => centre,
        Some(m) => {
            let mut e = format!("{centre} + (motion.{m} - 1/2)");
            if amount != 1.0 {
                e.push_str(&format!(" * {}", rational_text(amount, Some(1.0 / 20.0))));
            }
            if scaled_by_movement {
                e.push_str(" * movement");
            }
            e
        }
    };
    let mut out = source.to_string();
    out.replace_range(arg_start..arg_end, &new);
    let imported = out.lines().any(|l| l.trim_start().starts_with("import") && l.contains("motion.socool"));
    if motion.is_some() && !imported {
        out.insert_str(0, &format!("import {MOTION_LIB}\n\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_def_is_found_at_its_header_and_not_inside_a_visual_block() {
        let src = "{ f: 1 }\n\ndraw pad = { x }\n  pad = { Saw | Gm 2 }\nspeed = ^2\nmain = { pad }\n";
        assert_eq!(find_def(src, "pad"), Some(src.find("  pad").unwrap() + 2));
        assert_eq!(find_def(src, "main"), Some(src.find("main").unwrap()));
        assert_eq!(find_def(src, "speed"), Some(src.find("speed").unwrap()));
        assert_eq!(find_def(src, "nope"), None);
    }
}
