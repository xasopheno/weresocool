//! Extract `warp NAME = { ... }` blocks from .socool source before LALRPOP sees it.
//!
//! Mirrors how the external weresocool crate handles `wgsl { ... }` blocks
//! (regex-find + body-extract + replace before parsing). Warp blocks are
//! orthogonal to the rest of the AST — we just elide them from the source
//! and return the parsed defs alongside.

use super::ast::{WarpBlendMode, WarpDef, WarpPipeline};
use super::parser::ParseError;
use super::parser::parse_pipeline;
use super::parser::parse_pipeline_with_state;
use crate::dsl_extract::{
    collect_refs, extract_defs, find_matching_brace, is_ident_byte, is_ident_start,
    matches_keyword, skip_ws, DefBlock, DefError,
};
use std::collections::{HashMap, HashSet};

/// Either a named warp reference (`| plasma`) or an inline anonymous block
/// (`| warp { ... }`) discovered inside a def body.
#[derive(Clone)]
enum WarpTagSource {
    Named(String),
    /// Inline anonymous `| warp { … }`. Carries the parsed pipeline AND
    /// the body's byte range RELATIVE TO THE DEF BODY it was found in.
    /// Materialization lifts this to a global span via
    /// `def.body_start + body_span.start` so the promote-pass can scope
    /// its literal scan correctly. Without this the inline warp's
    /// tweakable params would be invisible to the UI.
    Inline {
        pipeline: WarpPipeline,
        /// `(start, end)` within the enclosing def's body slice.
        body_span: (usize, usize),
    },
}

#[derive(Debug)]
pub struct Preprocessed {
    /// Source with all `warp NAME = { ... }` blocks, `| warp { ... }` inline
    /// blocks, and `| <warp>` chain ops removed.
    pub stripped: String,
    /// Parsed warp definitions, in source order (includes inline anonymous warps).
    pub warps: Vec<WarpDef>,
    /// brush-index → chain of warp names, in cascade order. The first warp
    /// receives the brush's scene; each subsequent warp takes the previous
    /// warp's output as its scene. Built by walking the def-reference graph:
    /// each leaf's chain is its own tags followed by tags inherited from
    /// every composition def that reaches it (source-order).
    pub color_to_chain: HashMap<String, Vec<String>>,
    /// warp name → its declared blend mode (`warp NAME <mode> = {...}`).
    /// Absent = Additive. Used by the compositor when this warp is a chain's
    /// final stage.
    pub warp_blend_modes: HashMap<String, WarpBlendMode>,
    /// Audio def name → brush index (source order of Color-clause defs,
    /// matching weresocool's BrushIdentifier numbering). Lets downstream
    /// consumers resolve PART NAMES — `Hit(bd)` in the warp DSL — to the
    /// runtime channel slot for that part's brush.
    pub name_to_brush_idx: HashMap<String, u32>,
    /// Defs that pipe a warp and write no `Color`, with the brush id each is
    /// given (`WEAK_BRUSH_BASE + k`, source order). A warp lands on a BRUSH;
    /// without this an uncoloured voice has only the shared default brush,
    /// and its `| warp` had nothing to land on. `inject_weak_brushes` writes
    /// the matching op into the text the audio parser reads.
    pub weak_brushes: Vec<(String, u32)>,
    /// Inline-anonymous warp name → the audio def its `| warp { … }` was
    /// found inside. Used by `fit_length::apply_implicit_fit_length` to give
    /// each inline warp's top-level Seq an implicit cycle length equal to
    /// `length(<attached_def>)` — composers don't have to write `FitLength`
    /// (or `ModBy`) explicitly.
    pub inline_warp_attachments: HashMap<String, String>,
    /// Warp name → `(body_start, body_end)` byte range in the ORIGINAL
    /// source. The body is the text between `{` and the matching `}` in
    /// either form (`warp NAME = { body }` or `audio | warp { body }`).
    /// The promote-pass uses this to scope its source-scan to just the
    /// warp bodies — otherwise it'd see literals from `{ f: 311.127, ... }`
    /// or audio note tuples and desync against the warp AST.
    pub warp_body_spans: HashMap<String, (usize, usize)>,
}

#[derive(Debug)]
pub enum PreprocessError {
    UnbalancedBraces { start: usize },
    BadName { start: usize },
    Parse { name: String, err: ParseError },
    /// A warp that names another warp could not be laid out.
    Compose(String),
}

impl PreprocessError {
    /// If the variant carries a parse error, render it with full source
    /// context (`dsl_parse_error::DslParseError::display`). For structural
    /// errors (unbalanced braces etc.) prints a one-liner. `quiet`
    /// suppresses output entirely. Call this at the user-facing error
    /// boundary so failures look like weresocool's, not Rust's.
    pub fn display(&self, quiet: bool) {
        if quiet { return; }
        eprint!("{}", self.rendered());
    }

    /// What [`Self::display`] prints, as text ending in a newline.
    pub fn rendered(&self) -> String {
        match self {
            PreprocessError::Parse { name, err } => {
                format!("[warp] inside `{}`'s `Warp {{ … }}`:\n{}", name, err.rendered())
            }
            PreprocessError::UnbalancedBraces { start } =>
                format!("[warp] unbalanced braces starting at byte {}\n", start),
            PreprocessError::BadName { start } =>
                format!("[warp] invalid warp name at byte {}\n", start),
            PreprocessError::Compose(why) => format!("[warp] {}\n", why),
        }
    }
}

/// A warp is written inside a def as `Warp { … }`, so its error names the def
/// it is in; otherwise it is the error every def kind shares.
impl From<DefError> for PreprocessError {
    fn from(shared: DefError) -> Self {
        match shared {
            DefError::UnbalancedBraces { start, .. } => PreprocessError::UnbalancedBraces { start },
            DefError::Parse { name, err, .. } => PreprocessError::Parse { name, err },
        }
    }
}

/// `warp shadow multiply = { … }`: the word between the name and the `=` is
/// how the warp is laid over what is under it. No word is additive, and so is
/// a word that is not a blend mode, said once on stderr.
fn blend_mode_written_on(block: &DefBlock) -> WarpBlendMode {
    if block.tail.is_empty() {
        return WarpBlendMode::Additive;
    }
    WarpBlendMode::from_keyword(&block.tail).unwrap_or_else(|| {
        eprintln!(
            "[warp] `{}`: unknown blend mode `{}` — using additive \
             (known: additive, over, multiply, screen)",
            block.name, block.tail
        );
        WarpBlendMode::Additive
    })
}

/// A pass that only grades joins the frame the way the pass before it does.
/// A chain is laid by its last pass's mode, and a grade written after paint
/// that covers the ground must not turn it into light added to the ground.
fn a_grade_is_laid_as_the_pass_before_it(
    warps: &[WarpDef],
    chains: &HashMap<String, Vec<String>>,
    modes: &mut HashMap<String, WarpBlendMode>,
) {
    let only_grades = |name: &String| warps.iter().any(|w| &w.name == name && w.pipeline.only_grades());
    let mut brushes: Vec<&String> = chains.keys().collect();
    brushes.sort();
    for brush in brushes {
        let chain = &chains[brush];
        for at in 1..chain.len() {
            if modes.contains_key(&chain[at]) || !only_grades(&chain[at]) {
                continue;
            }
            if let Some(mode) = modes.get(&chain[at - 1]).copied() {
                modes.insert(chain[at].clone(), mode);
            }
        }
    }
}

/// Scan the source for `warp <name> = { ... }` blocks, pull them out, AND
/// scan top-level brush defs for `| warp <name>` chain ops — for each such
/// def, collect the color names it mentions (via `Color [...]`) and record
/// `color → warp_name`. The chain `| warp X` is also stripped so weresocool
/// doesn't see it.
pub fn extract_warps(source: &str) -> Result<Preprocessed, PreprocessError> {
    let found = extract_defs(source, "warp", |block| {
        let blend_mode = blend_mode_written_on(block);
        let body = rawify_raw_blocks(&block.body);
        let (state_names, pipeline) = parse_pipeline_with_state(&body)?;
        Ok((WarpDef { name: block.name.clone(), state_names, pipeline }, blend_mode))
    })?;
    let out_str = found.stripped;

    let mut warps = Vec::with_capacity(found.items.len());
    let mut warp_blend_modes: HashMap<String, WarpBlendMode> = HashMap::new();
    for (warp, blend_mode) in found.items {
        if blend_mode != WarpBlendMode::Additive {
            warp_blend_modes.insert(warp.name.clone(), blend_mode);
        }
        warps.push(warp);
    }
    let mut warp_body_spans: HashMap<String, (usize, usize)> =
        found.body_spans.into_iter().collect();

    let warp_name_set: HashSet<String> = warps.iter().map(|w| w.name.clone()).collect();
    // `out_str` is byte-aligned with the original source (blocks replaced by
    // spaces, multi-byte UTF-8 verbatim), so positions returned by
    // strip_chain_warp_ops are valid original-source byte offsets.
    let mut bad = Vec::new();
    let (second_pass_out, color_to_chain, inline_warps, inline_warp_attachments, inline_body_spans, name_to_brush_idx, weak_brushes) =
        strip_chain_warp_ops(&out_str, &warp_name_set, &mut bad);
    // AN INLINE WARP THAT DOES NOT PARSE IS AN ERROR, as a named one is and as
    // an inline draw is. It used to be dropped without a word: the piece
    // played on with no warp at all and nothing on screen to say why.
    if let Some((name, err)) = bad.into_iter().next() {
        return Err(PreprocessError::Parse { name: format!("{name} (a `Warp {{ … }}` in it)"), err });
    }
    // Merge inline body spans into the warp_body_spans map (which already
    // holds named-warp spans). After this, every WarpDef in `all_warps`
    // — named or inline — has an entry, and the promote-pass treats them
    // identically: scan-scoped to the body, literals become UserParams.
    for (name, span) in inline_body_spans {
        warp_body_spans.insert(name, span);
    }

    let mut all_warps = warps;
    all_warps.extend(inline_warps);

    // A warp named inside another warp: those words, written there. This
    // may turn one def into a row of passes and re-route its voices.
    let mut color_to_chain = color_to_chain;
    a_grade_is_laid_as_the_pass_before_it(&all_warps, &color_to_chain, &mut warp_blend_modes);
    super::compose::compose(&mut all_warps, &mut color_to_chain, &mut warp_blend_modes)
        .map_err(PreprocessError::Compose)?;

    Ok(Preprocessed {
        stripped: second_pass_out,
        warps: all_warps,
        color_to_chain,
        warp_blend_modes,
        inline_warp_attachments,
        warp_body_spans,
        name_to_brush_idx,
        weak_brushes,
    })
}

/// Implicit brushes are numbered from here, far above any written palette.
pub const WEAK_BRUSH_BASE: u32 = 1_000_000;

/// Write ` | __Brush N` at the end of each named def's body: after the last
/// code on its last code line, so no line is added and no later line moves.
/// For the text the AUDIO PARSER reads only — never for a text whose byte
/// offsets are kept.
pub fn inject_weak_brushes(source: &str, weak: &[(String, u32)]) -> String {
    if weak.is_empty() {
        return source.to_string();
    }
    let bytes = source.as_bytes();
    let mut inserts: Vec<(usize, String)> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let line_start = i == 0 || bytes[i - 1] == b'\n';
        if line_start && is_ident_start(bytes[i]) {
            let name_start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) { i += 1; }
            let name = &source[name_start..i];
            let j = skip_ws(bytes, i);
            if j < bytes.len() && bytes[j] == b'=' {
                let k = skip_ws(bytes, j + 1);
                if k < bytes.len() && bytes[k] == b'{' {
                    if let Some(body_end) = find_matching_brace(bytes, k) {
                        if let Some((_, id)) = weak.iter().find(|(n, _)| n == name) {
                            if let Some(at) = last_code_end(source, k + 1, body_end) {
                                inserts.push((at, format!(" | __Brush {id}")));
                            }
                        }
                        i = body_end + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    let mut out = String::with_capacity(source.len() + inserts.len() * 20);
    let mut cursor = 0usize;
    for (at, text) in inserts {
        out.push_str(&source[cursor..at]);
        out.push_str(&text);
        cursor = at;
    }
    out.push_str(&source[cursor..]);
    out
}

/// Byte offset just past the last code in `source[start..end]`, comments
/// (`--`, `//` to end of line) not counted. `None` if there is no code.
fn last_code_end(source: &str, start: usize, end: usize) -> Option<usize> {
    let body = &source[start..end];
    let mut line_start = start;
    let mut found = None;
    for line in body.split_inclusive('\n') {
        let cut = [line.find("--"), line.find("//")].into_iter().flatten().min().unwrap_or(line.len());
        let code = line[..cut].trim_end();
        if !code.trim().is_empty() {
            found = Some(line_start + code.len());
        }
        line_start += line.len();
    }
    found
}

/// Walk top-level let bindings looking for `| NAME` (NAME ∈ warp_names)
/// inside their bodies. Returns the source with those ops elided, plus a map
/// brush-index → warp_name. Brush index is the source-order position of the
/// def's `Color [...]` clause — that's what weresocool assigns as the
/// `BrushIdentifier` ("0", "1", ...).
struct DefInfo {
    body_start: usize,
    body_end: usize,
    has_color: bool,
    /// For each warp tag (parallel to `warp_tags`), which of this def's
    /// `Color` clauses it applies to — indices into the def's own colours.
    tag_colors: Vec<Vec<usize>>,
    /// How many `Color` clauses the def writes. Each is its own brush.
    n_colors: usize,
    /// All `| <warp>` / `| warp { ... }` clauses in this def's body, in order
    /// of appearance. Multiple tags compose (cascade) — each one's output is
    /// the next one's scene input. Just like multiple `wgsl { ... }` blocks
    /// on a brush stack their vertex transforms.
    warp_tags: Vec<WarpTagSource>,
    refs: Vec<String>,
    stripped_body: String,
    /// Where each warp clause was in `stripped_body`, parallel to `warp_tags`.
    tag_at: Vec<usize>,
}

/// Two-pass: (1) find every top-level `name = { body }` and parse its tag,
/// references, etc. (2) BFS from each tagged def down through references,
/// tagging every leaf brush def encountered with that warp. So `| plasma`
/// on `main` propagates through `Seq [bar_basic, ...]` → `Overlay [kick_a, ...]`
/// → `Seq [bd, ...]` → bd's brush index.
#[allow(clippy::type_complexity)]
fn strip_chain_warp_ops(
    source: &str,
    warp_names: &HashSet<String>,
    bad: &mut Vec<(String, ParseError)>,
) -> (String, HashMap<String, Vec<String>>, Vec<WarpDef>, HashMap<String, String>, HashMap<String, (usize, usize)>, HashMap<String, u32>, Vec<(String, u32)>) {
    let bytes = source.as_bytes();

    // Pass 1: collect all top-level let bindings (name → start of body, end of body).
    let mut def_order: Vec<String> = Vec::new();
    let mut defs: HashMap<String, DefInfo> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let line_start = i == 0 || bytes[i - 1] == b'\n';
        if line_start && is_ident_start(bytes[i]) {
            let name_start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) { i += 1; }
            let name = source[name_start..i].to_string();
            let j = skip_ws(bytes, i);
            if j < bytes.len() && bytes[j] == b'=' {
                let k = skip_ws(bytes, j + 1);
                if k < bytes.len() && bytes[k] == b'{' {
                    if let Some(body_end) = find_matching_brace(bytes, k) {
                        let body = &source[k + 1..body_end];
                        // Placeholder for now; refs filled in below once we
                        // know all def names.
                        let (stripped_body, warp_tags, has_color, tag_colors, n_colors, tag_at) = scan_def_body(body, warp_names, &name, bad);
                        if !defs.contains_key(&name) {
                            def_order.push(name.clone());
                        }
                        defs.insert(name, DefInfo {
                            body_start: k + 1,
                            body_end,
                            has_color,
                            tag_colors,
                            n_colors,
                            warp_tags,
                            refs: Vec::new(),
                            stripped_body,
                            tag_at,
                        });
                        i = body_end + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 2: now that we know all def names, scan each body for identifiers
    // that match — those are inter-def references.
    let def_names: HashSet<String> = defs.keys().cloned().collect();
    for info in defs.values_mut() {
        let body = &source[info.body_start..info.body_end];
        info.refs = collect_refs(body, &def_names);
    }

    // Pass 3: assign brush indices in source order — every def with a Color
    // clause gets the next sequential index. This matches weresocool's own
    // ordering, which is what `BrushIdentifier` ends up holding.
    //
    // EVERY `Color` CLAUSE IS ITS OWN BRUSH. A def that writes two (one per
    // item of a `Seq`, say) owns two indices, and the defs after it are
    // numbered from there. Counting one per def gave a def's warp to its
    // first colour whichever item it was written in, and shifted every later
    // def's routing by one.
    let mut name_to_brush_idx: HashMap<String, u32> = HashMap::new();
    let mut next_idx = 0u32;
    for name in &def_order {
        if let Some(d) = defs.get(name).filter(|d| d.has_color) {
            name_to_brush_idx.insert(name.clone(), next_idx);
            next_idx += d.n_colors.max(1) as u32;
        }
    }

    // A def that pipes a warp and writes no colour gets a brush of its own,
    // numbered apart from the written ones (so no written index moves).
    let mut weak_brushes: Vec<(String, u32)> = Vec::new();
    for name in &def_order {
        if let Some(d) = defs.get(name) {
            let is_a_copy = crate::dsl_extract::repeats_the_body_of(name).is_some();
            if !d.has_color && !d.warp_tags.is_empty() && !is_a_copy {
                weak_brushes.push((name.clone(), WEAK_BRUSH_BASE + weak_brushes.len() as u32));
            }
        }
    }

    // Pass 4 (pre): materialize every inline `| warp { ... }` block into a
    // named warp with a synthetic name. After this, each def has a `Vec<String>`
    // of resolved warp names — order = order they appeared in the chain.
    // Also record `__inline_<defname>_<i> → <defname>` so the cross-DSL
    // length env can apply an implicit FitLength to each inline warp's Seq
    // (cycle = length of the audio def the warp is attached to).
    let mut inline_warps: Vec<WarpDef> = Vec::new();
    let mut inline_attachments: HashMap<String, String> = HashMap::new();
    // Inline warp anon-name → (body_start, body_end) in the ORIGINAL
    // source (NOT in the def-body slice). Lifted from the per-tag
    // body_span (which is def-body-local) by adding the def's body_start.
    // Lets the promote-pass treat inline warps the same as named warps —
    // their literals get UserParam slots and the UI sees them.
    let mut inline_body_spans: HashMap<String, (usize, usize)> = HashMap::new();
    let mut names_for_def: HashMap<String, Vec<String>> = HashMap::new();
    for name in &def_order {
        let Some(info) = defs.get(name) else { continue };
        if let Some(borrowed) = crate::dsl_extract::names_a_copy_borrows(name, info.warp_tags.len(), &names_for_def) {
            names_for_def.insert(name.clone(), borrowed);
            continue;
        }
        let mut resolved: Vec<String> = Vec::with_capacity(info.warp_tags.len());
        for (i, tag) in info.warp_tags.iter().enumerate() {
            resolved.push(match tag {
                WarpTagSource::Named(n) => n.clone(),
                WarpTagSource::Inline { pipeline, body_span } => {
                    let anon = format!("__inline_{}_{}", name, i);
                    inline_warps.push(WarpDef {
                        name: anon.clone(),
                        state_names: Vec::new(),
                        pipeline: pipeline.clone(),
                    });
                    inline_attachments.insert(anon.clone(), name.clone());
                    let global = (
                        info.body_start + body_span.0,
                        info.body_start + body_span.1,
                    );
                    inline_body_spans.insert(anon.clone(), global);
                    anon
                }
            });
        }
        names_for_def.insert(name.clone(), resolved);
    }

    // Pass 4b: a `#kwarp_<name>` tag WHERE each warp clause was, so every
    // note carries the warps it went through (as draw clauses do).
    for name in &def_order {
        let Some(all) = names_for_def.get(name).cloned() else { continue };
        if let Some(info) = defs.get_mut(name) {
            for (n, at) in all.iter().zip(info.tag_at.clone().iter()).rev() {
                let at = (*at).min(info.stripped_body.len());
                info.stripped_body.insert_str(at, &format!("| #{}{} ", super::TAG_PREFIX, n));
            }
        }
    }

    // Pass 5: build each leaf brush's CASCADE CHAIN.
    //
    // The chain is built as: leaf's own warps first, then for every
    // composition def (no Color) whose ref-graph transitively contains this
    // leaf, its warps appended in source order. So `main | plasma | sphere`
    // on a leaf with `| pulse` becomes the chain [pulse, plasma, sphere]:
    // pulse runs first on the brush, plasma takes pulse's output, sphere
    // takes plasma's output. Mirrors how multiple `wgsl { ... }` blocks
    // compose on a brush — each one is a stage.
    let mut index_to_chain: HashMap<String, Vec<String>> = HashMap::new();
    for leaf_name in &def_order {
        let Some(leaf_info) = defs.get(leaf_name) else { continue };
        let weak_idx = weak_brushes.iter().find(|(n, _)| n == leaf_name).map(|(_, i)| *i);
        if !leaf_info.has_color && weak_idx.is_none() { continue }
        let own = names_for_def.get(leaf_name).cloned().unwrap_or_default();

        // Warps from every composition def that transitively reaches this
        // leaf (in source order, so ordering is deterministic).
        let mut inherited: Vec<String> = Vec::new();
        for comp_name in &def_order {
            if comp_name == leaf_name { continue }
            let Some(comp_info) = defs.get(comp_name) else { continue };
            if comp_info.has_color { continue }
            if crate::dsl_extract::repeats_the_body_of(comp_name).is_some() { continue }
            let comp_names = names_for_def.get(comp_name);
            if comp_names.map_or(true, |v| v.is_empty()) { continue }
            if reaches(comp_name, leaf_name, &defs) {
                inherited.extend(comp_names.unwrap().iter().cloned());
            }
        }

        // The def's implicit brush: all its own warps, then the inherited.
        if let Some(idx) = weak_idx {
            let mut chain = own.clone();
            chain.extend(inherited.iter().cloned());
            index_to_chain.insert(idx.to_string(), chain);
            continue;
        }
        let Some(&first_idx) = name_to_brush_idx.get(leaf_name) else { continue };

        // One chain per colour the def writes: the def's own warps that are
        // written where that colour flows, then the inherited ones.
        for c in 0..leaf_info.n_colors.max(1) {
            let mut chain: Vec<String> = own
                .iter()
                .enumerate()
                .filter(|(t, _)| leaf_info.tag_colors.get(*t).map_or(true, |cs| cs.contains(&c)))
                .map(|(_, n)| n.clone())
                .collect();
            chain.extend(inherited.iter().cloned());
            if !chain.is_empty() {
                index_to_chain.insert((first_idx + c as u32).to_string(), chain);
            }
        }
    }

    // Pass 5: reassemble the source — emit non-def regions as-is, replace
    // each def's body with its stripped version.
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    // Sort defs by source position.
    let mut by_pos: Vec<(&String, &DefInfo)> = defs.iter().collect();
    by_pos.sort_by_key(|(_, d)| d.body_start);
    for (_name, info) in &by_pos {
        // emit chars from cursor up to (body_start - 1) which is the `{`
        out.push_str(&source[cursor..info.body_start]); // includes `{`
        out.push_str(&info.stripped_body);
        out.push('}');
        cursor = info.body_end + 1;
    }
    out.push_str(&source[cursor..]);

    (out, index_to_chain, inline_warps, inline_attachments, inline_body_spans, name_to_brush_idx, weak_brushes)
}

/// True if `from` transitively references `to` through the def-ref graph.
fn reaches(from: &str, to: &str, defs: &HashMap<String, DefInfo>) -> bool {
    let mut visited: HashSet<String> = HashSet::new();
    let mut stack: Vec<String> = vec![from.to_string()];
    while let Some(d) = stack.pop() {
        if d == to { return true; }
        if !visited.insert(d.clone()) { continue }
        if let Some(info) = defs.get(&d) {
            for r in &info.refs { stack.push(r.clone()); }
        }
    }
    false
}

/// Scan a def's body for warp clauses. Returns (stripped_body, tags_in_order, has_color).
/// Tags are APPENDED, not overwritten — multiple `| warp { ... }` / `| NAME`
/// blocks in the same chain compose, each one becoming a stage in the cascade.
#[allow(clippy::type_complexity)]
fn scan_def_body(body: &str, warp_names: &HashSet<String>, def: &str, bad: &mut Vec<(String, ParseError)>) -> (String, Vec<WarpTagSource>, bool, Vec<Vec<usize>>, usize, Vec<usize>) {
    let scan = crate::dsl_extract::scan_def_body(body, b"warp", warp_names, /* allow_inline = */ true);
    let mut warp_tags = Vec::with_capacity(scan.tags.len());
    let mut tag_colors: Vec<Vec<usize>> = Vec::with_capacity(scan.tags.len());
    let mut tag_at: Vec<usize> = Vec::with_capacity(scan.tags.len());
    for ((t, at), out_at) in scan.tags.into_iter().zip(scan.tag_pos.iter().copied()).zip(scan.tag_out_pos.iter().copied()) {
        let scope = crate::dsl_extract::colors_in_scope(body, at, &scan.color_pos);
        match t {
            crate::dsl_extract::RefTag::Named(n) => {
                warp_tags.push(WarpTagSource::Named(n));
                tag_colors.push(scope);
                tag_at.push(out_at);
            }
            // Inline `| warp { … }`. `body_span` stays relative to this def's
            // body slice (materialization lifts it to a global span via
            // `def.body_start`); `open+1 .. close` is the inner range.
            crate::dsl_extract::RefTag::Inline { body, open, close } => {
                // `Raw { … }` takes braces here as it does in a named warp
                // (same length, so spans hold).
                match parse_pipeline(&rawify_raw_blocks(&body)) {
                    Ok(pipe) => {
                        warp_tags.push(WarpTagSource::Inline {
                            pipeline: pipe,
                            body_span: (open + 1, close),
                        });
                        tag_colors.push(scope);
                        tag_at.push(out_at);
                    }
                    Err(e) => bad.push((def.to_string(), e)),
                }
            }
        }
    }
    (scan.stripped, warp_tags, scan.has_color, tag_colors, scan.color_pos.len(), tag_at)
}

pub fn rawify_raw_blocks(body: &str) -> String {
    let mut out = body.as_bytes().to_vec();
    let mut i = 0usize;
    while i < out.len() {
        if matches_keyword(&out, i, b"Raw") {
            let j = skip_ws(&out, i + 3);
            if j < out.len() && out[j] == b'{' {
                if let Some(close) = find_matching_brace(&out, j) {
                    out[j] = b'`';
                    out[close] = b'`';
                    i = close + 1;
                    continue;
                }
            }
            i = j.max(i + 3);
        } else {
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod weak_brush_tests {
    use super::*;

    const SRC: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n\nwarp air = { Prev | Decay 0.9 | Overlay [AsIs, Scene] }\n\nbare = {\n    Fm 1\n    | air   -- trails\n}\n\npainted = { Fm 2 | Color [red] | air }\n\nmain = { Overlay [bare, painted] }\n";

    #[test]
    fn a_def_with_a_warp_and_no_colour_gets_its_own_brush() {
        let pre = extract_warps(SRC).unwrap();
        assert_eq!(pre.weak_brushes, vec![("bare".to_string(), WEAK_BRUSH_BASE)]);
        assert_eq!(pre.color_to_chain[&WEAK_BRUSH_BASE.to_string()], vec!["air".to_string()]);
        // the written colour keeps its index and its chain
        assert_eq!(pre.color_to_chain["0"], vec!["air".to_string()]);
    }

    #[test]
    fn the_brush_is_written_after_the_last_code_and_adds_no_line() {
        let pre = extract_warps(SRC).unwrap();
        let out = inject_weak_brushes(&pre.stripped, &pre.weak_brushes);
        assert_eq!(out.lines().count(), pre.stripped.lines().count());
        assert_eq!(out.matches("__Brush").count(), 1);
        let line = out.lines().find(|l| l.contains("__Brush")).unwrap();
        let brush = line.find("__Brush").unwrap();
        assert!(line.find("--").map_or(true, |c| brush < c), "{line}");
    }
}
