//! Parameterized-def expansion (monomorphization). See
//! `docs/dsl-params-design.md`.
//!
//! A source→source transform run BEFORE the per-DSL preprocessors: a
//! parameterized template `warp glow(amp, decay) = { … }` plus a call
//! `| glow(0.01, 0.9)` become a specialized def `warp glow__<hash> = { … }`
//! (params textually substituted, parenthesized) and a bare reference
//! `| glow__<hash>`. The grammars/ASTs/codegen never learn params exist.
//!
//! Scope: `warp` / `draw` / `surface` templates (wgsl lives in weresocool and
//! is out of scope). Positional args only in v1.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::dsl_extract::{
    find_matching_brace, find_matching_paren, is_ident_byte, is_ident_start, matches_keyword,
    skip_ws,
};

/// Fixpoint backstop — bounds recursion / fan-out so a missing base case
/// reports an error instead of hanging.
const MAX_EXPANSIONS: usize = 4096;
const KEYWORDS: [&str; 3] = ["warp", "draw", "surface"];

#[derive(Debug, Clone)]
struct Template {
    keyword: String,
    params: Vec<String>,
    /// Text between the params `)` and the body `{` — reproduces ` <mode> = `.
    header_tail: String,
    body: String,
}

struct CallSite {
    name: String,
    args: Vec<String>,
    /// Byte span of `name(args)` in the working source.
    span: (usize, usize),
    /// Where each argument's text sits in the working source.
    arg_spans: Vec<(usize, usize)>,
}

/// Where the text of an expanded source came from, byte for byte.
///
/// Expansion moves text: a template's header is cut out, a library word is
/// replaced by its body. A tweak slider must write its number back to the
/// file AS WRITTEN, so every byte of the output remembers the byte of the
/// input it is a copy of, if it is one.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    /// Input offset of each output byte, or [`Origin::NONE`] for text the
    /// expansion made up (a library body, a specialization's name).
    at: Vec<u32>,
    /// `0`, or 1 + an index into `tags`: this byte arrived as an argument.
    tag: Vec<u16>,
    /// `"gamma k"` — the word called and the parameter the argument filled.
    tags: Vec<String>,
}

impl Origin {
    const NONE: u32 = u32::MAX;

    fn identity(len: usize) -> Self {
        Origin { at: (0..len as u32).collect(), tag: vec![0; len], tags: Vec::new() }
    }

    fn tag_id(&mut self, label: String) -> u16 {
        if let Some(i) = self.tags.iter().position(|t| *t == label) {
            return i as u16 + 1;
        }
        self.tags.push(label);
        self.tags.len() as u16
    }

    /// The input span that output bytes `a..b` are a straight copy of, and —
    /// when they arrived as an argument to a word — which word and which
    /// parameter. `None` when any of it was made up or it is not one run.
    pub fn of(&self, a: usize, b: usize) -> Option<((usize, usize), Option<&str>)> {
        if a >= b || b > self.at.len() {
            return None;
        }
        let start = self.at[a];
        for (k, i) in (a..b).enumerate() {
            if self.at[i] == Self::NONE || self.at[i] != start + k as u32 {
                return None;
            }
        }
        let label = match self.tag[a] {
            0 => None,
            t => self.tags.get(t as usize - 1).map(String::as_str),
        };
        Some(((start as usize, start as usize + (b - a)), label))
    }
}

/// Expand all parameterized defs + their call sites. Returns the transformed
/// source (templates removed, specializations appended, calls rewritten to bare
/// refs). Fast no-op path when the source declares no parameterized defs.
pub fn expand(source: &str) -> Result<String, String> {
    expand_mapped(source).map(|(s, _)| s)
}

/// [`expand`], and where each byte of the result came from.
pub fn expand_mapped(source: &str) -> Result<(String, Origin), String> {
    // The surface (`Draw { … }`, `name = { Draw { … } }`) read into the
    // spelling everything below takes. Same length, so `Origin` is unmoved.
    let lowered = crate::draw_warp_ops::lower(source);
    let source = lowered.as_str();
    let (mut src, mut templates, cut) = extract_templates(source)?;
    // The library: built-in templates, taken only where the piece has not
    // used the name itself — its own def (of any kind) wins.
    for (name, t) in prelude() {
        if !templates.contains_key(name) && !defines_name(source, name) {
            templates.insert(name.clone(), t.clone());
        }
    }
    if templates.is_empty() {
        return Ok((source.to_string(), Origin::identity(source.len())));
    }
    // Template headers were cut out: what is left keeps its old offsets.
    let mut origin = Origin::default();
    let mut cur = 0;
    for (s, e) in cut.iter().chain(std::iter::once(&(source.len(), source.len()))) {
        origin.at.extend(cur as u32..*s as u32);
        cur = *e;
    }
    origin.tag = vec![0; origin.at.len()];
    debug_assert_eq!(origin.at.len(), src.len());

    // `Unseen`: a voice that is heard and puts no marks down. A word of the
    // language, read here as the library's `unseen()` so it works on a voice
    // and inside a `Draw { }` alike.
    if templates.contains_key("unseen") {
        // in the bodies of defs that take arguments too: they are written
        // out later, from here
        for t in templates.values_mut() {
            let mut from = 0;
            while let Some(at) = find_word(&t.body, "Unseen", from) {
                t.body.replace_range(at..at + 6, "unseen()");
                from = at + 8;
            }
        }
        let mut from = 0;
        while let Some(at) = find_word(&src, "Unseen", from) {
            let call = "unseen()";
            let mut o: Vec<u32> = origin.at[at..at + 6].to_vec();
            o.extend([Origin::NONE, Origin::NONE]);
            origin.at.splice(at..at + 6, o);
            origin.tag.splice(at..at + 6, std::iter::repeat(0).take(call.len()));
            src.replace_range(at..at + 6, call);
            from = at + call.len();
        }
    }

    let mut generated: HashSet<String> = HashSet::new();
    for _ in 0..MAX_EXPANSIONS {
        let Some(call) = find_call(&src, &templates) else {
            return Ok((src, origin));
        };
        let t = &templates[&call.name];
        if call.args.len() != t.params.len() {
            return Err(format!(
                "parameterized `{}` expects {} arg(s), got {}",
                call.name,
                t.params.len(),
                call.args.len()
            ));
        }
        // A WARP WITH NO SOURCE IS A FRAGMENT: a run of ops with a name. It
        // is spliced where it is called, so its numbers are still tweak
        // knobs and the feedback lint still sees a `Decay` or a `Knee` in
        // it. (A warp that begins with a source is a whole image, and is
        // specialized into its own def below.)
        // A draw called from INSIDE a draw is a fragment too: its ops join
        // the chain it was called in. (Called on a voice, it is a def with
        // a name the voice can route to, and is specialized below.)
        if is_warp_fragment(t) || (t.keyword == "draw" && inside_draw(&src, call.span.0)) {
            let (body, pastes) = substitute_mapped(&body_to_splice(t), &t.params, &call.args);
            // An argument's text keeps pointing at where it was written, and
            // says which parameter it filled — so a number written in a call
            // is as much a knob as one written on a primitive.
            let mut at = vec![Origin::NONE; body.len()];
            let mut tag = vec![0u16; body.len()];
            for (out, arg) in pastes {
                let (a, b) = call.arg_spans[arg];
                let id = origin.tag_id(format!("{} {}", call.name, t.params[arg]));
                for k in 0..b - a {
                    at[out + k] = origin.at[a + k];
                    tag[out + k] = if origin.tag[a + k] != 0 { origin.tag[a + k] } else { id };
                }
            }
            origin.at.splice(call.span.0..call.span.1, at);
            origin.tag.splice(call.span.0..call.span.1, tag);
            src.replace_range(call.span.0..call.span.1, &body);
            continue;
        }
        let spec = format!("{}__{}", call.name, hash_args(&call.name, &call.args));
        // Generate the specialization once per unique (name, args); its own body
        // may contain further calls, expanded on later iterations.
        if generated.insert(spec.clone()) {
            let body = substitute(&t.body, &t.params, &call.args);
            let kw = if t.keyword.is_empty() { String::new() } else { format!("{} ", t.keyword) };
            let text = format!("\n{}{}{}{{{}}}\n", kw, spec, t.header_tail, body);
            origin.at.extend(std::iter::repeat(Origin::NONE).take(text.len()));
            origin.tag.extend(std::iter::repeat(0).take(text.len()));
            src.push_str(&text);
        }
        origin.at.splice(call.span.0..call.span.1, std::iter::repeat(Origin::NONE).take(spec.len()));
        origin.tag.splice(call.span.0..call.span.1, std::iter::repeat(0).take(spec.len()));
        src.replace_range(call.span.0..call.span.1, &spec);
    }
    Err("parameterized-def expansion exceeded depth (recursion without a base case?)".into())
}

/// The next whole word `word` at or after `from`, outside `--` comments.
fn find_word(src: &str, word: &str, from: usize) -> Option<usize> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut i = from;
    while i + word.len() <= b.len() {
        if b[i] == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' { i += 1; }
            continue;
        }
        if b[i..].starts_with(word.as_bytes())
            && (i == 0 || !ident(b[i - 1]))
            && b.get(i + word.len()).map_or(true, |c| !ident(*c))
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// What a warp body can begin with when it is a whole image.
const WARP_SOURCES: [&str; 10] = [
    "Prev", "Scene", "Volume", "Fluid", "Raymarch", "Osc", "Noise", "Gradient", "state", "fields",
];

fn is_warp_fragment(t: &Template) -> bool {
    if t.keyword != "warp" {
        return false;
    }
    let body = flatten(&t.body);
    let first: String = body.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    // `Noise(` is the read, not the source (`Noise {`), but a body cannot
    // begin with a bare expression anyway — a fragment begins with an op.
    !WARP_SOURCES.contains(&first.as_str())
}

/// Is byte `pos` inside the body of a draw — `draw NAME = { … }` or an
/// inline `draw { … }`?
fn inside_draw(src: &str, pos: usize) -> bool {
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    let mut i = pos;
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b'}' => depth += 1,
            b'{' if depth > 0 => depth -= 1,
            b'{' => {
                // an opener that encloses `pos`: what is it the body of?
                let head = src[..i].trim_end();
                let head = head.strip_suffix('=').map(str::trim_end).unwrap_or(head);
                let line = &head[head.rfind('\n').map(|n| n + 1).unwrap_or(0)..];
                let last = line.rsplit(|c: char| c == '|' || c == '{').next().unwrap_or("").trim();
                let mut words = last.split_whitespace();
                if words.next() == Some("draw") && words.count() <= 1 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// A fragment's body as it joins the chain that called it. A def written
/// with `Brush { … }` leaves its mark behind: its words are then inside the
/// block that called it, and are read by that block's rule (about the note
/// in a `Brush`, as a `Draw` reads them in a `Draw`).
fn body_to_splice(t: &Template) -> String {
    let body = flatten(&t.body);
    if t.keyword != "draw" {
        return body;
    }
    crate::draw::ast::without_about_note_mark(&body).0.trim_start().to_string()
}

/// A body on one line: comments dropped, whitespace runs collapsed — so it
/// can be dropped into the middle of a chain.
fn flatten(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for line in body.lines() {
        let line = match (line.find("--"), line.find("//")) {
            (Some(a), Some(b)) => &line[..a.min(b)],
            (Some(a), None) | (None, Some(a)) => &line[..a],
            (None, None) => line,
        };
        for word in line.split_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

/// The library's source — `std/prelude.socool`, built into the binary so it
/// is there in every front door (file, live edit, browser).
pub const PRELUDE: &str = include_str!("../std/prelude.socool");

fn prelude() -> &'static HashMap<String, Template> {
    static T: std::sync::OnceLock<HashMap<String, Template>> = std::sync::OnceLock::new();
    T.get_or_init(|| extract_templates(&crate::draw_warp_ops::lower(PRELUDE)).map(|(_, t, _)| t).unwrap_or_default())
}

/// Does the piece define `name` itself — `name = {`, `name(…) = {`, or after
/// a def keyword? Then the library's word of that name stays out of its way.
fn defines_name(source: &str, name: &str) -> bool {
    source.lines().any(|line| {
        let l = line.trim_start();
        let l = ["warp ", "draw ", "surface ", "layer ", "canvas ", "color ", "light ", "text ", "camera "]
            .iter()
            .find_map(|kw| l.strip_prefix(kw))
            .unwrap_or(l)
            .trim_start();
        match l.strip_prefix(name) {
            Some(rest) => {
                let rest = rest.trim_start();
                (rest.starts_with('=') && !rest.starts_with("=="))
                    || (rest.starts_with('(') && rest.contains('=') && rest.contains('{'))
            }
            None => false,
        }
    })
}

/// Pull every `<kw> NAME(params) <tail> = { body }` template out of the source,
/// returning the source with those headers removed and a name→template map.
fn extract_templates(source: &str) -> Result<(String, HashMap<String, Template>, Vec<(usize, usize)>), String> {
    let bytes = source.as_bytes();
    let mut templates: HashMap<String, Template> = HashMap::new();
    let mut cut: Vec<(usize, usize)> = Vec::new();
    let visual = visual_def_names(source);
    // Plain functions, kept aside: one that calls a template becomes one.
    let mut natives: Vec<(String, Template, (usize, usize))> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Never match keywords inside a line comment (a `warp Seq(…)` mention in
        // prose must not read as a def header).
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // A visual keyword template (`warp glow(a) = {`), or an AUDIO function
        // at the start of a line (`pen(colour) = {`) — the latter is only taken
        // when its body routes to a visual def (checked below), because those
        // routes are what the per-DSL preprocessors can't see inside a function.
        // Every other weresocool function stays native.
        let kw: &str = match KEYWORDS.iter().find(|kw| matches_keyword(bytes, i, kw.as_bytes())) {
            Some(kw) => kw,
            None if (i == 0 || bytes[i - 1] == b'\n') && is_ident_start(bytes[i]) => "",
            None => {
                i += 1;
                continue;
            }
        };
        let j = if kw.is_empty() { i } else { skip_ws(bytes, i + kw.len()) };
        if j >= bytes.len() || !is_ident_start(bytes[j]) {
            i += 1;
            continue;
        }
        let mut k = j + 1;
        while k < bytes.len() && is_ident_byte(bytes[k]) {
            k += 1;
        }
        let p = skip_ws(bytes, k);
        // Parameterized ONLY if a `(` follows the name. Plain `NAME = {…}` defs
        // fall through untouched.
        if p >= bytes.len() || bytes[p] != b'(' {
            i += 1;
            continue;
        }
        // From here, ANY shape mismatch means this wasn't a param-def header —
        // skip it (advance one byte), never error. Keeps false `kw ident(` hits
        // (in code or odd spots) from aborting the whole expansion.
        let Some(close) = find_matching_paren(bytes, p) else { i += 1; continue };
        let params: Vec<String> = split_args(&source[p + 1..close]);
        if params.iter().any(|pm| !is_valid_ident(pm)) {
            i += 1;
            continue;
        }
        // The header `) [mode] = {` must be single-line — bail on a newline or a
        // stray `{|(` before `=`.
        let mut e = close + 1;
        while e < bytes.len() && !matches!(bytes[e], b'=' | b'\n' | b'{' | b'|' | b'(') {
            e += 1;
        }
        if e >= bytes.len() || bytes[e] != b'=' {
            i += 1;
            continue;
        }
        let Some(brace) = find_byte_from(bytes, e + 1, b'{') else { i += 1; continue };
        // Only whitespace between `=` and `{`.
        if !source[e + 1..brace].trim().is_empty() {
            i += 1;
            continue;
        }
        let Some(body_close) = find_matching_brace(bytes, brace) else { i += 1; continue };
        let name = source[j..k].to_string();
        let tmpl = Template {
            keyword: kw.to_string(),
            params,
            header_tail: source[close + 1..brace].to_string(),
            body: source[brace + 1..body_close].to_string(),
        };
        let seen_only_by_text = routes_to_visual(&source[brace + 1..body_close], &visual)
            || colours_by_parameter(&source[brace + 1..body_close], &tmpl.params);
        if kw.is_empty() && !seen_only_by_text {
            natives.push((name, tmpl, (i, body_close + 1)));
            i = body_close + 1;
            continue;
        }
        if templates.insert(name.clone(), tmpl).is_some() {
            return Err(format!("duplicate parameterized def `{name}`"));
        }
        cut.push((i, body_close + 1));
        i = body_close + 1;
    }

    // A FUNCTION THAT CALLS A TEMPLATE IS ONE. A template is expanded as
    // text, before any function runs; called from a plain function with that
    // function's own parameter (`song(chords) = { … thing(chords) … }`), the
    // text it is given is a name only the function binds, and the expanded
    // def has nothing to bind it to. Expanded as text too, the function hands
    // on what it was given. Until nothing changes: it may be a chain.
    loop {
        let before = natives.len();
        let mut k = 0;
        while k < natives.len() {
            let calls = templates.keys().any(|t| calls_name(&natives[k].1.body, t));
            if calls {
                let (name, tmpl, span) = natives.remove(k);
                if templates.insert(name.clone(), tmpl).is_some() {
                    return Err(format!("duplicate parameterized def `{name}`"));
                }
                cut.push(span);
            } else {
                k += 1;
            }
        }
        if natives.len() == before {
            break;
        }
    }
    cut.sort_unstable();

    let mut out = String::with_capacity(source.len());
    let mut cur = 0;
    for (s, e) in &cut {
        out.push_str(&source[cur..*s]);
        cur = *e;
    }
    out.push_str(&source[cur..]);
    Ok((out, templates, cut))
}

/// Does `body` call `name(…)` (outside a comment)?
fn calls_name(body: &str, name: &str) -> bool {
    let bytes = body.as_bytes();
    let mut from = 0;
    while let Some(off) = body[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && is_ident_byte(bytes[at - 1]) {
            continue;
        }
        if from < bytes.len() && is_ident_byte(bytes[from]) {
            continue;
        }
        let line = body[..at].rfind('\n').map_or(0, |n| n + 1);
        if body[line..at].contains("--") || body[line..at].contains("//") {
            continue;
        }
        if skip_ws(bytes, from) < bytes.len() && bytes[skip_ws(bytes, from)] == b'(' {
            return true;
        }
    }
    false
}

/// The first `NAME(args)` call to a known template in `src`, or `None`.
fn find_call(src: &str, templates: &HashMap<String, Template>) -> Option<CallSite> {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + 1;
            while k < bytes.len() && is_ident_byte(bytes[k]) {
                k += 1;
            }
            let name = &src[i..k];
            if templates.contains_key(name) {
                // A CALL IS `name(` WITH NO GAP.
                //
                // This used to `skip_ws` between the name and the paren, and
                // that is not a stylistic nicety — it collides with the shape
                // `VERB channel (expr)`, which the substance verbs use
                // constantly:
                //
                //     | Decay pigment (1.0 - (lift))
                //
                // `pigment` is a state channel there AND the name of a warp
                // template in the medium library, so the whole line read as a
                // one-argument call to a two-argument template and the piece
                // died with "parameterized `pigment` expects 2 arg(s), got 1".
                // The library's own body does this, and so does
                // `jdbeck_orchestra`. Every call in the corpus is written
                // tight, which is also how every other language spells one.
                let p = k;
                if p < bytes.len() && bytes[p] == b'(' {
                    if let Some(close) = find_matching_paren(bytes, p) {
                        let args = split_args(&src[p + 1..close]);
                        // Arguments come back trimmed; they sit in the call
                        // in order, with only commas and space between.
                        let mut at = p + 1;
                        let arg_spans = args
                            .iter()
                            .map(|a| {
                                let s = at + src[at..close].find(a.as_str()).unwrap_or(0);
                                at = s + a.len();
                                (s, at)
                            })
                            .collect();
                        return Some(CallSite {
                            name: name.to_string(),
                            args,
                            span: (i, close + 1),
                            arg_spans,
                        });
                    }
                }
            }
            i = k;
        } else {
            i += 1;
        }
    }
    None
}

/// Replace every token-boundary occurrence of each param with `(arg)`. Line
/// comments are copied verbatim (no substitution inside them).
fn substitute(body: &str, params: &[String], args: &[String]) -> String {
    substitute_mapped(body, params, args).0
}

/// [`substitute`], and where each argument landed: `(offset in the result,
/// index of the argument)` for every paste.
fn substitute_mapped(body: &str, params: &[String], args: &[String]) -> (String, Vec<(usize, usize)>) {
    let map: HashMap<&str, usize> = params.iter().map(String::as_str).zip(0..args.len()).collect();
    let mut pastes = Vec::new();
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len());
    let mut last = 0; // start of not-yet-copied region
    let mut i = 0;
    while i < bytes.len() {
        if is_line_comment(bytes, i) {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if is_ident_start(bytes[i]) && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + 1;
            while k < bytes.len() && is_ident_byte(bytes[k]) {
                k += 1;
            }
            // An ident directly followed by `:` is a named-arg KEY (`amp:`), not
            // a value — never substitute it, or `Bloom(strength: strength)` with
            // `strength` a param would corrupt the key.
            let is_named_key = k < bytes.len() && bytes[k] == b':';
            if !is_named_key {
                if let Some(&n) = map.get(&body[i..k]) {
                    let arg = &args[n];
                    out.push_str(&body[last..i]);
                    // Brackets are for arithmetic: they keep `1 - k`
                    // whole inside `2 * k`. A name, a number, a call, an
                    // image (`Scene`, `Osc { … } | Bm 1.2`) goes in as it
                    // is — a parameter can then stand where only a name
                    // or only an image may.
                    let plain = !arg.is_empty() && !needs_brackets(arg);
                    if !plain {
                        out.push('(');
                    }
                    pastes.push((out.len(), n));
                    out.push_str(arg);
                    if !plain {
                        out.push(')');
                    }
                    last = k;
                }
            }
            i = k;
        } else {
            i += 1;
        }
    }
    out.push_str(&body[last..]);
    (out, pastes)
}

/// Is this argument arithmetic at its top level — an operator outside every
/// bracket — and not a chain of ops (`|`)? A sign written against its number
/// after a space (`Ya -0.005`) is not an operator.
fn needs_brackets(arg: &str) -> bool {
    let (mut depth, mut op) = (0i32, false);
    let bytes = arg.as_bytes();
    let is_sign = |i: usize| {
        matches!(bytes[i], b'-' | b'+')
            && i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && bytes.get(i + 1).is_some_and(|c| !c.is_ascii_whitespace())
    };
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'|' if depth == 0 => return false,
            b'+' | b'-' | b'*' | b'/' if depth == 0 && !is_sign(i) => op = true,
            _ => {}
        }
    }
    op
}

/// Names declared by a visual def keyword anywhere in the source
/// (`draw mark = {`, `warp wet = {`, `canvas leaf = {` …).
fn visual_def_names(source: &str) -> HashSet<String> {
    const VISUAL: [&str; 7] = ["draw", "warp", "surface", "canvas", "light", "layer", "text"];
    let bytes = source.as_bytes();
    let mut names = HashSet::new();
    for (i, _) in source.char_indices() {
        if i > 0 && bytes[i - 1] != b'\n' {
            continue;
        }
        let i = skip_ws(bytes, i);
        for kw in VISUAL {
            if matches_keyword(bytes, i, kw.as_bytes()) {
                let j = skip_ws(bytes, i + kw.len());
                let mut k = j;
                while k < bytes.len() && is_ident_byte(bytes[k]) {
                    k += 1;
                }
                if k > j {
                    names.insert(source[j..k].to_string());
                }
            }
        }
    }
    names
}

/// Does an audio function body pipe into a visual def (`| mark`) or carry an
/// inline visual block (`| wgsl {`, `| draw {`)?
fn routes_to_visual(body: &str, visual: &HashSet<String>) -> bool {
    body.split('|').skip(1).any(|clause| {
        let c = clause.trim_start();
        let end = c.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).unwrap_or(c.len());
        let word = &c[..end];
        visual.contains(word) || matches!(word, "wgsl" | "draw" | "warp")
    })
}

/// Does an audio function body write one of its own parameters inside a
/// `Color [ … ]`? A colour is a brush, minted where it is written, before any
/// function runs: `Color [c]` in a function that stays native is the name
/// `c`, which is no colour. Expanded as text, each call writes its own.
fn colours_by_parameter(body: &str, params: &[String]) -> bool {
    let bytes = body.as_bytes();
    let mut from = 0;
    while let Some(at) = find_word(body, "Color", from) {
        from = at + "Color".len();
        let open = skip_ws(bytes, from);
        if open >= bytes.len() || bytes[open] != b'[' {
            continue;
        }
        let close = body[open..].find(']').map_or(body.len(), |n| open + n);
        let written = &body[open + 1..close];
        let names_a_parameter = written
            .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
            .any(|word| params.iter().any(|p| p == word));
        if names_a_parameter {
            return true;
        }
        from = close;
    }
    false
}

fn is_line_comment(bytes: &[u8], i: usize) -> bool {
    i + 1 < bytes.len()
        && ((bytes[i] == b'/' && bytes[i + 1] == b'/') || (bytes[i] == b'-' && bytes[i + 1] == b'-'))
}

/// Split on top-level commas (paren/bracket/brace-depth aware). `""` → `[]`;
/// a trailing comma adds no argument.
fn split_args(s: &str) -> Vec<String> {
    let s = s.trim();
    if s.is_empty() {
        return Vec::new();
    }
    let bytes = s.as_bytes();
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                args.push(s[start..idx].trim().to_string());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let last = s[start..].trim();
    if !last.is_empty() || args.is_empty() {
        args.push(last.to_string());
    }
    args
}

fn find_byte_from(bytes: &[u8], from: usize, target: u8) -> Option<usize> {
    (from..bytes.len()).find(|&i| bytes[i] == target)
}

fn is_valid_ident(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && is_ident_start(b[0]) && b.iter().all(|&c| is_ident_byte(c))
}

/// Deterministic (fixed-seed `DefaultHasher`) so specialization names are stable
/// across runs — the routing golden depends on it.
fn hash_args(name: &str, args: &[String]) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    for a in args {
        a.hash(&mut h);
    }
    format!("{:016x}", h.finish())
}

#[cfg(test)]
mod tests {

    #[test]
    fn unseen_is_a_word() {
        // on a voice, inside a draw, and inside a def that takes arguments
        let on_voice = expand("main = { Fm 1 | Unseen }\n").expect("expands");
        assert!(on_voice.contains("| unseen__"), "{on_voice}");
        let in_draw = expand("main = { Fm 1 | Draw { Unseen } }\n").expect("expands");
        assert!(in_draw.contains("Overlay 0 [AsIs]"), "{in_draw}");
        let in_def = expand("part(x) = { Fm x | Unseen }\nmain = { part(2) }\n").expect("expands");
        assert!(in_def.contains("| unseen__"), "{in_def}");
        // not inside another word, not in a comment
        let other = expand("main = { Fm 1 }   -- Unseen\n").expect("expands");
        assert!(!other.contains("unseen"), "{other}");
    }

    use super::*;

    #[test]
    fn a_trailing_comma_adds_no_argument() {
        assert_eq!(split_args("Fm 1, Color [red, blue],"), vec!["Fm 1", "Color [red, blue]"]);
        assert_eq!(split_args("a,\n"), vec!["a"]);
        assert_eq!(split_args(""), Vec::<String>::new());
        let src = "part(a, b) = { a | b }\nmain = { part(\n    Fm 1,\n    Color [red, blue],\n) }\n";
        assert!(expand(src).is_ok());
    }

    #[test]
    fn an_op_with_a_negative_number_goes_in_bare() {
        assert!(!needs_brackets("Ya -0.005"));
        assert!(!needs_brackets("Fm +2"));
        assert!(needs_brackets("1 - k"));
        assert!(needs_brackets("1-k"));
        assert!(needs_brackets("Tau / 3"));
        assert!(needs_brackets("2 * -k"));
    }

    #[test]
    fn a_warp_with_no_source_is_spliced_where_it_is_called() {
        let src = "warp soften(k) = {\n    Blur k -- a comment\n    | Decay 0.9\n}\nwarp w = { Prev | soften(1.5) | Knee 0.3 }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("warp w = { Prev | Blur 1.5 | Decay 0.9 | Knee 0.3 }"), "{out}");
        assert!(!out.contains("soften"), "{out}");
        // one that begins with a source is a whole image: its own def
        let src = "warp glow(k) = { Prev | Decay k }\nmain = { x | glow(0.9) }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("warp glow__"), "{out}");
    }

    #[test]
    fn the_library_is_there_without_a_use_and_a_piece_can_shadow_it() {
        // a library word, called inside a counted bracket
        let out = expand("draw d = { Overlay 4 [Xa 0..1 | jitter(0.01)] }\n").unwrap();
        // inside a draw it joins the chain it was called in
        assert!(!out.contains("jitter__"), "{out}");
        assert!(out.contains("(0.01 * Random"), "{out}");
        assert!(!out.contains("jitter(0.01)"), "{out}");
        // the piece's own def of that name wins
        let own = "draw jitter(s) = { Xa s }\ndraw d = { jitter(0.5) }\n";
        let out = expand(own).unwrap();
        assert!(out.contains("Xa 0.5") && !out.contains("Random"), "{out}");
        // and a piece that never says the word is untouched
        let plain = "draw d = { Xa 0.1 }\n";
        assert_eq!(expand(plain).unwrap(), plain);
    }

    #[test]
    fn no_params_is_unchanged() {
        let src = "warp plain = { Prev | Decay 0.9 }\nmain = { plain }";
        assert_eq!(expand(src).unwrap(), src);
    }

    #[test]
    fn expands_warp_call() {
        let src = "warp glow(amp, decay) = { Prev | CurlFlow(amp) | Decay decay }\n\
                   main = { Prev | glow(0.01, 0.9) }";
        let out = expand(src).unwrap();
        // template header removed
        assert!(!out.contains("glow(amp"));
        // specialization generated with args substituted (parenthesized)
        assert!(out.contains("warp glow__"), "specialized def: {out}");
        assert!(out.contains("CurlFlow(0.01)"), "arg substituted: {out}");
        assert!(out.contains("Decay 0.9"), "arg substituted: {out}");
        // call rewritten to a bare ref (no parens)
        assert!(!out.contains("glow(0.01"), "call rewritten: {out}");
    }

    #[test]
    fn same_args_dedupe_to_one_def() {
        let src = "draw s(n) = { Overlay n [Rz 1/4] }\n\
                   a = { s(8) }\nb = { s(8) }\nc = { s(6) }";
        let out = expand(src).unwrap();
        // Two distinct specializations: s(8) shared by a & b, s(6) for c.
        assert_eq!(out.matches("draw s__").count(), 2, "2 specialized defs: {out}");
    }

    #[test]
    fn nested_param_call_expands() {
        // A template body that itself calls another template.
        let src = "draw dot(r) = { Sm r }\n\
                   draw ring(r) = { dot(r) | Spawn(6, Rz(1/6)) }\n\
                   main = { ring(0.3) }";
        let out = expand(src).unwrap();
        assert!(out.contains("draw ring__"), "ring specialized: {out}");
        // the inner call sits inside a draw: its ops join that draw's chain
        assert!(out.contains("{ Sm 0.3 | Spawn"), "nested dot spliced: {out}");
        // the inner `dot(r)` call is rewritten to a bare ref, not left as a call
        assert!(!out.contains("dot(("), "nested call rewritten: {out}");
        assert!(out.contains("0.3"), "value threaded through both levels: {out}");
    }

    #[test]
    fn named_arg_key_not_substituted() {
        // `amp` is both a named-arg KEY and a VALUE — only the value expands.
        let src = "warp g(amp) = { Prev | CurlFlow { amp: amp, freq: 6 } }\nmain = { g(0.01) }";
        let out = expand(src).unwrap();
        assert!(out.contains("CurlFlow { amp: 0.01, freq: 6 }"), "key kept, value expanded: {out}");
    }

    #[test]
    fn audio_function_routing_to_a_visual_def_is_specialized() {
        let src = "draw mark = { AsIs }\n\
                   pen(colour) = { AsIs | colour | mark }\n\
                   ink = { pen(Color [#000000]) }\n\
                   main = { Fm 1 | ink }";
        let out = expand(src).unwrap();
        assert!(!out.contains("pen(colour)"), "template removed: {out}");
        assert!(out.contains("\npen__"), "specialized at line start, no keyword: {out}");
        assert!(out.contains("| Color [#000000] | mark"), "arg substituted: {out}");
        assert!(out.contains("ink = { pen__"), "call rewritten: {out}");
    }

    #[test]
    fn a_function_handing_its_parameter_to_a_template_is_expanded_too() {
        // `thing` holds an inline draw, so it is expanded as text; `song`
        // hands it its own parameter, which only `song` binds
        let src = "thing(m) = {\n    m | draw { Sm 0.3 }\n}\n\nsong(m) = {\n    Overlay [thing(m), Fm 2]\n}\n\ntune = { Fm 1 }\nmain = { song(tune) }\n";
        let out = expand(src).unwrap();
        assert!(!out.contains("song(tune)"), "song specialized: {out}");
        assert!(out.contains("tune | draw { Sm 0.3 }"), "argument handed on: {out}");
        // and a function that calls no template stays a function
        let plain = "song(m) = {\n    Overlay [m, Fm 2]\n}\nmain = { song(Fm 1) }\n";
        assert_eq!(expand(plain).unwrap(), plain);
    }

    #[test]
    fn a_colour_passed_as_an_argument_is_that_calls_colour() {
        let src = "part(c1, c2) = {\n    Overlay [Fm 1 | Color [c1], Fm 2 | Color [c2, #ffffff]]\n}\n\
                   main = { Seq [part(#e8502a, red), part(#3a4a8c, blue)] }\n";
        let out = expand(src).unwrap();
        assert!(!out.contains("Color [c1]") && !out.contains("c2,"), "no parameter left as a colour: {out}");
        assert!(out.contains("Fm 1 | Color [#e8502a]") && out.contains("Fm 2 | Color [red, #ffffff]"), "first call: {out}");
        assert!(out.contains("Fm 1 | Color [#3a4a8c]") && out.contains("Fm 2 | Color [blue, #ffffff]"), "second call: {out}");
        assert_eq!(out.matches("\npart__").count(), 2, "one def per call, so one brush per call: {out}");
        let fixed = "part(m) = { m | Color [red] }\nmain = { part(Fm 1) }";
        assert_eq!(expand(fixed).unwrap(), fixed, "a colour that is no parameter leaves the function native");
    }

    #[test]
    fn plain_audio_function_stays_native() {
        let src = "melody(a) = { a | Repeat 3 }\nmain = { melody(Fm 1) }";
        assert_eq!(expand(src).unwrap(), src);
    }

    #[test]
    fn arity_mismatch_errors() {
        let src = "warp g(a, b) = { Prev }\nmain = { g(1) }";
        assert!(expand(src).is_err());
    }

    // The real Phase-0 chain: a parameterized def lives in an imported lib, and
    // the importer calls it. `dsl_imports::resolve` runs first, then `expand`
    // (mirrors `socool_processor`). This is the integration seam of the two new
    // source transforms.
    #[test]
    fn imports_then_params_compose() {
        let dir = std::env::temp_dir().join("kintaro_params_imports_seam");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.socool"),
            "warp glow(amp) = { Prev | Decay amp }\n",
        )
        .unwrap();
        let main = "use \"lib\"\nmain = { Prev | glow(0.9) }";

        // 1. imports inline the lib (template comes along), 2. params expand it.
        let inlined = crate::dsl_imports::resolve(main, &dir).unwrap();
        assert!(inlined.contains("warp glow(amp)"), "template inlined: {inlined}");
        let out = expand(&inlined).unwrap();

        assert!(out.contains("warp glow__"), "specialized: {out}");
        assert!(out.contains("Decay 0.9"), "arg substituted: {out}");
        assert!(!out.contains("glow(0.9)"), "call rewritten: {out}");
        assert!(!out.contains("use \""), "import resolved: {out}");
        std::fs::remove_dir_all(&dir).ok();
    }
    #[test]
    fn an_argument_remembers_where_it_was_written() {
        let src = "warp w = { Prev | gamma(1.25) | Decay 0.9 | chromashift(0.004) }\n";
        let (out, origin) = expand_mapped(src).unwrap();
        // Text written in the piece after a splice still maps to itself.
        let a = out.find("0.9").unwrap();
        let ((da, db), label) = origin.of(a, a + 3).unwrap();
        assert_eq!((&src[da..db], label), ("0.9", None));
        // A number passed to a library word maps to the call, and is named.
        let a = out.find("1.25").unwrap();
        let ((da, db), label) = origin.of(a, a + 4).unwrap();
        assert_eq!((&src[da..db], label), ("1.25", Some("gamma k")));
        // Used twice in the body: both uses are the one number in the file.
        let hits: Vec<usize> = out.match_indices("0.004").map(|(i, _)| i).collect();
        assert_eq!(hits.len(), 2, "{out}");
        for h in hits {
            let ((da, db), label) = origin.of(h, h + 5).unwrap();
            assert_eq!((&src[da..db], label), ("0.004", Some("chromashift k")));
        }
        // The library's own numbers are nobody's.
        let a = out.find("max(RGB, 0)").unwrap() + 9;
        assert!(origin.of(a, a + 1).is_none());
    }

    #[test]
    fn a_draw_called_inside_a_draw_joins_its_chain() {
        // in a def, and in an inline block on a voice
        let out = expand("draw m = { Lm 2 | slew(0.5, 10) | Xa 0.1 }\nmain = { Fm 1 | draw { Sm 2 | slew(0.2, 4) } | m }\n").unwrap();
        assert!(!out.contains("slew"), "{out}");
        assert!(out.contains("draw m = { Lm 2 | Bm (0.5 + (1 - 0.5) * exp(-Age * 10)) | Xa 0.1 }"), "{out}");
        assert!(out.contains("draw { Sm 2 | Bm (0.2 + (1 - 0.2) * exp(-Age * 4)) }"), "{out}");
        // called on a voice it is still a def the voice routes to
        let out = expand("main = { Fm 1 | jitter(0.1) }\n").unwrap();
        assert!(out.contains("| jitter__"), "{out}");
    }

}

#[cfg(test)]
mod scanning_tests {
    use super::*;

    #[test]
    fn a_call_closes_at_its_own_paren_past_nested_ones() {
        let src = "warp soften(k, d) = { Blur k | Decay d }\nwarp w = { Prev | soften((1.5), min(0.9, (1))) | Knee 0.3 }\n";
        let out = expand(src).unwrap();
        assert!(out.contains("warp w = { Prev | Blur (1.5) | Decay min(0.9, (1)) | Knee 0.3 }"), "{out}");
        assert!(!out.contains("soften"), "{out}");
    }

    #[test]
    fn a_dot_ends_a_name() {
        assert!(calls_name("a.thing(1)", "thing"));
        assert!(!calls_name("my_thing(1)", "thing"));
        assert!(!calls_name("thing2(1)", "thing"));
    }
}
