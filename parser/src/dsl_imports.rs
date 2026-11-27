//! `use "path"` file imports — inline another `.socool`'s defs before
//! processing. A source→source resolution run in the **file-based** entry
//! points (where the composition's directory is known), before param expansion.
//!
//! Diamond/cycle safe via a visited set (a re-import is skipped, not an error).
//! Imported content is **prepended** so its defs are available to the importer.
//! v1: relative paths (resolved against the importing file's dir), `.socool`
//! extension inferred, top-level `use` lines only. The pure-source path (browser
//! live-edit) doesn't resolve imports — a `use` there passes through unchanged.
//!
//! A "std lib" is just a `.socool` of shared parameterized defs you `use`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Bounds import nesting so a pathological chain reports instead of hanging.
const MAX_DEPTH: usize = 64;

/// One line of the inlined text, and the line of a file it was read from.
#[derive(Debug, Clone)]
pub struct LineOrigin {
    /// The file the line came from; `None` is the piece itself.
    pub file: Option<PathBuf>,
    /// Where the line starts in the inlined text.
    pub out_start: usize,
    /// Its length there, without the newline.
    pub out_len: usize,
    /// Where the line starts in its file.
    pub src_start: usize,
    /// Bytes the inlined line has that its file does not: `(column in the
    /// inlined line where they begin, column where they end, how many of the
    /// file's bytes they stand for)`, left to right.
    pub put_in: Vec<(usize, usize, usize)>,
}

/// The inlined text, with the way back from any byte of it to a file.
#[derive(Debug, Clone, Default)]
pub struct Inlined {
    pub text: String,
    /// Empty when nothing was imported: the text is the piece, byte for byte.
    pub lines: Vec<LineOrigin>,
    /// Set by a host whose later stages moved the text: no byte is trusted.
    pub refuse: bool,
}

impl Inlined {
    /// The text of a piece that imports nothing.
    pub fn of_the_piece_alone(text: &str) -> Self {
        Inlined { text: text.to_string(), lines: Vec::new(), refuse: false }
    }

    /// The file a span of the inlined text was read from (`None`: the piece)
    /// and the same bytes there. `None` when the span is not a copy of any
    /// file's bytes: it crosses a line, or touches a name the import wrote.
    pub fn to_file(&self, span: (usize, usize)) -> Option<(Option<PathBuf>, (usize, usize))> {
        if self.refuse || span.0 > span.1 {
            return None;
        }
        if self.lines.is_empty() {
            return Some((None, span));
        }
        let at = self.lines.partition_point(|l| l.out_start <= span.0).checked_sub(1)?;
        let line = &self.lines[at];
        let (a, b) = (span.0 - line.out_start, span.1 - line.out_start);
        if b > line.out_len {
            return None;
        }
        let mut back = 0isize;
        for &(from, to, stood_for) in &line.put_in {
            if to <= a {
                back += (to - from) as isize - stood_for as isize;
            } else if from < b {
                return None;
            }
        }
        let a = (line.src_start + a) as isize - back;
        let b = (line.src_start + b) as isize - back;
        Some((line.file.clone(), (a as usize, b as usize)))
    }
}

/// A line as it is being built.
struct Built {
    text: String,
    file: Option<PathBuf>,
    src_start: usize,
    put_in: Vec<(usize, usize, usize)>,
}

/// Inline every `use "…"` import in `source`, resolving paths relative to
/// `base_dir`. No-op fast path when there are no imports.
pub fn resolve(source: &str, base_dir: &Path) -> Result<String, String> {
    resolve_mapped(source, base_dir).map(|inlined| inlined.text)
}

/// [`resolve`], keeping where every line came from.
///
/// `use "lib" as name` brings the library in under a name: what it defines
/// as `thing` is written `name.thing` by the importer, and two libraries may
/// both define `thing`. Past this stage the def is the one word `name_thing`
/// (two underscores are kept for names the front end makes up itself).
pub fn resolve_mapped(source: &str, base_dir: &Path) -> Result<Inlined, String> {
    if !source.lines().any(|l| parse_use(l).is_some()) {
        return Ok(Inlined::of_the_piece_alone(source));
    }
    let mut visited = HashSet::new();
    // The origin `{ f: …, l: …, g: …, p: … }` must stay the first thing the
    // audio parser reads, or an imported AUDIO def (a pen, a timbre) lands
    // above it and the piece fails to parse. Keep the origin on top and
    // inline the imports right after it.
    let (origin, body) = split_origin(source);
    let mut names = Vec::new();
    let (imported, mut rest) = resolve_inner(body, origin.len(), None, base_dir, &mut visited, 0, &mut names)?;
    let mut built = lines_of(origin, 0, None);
    for line in &mut rest {
        say_the_names_as_one_word(line, &names);
    }
    built.extend(imported);
    built.extend(rest);
    let mut text = String::new();
    let mut lines = Vec::with_capacity(built.len());
    for line in built {
        lines.push(LineOrigin { file: line.file, out_start: text.len(), out_len: line.text.len(), src_start: line.src_start, put_in: line.put_in });
        text.push_str(&line.text);
        text.push('\n');
    }
    Ok(Inlined { text, lines, refuse: false })
}

/// The lines of `text`, which starts at byte `at` of `file`.
fn lines_of(text: &str, at: usize, file: Option<&Path>) -> Vec<Built> {
    let mut out = Vec::new();
    let mut start = 0;
    for whole in text.split_inclusive('\n') {
        let line = whole.strip_suffix('\n').unwrap_or(whole);
        let line = line.strip_suffix('\r').unwrap_or(line);
        out.push(Built { text: line.to_string(), file: file.map(Path::to_path_buf), src_start: at + start, put_in: Vec::new() });
        start += whole.len();
    }
    out
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// In a line of the importer, `name.thing` becomes the one word the library's
/// `thing` was given. Not inside a string, and not inside a `Raw { … }` body
/// that opens and closes on the line.
fn say_the_names_as_one_word(line: &mut Built, aliases: &[String]) {
    if aliases.is_empty() || !line.text.contains('.') {
        return;
    }
    let bytes = line.text.as_bytes();
    let mut out = String::with_capacity(line.text.len() + 8);
    let mut put_in = Vec::new();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' {
            in_string = !in_string;
        }
        let starts_word = !in_string && (c.is_ascii_alphabetic() || c == b'_') && (i == 0 || !(is_word(bytes[i - 1]) || bytes[i - 1] == b'.'));
        if starts_word {
            let mut j = i;
            while j < bytes.len() && is_word(bytes[j]) {
                j += 1;
            }
            let word = &line.text[i..j];
            let named = bytes.get(j) == Some(&b'.') && bytes.get(j + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == b'_') && aliases.iter().any(|a| a == word);
            out.push_str(word);
            if named {
                put_in.push((out.len(), out.len() + 1, 1));
                out.push('_');
                i = j + 1;
            } else {
                i = j;
            }
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    if !put_in.is_empty() && line.text.is_ascii() {
        line.text = out;
        line.put_in = put_in;
    }
}

/// What a library defines at its top level: `name = …`, `name(a, b) = …`,
/// `kind name = …`.
fn names_defined_in(lines: &[Built]) -> Vec<String> {
    let mut names = Vec::new();
    let mut depth = 0i32;
    for line in lines {
        if depth == 0 {
            if let Some(name) = defined_on(&line.text) {
                if !names.contains(&name.0) {
                    names.push(name.0);
                }
            }
        }
        for c in line.text.bytes() {
            match c {
                b'{' | b'[' | b'(' => depth += 1,
                b'}' | b']' | b')' => depth -= 1,
                _ => {}
            }
        }
    }
    names
}

/// The name a top-level line defines and the parameters it takes.
fn defined_on(line: &str) -> Option<(String, Vec<String>)> {
    let eq = line.find('=')?;
    if line.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    let head = line[..eq].trim();
    let (head, params) = match head.strip_suffix(')') {
        Some(open) => {
            let at = open.rfind('(')?;
            (open[..at].trim_end(), open[at + 1..].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect())
        }
        None => (head, Vec::new()),
    };
    let name = head.rsplit(char::is_whitespace).next()?;
    let plain = !name.is_empty() && name.bytes().all(is_word) && !name.as_bytes()[0].is_ascii_digit();
    let kinds_before = head[..head.len() - name.len()].split_whitespace().count();
    (plain && kinds_before <= 1 && !head.starts_with('{')).then(|| (name.to_string(), params))
}

/// Give everything a library defines the importer's name for it, where it is
/// defined and wherever the library itself says it. Left alone: a string, a
/// `Raw { … }` body (that is shader text, and its words are its own), a word
/// after a dot, a key before a colon, the unit a `Plugin(…)` names, and a
/// function's own parameters inside that function.
fn bring_in_under(alias: &str, lines: &mut [Built]) {
    let names = names_defined_in(lines);
    let mut depth = 0i32;
    let mut raw_until: Option<i32> = None;
    let mut params: Vec<String> = Vec::new();
    for line in lines.iter_mut() {
        if depth == 0 {
            if let Some((_, own)) = defined_on(&line.text) {
                params = own;
            }
        }
        if !line.text.is_ascii() {
            for c in line.text.bytes() {
                match c {
                    b'{' | b'[' | b'(' => depth += 1,
                    b'}' | b']' | b')' => depth -= 1,
                    _ => {}
                }
            }
            continue;
        }
        let bytes = line.text.as_bytes().to_vec();
        let mut out = String::with_capacity(bytes.len() + 16);
        let mut put_in = Vec::new();
        let mut in_string = false;
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'"' {
                in_string = !in_string;
            }
            if !in_string {
                match c {
                    b'{' | b'[' | b'(' => depth += 1,
                    b'}' | b']' | b')' => {
                        depth -= 1;
                        if raw_until.is_some_and(|d| depth <= d) {
                            raw_until = None;
                        }
                    }
                    _ => {}
                }
            }
            let starts_word = !in_string && (c.is_ascii_alphabetic() || c == b'_') && (i == 0 || !is_word(bytes[i - 1]));
            if !starts_word {
                out.push(c as char);
                i += 1;
                continue;
            }
            let mut j = i;
            while j < bytes.len() && is_word(bytes[j]) {
                j += 1;
            }
            let word = std::str::from_utf8(&bytes[i..j]).unwrap_or("");
            let mut next = j;
            while next < bytes.len() && bytes[next] == b' ' {
                next += 1;
            }
            if word == "Raw" && bytes.get(next) == Some(&b'{') && raw_until.is_none() {
                raw_until = Some(depth);
            }
            let after_dot = i > 0 && bytes[i - 1] == b'.';
            let a_key = bytes.get(next) == Some(&b':');
            let a_unit = out.ends_with("Plugin(");
            let its_own = raw_until.is_none() && !after_dot && !a_key && !a_unit && names.iter().any(|n| n == word) && !params.iter().any(|p| p == word);
            if its_own {
                let added = alias.len() + 1;
                put_in.push((out.len(), out.len() + added, 0));
                out.push_str(alias);
                out.push('_');
            }
            out.push_str(word);
            i = j;
        }
        line.text = out;
        line.put_in = put_in;
    }
}

/// Split off a leading origin block: everything up to and including the
/// `}` that closes the first top-level `{`, when that `{` is the first
/// non-comment, non-blank content. Returns `("", source)` otherwise.
fn split_origin(source: &str) -> (&str, &str) {
    let mut i = 0;
    let b = source.as_bytes();
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'-' if b.get(i + 1) == Some(&b'-') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'{' => {
                let mut depth = 0usize;
                for (j, &c) in b.iter().enumerate().skip(i) {
                    if c == b'{' {
                        depth += 1;
                    } else if c == b'}' {
                        depth -= 1;
                        if depth == 0 {
                            // keep the rest of the origin's line with it
                            let end = source[j..].find('\n').map_or(source.len(), |n| j + n + 1);
                            return (&source[..end], &source[end..]);
                        }
                    }
                }
                return ("", source);
            }
            _ => return ("", source),
        }
    }
    ("", source)
}

/// The imports of `source` inlined, and the lines of `source` that are not
/// imports. `at` is where `source` starts in `file` (`None`: the piece).
#[allow(clippy::type_complexity)]
fn resolve_inner(
    source: &str,
    at: usize,
    file: Option<&Path>,
    base_dir: &Path,
    visited: &mut HashSet<PathBuf>,
    depth: usize,
    names: &mut Vec<String>,
) -> Result<(Vec<Built>, Vec<Built>), String> {
    if depth > MAX_DEPTH {
        return Err("import nesting too deep (cycle?)".into());
    }
    let mut imported = Vec::new();
    let mut rest = Vec::new();
    for line in lines_of(source, at, file) {
        let Some((path, alias)) = parse_use_as(&line.text) else {
            rest.push(line);
            continue;
        };
        let abs = resolve_path(base_dir, &path);
        // First include wins; later imports of the same file (diamond or
        // cycle) are skipped.
        if !visited.insert(abs.clone()) {
            continue;
        }
        let content = std::fs::read_to_string(&abs)
            .map_err(|e| format!("import `{}`: {e}", abs.display()))?;
        let sub_base = abs.parent().unwrap_or(base_dir).to_path_buf();
        let mut inner_names = Vec::new();
        let (mut theirs, mut own) = resolve_inner(&content, 0, Some(&abs), &sub_base, visited, depth + 1, &mut inner_names)?;
        let header = split_origin(&content).0.len();
        own.retain(|line| line.src_start >= header);
        // A library's doc comments are for ITS author — strip them so
        // prose/examples never reach the importing composition's parsers
        // (weresocool would try to read `-- … Overlay [scene] …` as code).
        for line in &mut own {
            line.text = without_comment(&line.text).to_string();
        }
        leave_out_its_own_piece(&mut own);
        for line in &mut own {
            say_the_names_as_one_word(line, &inner_names);
        }
        theirs.extend(own);
        if let Some(alias) = alias {
            bring_in_under(&alias, &mut theirs);
            if !names.contains(&alias) {
                names.push(alias);
            }
        }
        imported.extend(theirs);
    }
    Ok((imported, rest))
}

/// A library may be a piece too: a header and a `main` of its own, so it can
/// be played by itself to hear and see what it holds. Imported, neither comes
/// along: the importer has its own header and its own `main`.
fn leave_out_its_own_piece(lines: &mut Vec<Built>) {
    let mut depth = 0i32;
    let mut inside = false;
    lines.retain(|line| {
        if depth == 0 {
            inside = defined_on(&line.text).is_some_and(|(name, params)| name == "main" && params.is_empty());
        }
        for c in line.text.bytes() {
            match c {
                b'{' | b'[' | b'(' => depth += 1,
                b'}' | b']' | b')' => depth -= 1,
                _ => {}
            }
        }
        !inside
    });
}

/// `use "foo/bar"` → `Some("foo/bar")`. Only a line whose first token is `use`
/// followed by a double-quoted path (so a `--`/`//` comment or any other line
/// returns `None`).
fn parse_use(line: &str) -> Option<String> {
    parse_use_as(line).map(|(path, _)| path)
}

/// `use "foo/bar" as name` → the path and `Some("name")`.
fn parse_use_as(line: &str) -> Option<(String, Option<String>)> {
    let rest = line.trim().strip_prefix("use ")?.trim_start();
    let inner = rest.strip_prefix('"')?;
    let end = inner.find('"')?;
    let after = without_comment(&inner[end + 1..]).trim();
    let alias = after.strip_prefix("as ").map(str::trim).filter(|a| !a.is_empty() && a.bytes().all(is_word)).map(str::to_string);
    Some((inner[..end].to_string(), alias))
}

/// A line up to its `--` or `//` comment. In every kintaro DSL those begin a
/// comment, and `//` never appears in code (division is `/`), so cutting at
/// the first occurrence is safe.
fn without_comment(line: &str) -> &str {
    let cut = line.find("--").into_iter().chain(line.find("//")).min();
    match cut {
        Some(i) => line[..i].trim_end(),
        None => line,
    }
}

/// Resolve `rel` against `base_dir`, inferring the `.socool` extension.
fn resolve_path(base_dir: &Path, rel: &str) -> PathBuf {
    let mut p = base_dir.join(rel);
    if p.extension().is_none() {
        p.set_extension("socool");
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_use_line() {
        assert_eq!(parse_use(r#"use "brushes""#), Some("brushes".into()));
        assert_eq!(parse_use(r#"  use "a/b.socool"  "#), Some("a/b.socool".into()));
        assert_eq!(parse_use("main = { Prev }"), None);
        assert_eq!(parse_use(r#"-- use "x""#), None); // comment, not an import
    }

    #[test]
    fn resolve_inlines_and_dedupes() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_dedupe");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.socool"), "warp glow = { Prev | Decay 0.9 }\n").unwrap();
        let main = "use \"lib\"\nuse \"lib\"\nmain = { glow }";
        let out = resolve(main, &dir).unwrap();
        assert!(out.contains("warp glow = { Prev | Decay 0.9 }"), "lib inlined: {out}");
        assert_eq!(out.matches("warp glow =").count(), 1, "diamond deduped: {out}");
        assert!(out.contains("main = { glow }"));
        assert!(!out.contains("use \""), "use lines removed: {out}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_import_errors() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_missing");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(resolve("use \"nope\"\nmain = {}", &dir).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_imports_is_unchanged() {
        let src = "main = { Prev | Decay 0.9 }";
        assert_eq!(resolve(src, Path::new(".")).unwrap(), src);
    }

    #[test]
    fn imports_land_after_the_origin() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_origin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pens.socool"), "-- a pen\nink = { AsIs }\n").unwrap();
        let main = "-- piece\n{ f: 220, l: 1, g: 1, p: 0 }\n\nuse \"pens\"\n\nmain = { ink }";
        let out = resolve(main, &dir).unwrap();
        let origin = out.find("{ f: 220").unwrap();
        let pen = out.find("ink = { AsIs }").unwrap();
        assert!(origin < pen, "origin stays first: {out}");
        assert!(out.find("main =").unwrap() > pen, "defs before main: {out}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_library_brought_in_under_a_name_is_said_with_that_name() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_as");
        std::fs::create_dir_all(&dir).unwrap();
        let lib = "terra = { Plugin(terra) { state: \"kit\" } }\nbar = 7/4\nchords = { Seq [Fm 1, Fm 3/2] | Lm bar }\nlook = { Brush { ring(8, 0.1) } }\npass(c, part) = { part | look | Color [c] }\nmedium = { Warp { Raw { let look = tweak(5.0) * 0.2; color = AsIs(uv) * look; } } }\n";
        std::fs::write(dir.join("song.socool"), lib).unwrap();
        let main = "{ f: 220, l: 1, g: 1, p: 0 }\nuse \"song\" as terra\nmine = { Fm 2 }\nmain = { terra.pass(#ff0000, terra.chords) | terra.medium }\n";
        let inlined = resolve_mapped(main, &dir).unwrap();
        let out = &inlined.text;
        assert!(out.contains("terra_chords = { Seq [Fm 1, Fm 3/2] | Lm terra_bar }"), "{out}");
        assert!(out.contains(r#"terra_terra = { Plugin(terra) { state: "kit" } }"#), "a unit keeps its name: {out}");
        assert!(out.contains("terra_pass(c, part) = { part | terra_look | Color [c] }"), "a parameter keeps its name: {out}");
        assert!(out.contains("Raw { let look = tweak(5.0) * 0.2; color = AsIs(uv) * look; }"), "shader text is left alone: {out}");
        assert!(out.contains("main = { terra_pass(#ff0000, terra_chords) | terra_medium }"), "{out}");
        let knob = out.find("5.0").unwrap();
        let (file, span) = inlined.to_file((knob, knob + 3)).unwrap();
        assert_eq!(file.as_deref(), Some(dir.join("song.socool").as_path()));
        assert_eq!(&lib[span.0..span.1], "5.0");
        let colour = out.find("#ff0000").unwrap();
        let (file, span) = inlined.to_file((colour, colour + 7)).unwrap();
        assert_eq!(file, None, "the piece's own bytes are the piece's");
        assert_eq!(&main[span.0..span.1], "#ff0000");
        let written = out.find("terra_chords)").unwrap();
        assert_eq!(inlined.to_file((written, written + 12)), None, "a name the import wrote is nobody's bytes");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_library_that_is_a_piece_too_leaves_its_header_and_main_behind() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_playable");
        std::fs::create_dir_all(&dir).unwrap();
        let lib = "{ f: 110, l: 1, g: 1, p: 0 }\n\nmedium = { Warp { Raw { let amount = tweak(5.0); color = AsIs(uv) * amount; } } }\n\nmain = {\n    Fm 1\n    | medium\n}\ntail = { Fm 2 }\n";
        std::fs::write(dir.join("field.socool"), lib).unwrap();
        let main = "{ f: 220, l: 1, g: 1, p: 0 }\nuse \"field\" as glass\nmain = { Fm 1 | glass.medium }\n";
        let inlined = resolve_mapped(main, &dir).unwrap();
        let out = &inlined.text;
        assert!(!out.contains("f: 110"), "its header stays behind: {out}");
        assert_eq!(out.matches("main =").count(), 1, "its main stays behind: {out}");
        assert!(!out.contains("glass_main"), "{out}");
        assert!(out.contains("glass_tail = { Fm 2 }"), "what follows its main comes along: {out}");
        let knob = out.find("5.0").unwrap();
        let (_, span) = inlined.to_file((knob, knob + 3)).unwrap();
        assert_eq!(&lib[span.0..span.1], "5.0", "and its numbers are still found in the file");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_piece_that_imports_nothing_maps_onto_itself() {
        let inlined = resolve_mapped("main = { Fm 1 }", Path::new(".")).unwrap();
        assert_eq!(inlined.to_file((3, 7)), Some((None, (3, 7))));
    }

    #[test]
    fn strips_comments_from_imported_lib() {
        let dir = std::env::temp_dir().join("kintaro_imports_test_comments");
        std::fs::create_dir_all(&dir).unwrap();
        // A lib comment full of code-shaped prose that would choke the audio parser.
        std::fs::write(
            dir.join("lib.socool"),
            "-- example: main = { Overlay [scene] | glow(1) }\nwarp g = { Prev } -- note\n",
        )
        .unwrap();
        let out = resolve("use \"lib\"\nmain = {}", &dir).unwrap();
        assert!(!out.contains("scene"), "import comments stripped: {out}");
        assert!(out.contains("warp g = { Prev }"), "code survives: {out}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
