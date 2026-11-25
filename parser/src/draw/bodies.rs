//! Where the draw bodies of a source file are, for tools that read every
//! one of them (`examples/check_draw.rs`).

use crate::dsl_extract::{find_matching_brace, is_ident_byte};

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

#[cfg(test)]
mod scanning_tests {
    use super::find_bodies;

    fn bodies_of(src: &str) -> Vec<&str> {
        find_bodies(src).into_iter().map(|(from, to, _)| &src[from..to]).collect()
    }

    #[test]
    fn a_body_closes_at_its_own_brace_past_nested_ones() {
        assert_eq!(bodies_of("x = { Fm 1 | draw { Seq [ Raw { a { b } } ] } | Gm 1 }"), [" Seq [ Raw { a { b } } ] "]);
    }

    #[test]
    fn draw_inside_a_longer_word_opens_no_body() {
        assert_eq!(bodies_of("x = { Fm 1 | draw_2 { Xa 1 } | redraw { Xa 2 } | draw { Sm 2 } }"), [" Sm 2 "]);
    }

    #[test]
    fn a_dot_is_not_part_of_a_word_here() {
        assert_eq!(bodies_of("x = { Fm 1 | a.draw { Xa 1 } }"), [" Xa 1 "]);
    }
}
