//! A def as it was written: its text found in the source, its comments
//! kept, its whitespace normalised.
use super::*;

/// Every run of comment lines that is not glued to the line below it (those
/// belong to that def and print with it) and does not sit inside a def:
/// `(byte offset, text)`.
pub(super) fn orphan_comment_blocks(src: &str, spans: &[(usize, usize)]) -> Vec<(usize, String)> {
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
pub(super) fn leading_comments(src: &str, start: usize) -> Option<String> {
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

pub(super) fn add_indent(result: &mut String, level: usize) {
    for _ in 0..(level * INDENT as usize) {
        result.push(' ');
    }
}

pub(super) fn skip_whitespace_except_newline(chars: &mut std::iter::Peekable<std::str::Chars>) {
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
pub(super) fn should_collapse_bracket(remaining: &str) -> bool {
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
pub(super) fn statement_starts_at(source: &str, pos: usize) -> bool {
    let line_start = source[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before = &source[line_start..pos];
    if !before.trim().is_empty() {
        return false;
    }
    let rest = source[pos..].trim_start();
    !(rest.starts_with("--") || rest.starts_with("//"))
}

pub(super) fn find_def_in_source(source: &str, name: &str) -> Option<(usize, usize)> {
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
