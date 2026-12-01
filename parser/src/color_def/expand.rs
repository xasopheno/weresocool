//! `NAME = { Color [ … ] }` → gone, and every `| NAME` → `| Color [ … ]`.
//!
//! A source→source pass, in the family of `dsl_params` / `dsl_let` /
//! `dsl_compose`: it runs before any grammar sees the file and leaves behind
//! only text the language already understood.
//!
//! WHY EXPANSION AND NOT A SHARED ID. A colour id IS a brush's identity
//! downstream — warp chains, draw routing and the instance pool are keyed by
//! it — so two voices pointing at one id would be one brush with two voices
//! feeding it, which is how the bass got lost twice (see
//! `ColorMap::insert_unique`). `| zorn` means "the same COLOURS", not "the
//! same brush", so each site expands to its own literal list and mints its own
//! identity, exactly as if the composer had typed the hexes there. What the
//! name buys is one place to edit them and a way to derive one palette from
//! another.

use crate::color_def::ast::{ColorDef, ColorExpr, PaletteBase, PaletteExpr, PaletteOp};
use crate::color_def::color_grammar::PaletteParser;
use crate::dsl_extract::{is_ident_byte, skip_ws};
use std::collections::HashMap;

#[derive(Debug)]
pub enum ColorDefError {
    Parse { name: String, msg: String },
    UnknownPalette { in_def: String, name: String },
    BadIndex { name: String, index: usize, len: usize },
    Empty { name: String },
}

impl std::fmt::Display for ColorDefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ColorDefError::Parse { name, msg } => {
                write!(f, "in `{name} = {{ Color … }}`: {msg}")
            }
            ColorDefError::UnknownPalette { in_def, name } => write!(
                f,
                "the palette `{in_def}` refers to a palette named `{name}`, which is not defined \
                 (a palette must be declared before the def that uses it)"
            ),
            ColorDefError::BadIndex { name, index, len } => write!(
                f,
                "`{name}.{index}` — that palette has {len} colour(s), so its last index is {}",
                len.saturating_sub(1)
            ),
            ColorDefError::Empty { name } => {
                write!(f, "the palette `{name}` came out empty — a palette needs at least one colour")
            }
        }
    }
}

/// A resolved palette: plain `#rrggbb`, ready to be written back into the
/// source as a `Color [ … ]` clause.
type Resolved = Vec<String>;

fn to_rgb(spelling: &str) -> [f32; 3] {
    let c = weresocool_ast::color::parse_css_color(spelling);
    [c.r, c.g, c.b]
}

fn eval_color(
    e: &ColorExpr,
    table: &HashMap<String, Resolved>,
    in_def: &str,
) -> Result<[f32; 3], ColorDefError> {
    use weresocool_ast::color::oklab;
    Ok(match e {
        ColorExpr::Literal(s) => to_rgb(s),
        ColorExpr::Element(name, i) => {
            let p = table
                .get(name)
                .ok_or_else(|| ColorDefError::UnknownPalette {
                    in_def: in_def.to_string(),
                    name: name.clone(),
                })?;
            let hex = p.get(*i).ok_or_else(|| ColorDefError::BadIndex {
                name: name.clone(),
                index: *i,
                len: p.len(),
            })?;
            to_rgb(hex)
        }
        ColorExpr::Mix(a, b, t) => oklab::mix(
            eval_color(a, table, in_def)?,
            eval_color(b, table, in_def)?,
            *t,
        ),
        ColorExpr::Complement(c) => oklab::complement(eval_color(c, table, in_def)?),
        ColorExpr::Shade(c, t) => oklab::shade(eval_color(c, table, in_def)?, *t),
        ColorExpr::Tint(c, t) => oklab::tint(eval_color(c, table, in_def)?, *t),
        ColorExpr::Desaturate(c, t) => oklab::desaturate(eval_color(c, table, in_def)?, *t),
        ColorExpr::Rotate(c, t) => oklab::rotate_hue(eval_color(c, table, in_def)?, *t),
    })
}

fn eval_palette(
    def: &ColorDef,
    table: &HashMap<String, Resolved>,
) -> Result<Resolved, ColorDefError> {
    use weresocool_ast::color::oklab;

    let mut out: Vec<[f32; 3]> = match &def.expr.base {
        PaletteBase::List(cs) => cs
            .iter()
            .map(|c| eval_color(c, table, &def.name))
            .collect::<Result<_, _>>()?,
        PaletteBase::Named(n) => table
            .get(n)
            .ok_or_else(|| ColorDefError::UnknownPalette {
                in_def: def.name.clone(),
                name: n.clone(),
            })?
            .iter()
            .map(|h| to_rgb(h))
            .collect(),
    };

    for op in &def.expr.ops {
        match op {
            PaletteOp::Reverse => out.reverse(),
            PaletteOp::Complement => {
                out = out.into_iter().map(oklab::complement).collect()
            }
            PaletteOp::Desaturate(t) => {
                out = out.into_iter().map(|c| oklab::desaturate(c, *t)).collect()
            }
            PaletteOp::Rotate(t) => {
                out = out.into_iter().map(|c| oklab::rotate_hue(c, *t)).collect()
            }
        }
    }

    if out.is_empty() {
        return Err(ColorDefError::Empty { name: def.name.clone() });
    }
    Ok(out.iter().map(|c| oklab::to_hex(*c)).collect())
}

/// The `Color [ … ]` clause a name expands to.
fn as_clause(p: &Resolved) -> String {
    format!("Color [{}]", p.join(", "))
}

/// `paint | Choose`: each note takes one whole colour of the palette, by
/// chance, where `paint` alone runs the palette across the mark. A colour
/// written twice comes up twice as often.
///
/// The marks are white and the note's draw tints them, so the pick is the
/// draw's own `Choose`: three lists read at one place agree on the place.
/// `Tint` multiplies light, and a hex is a colour as the screen shows it, so
/// each part is taken to light here. Black is kept a hair above nothing,
/// because a mark's cover is read from its brightest part.
fn as_one_per_note(p: &Resolved) -> String {
    const DARKEST: f32 = 0.002;
    let light = |v: f32| {
        let v = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        format!("{:.4}", v.max(DARKEST))
    };
    let part = |k: usize| {
        let of_each: Vec<String> = p.iter().map(|hex| light(to_rgb(hex)[k])).collect();
        format!("Choose([{}])", of_each.join(", "))
    };
    format!("Color [#ffffff] | draw{{@ Tint({}, {}, {}) }}", part(0), part(1), part(2))
}

/// If `| Choose` follows at `at` as a word on its own (not the voice
/// operation `Choose [ … ]`), where it ends.
fn chosen_after(bytes: &[u8], at: usize) -> Option<usize> {
    const WORD: &[u8] = b"Choose";
    let bar = skip_ws(bytes, at);
    if bytes.get(bar) != Some(&b'|') {
        return None;
    }
    let word = skip_ws(bytes, bar + 1);
    let end = word + WORD.len();
    if bytes.get(word..end) != Some(WORD) || bytes.get(end).is_some_and(|b| is_ident_byte(*b)) {
        return None;
    }
    let next = skip_ws(bytes, end);
    (bytes.get(next) != Some(&b'[')).then_some(end)
}

/// Pull every palette def out of `source`, resolve it, and rewrite
/// each `| NAME` reference into the literal clause.
pub fn expand(source: &str) -> Result<String, ColorDefError> {
    expand_with_table(source).map(|(s, _)| s)
}

/// As [`expand`], and also hand back what each name resolved to, in source
/// order, so a host can report it. A composer who writes
/// `zorn | Complement | Desaturate(0.3)` should be able to see the hexes that
/// came out without rendering.
pub fn expand_with_table(
    source: &str,
) -> Result<(String, Vec<(String, Vec<String>)>), ColorDefError> {
    let bytes = source.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut table: HashMap<String, Resolved> = HashMap::new();
    // Insertion order, for a stable report.
    let mut order: Vec<String> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        // A def at the start of a line, `NAME = { … }`, whose body is a
        // palette: `Color [ … ]` and what is done to it, or a palette's name
        // and what is done to that.
        let line_start = i == 0 || bytes[i - 1] == b'\n';
        let Some((name, open, close)) = line_start.then(|| def_at(bytes, i)).flatten() else {
            out.push(bytes[i]);
            i += 1;
            continue;
        };
        let body = source[open + 1..close].trim();
        let (said, is_list) = match body.strip_prefix("Color") {
            Some(rest) if rest.trim_start().starts_with('[') => (rest.trim_start(), true),
            _ => (body, false),
        };
        let head_is_a_palette = said
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .is_some_and(|head| table.contains_key(head));
        if !is_list && !head_is_a_palette {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let expr: PaletteExpr = match PaletteParser::new().parse(said) {
            Ok(expr) => expr,
            // `Color [ … ]` with a voice's operations after it is a voice.
            Err(_) if !is_list || said[said.find(']').map_or(0, |e| e + 1)..].trim_start().starts_with('|') => {
                out.push(bytes[i]);
                i += 1;
                continue;
            }
            Err(e) => {
                return Err(ColorDefError::Parse { name, msg: format!("{e}") });
            }
        };
        let resolved = eval_palette(&ColorDef { name: name.clone(), expr }, &table)?;
        if !table.contains_key(&name) {
            order.push(name.clone());
        }
        table.insert(name, resolved);

        // Blank the def byte-for-byte so every downstream byte-span — the warp
        // promote pass above all — stays aligned with the file on disk.
        for p in i..=close {
            out.push(if bytes[p] == b'\n' { b'\n' } else { b' ' });
        }
        i = close + 1;
    }

    let stripped = String::from_utf8(out).expect("colour stripper preserves UTF-8");
    let report: Vec<(String, Vec<String>)> = order
        .iter()
        .map(|n| (n.clone(), table[n].clone()))
        .collect();
    if table.is_empty() {
        return Ok((stripped, report));
    }
    Ok((rewrite_refs(&stripped, &table), report))
}

/// If `NAME = { … }` starts at `at`: the name, and where its braces are.
fn def_at(bytes: &[u8], at: usize) -> Option<(String, usize, usize)> {
    let mut e = at;
    while e < bytes.len() && is_ident_byte(bytes[e]) {
        e += 1;
    }
    if e == at || bytes[at].is_ascii_digit() {
        return None;
    }
    let mut eq = e;
    while eq < bytes.len() && (bytes[eq] == b' ' || bytes[eq] == b'\t') {
        eq += 1;
    }
    if bytes.get(eq) != Some(&b'=') {
        return None;
    }
    let open = skip_ws(bytes, eq + 1);
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let close = crate::dsl_extract::find_matching_brace(bytes, open)?;
    Some((String::from_utf8_lossy(&bytes[at..e]).into_owned(), open, close))
}

/// `| zorn` → `| Color [#…, #…]`.
///
/// A bare name in a chain is how every visual def is reached — `| wet` is a
/// warp, `| form` is a draw — and a palette is no different. Only names that
/// were actually declared are touched, so a warp or draw called something else
/// passes through untouched, and line comments are copied verbatim.
fn rewrite_refs(source: &str, table: &HashMap<String, Resolved>) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    while i < bytes.len() {
        // Copy comments through without looking for refs inside them.
        if bytes[i] == b'-' && bytes.get(i + 1) == Some(&b'-')
            || bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/')
        {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(bytes[i] as char);
                i += 1;
            }
            continue;
        }
        if bytes[i] != b'|' {
            // Multi-byte UTF-8 is copied verbatim; we only ever branch on ASCII.
            out.push_str(&source[i..i + 1]);
            i += 1;
            continue;
        }
        let after = skip_ws(bytes, i + 1);
        let name_start = after;
        let mut j = after;
        while j < bytes.len() && is_ident_byte(bytes[j]) {
            j += 1;
        }
        if j > name_start {
            if let Some(p) = table.get(&source[name_start..j]) {
                out.push_str("| ");
                match chosen_after(bytes, j) {
                    Some(end) => {
                        out.push_str(&as_one_per_note(p));
                        i = end;
                    }
                    None => {
                        out.push_str(&as_clause(p));
                        i = j;
                    }
                }
                continue;
            }
        }
        out.push('|');
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_palette_chosen_from_gives_each_note_one_colour() {
        let out = expand("p = { Color [#000000, #ffffff] }\nx = { Fm 1 | p | Choose | Lm 2 }").unwrap();
        assert!(out.contains("| Color [#ffffff] | draw{@ Tint(Choose([0.0020, 1.0000]), Choose([0.0020, 1.0000]), Choose([0.0020, 1.0000])) } | Lm 2"), "{out}");
    }

    #[test]
    fn the_voice_operation_choose_is_left_alone() {
        let out = expand("p = { Color [#000000] }\nx = { Fm 1 | p | Choose [Fm 1, Fm 2] }").unwrap();
        assert!(out.contains("| Color [#000000] | Choose [Fm 1, Fm 2]"), "{out}");
    }

    #[test]
    fn a_named_palette_expands_at_every_use() {
        let src = "zorn = { Color [#1a1a1a, #b8863b] }\nbass = { Fm 1 | zorn }\nlead = { Fm 2 | zorn }";
        let out = expand(src).unwrap();
        assert_eq!(out.matches("Color [#1a1a1a, #b8863b]").count(), 2);
        assert!(!out.contains("color zorn"));
        // byte-for-byte blanking keeps every downstream span aligned
        assert_eq!(out.lines().count(), src.lines().count());
    }

    #[test]
    fn reverse_turns_the_ramp_end_for_end() {
        let out = expand("a = { Color [#000000, #ffffff] }\nb = { a | Reverse }\nx = { Fm 1 | b }")
            .unwrap();
        assert!(out.contains("Color [#ffffff, #000000]"), "{out}");
    }

    #[test]
    fn a_complement_is_a_hue_turn_not_a_negative() {
        let out = expand("g = { Color [#d9a441] }\nc = { g | Complement }\nx = { Fm 1 | c }").unwrap();
        let hex = out.split("Color [").nth(1).unwrap().split(']').next().unwrap();
        let rgb = to_rgb(hex);
        assert!(rgb[2] > rgb[0], "the opposite of gold is blue, got {hex}");
        // a negative would be much darker; a complement holds its weight
        let l = weresocool_ast::color::oklab::srgb_to_oklab(rgb)[0];
        let lg = weresocool_ast::color::oklab::srgb_to_oklab(to_rgb("#d9a441"))[0];
        assert!((l - lg).abs() < 0.05, "lightness moved: {l} vs {lg}");
    }

    #[test]
    fn colours_derive_from_other_palettes() {
        let out = expand(
            "zorn = { Color [#1a1a1a, #b8863b, #9c3a2e] }\n\
             duo = { Color [zorn.1, mix(zorn.1, zorn.2, 0.5), complement(zorn.1)] }\n\
             x = { Fm 1 | duo }",
        )
        .unwrap();
        assert!(out.contains("Color [#b8863b, "), "{out}");
        assert_eq!(out.split("Color [").nth(1).unwrap().split(',').count(), 3);
    }

    #[test]
    fn css_and_xkcd_names_still_work() {
        // Same lookup `Color [royalblue]` has always used — xkcd first, then
        // CSS — so a name means here exactly what it meant before.
        let out = expand("c = { Color [royalblue, black] }\nx = { Fm 1 | c }").unwrap();
        assert!(out.contains("#0504aa"), "xkcd royal blue: {out}");
        assert!(out.contains("#000000"), "{out}");
    }

    #[test]
    fn a_raw_wgsl_color_assignment_is_not_a_def() {
        let src = "warp w = { Raw { color = vec4<f32>(1.0); } }";
        assert_eq!(expand(src).unwrap(), src);
    }

    #[test]
    fn an_unknown_name_is_left_for_the_dsl_that_owns_it() {
        let src = "c = { Color [black] }\nx = { Fm 1 | wet | c | form }";
        let out = expand(src).unwrap();
        assert!(out.contains("| wet"), "{out}");
        assert!(out.contains("| form"), "{out}");
    }

    #[test]
    fn a_missing_palette_says_so() {
        let e = expand("b = { Color [a.0] }").unwrap_err();
        assert!(format!("{e}").contains("not defined"), "{e}");
    }

    #[test]
    fn an_out_of_range_element_names_the_length() {
        let e = expand("a = { Color [#000000] }\nb = { Color [a.4] }").unwrap_err();
        assert!(format!("{e}").contains("last index is 0"), "{e}");
    }
}

#[cfg(test)]
mod scanning_tests {
    use super::*;

    #[test]
    fn a_list_spread_over_lines_closes_at_its_own_bracket() {
        let src = "z = { Color [\n  #000000,\n  #ffffff\n] }\nx = { Seq [Fm 1, Fm 2] | z }";
        let out = expand(src).unwrap();
        assert!(out.contains("Color [#000000, #ffffff]"), "{out}");
        assert!(out.contains("Seq [Fm 1, Fm 2]"), "{out}");
        assert!(!out.contains("color z"));
        assert_eq!(out.lines().count(), src.lines().count());
    }

    #[test]
    fn a_list_that_never_closes_is_said_by_name() {
        let said = expand("z = { Color [#000000 }\nx = { Fm 1 }").unwrap_err();
        assert!(format!("{said}").contains("`z = { Color"), "{said}");
    }

    #[test]
    fn a_dot_ends_a_colour_name() {
        let out = expand("z = { Color [#000000] }\nx = { Fm 1 | z.w | z }").unwrap();
        assert_eq!(out.matches("Color [#000000]").count(), 2, "{out}");
    }
}
