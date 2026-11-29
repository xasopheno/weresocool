//! "Save to source": the knobs' values written into the piece at the bytes
//! they came from, and nothing else touched.

use super::CtlError;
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
    let mut out = source.to_string();
    for (start, end, text) in what_to_write(source, surface, values)? {
        out.replace_range(start..end, &text);
    }
    Ok(out)
}

/// What [`write_back`] writes, number by number: where each is in
/// `source` and what goes there, last first.
pub fn what_to_write(source: &str, surface: &Surface, values: &[f64]) -> Result<Vec<(usize, usize, String)>, CtlError> {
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
        let head = &source[..start.min(source.len())];
        let tail = source.get(end..).unwrap_or("");
        let before = if head.ends_with("..") { None } else { head.chars().next_back() };
        let after = if tail.starts_with("..") { None } else { tail.chars().next() };
        if source.get(start..end) != Some(text.as_str()) || in_number(before) || in_number(after) {
            return Err(CtlError::new(start, format!("`{}`: the source changed under this knob (expected `{text}` at byte {start} of `{def}`); reload before saving", c.id)));
        }
        edits.push((start, end, c.written(v)));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(edits)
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
