//! Extract `draw NAME = { … }` blocks from .socool source before LALRPOP sees it.
//!
//! Mirrors `crate::warp::preprocess` exactly in shape. Differences:
//! - No blend modes (draw produces instances, not a composited frame).
//! - Draws APPLY, like audio ops: `voice | draw a | draw b` runs `a`, then `b`
//!   on what `a` made. Every clause is tagged onto the def's ops in order
//!   (`#__kdraw_a`, `#__kdraw_b`), inner defs before the defs that enclose
//!   them, and the renderer chains them.
//!
//! See `docs/draw-dsl-design.md`.

use super::ast::{DrawDef, DrawPipeline};
use super::parser::ParseError;
use super::parser::parse_pipeline;
use crate::dsl_extract::{
    collect_refs, extract_defs, find_matching_brace, is_ident_byte, is_ident_start, skip_ws,
    DefError,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
enum DrawTagSource {
    Named(String),
    Inline(DrawPipeline),
}

#[derive(Debug)]
pub struct Preprocessed {
    /// Source with `draw NAME = { … }` blocks, `| draw { … }` inline blocks,
    /// and `| <draw_name>` chain ops removed. Top-level blocks are blanked
    /// one space per source byte (newlines kept) so byte offsets stay
    /// aligned for downstream errors; chain ops and inline blocks are
    /// elided by `dsl_extract::scan_def_body` (newlines kept, so LINE
    /// numbers stay aligned even where byte offsets shift).
    pub stripped: String,
    /// Parsed draw definitions in source order (includes synthesized
    /// `__inline_<def>_<i>` blocks materialized from inline forms).
    pub draws: Vec<DrawDef>,
    /// brush-index → name of the draw to run for this brush. Late binding to
    /// the `draws` Vec by name. Missing means "no draw — use the default
    /// 1-note-1-instance dispatch path."
    pub color_to_draw: HashMap<String, String>,
}

#[derive(Debug)]
pub enum PreprocessError {
    UnbalancedBraces { start: usize },
    Parse { name: String, err: ParseError },
}

impl PreprocessError {
    /// If the variant carries a parse error, render it with full source
    /// context. For structural errors prints a one-liner. `quiet`
    /// suppresses output. See `warp::PreprocessError::display`.
    pub fn display(&self, quiet: bool) {
        if quiet { return; }
        eprint!("{}", self.rendered());
    }

    /// What [`Self::display`] prints, as text ending in a newline.
    pub fn rendered(&self) -> String {
        match self {
            PreprocessError::Parse { name, err } => {
                format!("[draw] inside `{}`'s `Draw {{ … }}`:\n{}", name, err.rendered())
            }
            PreprocessError::UnbalancedBraces { start } =>
                format!("[draw] unbalanced braces starting at byte {}\n", start),
        }
    }
}

/// A draw is written inside a def as `Draw { … }`, so its error names the def
/// it is in; otherwise it is the error every def kind shares.
impl From<DefError> for PreprocessError {
    fn from(shared: DefError) -> Self {
        match shared {
            DefError::UnbalancedBraces { start, .. } => PreprocessError::UnbalancedBraces { start },
            DefError::Parse { name, err, .. } => PreprocessError::Parse { name, err },
        }
    }
}

pub fn extract_draws(source: &str) -> Result<Preprocessed, PreprocessError> {
    let found = extract_defs(source, "draw", |block| {
        parse_pipeline(&block.body).map(|pipeline| DrawDef { name: block.name.clone(), pipeline })
    })?;
    let out = found.stripped;
    let draws = found.items;

    let name_set: HashSet<String> = draws.iter().map(|d| d.name.clone()).collect();
    let (stripped, color_to_draw, inline_draws, bad) =
        strip_chain_draw_ops(&out, &name_set);
    // AN INLINE DRAW THAT DOES NOT PARSE IS AN ERROR, as a named one is. It
    // used to be dropped with a line on stderr while the piece went on
    // without it — "my visuals vanished", with nothing on screen to say why.
    if let Some((name, err)) = bad.into_iter().next() {
        return Err(PreprocessError::Parse { name: format!("{name} (a `Draw {{ … }}` in it)"), err });
    }

    let mut all = draws;
    all.extend(inline_draws);

    Ok(Preprocessed {
        stripped,
        draws: all,
        color_to_draw,
    })
}

struct DefInfo {
    body_start: usize,
    body_end: usize,
    has_color: bool,
    /// Draw clauses found in this def's body, in source order. All of them
    /// apply, in this order.
    draw_tags: Vec<DrawTagSource>,
    /// Where each of those clauses was in `stripped_body`, parallel to
    /// `draw_tags` — its tag is written back there.
    tag_at: Vec<usize>,
    /// Which of the def's colours each clause's notes are painted with,
    /// parallel to `draw_tags`.
    tag_colors: Vec<Vec<usize>>,
    /// How many colours the def writes: it has that many brushes.
    n_colors: usize,
    refs: Vec<String>,
    stripped_body: String,
}

fn strip_chain_draw_ops(
    source: &str,
    draw_names: &HashSet<String>,
) -> (String, HashMap<String, String>, Vec<DrawDef>, Vec<(String, ParseError)>) {
    let bytes = source.as_bytes();
    // inline draws that did not parse, by the def they were written in
    let mut bad: Vec<(String, ParseError)> = Vec::new();

    // Pass 1: collect top-level let bindings.
    let mut def_order: Vec<String> = Vec::new();
    let mut defs: HashMap<String, DefInfo> = HashMap::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let line_start = i == 0 || bytes[i - 1] == b'\n';
        if line_start {
            // Skip leading spaces/tabs so INDENTED top-level defs are found:
            // palette-block brushes are hoisted to top level later but keep
            // their indentation, and their `| <draw>` clauses still need routing.
            let mut s = i;
            while s < bytes.len() && (bytes[s] == b' ' || bytes[s] == b'\t') {
                s += 1;
            }
            if s < bytes.len() && is_ident_start(bytes[s]) {
                let name_start = s;
                let mut e = s;
                while e < bytes.len() && is_ident_byte(bytes[e]) { e += 1; }
                let name = source[name_start..e].to_string();
                let j = skip_ws(bytes, e);
                if j < bytes.len() && bytes[j] == b'=' {
                    let k = skip_ws(bytes, j + 1);
                    if k < bytes.len() && bytes[k] == b'{' {
                        if let Some(body_end) = find_matching_brace(bytes, k) {
                            let body = &source[k + 1..body_end];
                            let (stripped_body, draw_tags, has_color, tag_at, tag_colors, n_colors) =
                                scan_def_body(body, draw_names, &name, &mut bad);
                            if !defs.contains_key(&name) {
                                def_order.push(name.clone());
                            }
                            defs.insert(name, DefInfo {
                                body_start: k + 1,
                                body_end,
                                has_color,
                                draw_tags,
                                tag_at,
                                tag_colors,
                                n_colors,
                                refs: Vec::new(),
                                stripped_body,
                            });
                            i = body_end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // Pass 2: discover def references.
    let def_names: HashSet<String> = defs.keys().cloned().collect();
    for info in defs.values_mut() {
        let body = &source[info.body_start..info.body_end];
        info.refs = collect_refs(body, &def_names);
    }

    // Pass 3: assign brush indices in source order (matches weresocool's own
    // assignment for `Color [...]` clauses).
    let mut name_to_brush_idx: HashMap<String, u32> = HashMap::new();
    let mut next_idx = 0u32;
    for name in &def_order {
        if defs.get(name).map_or(false, |d| d.has_color) {
            name_to_brush_idx.insert(name.clone(), next_idx);
            next_idx += defs[name].n_colors.max(1) as u32;
        }
    }

    // Pass 4: materialize inline `| draw { … }` blocks into synthetic names.
    let mut inline_draws: Vec<DrawDef> = Vec::new();
    let mut names_for_def: HashMap<String, Vec<String>> = HashMap::new();
    for name in &def_order {
        let Some(info) = defs.get(name) else { continue };
        if let Some(borrowed) = crate::dsl_extract::names_a_copy_borrows(name, info.draw_tags.len(), &names_for_def) {
            names_for_def.insert(name.clone(), borrowed);
            continue;
        }
        let mut resolved: Vec<String> = Vec::with_capacity(info.draw_tags.len());
        for (i, tag) in info.draw_tags.iter().enumerate() {
            resolved.push(match tag {
                DrawTagSource::Named(n) => n.clone(),
                DrawTagSource::Inline(pipe) => {
                    let anon = format!("__inline_draw_{}_{}", name, i);
                    inline_draws.push(DrawDef { name: anon.clone(), pipeline: pipe.clone() });
                    anon
                }
            });
        }
        names_for_def.insert(name.clone(), resolved);
    }

    // Pass 4b: write a `#__kdraw_<name>` tag WHERE each draw clause was.
    //
    // A draw in a pipe acts on the notes that flow through that point, as
    // every other op does. Inside `Overlay [a | ring, b | bar]` that is `a`
    // for `ring` and `b` for `bar` — so the tag goes back in the clause's own
    // place, not on the end of the def, where all of the def's draws would
    // land on all of its notes. The tags ride the ops through Perform / DAW
    // injection, and because a def's ops are tagged as the def is applied,
    // an inner def's tags come before those of the defs that enclose it —
    // which is the order the renderer applies them in.
    for name in &def_order {
        let Some(all) = names_for_def.get(name).cloned() else {
            continue;
        };
        if let Some(info) = defs.get_mut(name) {
            // back to front, so earlier positions stay valid
            for (n, at) in all.iter().zip(info.tag_at.iter()).rev() {
                let at = (*at).min(info.stripped_body.len());
                info.stripped_body
                    .insert_str(at, &format!("| #{}{} ", super::TAG_PREFIX, n));
            }
        }
    }

    // Pass 5: for each leaf brush, pick the effective draw — leaf's own last
    // clause if any, else the deepest-source-order composition def that
    // reaches it.
    let mut index_to_draw: HashMap<String, String> = HashMap::new();
    for leaf_name in &def_order {
        let Some(leaf_info) = defs.get(leaf_name) else { continue };
        if !leaf_info.has_color { continue }
        let Some(&idx) = name_to_brush_idx.get(leaf_name) else { continue };

        // Leaf's own draw wins if present: for each colour the def writes,
        // the last draw written where that colour flows.
        if let Some(names) = names_for_def.get(leaf_name).filter(|n| !n.is_empty()) {
            for c in 0..leaf_info.n_colors.max(1) {
                let own = names
                    .iter()
                    .enumerate()
                    .filter(|(t, _)| leaf_info.tag_colors.get(*t).map_or(true, |cs| cs.contains(&c)))
                    .map(|(_, n)| n)
                    .last();
                if let Some(last) = own {
                    index_to_draw.insert((idx + c as u32).to_string(), last.clone());
                }
            }
            continue;
        }
        // Otherwise scan composition defs whose ref-graph transitively
        // contains this leaf. Last-in-source-order wins.
        for comp_name in def_order.iter().rev() {
            if comp_name == leaf_name { continue }
            let Some(comp_info) = defs.get(comp_name) else { continue };
            if comp_info.has_color { continue }
            if crate::dsl_extract::repeats_the_body_of(comp_name).is_some() { continue }
            let Some(comp_names) = names_for_def.get(comp_name) else { continue };
            let Some(last) = comp_names.last() else { continue };
            if reaches(comp_name, leaf_name, &defs) {
                index_to_draw.insert(idx.to_string(), last.clone());
                break;
            }
        }
    }

    // Pass 6: reassemble the source, replacing each def body with its stripped form.
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut by_pos: Vec<(&String, &DefInfo)> = defs.iter().collect();
    by_pos.sort_by_key(|(_, d)| d.body_start);
    for (_name, info) in &by_pos {
        out.push_str(&source[cursor..info.body_start]); // includes `{`
        out.push_str(&info.stripped_body);
        out.push('}');
        cursor = info.body_end + 1;
    }
    out.push_str(&source[cursor..]);

    (out, index_to_draw, inline_draws, bad)
}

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

fn scan_def_body(
    body: &str,
    draw_names: &HashSet<String>,
    def: &str,
    bad: &mut Vec<(String, ParseError)>,
) -> (String, Vec<DrawTagSource>, bool, Vec<usize>, Vec<Vec<usize>>, usize) {
    let scan = crate::dsl_extract::scan_def_body(body, b"draw", draw_names, /* allow_inline = */ true);
    let mut tags = Vec::with_capacity(scan.tags.len());
    // where each KEPT tag was in the stripped body (a malformed inline block
    // is dropped, and its place with it)
    let mut tag_at = Vec::with_capacity(scan.tags.len());
    let mut tag_colors = Vec::with_capacity(scan.tags.len());
    for ((t, was_at), at) in scan.tags.into_iter().zip(scan.tag_pos.iter().copied()).zip(scan.tag_out_pos.iter().copied()) {
        let scope = crate::dsl_extract::colors_in_scope(body, was_at, &scan.color_pos);
        match t {
            crate::dsl_extract::RefTag::Named(n) => {
                tags.push(DrawTagSource::Named(n));
                tag_at.push(at);
                tag_colors.push(scope);
            }
            // Inline `| draw { … }` — parse the body into a pipeline. A
            // malformed inline is still elided from the audio (so playback
            // continues), but the composer must HEAR about it — a silently
            // dropped draw clause looks like "my visuals vanished".
            crate::dsl_extract::RefTag::Inline { body, .. } => {
                match parse_pipeline(&body) {
                    Ok(pipe) => {
                        tags.push(DrawTagSource::Inline(pipe));
                        tag_at.push(at);
                        tag_colors.push(scope);
                    }
                    Err(e) => bad.push((def.to_string(), e)),
                }
            }
        }
    }
    (scan.stripped, tags, scan.has_color, tag_at, tag_colors, scan.color_pos.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_def_with_two_colours_names_a_draw_for_each_and_the_next_def_keeps_its_own() {
        let src = "
both = { Overlay [Fm 1 | Color [red] | draw { Xa 1 }, Fm 2 | Color [blue] | draw { Ya 1 }] }
after = { Fm 3 | Color [green] | draw { Sm 2 } }
";
        let pre = extract_draws(src).expect("preprocess");
        assert_eq!(pre.color_to_draw.get("0"), Some(&"__inline_draw_both_0".to_string()));
        assert_eq!(pre.color_to_draw.get("1"), Some(&"__inline_draw_both_1".to_string()));
        assert_eq!(pre.color_to_draw.get("2"), Some(&"__inline_draw_after_0".to_string()));
    }

    #[test]
    fn extracts_top_level_draw_block() {
        let src = "
draw ring = { Xa 0.3 | Overlay 8 [Rz 1/8] }
voice = { Color [red, blue] | draw ring }
";
        let pre = extract_draws(src).expect("preprocess");
        assert_eq!(pre.draws.len(), 1);
        assert_eq!(pre.draws[0].name, "ring");
        // brush 0 should route to `ring`.
        assert_eq!(pre.color_to_draw.get("0"), Some(&"ring".to_string()));
        // The stripped source must not contain `draw ring` (the block is gone).
        assert!(!pre.stripped.contains("draw ring"));
    }

    #[test]
    fn bare_draw_ref_without_keyword() {
        // `| ring` with no `draw` keyword routes the same as `| draw ring`,
        // mirroring warp's bare `| warp_name`. Audio ops in the same chain
        // (here `Gain`) must NOT be swallowed.
        let src = "
draw ring = { Xa 0.3 | Overlay 8 [Rz 1/8] }
voice = { Color [red, blue] | Gain 1/2 | ring }
";
        let pre = extract_draws(src).expect("preprocess");
        assert_eq!(pre.color_to_draw.get("0"), Some(&"ring".to_string()));
        // The draw ref is stripped, but the audio op survives.
        assert!(!pre.stripped.contains("| ring"));
        assert!(pre.stripped.contains("Gain 1/2"));
    }

    #[test]
    fn routes_inline_draw_block() {
        let src = "
voice = { Color [red] | draw { Xa 0.3 | Overlay 8 [Rz 1/8] } }
";
        let pre = extract_draws(src).expect("preprocess");
        // One synthesized inline def.
        assert_eq!(pre.draws.len(), 1);
        assert!(pre.draws[0].name.starts_with("__inline_draw_voice_"));
        // Brush 0 routes to it.
        assert_eq!(
            pre.color_to_draw.get("0"),
            Some(&pre.draws[0].name)
        );
    }

    #[test]
    fn inline_draw_with_nothing_before_it_reads_as_asis() {
        let src = "voice = {\n  Tm 1 | Seq [\n    draw { Xa -1 },\n    AsIs | draw { Xa 1 },\n  ]\n}\n";
        let pre = extract_draws(src).unwrap();
        assert_eq!(pre.draws.len(), 2);
        let bare = pre.stripped.matches("AsIs | #").count();
        assert_eq!(bare, 2, "both elements become `AsIs | #tag`: {}", pre.stripped);
    }

    #[test]
    fn non_ascii_passthrough_preserves_bytes() {
        // UTF-8 outside draw blocks must pass through untouched — the old
        // byte-by-byte `as char` pass-through re-encoded bytes ≥ 0x80 as
        // Latin-1 mojibake (each source byte became TWO output bytes),
        // corrupting content and breaking the byte-offset invariant.
        // (No `| draw name` chain op here: chain-op elision is length-
        // changing by design; this test pins the block-blanking path.)
        let src = "
-- “détail” — smart quotes and é
draw ring = { Xa 0.3 | Overlay 8 [Rz 1/8] }
voice = { Color [red] }
-- après
";
        let pre = extract_draws(src).expect("preprocess");
        // Byte-offset invariant: output length equals input length (the
        // draw block is blanked one space per source byte).
        assert_eq!(pre.stripped.len(), src.len(), "byte offsets must stay aligned");
        // Content outside the draw block is unchanged.
        assert!(pre.stripped.contains("“détail” — smart quotes and é"));
        assert!(pre.stripped.contains("après"));
        assert!(pre.stripped.contains("Color [red]"));
        // The draw block itself is still extracted and blanked out.
        assert_eq!(pre.draws.len(), 1);
        assert_eq!(pre.draws[0].name, "ring");
        assert!(!pre.stripped.contains("draw ring"));
    }

    #[test]
    fn propagates_through_composition() {
        let src = "
draw ring = { Xa 0.3 | Overlay 8 [Rz 1/8] }
voice = { Color [red] }
main = { voice | draw ring }
";
        let pre = extract_draws(src).expect("preprocess");
        // The leaf has no own clause, but `main` reaches it.
        assert_eq!(pre.color_to_draw.get("0"), Some(&"ring".to_string()));
    }
}
