//! Where the draw bodies of a source file are, for tools that read every
//! one of them (`examples/check_draw.rs`).

use crate::dsl_extract::find_matching_brace;

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The `{` that opens the body of the `draw` keyword ending at `after_kw`:
/// either a top-level `draw name(…) = {` on one line, or an inline
/// `| draw {`.
fn body_open(src: &str, line_start: usize, kw: usize, after_kw: usize) -> Option<usize> {
    let rest = &src[after_kw..];
    let off = rest.find('{')?;
    let head = &rest[..off];
    let before = &src[line_start..kw];
    let top = before.trim().is_empty()
        && head.contains('=')
        && !head.contains('\n')
        && !head.contains('|');
    let inline = head.trim().is_empty() && before.contains('|');
    (top || inline).then_some(after_kw + off)
}

/// Every draw body in a source file: `draw name(…)? = { … }` and inline
/// `| draw { … }`. Returns (body start, body end) byte ranges and the byte
/// where the line holding the opening keyword starts. A `--` comment is
/// only text.
pub fn find_bodies(src: &str) -> Vec<(usize, usize, usize)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line_start = 0usize;
    let mut in_comment = false;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line_start = i + 1;
            in_comment = false;
            i += 1;
            continue;
        }
        if in_comment {
            i += 1;
            continue;
        }
        if c == b'-' && i + 1 < b.len() && b[i + 1] == b'-' {
            in_comment = true;
            i += 2;
            continue;
        }
        let is_keyword = b[i..].starts_with(b"draw")
            && (i == 0 || !is_ident_byte(b[i - 1]))
            && b.get(i + 4).is_some_and(|&n| !is_ident_byte(n));
        if is_keyword {
            let close = body_open(src, line_start, i, i + 4)
                .and_then(|open| find_matching_brace(b, open).map(|close| (open, close)));
            if let Some((open, close)) = close {
                out.push((open + 1, close, line_start));
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::find_bodies;

    #[test]
    fn finds_top_level_and_inline_bodies_and_skips_comments() {
        let src = "draw ring = { Xa 0.3 }\n-- draw ghost = { Xa 1 }\nmain = { Fm 1 | draw { Sm 2 } }\n";
        let bodies: Vec<&str> = find_bodies(src).iter().map(|(s, e, _)| &src[*s..*e]).collect();
        assert_eq!(bodies, vec![" Xa 0.3 ", " Sm 2 "]);
    }
}
