//! The formatter, on text. A piece is a run of top-level statements (the
//! header, `use` lines, defs of every kind) and comment blocks between them.
//! Each statement is found by bracket depth alone, so a new word in the
//! language never stops the formatter: it needs no parse.
//!
//! A statement prints with its whitespace normalized and its old spellings
//! modernized. The body of a `Raw { }` block is WGSL, not the language: it
//! keeps its own lines and is only re-indented.

use crate::format::normalize_def_whitespace;
use crate::modernize::modernize;

const INDENT: usize = 4;
const RAW_MARK: &str = "__KINTARO_RAW_";

enum Item {
    Comments(Vec<String>),
    Statement { comments: Vec<String>, text: String },
}

/// An item, and whether a blank line was written above it.
struct Spaced {
    blank_above: bool,
    item: Item,
}

/// Format a whole piece.
pub fn format_text(source: &str) -> String {
    let items = split_items(source);
    let mut out = String::new();
    for (i, Spaced { blank_above, item }) in items.iter().enumerate() {
        let (block, _) = match item {
            Item::Comments(lines) => (lines.join("\n"), false),
            Item::Statement { comments, text } => {
                let is_use = text.trim_start().starts_with("use ");
                let body = if is_use { text.trim().to_string() } else { format_statement(text) };
                let mut block = comments.join("\n");
                if !block.is_empty() {
                    block.push('\n');
                }
                block.push_str(&body);
                (block, is_use)
            }
        };
        if i > 0 {
            out.push_str(if *blank_above { "\n\n" } else { "\n" });
        }
        out.push_str(&block);
    }
    out.push('\n');
    out
}

fn is_comment(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("--") || t.starts_with("//")
}

/// How far `line` moves the bracket depth, outside strings and comments.
fn depth_change(line: &str) -> isize {
    let mut d = 0;
    let mut in_string = false;
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string {
            if (c == b'-' || c == b'/') && b.get(i + 1) == Some(&c) {
                break;
            }
            match c {
                b'{' | b'[' | b'(' => d += 1,
                b'}' | b']' | b')' => d -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    d
}

fn split_items(source: &str) -> Vec<Spaced> {
    let lines: Vec<&str> = source.lines().collect();
    let mut items = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut blank = false;
    let mut pending_blank = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            if !pending.is_empty() {
                items.push(Spaced { blank_above: pending_blank, item: Item::Comments(std::mem::take(&mut pending)) });
            }
            blank = true;
            i += 1;
            continue;
        }
        if is_comment(line) {
            if pending.is_empty() {
                pending_blank = blank;
                blank = false;
            }
            pending.push(line.trim_end().to_string());
            i += 1;
            continue;
        }
        let blank_above = if pending.is_empty() { blank } else { pending_blank };
        blank = false;
        let mut text = String::from(line);
        let mut depth = depth_change(line);
        i += 1;
        while depth > 0 && i < lines.len() {
            text.push('\n');
            text.push_str(lines[i]);
            depth += depth_change(lines[i]);
            i += 1;
        }
        items.push(Spaced { blank_above, item: Item::Statement { comments: std::mem::take(&mut pending), text } });
    }
    if !pending.is_empty() {
        items.push(Spaced { blank_above: pending_blank, item: Item::Comments(pending) });
    }
    items
}

/// Where the next `Raw { … }` is: (start of the word, its `{`, its `}`),
/// skipping comments and strings.
fn next_raw_block(text: &str, from: usize) -> Option<(usize, usize, usize)> {
    next_block(text, from, &["Raw"])
}

/// The next block opened by one of `words`: (start of the word, its `{`,
/// its matching `}`), skipping comments and strings.
fn next_block(text: &str, from: usize, words: &[&str]) -> Option<(usize, usize, usize)> {
    let b = text.as_bytes();
    let mut i = from;
    let mut in_string = false;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            in_string = !in_string;
        } else if !in_string {
            if (c == b'-' || c == b'/') && b.get(i + 1) == Some(&c) {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            let word_start = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            let hit = words.iter().find(|w| {
                text[i..].starts_with(**w)
                    && !text[i + w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            });
            if let (true, Some(w)) = (word_start, hit) {
                let after = i + w.len();
                let rest = &text[after..];
                let gap = rest.len() - rest.trim_start().len();
                if rest.trim_start().starts_with('{') {
                    let open = after + gap;
                    let mut depth = 0;
                    let mut j = open;
                    while j < b.len() {
                        match b[j] {
                            b'{' => depth += 1,
                            b'}' => {
                                depth -= 1;
                                if depth == 0 {
                                    return Some((i, open, j));
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    return None;
                }
            }
        }
        i += 1;
    }
    None
}

/// One statement, normalized, with every `Raw { }` body kept as written.
fn format_statement(text: &str) -> String {
    let mut bodies: Vec<String> = Vec::new();
    let mut masked = String::new();
    let mut at = 0;
    while let Some((_, open, close)) = next_raw_block(text, at) {
        masked.push_str(&text[at..open]);
        masked.push_str(&format!("{RAW_MARK}{}__", bodies.len()));
        bodies.push(text[open + 1..close].to_string());
        at = close + 1;
    }
    masked.push_str(&text[at..]);

    let normalized = normalize_def_whitespace(&modernize_sound_only(&masked));
    if bodies.is_empty() {
        return normalized;
    }
    let mut out = String::new();
    for line in normalized.lines() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&expand_raw(line, &bodies));
    }
    out
}

/// Old spellings are the sound language's: a `Draw { }`, `Brush { }` or
/// `Warp { }` has its own words (`Ta` there is born-later, not a
/// transpose), so those blocks pass through untouched.
fn modernize_sound_only(text: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some((start, _, close)) = next_block(text, at, &["Draw", "Brush", "Warp"]) {
        out.push_str(&modernize(&text[at..start]));
        out.push_str(&text[start..=close]);
        at = close + 1;
    }
    out.push_str(&modernize(&text[at..]));
    out
}

/// Put a Raw body back where its mark is in `line`.
fn expand_raw(line: &str, bodies: &[String]) -> String {
    let Some(pos) = line.find(RAW_MARK) else { return line.to_string() };
    let num_start = pos + RAW_MARK.len();
    let num_end = num_start + line[num_start..].find("__").unwrap_or(0);
    let Ok(n) = line[num_start..num_end].parse::<usize>() else { return line.to_string() };
    let rest = &line[num_end + 2..];
    let indent = line.len() - line.trim_start().len();
    let body = &bodies[n];
    let block = if body.contains('\n') {
        let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
        let common = lines.iter().map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
        let inner = " ".repeat(indent + INDENT);
        let mut s = String::from("{\n");
        for l in lines {
            s.push_str(&inner);
            s.push_str(l[common..].trim_end());
            s.push('\n');
        }
        s.push_str(&" ".repeat(indent));
        s.push('}');
        s
    } else {
        format!("{{ {} }}", body.trim())
    };
    expand_raw(&format!("{}{}{}", &line[..pos], block, rest), bodies)
}
