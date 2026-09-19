//! The old spellings, printed the one way. `weresocool fmt` is how a piece
//! moves: the grammar still reads every form below, the printer writes
//! only the canonical one, and a def's text is rewritten token by token,
//! comments and strings untouched.
//!
//! | old | printed |
//! |---|---|
//! | `Tm` `Ta` `Gain` `Length` `PanM` `PanA` | `Fm` `Fa` `Gm` `Lm` `Pm` `Pa` |
//! | `Sequence` `ModulateBy` `Triangle` `Pulse` `LowPass` `HighPass` `BandPass` | `Seq` `ModBy` `Tri` `Square` `Lowpass` `Highpass` `Bandpass` |
//! | `Reverb 1` | `Reverb { mix: 1 }` |
//! | `Lowpass 30 1` | `Lowpass { cutoff: 30, q: 1 }` |
//! | `x ~ Lfo { … }` | `Lfo { base: x, … }` |
//! | `Mod { on: Fm, … }` | `Fm Lfo { base: 1, … }` (`base: 0` for `Fa`, `Pa`) |
//! | `At { x: a, y: b, z: c }` | `Xa a \| Ya b \| Za c-1 \| Binaural` |
//! | `O[ (f, a, g, p), … ]` | `Overlay [ {f, a, g, p}, … ]` |

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Word,
    Num,
    Punct,
    Ws,
    Comment,
    Str,
}

#[derive(Clone, Debug)]
struct Tok {
    kind: Kind,
    text: String,
}

fn lex(src: &str) -> Vec<Tok> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let push = |out: &mut Vec<Tok>, kind: Kind, s: &str| out.push(Tok { kind, text: s.to_string() });
    while i < b.len() {
        let c = b[i] as char;
        let rest = &src[i..];
        if rest.starts_with("--") || rest.starts_with("//") {
            let end = rest.find('\n').map(|e| i + e).unwrap_or(b.len());
            push(&mut out, Kind::Comment, &src[i..end]);
            i = end;
        } else if c == '"' || c == '`' {
            let close = src[i + 1..].find(c).map(|e| i + 1 + e + 1).unwrap_or(b.len());
            push(&mut out, Kind::Str, &src[i..close]);
            i = close;
        } else if c.is_whitespace() {
            let mut e = i;
            while e < b.len() && (b[e] as char).is_whitespace() {
                e += 1;
            }
            push(&mut out, Kind::Ws, &src[i..e]);
            i = e;
        } else if c.is_ascii_digit() || (c == '-' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit()) {
            let mut e = i + 1;
            while e < b.len() && (b[e] as char).is_ascii_digit() {
                e += 1;
            }
            // `3/2` is one number, so is `1.5`; `1..2` is not.
            if e < b.len() && b[e] == b'/' && e + 1 < b.len() && (b[e + 1] as char).is_ascii_digit() {
                e += 1;
                while e < b.len() && (b[e] as char).is_ascii_digit() {
                    e += 1;
                }
            } else if e < b.len() && b[e] == b'.' && e + 1 < b.len() && (b[e + 1] as char).is_ascii_digit() {
                e += 1;
                while e < b.len() && (b[e] as char).is_ascii_digit() {
                    e += 1;
                }
            }
            push(&mut out, Kind::Num, &src[i..e]);
            i = e;
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut e = i + 1;
            while e < b.len() && ((b[e] as char).is_ascii_alphanumeric() || b[e] == b'_' || b[e] == b'.') {
                e += 1;
            }
            push(&mut out, Kind::Word, &src[i..e]);
            i = e;
        } else if rest.starts_with("->") || rest.starts_with("..") || rest.starts_with("++") {
            push(&mut out, Kind::Punct, &src[i..i + 2]);
            i += 2;
        } else {
            push(&mut out, Kind::Punct, &src[i..i + 1]);
            i += 1;
        }
    }
    out
}

fn sig(toks: &[Tok], mut i: usize) -> Option<usize> {
    while i < toks.len() {
        if !matches!(toks[i].kind, Kind::Ws | Kind::Comment) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn sig_back(toks: &[Tok], i: usize) -> Option<usize> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        if !matches!(toks[j].kind, Kind::Ws | Kind::Comment) {
            return Some(j);
        }
    }
    None
}

/// Index of the token closing the bracket opened at `open`.
fn matching(toks: &[Tok], open: usize) -> Option<usize> {
    let (o, c) = match toks[open].text.as_str() {
        "{" => ("{", "}"),
        "[" => ("[", "]"),
        "(" => ("(", ")"),
        _ => return None,
    };
    let mut depth = 0;
    for (k, t) in toks.iter().enumerate().skip(open) {
        if t.kind == Kind::Punct {
            if t.text == o {
                depth += 1;
            } else if t.text == c {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
        }
    }
    None
}

fn alias(w: &str) -> Option<&'static str> {
    Some(match w {
        "Tm" => "Fm",
        "Ta" => "Fa",
        "Gain" => "Gm",
        "Length" => "Lm",
        "PanM" => "Pm",
        "PanA" => "Pa",
        "Sequence" => "Seq",
        "ModulateBy" => "ModBy",
        "Triangle" => "Tri",
        "Pulse" => "Square",
        "LowPass" => "Lowpass",
        "HighPass" => "Highpass",
        "BandPass" => "Bandpass",
        _ => return None,
    })
}

fn text_of(toks: &[Tok]) -> String {
    toks.iter().map(|t| t.text.as_str()).collect()
}

/// `key: value, key: value` pairs of a block's inside, values kept as text.
fn pairs(toks: &[Tok]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let mut items: Vec<&[Tok]> = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        if t.kind == Kind::Punct {
            match t.text.as_str() {
                "{" | "[" | "(" => depth += 1,
                "}" | "]" | ")" => depth -= 1,
                "," if depth == 0 => {
                    items.push(&toks[start..k]);
                    start = k + 1;
                }
                _ => {}
            }
        }
    }
    items.push(&toks[start..]);
    for item in items {
        let Some(colon) = item.iter().position(|t| t.kind == Kind::Punct && t.text == ":") else { continue };
        let key = text_of(&item[..colon]).trim().to_string();
        let value = text_of(&item[colon + 1..]).trim().to_string();
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

fn minus_one(v: &str) -> String {
    let v = v.trim();
    if let Some((n, d)) = v.split_once('/') {
        if let (Ok(n), Ok(d)) = (n.parse::<i64>(), d.parse::<i64>()) {
            let r = num_rational::Rational64::new(n - d, d);
            return if *r.denom() == 1 { r.numer().to_string() } else { format!("{}/{}", r.numer(), r.denom()) };
        }
    }
    if let Ok(n) = v.parse::<i64>() {
        return (n - 1).to_string();
    }
    if v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
        return format!("{v} - 1");
    }
    format!("({v}) - 1")
}

/// One rewrite of the token stream; `None` when nothing applies.
fn step(toks: &[Tok]) -> Option<Vec<Tok>> {
    let word = |i: usize, w: &str| toks.get(i).is_some_and(|t| t.kind == Kind::Word && t.text == w);
    let punct = |i: usize, p: &str| toks.get(i).is_some_and(|t| t.kind == Kind::Punct && t.text == p);
    let num = |i: usize| toks.get(i).is_some_and(|t| t.kind == Kind::Num);
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let splice = |out: &mut Vec<Tok>, text: &str| out.push(Tok { kind: Kind::Word, text: text.to_string() });
    while i < toks.len() {
        let t = &toks[i];
        if t.kind == Kind::Word {
            // `Reverb 1` → `Reverb { mix: 1 }`
            if t.text == "Reverb" {
                if let Some(n) = sig(toks, i + 1).filter(|n| num(*n)) {
                    splice(&mut out, &format!("Reverb {{ mix: {} }}", toks[n].text));
                    out.extend_from_slice(&toks[n + 1..]);
                    return Some(out);
                }
            }
            // `Lowpass 30 1` → `Lowpass { cutoff: 30, q: 1 }`
            if matches!(t.text.as_str(), "Lowpass" | "Highpass" | "Bandpass") {
                if let Some(n1) = sig(toks, i + 1).filter(|n| num(*n)) {
                    let n2 = sig(toks, n1 + 1).filter(|n| num(*n));
                    let q = n2.map(|n| toks[n].text.clone()).unwrap_or_else(|| "1".to_string());
                    splice(&mut out, &format!("{} {{ cutoff: {}, q: {} }}", t.text, toks[n1].text, q));
                    out.extend_from_slice(&toks[n2.unwrap_or(n1) + 1..]);
                    return Some(out);
                }
            }
            // `Mod { on: Fm, … }` → `Fm Lfo { base: 1, … }`
            if t.text == "Mod" {
                if let Some(open) = sig(toks, i + 1).filter(|o| punct(*o, "{")) {
                    if let Some(close) = matching(toks, open) {
                        let kv = pairs(&toks[open + 1..close]);
                        let on = kv.iter().find(|(k, _)| k == "on").map(|(_, v)| alias(v).unwrap_or(v.as_str()).to_string());
                        if let Some(on) = on {
                            let base = if matches!(on.as_str(), "Fa" | "Pa") { "0" } else { "1" };
                            let rest: Vec<String> = kv.iter().filter(|(k, _)| k != "on").map(|(k, v)| format!("{k}: {v}")).collect();
                            splice(&mut out, &format!("{on} Lfo {{ base: {base}, {} }}", rest.join(", ")));
                            out.extend_from_slice(&toks[close + 1..]);
                            return Some(out);
                        }
                    }
                }
            }
            // `At { x: a, y: b, z: c }` → `Xa a | Ya b | Za c-1 | Binaural`
            if t.text == "At" {
                if let Some(open) = sig(toks, i + 1).filter(|o| punct(*o, "{")) {
                    if let Some(close) = matching(toks, open) {
                        let kv = pairs(&toks[open + 1..close]);
                        let mut parts = Vec::new();
                        for (k, v) in &kv {
                            match k.as_str() {
                                "x" => parts.push(format!("Xa {v}")),
                                "y" => parts.push(format!("Ya {v}")),
                                "z" => parts.push(format!("Za {}", minus_one(v))),
                                _ => {}
                            }
                        }
                        parts.push("Binaural".to_string());
                        splice(&mut out, &parts.join(" | "));
                        out.extend_from_slice(&toks[close + 1..]);
                        return Some(out);
                    }
                }
            }
            // `O[ (f, a, g, p), … ]` → `Overlay [ {f, a, g, p}, … ]`
            if t.text == "O" && punct(i + 1, "[") {
                if let Some(close) = matching(toks, i + 1) {
                    let mut inner: Vec<Tok> = toks[i + 2..close].to_vec();
                    let mut depth = 0;
                    for tok in inner.iter_mut() {
                        if tok.kind == Kind::Punct {
                            match tok.text.as_str() {
                                "(" if depth == 0 => {
                                    tok.text = "{".into();
                                    depth += 1;
                                }
                                ")" if depth == 1 => {
                                    tok.text = "}".into();
                                    depth -= 1;
                                }
                                "(" => depth += 1,
                                ")" => depth -= 1,
                                _ => {}
                            }
                        }
                    }
                    splice(&mut out, "Overlay");
                    out.push(Tok { kind: Kind::Ws, text: " ".into() });
                    out.push(Tok { kind: Kind::Punct, text: "[".into() });
                    out.extend(inner);
                    out.push(Tok { kind: Kind::Punct, text: "]".into() });
                    out.extend_from_slice(&toks[close + 1..]);
                    return Some(out);
                }
            }
            if let Some(a) = alias(&t.text) {
                out.push(Tok { kind: Kind::Word, text: a.into() });
                out.extend_from_slice(&toks[i + 1..]);
                return Some(out);
            }
        }
        // `x ~ Lfo { … }` → `Lfo { base: x, … }`
        if t.kind == Kind::Punct && t.text == "~" {
            if let (Some(lfo), Some(b)) = (sig(toks, i + 1).filter(|l| word(*l, "Lfo")), sig_back(toks, i)) {
                if let Some(open) = sig(toks, lfo + 1).filter(|o| punct(*o, "{")) {
                    // The base: one token, or a parenthesized group.
                    let base_start = if punct(b, ")") { toks[..=b].iter().rposition(|t| t.kind == Kind::Punct && t.text == "(").unwrap_or(b) } else { b };
                    let base = text_of(&toks[base_start..=b]);
                    out.truncate(base_start);
                    splice(&mut out, &format!("Lfo {{ base: {base}, "));
                    let after = sig(toks, open + 1).unwrap_or(open + 1);
                    out.extend_from_slice(&toks[after..]);
                    return Some(out);
                }
            }
        }
        out.push(t.clone());
        i += 1;
    }
    None
}

/// A def's text with every old spelling rewritten.
pub fn modernize(src: &str) -> String {
    let mut toks = lex(src);
    for _ in 0..10_000 {
        match step(&toks) {
            // A rewrite splices text in as one token; lex it again so the
            // next rewrite sees inside it (`shape: Triangle` in a `Mod`).
            Some(next) => toks = lex(&text_of(&next)),
            None => break,
        }
    }
    text_of(&toks)
}

#[cfg(test)]
mod tests {
    use super::modernize;

    #[test]
    fn aliases_become_the_one_spelling() {
        assert_eq!(modernize("Tm 1 | Ta 2 | Gain 3 | Length 4 | PanM 5 | PanA 6 | Triangle | Pulse | LowPass { cutoff: 1, q: 1 }"),
                   "Fm 1 | Fa 2 | Gm 3 | Lm 4 | Pm 5 | Pa 6 | Tri | Square | Lowpass { cutoff: 1, q: 1 }");
        assert_eq!(modernize("Sequence [Tm 1, Tm 9/8] | ModulateBy [Tm 1]"), "Seq [Fm 1, Fm 9/8] | ModBy [Fm 1]");
        assert_eq!(modernize("-- Tm stays in a comment\n#tag | \"Tm\""), "-- Tm stays in a comment\n#tag | \"Tm\"");
        assert_eq!(modernize("timing = { Tm 1 }"), "timing = { Fm 1 }", "a name that starts like an alias is not one");
    }

    #[test]
    fn positional_blocks_become_blocks() {
        assert_eq!(modernize("Reverb 1 | Lowpass 30 1 | Highpass 12"), "Reverb { mix: 1 } | Lowpass { cutoff: 30, q: 1 } | Highpass { cutoff: 12, q: 1 }");
        assert_eq!(modernize("Reverb { mix: 1/2 } | Lowpass { cutoff: 30, q: 1 }"), "Reverb { mix: 1/2 } | Lowpass { cutoff: 30, q: 1 }");
    }

    #[test]
    fn the_old_modulation_spellings_become_lfo_blocks() {
        assert_eq!(modernize("Delay { time: 1/8 ~ Lfo { rate: 1/4, depth: 1/64 } }"), "Delay { time: Lfo { base: 1/8, rate: 1/4, depth: 1/64 } }");
        assert_eq!(modernize("Fm (1 + k) ~ Lfo { rate: 1, depth: 1 }"), "Fm Lfo { base: (1 + k), rate: 1, depth: 1 }");
        assert_eq!(modernize("Mod { on: Fm, rate: 1/4, depth: 1/16 } | Mod { on: Pa, rate: 1, depth: 1, shape: Tri }"),
                   "Fm Lfo { base: 1, rate: 1/4, depth: 1/16 } | Pa Lfo { base: 0, rate: 1, depth: 1, shape: Tri }");
    }

    #[test]
    fn at_and_o_become_slots_and_overlay() {
        assert_eq!(modernize("At { x: 1/2, y: 0, z: 3/2 }"), "Xa 1/2 | Ya 0 | Za 1/2 | Binaural");
        assert_eq!(modernize("At { x: 1, z: far }"), "Xa 1 | Za far - 1 | Binaural");
        assert_eq!(modernize("O[\n  (3/2, 0, 1, 1),\n  (1/1, 2, 1/2, -1),\n]"), "Overlay [\n  {3/2, 0, 1, 1},\n  {1/1, 2, 1/2, -1},\n]");
    }
}
