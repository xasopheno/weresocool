//! Rewrite a draw body from the pre-November-2026 syntax into the new one.
//!
//! MIGRATION ONLY. `migrate_grammar.lalrpop` parses the old language with
//! every expression kept as raw source text; this module turns that tree into
//! new syntax (see kintaro's `docs/DRAW.md`, section 9) and splices it back
//! into the body around the original separators, so `let` lines, layout and
//! the comments between ops survive. What cannot be carried over is reported
//! as a note for the caller to write above the def.

lalrpop_util::lalrpop_mod!(
    #[allow(clippy::all)]
    #[allow(dead_code)]
    migrate_grammar,
    "/draw/migrate_grammar.rs"
);

/// A point written as three expression texts.
#[derive(Debug, Clone)]
pub struct V3 {
    pub x: String,
    pub y: String,
    pub z: String,
}

/// A `Lerp` target, reduced to per-axis expression texts (`None` = zero).
#[derive(Debug, Clone)]
pub struct Anchor3 {
    pub c: [Option<String>; 3],
}

impl Anchor3 {
    pub fn zero() -> Self {
        Self { c: [None, None, None] }
    }
    pub fn axis(i: usize, e: String) -> Self {
        let mut a = Self::zero();
        a.c[i] = nonzero(e);
        a
    }
    pub fn full(x: String, y: String, z: String) -> Self {
        Self { c: [nonzero(x), nonzero(y), nonzero(z)] }
    }
    pub fn add(self, r: Anchor3, op: &str) -> Self {
        let mut out = Self::zero();
        for i in 0..3 {
            out.c[i] = match (&self.c[i], &r.c[i]) {
                (None, None) => None,
                (Some(a), None) => Some(a.clone()),
                (None, Some(b)) => Some(if op == "-" { format!("0 - {}", p(b)) } else { b.clone() }),
                (Some(a), Some(b)) => Some(format!("{a} {op} {}", if op == "-" { p(b) } else { b.clone() })),
            };
        }
        out
    }
    pub fn scale(self, k: &str) -> Self {
        let mut out = self;
        for c in out.c.iter_mut() {
            if let Some(e) = c {
                *e = format!("{} * {}", p(e), p(k));
            }
        }
        out
    }
}

/// One step of an old `Spawn { by: … }`.
#[derive(Debug, Clone)]
pub enum Inc {
    Move(&'static str, String),
    Dir(V3),
}

/// An old op.
#[derive(Debug, Clone)]
pub enum MOp {
    Point,
    Path(Vec<V3>),
    /// A one-argument op that carries over by name: `Xa`, `Rz`, `Sm`, `Lm`, …
    Move(&'static str, String),
    Cool(String),
    AtY(String),
    Smooth(String),
    /// Carried over verbatim: `Pin`, `AsIs`, `None`, `Tint(…)`, `Gradient(…)`,
    /// `Into(…)`, a bare draw name.
    Raw(String),
    Direction(V3),
    Mirror(char),
    ModSin { freq: String, amt: String },
    ModNoise(String),
    ModFlow { scale: String, seed: Option<String>, amt: String },
    ModConst { e: String, amt: String },
    Lerp { to: Anchor3, n: String },
    Spawn { n: String, by: Vec<Inc> },
    Echo { n: String, dt: String, decay: Option<String> },
    Stagger(String),
    Drag { over: String, n: String, dv: String },
    Each(Vec<MOp>),
    Jux(Vec<MOp>),
    Seq(Vec<Vec<MOp>>),
    Overlay(Vec<Vec<MOp>>),
    Alt(Vec<Vec<MOp>>),
    Iterate(String, Vec<MOp>),
    Every(String, Vec<MOp>),
    Sometimes(String, Vec<MOp>),
    Dropped(String),
}

/// A new op, before it becomes text. Structured so that a later old op
/// (`Stagger`, `Smooth`) can reach back and change an earlier one.
#[derive(Debug, Clone)]
enum NOp {
    Text(String),
    /// `Overlay n [rule]` / `Seq n [rule]`. `lm` is an `Lm` written straight
    /// after it, for a `Stagger` that turned it into a `Seq`.
    Counted { seq: bool, n: String, rule: Vec<NOp>, lm: Option<String>, kind: CountedKind },
    Written { seq: bool, items: Vec<Vec<NOp>> },
    /// An old `Path`, kept as points until we know whether a `Smooth` follows.
    Path(Vec<V3>),
}

#[derive(Debug, Clone, PartialEq)]
enum CountedKind {
    /// From `Lerp`: a straight line, so a `Smooth` only changes its count.
    Line,
    /// From `Path | Smooth`: a curve.
    Curve,
    Step,
}

pub(crate) fn strip_parens(s: &str) -> String {
    let t = s.trim();
    if t.starts_with('(') && t.ends_with(')') && matched_outer(t) {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

fn matched_outer(t: &str) -> bool {
    let mut depth = 0i32;
    for (i, c) in t.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != t.len() - 1 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn nonzero(e: String) -> Option<String> {
    let t = e.trim();
    if t == "0" || t == "0.0" || t == "0.00" {
        None
    } else {
        Some(t.to_string())
    }
}

/// Parenthesise an expression text unless it is already an atom.
fn p(s: &str) -> String {
    let t = s.trim();
    let atom = t.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '/')
        || (t.starts_with('(') && t.ends_with(')') && matched_outer(t))
        || (t.ends_with(')') && t.find('(').map_or(false, |i| {
            t[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && matched_outer(&t[i..])
        }));
    if atom && !t.contains('/') || is_rational(t) || (atom && t.starts_with('(')) {
        t.to_string()
    } else if atom && !t.contains(' ') && !t.contains('/') {
        t.to_string()
    } else {
        format!("({t})")
    }
}

fn is_rational(t: &str) -> bool {
    let mut it = t.split('/');
    matches!((it.next(), it.next(), it.next()), (Some(a), Some(b), None)
        if !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()))
}

fn neg(s: &str) -> String {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('-') {
        if rest.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/') {
            return rest.to_string();
        }
    }
    format!("-{}", p(t))
}

fn tuple(v: &V3) -> String {
    match nonzero(v.z.clone()) {
        None => format!("({}, {})", v.x, v.y),
        Some(z) => format!("({}, {}, {})", v.x, v.y, z),
    }
}

fn int_lit(s: &str) -> Option<usize> {
    s.trim().parse::<usize>().ok()
}

/// The count of an old expansion as written for `Overlay n [ … ]`.
fn count(n: &str) -> String {
    let t = n.trim();
    if t.chars().all(|c| c.is_ascii_digit()) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

struct Ctx {
    notes: Vec<String>,
}

fn inc_text(i: &Inc) -> String {
    match i {
        Inc::Move(name, e) => format!("{name} {e}"),
        Inc::Dir(v) => tuple(v),
    }
}

fn line_rule(to: &Anchor3) -> Vec<NOp> {
    let names = ["Xa", "Ya", "Za"];
    let set: Vec<usize> = (0..3).filter(|&i| to.c[i].is_some()).collect();
    match set.as_slice() {
        [] => vec![NOp::Text("AsIs".into())],
        [i] => vec![NOp::Text(format!("{} 0..{}", names[*i], to.c[*i].as_ref().unwrap()))],
        _ => {
            let get = |i: usize| to.c[i].clone().unwrap_or_else(|| "0".into());
            let end = if to.c[2].is_some() {
                format!("({}, {}, {})", get(0), get(1), get(2))
            } else {
                format!("({}, {})", get(0), get(1))
            };
            let start = if to.c[2].is_some() { "(0, 0, 0)" } else { "(0, 0)" };
            vec![NOp::Text(format!("{start}..{end}"))]
        }
    }
}

/// Turn the last expansion in `ops` into a `Seq` lasting `over` in all. False
/// if there was nothing to turn.
fn stagger(ops: &mut [NOp], over: &str) -> bool {
    for op in ops.iter_mut().rev() {
        match op {
            NOp::Counted { seq, n, lm, .. } => {
                *seq = true;
                *lm = Some(match int_lit(n) {
                    Some(k) if k > 1 => format!("{} / {}", p(over), k - 1),
                    _ => format!("{} / ({} - 1)", p(over), n.trim_matches(|c| c == '(' || c == ')')),
                });
                return true;
            }
            NOp::Written { seq: false, items } => {
                let mut any = false;
                for it in items.iter_mut() {
                    any |= stagger(it, over);
                }
                if any {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn convert(ops: &[MOp], ctx: &mut Ctx) -> Vec<NOp> {
    let mut out: Vec<NOp> = Vec::new();
    for op in ops {
        convert_one(op, &mut out, ctx, false);
    }
    out
}

/// Convert one old op, appending to `out`. `top` lets an `Echo` know it may
/// move to the front of the body.
fn convert_one(op: &MOp, out: &mut Vec<NOp>, ctx: &mut Ctx, top: bool) {
    let _ = top;
    match op {
        MOp::Point => {}
        MOp::Path(pts) => out.push(NOp::Path(pts.clone())),
        MOp::Move(name, e) => out.push(NOp::Text(format!("{name} {e}"))),
        MOp::Cool(e) => out.push(NOp::Text(format!("Warm {}", neg(e)))),
        MOp::AtY(e) => ctx.notes.push(format!("AtY {e} was dropped")),
        MOp::Raw(s) => out.push(NOp::Text(s.clone())),
        MOp::Direction(v) => out.push(NOp::Text(tuple(v))),
        MOp::Mirror(a) => out.push(NOp::Written {
            seq: false,
            items: vec![vec![NOp::Text("AsIs".into())], vec![NOp::Text(format!("{a}m -1"))]],
        }),
        MOp::ModSin { freq, amt } => {
            let a = format!("{} * sin({} * Note.t)", p(amt), p(freq));
            out.push(NOp::Text(format!("({a}, {a}, {a})")));
        }
        MOp::ModNoise(a) => out.push(NOp::Text(format!("Jitter {a}"))),
        MOp::ModFlow { scale, seed, amt } => out.push(NOp::Text(match seed {
            None => format!("Flow({scale}, {amt})"),
            Some(d) => format!("Flow({scale}, {amt}, {d})"),
        })),
        MOp::ModConst { e, amt } => {
            let a = format!("{} * {}", p(e), p(amt));
            out.push(NOp::Text(format!("({a}, {a}, {a})")));
        }
        MOp::Smooth(m) => {
            match out.last_mut() {
                Some(NOp::Path(pts)) => {
                    let pts = pts.clone();
                    out.pop();
                    let curve = pts.iter().map(tuple).collect::<Vec<_>>().join("..");
                    out.push(NOp::Counted {
                        seq: false,
                        n: count(m),
                        rule: vec![NOp::Text(curve)],
                        lm: None,
                        kind: CountedKind::Curve,
                    });
                }
                Some(NOp::Counted { n, kind, .. }) if *kind == CountedKind::Line => {
                    *n = count(m);
                }
                _ => ctx.notes.push(format!("Smooth {m} had no path before it and was dropped")),
            }
        }
        MOp::Lerp { to, n } => out.push(NOp::Counted {
            seq: false,
            n: count(n),
            rule: line_rule(to),
            lm: None,
            kind: CountedKind::Line,
        }),
        MOp::Spawn { n, by } => out.push(NOp::Counted {
            seq: false,
            n: count(n),
            rule: vec![NOp::Text(by.iter().map(inc_text).collect::<Vec<_>>().join(" | "))],
            lm: None,
            kind: CountedKind::Step,
        }),
        MOp::Echo { n, dt, decay } => out.push(NOp::Counted {
            seq: true,
            n: count(n),
            rule: vec![NOp::Text(match decay {
                Some(d) => format!("Sm {d}"),
                None => "AsIs".into(),
            })],
            lm: Some(dt.clone()),
            kind: CountedKind::Step,
        }),
        MOp::Stagger(over) => {
            if !stagger(out, over) {
                ctx.notes.push(format!("Stagger {over} had nothing to spread and was dropped"));
            }
        }
        MOp::Drag { over, n, dv } => out.push(NOp::Counted {
            seq: true,
            n: count(n),
            rule: vec![NOp::Text(format!("Za {} / {}", p(dv), p(n)))],
            lm: Some(format!("{} / {}", p(over), p(n))),
            kind: CountedKind::Step,
        }),
        MOp::Each(sub) => {
            for o in sub {
                convert_one(o, out, ctx, false);
            }
        }
        MOp::Jux(sub) => out.push(NOp::Written {
            seq: false,
            items: vec![vec![NOp::Text("AsIs".into())], convert(sub, ctx)],
        }),
        MOp::Overlay(layers) => out.push(NOp::Written {
            seq: false,
            items: layers.iter().map(|l| convert(l, ctx)).collect(),
        }),
        MOp::Seq(phases) => {
            ctx.notes.push(format!(
                "a Seq of {} shapes over time was cut to its first; switch draws in the score instead",
                phases.len()
            ));
            if let Some(first) = phases.first() {
                let first: Vec<MOp> = first.iter().filter(|o| !matches!(o, MOp::Move("Lm", _))).cloned().collect();
                out.extend(convert(&first, ctx));
            }
        }
        // Per-note choices become copies counted 1 or 0: `Overlay g [AsIs]`
        // keeps the figure when `g` is 1 and empties it when `g` is 0, so a
        // branch gated that way draws only on the notes it belongs to.
        MOp::Alt(branches) => {
            let k = branches.len();
            let items = branches
                .iter()
                .enumerate()
                .map(|(i, b)| gated(&format!("max(0, 1 - abs(Wrap(Count, {k}) - {i}))"), convert(b, ctx)))
                .collect();
            out.push(NOp::Written { seq: false, items });
        }
        MOp::Every(n, sub) => {
            let g = format!("max(0, 1 - Wrap(Count, {}))", n);
            out.push(NOp::Written {
                seq: false,
                items: vec![gated(&g, convert(sub, ctx)), gated(&format!("1 - {}", g), vec![])],
            });
        }
        MOp::Sometimes(pr, sub) => {
            let g = format!("floor({} + Rand(7))", pr);
            out.push(NOp::Written {
                seq: false,
                items: vec![gated(&g, convert(sub, ctx)), gated(&format!("1 - {}", g), vec![])],
            });
        }
        MOp::Iterate(n, sub) => match int_lit(n) {
            Some(k) if k <= 16 => {
                for _ in 0..k {
                    out.extend(convert(sub, ctx));
                }
            }
            _ => {
                ctx.notes.push(format!("Iterate {n} was cut to one pass"));
                out.extend(convert(sub, ctx));
            }
        },
        MOp::Dropped(what) => ctx.notes.push(format!("{what} was dropped")),
    }
}

fn gated(g: &str, rest: Vec<NOp>) -> Vec<NOp> {
    let mut v = vec![NOp::Text(format!("Overlay ({g}) [AsIs]"))];
    v.extend(rest);
    v
}

fn render(ops: &[NOp]) -> Vec<String> {
    let mut v = Vec::new();
    for op in ops {
        match op {
            NOp::Text(s) => v.push(s.clone()),
            NOp::Path(pts) => {
                let items = pts.iter().map(tuple).collect::<Vec<_>>().join(", ");
                v.push(format!("Overlay [{items}]"));
            }
            NOp::Counted { seq, n, rule, lm, .. } => {
                let word = if *seq { "Seq" } else { "Overlay" };
                v.push(format!("{word} {n} [{}]", render(rule).join(" | ")));
                if let Some(l) = lm {
                    v.push(format!("Lm {l}"));
                }
            }
            NOp::Written { seq, items } => {
                let word = if *seq { "Seq" } else { "Overlay" };
                let parts: Vec<String> = items
                    .iter()
                    .map(|it| {
                        let r = render(it);
                        if r.is_empty() { "AsIs".to_string() } else { r.join(" | ") }
                    })
                    .collect();
                v.push(format!("{word} [{}]", parts.join(", ")));
            }
        }
    }
    v
}

/// The result of migrating one body.
pub struct Migrated {
    pub body: String,
    pub notes: Vec<String>,
}

/// Blank `let` lines (keeping byte offsets) so the old grammar, which never
/// saw them, can parse what follows.
fn blank_lets(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        if line.trim_start().starts_with("let ") {
            for c in line.chars() {
                out.push(if c == '\n' { '\n' } else { ' ' });
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Migrate one draw body (the text between the braces).
pub fn migrate_body(body: &str) -> Result<Migrated, String> {
    let blanked = blank_lets(body);
    if blanked.trim().is_empty() {
        return Ok(Migrated { body: body.to_string(), notes: vec![] });
    }
    let ops = migrate_grammar::BodyParser::new()
        .parse(&blanked, &blanked)
        .map_err(|e| format!("{e:?}"))?;
    let mut ctx = Ctx { notes: Vec::new() };

    // Convert each top-level op on its own so it keeps its separator.
    let mut groups: Vec<Vec<NOp>> = Vec::new();
    let mut flat: Vec<NOp> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    let mut front_after: Option<usize> = None; // index in `flat` after which a moved Echo goes
    let mut moved: Vec<NOp> = Vec::new();
    for (i, (_, op, _)) in ops.iter().enumerate() {
        match op {
            // An Echo at the top level copies the finished figure; written
            // first it copies the note's mark instead, and every later op
            // builds the figure from each copy — the same picture, without
            // `Sm` pulling the copies in toward the note. It cannot move past
            // a `Pick`, which keeps only one mark.
            MOp::Echo { .. } => {
                let mut tmp = Vec::new();
                convert_one(op, &mut tmp, &mut ctx, true);
                moved.extend(tmp);
                groups.push(vec![]);
            }
            MOp::Stagger(_) | MOp::Smooth(_) => {
                // These reach back into what came before.
                convert_one(op, &mut flat, &mut ctx, true);
                groups.push(vec![]);
            }
            _ => {
                if matches!(op, MOp::Move("Pick", _)) {
                    front_after = Some(flat.len() + 1);
                }
                let before = flat.len();
                convert_one(op, &mut flat, &mut ctx, true);
                for _ in before..flat.len() {
                    owner.push(i);
                }
                groups.push(vec![]);
            }
        }
        // keep `owner` the same length as `flat` (Smooth may pop and push)
        while owner.len() < flat.len() {
            owner.push(i);
        }
        owner.truncate(flat.len());
    }
    if !moved.is_empty() {
        let at = front_after.unwrap_or(0).min(flat.len());
        let o = if at < owner.len() { owner[at] } else { owner.last().copied().unwrap_or(0) };
        for (k, m) in moved.into_iter().enumerate() {
            flat.insert(at + k, m);
            owner.insert(at + k, o);
        }
    }
    let _ = groups;

    // Render, remembering which original op each new op came from.
    let mut pieces: Vec<(usize, String)> = Vec::new();
    for (k, op) in flat.iter().enumerate() {
        for s in render(std::slice::from_ref(op)) {
            pieces.push((owner[k], s));
        }
    }

    let starts: Vec<usize> = ops.iter().map(|(l, _, _)| *l).collect();
    let ends: Vec<usize> = ops.iter().map(|(_, _, r)| *r).collect();
    let mut out = String::new();
    out.push_str(&body[..starts[0]]);
    let mut prev: Option<usize> = None;
    for (o, s) in &pieces {
        match prev {
            None => {}
            Some(q) if q == *o => out.push_str(" | "),
            Some(_) => {
                // the separator that stood before this op in the source
                let sep = &body[ends[o - 1]..starts[*o]];
                if *o >= 1 && sep.contains('|') {
                    out.push_str(sep);
                } else {
                    out.push_str(" | ");
                }
            }
        }
        out.push_str(s);
        prev = Some(*o);
    }
    if pieces.is_empty() {
        out.push_str("AsIs");
    }
    out.push_str(&body[*ends.last().unwrap()..]);
    Ok(Migrated { body: out, notes: ctx.notes })
}

/// Every draw body in a source file: `draw name(…)? = { … }` and inline
/// `| draw { … }`. Returns (body start, body end) byte ranges and the byte
/// where the line holding the opening keyword starts.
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
        if b[i..].starts_with(b"draw")
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
            && b.get(i + 4).map_or(false, |&n| !(n.is_ascii_alphanumeric() || n == b'_'))
        {
            // find the `{` that opens the body, allowing `draw name(…) =` or `draw`
            let mut j = i + 4;
            let rest = &src[j..];
            let open = if let Some(off) = rest.find('{') {
                let head = &rest[..off];
                let top = src[line_start..i].trim().is_empty();
                let ok_top = top && head.contains('=') && !head.contains('\n') && !head.contains('|');
                let ok_inline = head.trim().is_empty() && src[line_start..i].contains('|');
                if ok_top || ok_inline { Some(j + off) } else { None }
            } else {
                None
            };
            if let Some(o) = open {
                if let Some(close) = crate::dsl_extract::find_matching_brace(b, o) {
                    out.push((o + 1, close, line_start));
                    i = close + 1;
                    continue;
                }
            }
            j += 0;
            let _ = j;
        }
        i += 1;
    }
    out
}

/// Migrate every draw body in a source file. Returns the new text, the notes
/// (with the line each belongs to) and the bodies that failed to parse.
pub fn migrate_source(src: &str) -> (String, Vec<String>, Vec<String>) {
    let bodies = find_bodies(src);
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    let mut notes_all = Vec::new();
    let mut fails = Vec::new();
    // notes go above the line that holds the keyword
    let mut pending: Vec<(usize, Vec<String>)> = Vec::new();
    let mut replaced: Vec<(usize, usize, String)> = Vec::new();
    for (s, e, ls) in bodies {
        let body = &src[s..e];
        match migrate_body(body) {
            Ok(m) => {
                if !m.notes.is_empty() {
                    pending.push((ls, m.notes.clone()));
                    notes_all.extend(m.notes);
                }
                replaced.push((s, e, m.body));
            }
            Err(err) => fails.push(format!("{}: {}", body.trim().chars().take(80).collect::<String>(), err)),
        }
    }
    let mut events: Vec<(usize, u8, usize, String)> = Vec::new();
    for (ls, notes) in pending {
        let indent: String = src[ls..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let text: String = notes.iter().map(|n| format!("{indent}-- draw migration: {n}\n")).collect();
        events.push((ls, 0, ls, text));
    }
    for (s, e, body) in replaced {
        events.push((s, 1, e, body));
    }
    events.sort_by_key(|(p, k, _, _)| (*p, *k));
    for (pos, _, end, text) in events {
        if pos < cursor {
            continue;
        }
        out.push_str(&src[cursor..pos]);
        out.push_str(&text);
        cursor = if end > pos { end } else { pos };
    }
    out.push_str(&src[cursor..]);
    (out, notes_all, fails)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> String {
        migrate_body(s).unwrap().body
    }

    #[test]
    fn flower() {
        assert_eq!(
            m(" Point | Xa(0.04) | Spawn { n: 4, by: Rz(1/4) } | Each(Point | Lerp { to: Direction(0.05, 0.028, 0), n: 4 }) | Modulate(Noise { scale: 4 }, 0.006) "),
            " Xa 0.04 | Overlay 4 [Rz 1/4] | Overlay 4 [(0, 0)..(0.05, 0.028)] | Jitter 0.006 "
        );
    }

    #[test]
    fn stem() {
        assert_eq!(
            m(" Point | Lerp { to: Direction(Note.x, 0.15 - Note.y, 0), n: 24 } "),
            " Overlay 24 [(0, 0)..(Note.x, 0.15 - Note.y)] "
        );
    }

    #[test]
    fn arch() {
        assert_eq!(
            m(" Path [ (-0.18, -0.04), (0, 0.08 + Note.y * 0.1), (0.18, -0.04) ] | Smooth(24) "),
            " Overlay 24 [(-0.18, -0.04)..(0, 0.08 + Note.y * 0.1)..(0.18, -0.04)] "
        );
    }

    #[test]
    fn layout_and_lets_survive() {
        let src = "\n    let h = 0.3\n    Point\n    | Ya(-0.85)\n    -- a comment\n    | Lerp { to: Ya(h), n: 64 }\n";
        assert_eq!(m(src), "\n    let h = 0.3\n    Ya -0.85\n    -- a comment\n    | Overlay 64 [Ya 0..h]\n");
    }

    #[test]
    fn echo_moves_to_the_front() {
        assert_eq!(
            m(" Point | Lerp { to: Xa(0.3), n: 8 } | Echo { n: 3, dt: 0.05, decay: 0.6 } "),
            " Seq 3 [Sm 0.6] | Lm 0.05 | Overlay 8 [Xa 0..0.3] "
        );
    }

    #[test]
    fn stagger_turns_the_expansion_into_a_seq() {
        assert_eq!(
            m(" Point | Lerp { to: Ya(0.3), n: 13 } | Stagger { over: 0.6 } "),
            " Seq 13 [Ya 0..0.3] | Lm 0.6 / 12 "
        );
    }

    #[test]
    fn alt_becomes_gated_copies() {
        assert_eq!(
            m(" Point | Alt [ Xa 0.1, Ya 0.2 ] "),
            " Overlay [Overlay (max(0, 1 - abs(Wrap(Count, 2) - 0))) [AsIs] | Xa 0.1, Overlay (max(0, 1 - abs(Wrap(Count, 2) - 1))) [AsIs] | Ya 0.2] "
        );
    }

    #[test]
    fn mirror_and_cool() {
        assert_eq!(m(" Point | Mirror(X) | Cool(0.3) "), " Overlay [AsIs, Xm -1] | Warm -0.3 ");
    }
}
