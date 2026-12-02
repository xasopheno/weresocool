//! A warp name used inside another warp: those words, written here.
//!
//! ```text
//! trail = { Warp { Prev | Sm 0.99 | Decay 0.95 | Overlay [AsIs, Scene] } }
//! hall  = { Warp { Prev | Blur 3 | Decay 0.985 | Overlay [AsIs, Scene | Bm 0.005] } }
//! air   = { Warp { trail | Overlay [AsIs, hall] } }
//! ```
//!
//! The grammar reads a bare name as "that def's picture" (`Scene(name)`),
//! which is right when voices are piped into that def somewhere: it exists,
//! and this taps it. When NOTHING is piped into it, there is no picture to
//! tap, and the name can only mean its words. This pass gives it that
//! meaning:
//!
//! * a def that does not remember (no `Prev`): its ops are written in place;
//! * a def that remembers: it needs its own pass, so the def that uses it is
//!   laid out as a row of passes, and every voice piped into that def is
//!   piped through the row instead.
//!
//! The writer never sees the row. For `air` above it is
//! `trail`, `hall`, and one more pass that adds `trail` back.

use std::collections::{HashMap, HashSet};

use super::ast::{for_each_child, for_each_child_mut, Nested, NestedMut, Source, WarpDef, WarpOp, WarpPipeline};

/// Does this pipeline read its own last frame anywhere?
fn remembers(p: &WarpPipeline) -> bool {
    fn in_ops(ops: &[WarpOp]) -> bool {
        ops.iter().any(|op| {
            let mut found = matches!(op, WarpOp::Raw(text) if raw_calls(text, "Prev"));
            for_each_child(op, &mut |c| match c {
                Nested::Pipeline(p) => found |= p.source == Source::Prev || in_ops(&p.ops),
                Nested::Ops(o) => found |= in_ops(o),
            });
            found
        })
    }
    p.source == Source::Prev || in_ops(&p.ops)
}

/// Does a `Raw { }` block call `word(…)`? `Prev(at)` in WGSL is the same
/// memory as the word `Prev`: the def that holds it needs a pass of its own.
fn raw_calls(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(off) = text[from..].find(word) {
        let at = from + off;
        from = at + word.len();
        let starts = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_' || bytes[at - 1] == b'.');
        if starts && text[from..].trim_start().starts_with('(') {
            return true;
        }
    }
    false
}

/// The name a `[Mute, Add(Scene(name) | ops)]` pair or an `Add(Scene(name) | ops)` reads.
fn used_name(p: &WarpPipeline) -> Option<&str> {
    match &p.source {
        Source::SceneOf(n) => Some(n.as_str()),
        _ => None,
    }
}

struct Names<'a> {
    /// every warp def, by name
    defs: &'a HashMap<String, WarpDef>,
    /// names some voice is piped into: those are pictures that exist
    routed: &'a HashSet<String>,
}

impl Names<'_> {
    /// A def nothing is piped into: the name means its words.
    fn words(&self, name: &str) -> Option<&WarpDef> {
        if self.routed.contains(name) {
            return None;
        }
        self.defs.get(name)
    }
}

/// Write every use of a def that does not remember in place, at any depth.
/// Returns whether anything changed.
fn inline_plain(ops: &mut Vec<WarpOp>, names: &Names, user: &str) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < ops.len() {
        // `| name`, or an Overlay item that is a name: [Mute, Add(Scene(name) | tail)]
        let pair = match (&ops[i], ops.get(i + 1)) {
            (WarpOp::Mute, Some(WarpOp::Add(p))) => used_name(p)
                .filter(|n| *n != user)
                .and_then(|n| names.words(n))
                .filter(|d| !remembers(&d.pipeline) && d.pipeline.source == Source::Scene)
                .map(|d| {
                    let mut v = d.pipeline.ops.clone();
                    v.extend(p.ops.clone());
                    v
                }),
            _ => None,
        };
        if let Some(v) = pair {
            let n = v.len();
            ops.splice(i..i + 2, v);
            changed = true;
            i += n;
            continue;
        }
        // `Overlay [AsIs, name]`, which the grammar folds to a plain Add
        let folded = match &ops[i] {
            WarpOp::Add(p) => used_name(p)
                .filter(|n| *n != user)
                .and_then(|n| names.words(n))
                .filter(|d| !remembers(&d.pipeline) && d.pipeline.source == Source::Scene)
                .map(|d| {
                    let mut v = d.pipeline.ops.clone();
                    v.extend(p.ops.clone());
                    v
                }),
            _ => None,
        };
        if let Some(v) = folded {
            ops[i] = WarpOp::Overlay {
                rule: super::ast::OverlayRule::Sum,
                layers: vec![vec![WarpOp::AsIs], v],
            };
            changed = true;
        }
        for_each_child_mut(&mut ops[i], &mut |c| match c {
            NestedMut::Pipeline(p) => changed |= inline_plain(&mut p.ops, names, user),
            NestedMut::Ops(o) => changed |= inline_plain(o, names, user),
        });
        i += 1;
    }
    changed
}

/// One use of a def that remembers, at the top of a def's pipe.
enum Use<'a> {
    /// `| name`
    Pipe(&'a str),
    /// `Overlay [AsIs, name | tail]`
    Beside(&'a str, &'a [WarpOp]),
}

fn remembering_use<'a>(ops: &'a [WarpOp], i: usize, names: &Names, user: &str) -> Option<(Use<'a>, usize)> {
    let stateful = |n: &str| n != user && names.words(n).map(|d| remembers(&d.pipeline)).unwrap_or(false);
    match (&ops[i], ops.get(i + 1)) {
        (WarpOp::Mute, Some(WarpOp::Add(p))) if p.ops.is_empty() => {
            used_name(p).filter(|n| stateful(n)).map(|n| (Use::Pipe(n), 2))
        }
        (WarpOp::Add(p), _) => used_name(p).filter(|n| stateful(n)).map(|n| (Use::Beside(n, &p.ops), 1)),
        _ => None,
    }
}

/// An `Overlay` item as a plain pipe: `name | tail`, which the grammar holds
/// as `[Mute, Add(Scene(name) | tail)]`, becomes `| name | tail`.
fn item_as_pipe(layer: &[WarpOp], names: &Names, user: &str) -> Vec<WarpOp> {
    if let [WarpOp::Mute, WarpOp::Add(p)] = layer {
        let named = used_name(p).filter(|n| *n != user).and_then(|n| names.words(n)).is_some();
        if named && !p.ops.is_empty() {
            let mut flat = vec![
                WarpOp::Mute,
                WarpOp::Add(Box::new(WarpPipeline { source: p.source.clone(), ops: Vec::new() })),
            ];
            flat.extend(p.ops.iter().cloned());
            return flat;
        }
    }
    layer.to_vec()
}

/// Does this item, read as a pipe, use a def that remembers at its top?
fn item_remembers(layer: &[WarpOp], names: &Names, user: &str) -> bool {
    let flat = item_as_pipe(layer, names, user);
    (0..flat.len()).any(|i| matches!(remembering_use(&flat, i, names, user), Some((Use::Pipe(_), _))))
}

/// `Overlay <rule> [.., name | tail, ..]` at the top of a def, where `name`
/// remembers: which item it is.
fn remembering_item(op: &WarpOp, names: &Names, user: &str) -> Result<Option<usize>, String> {
    let WarpOp::Overlay { layers, .. } = op else { return Ok(None) };
    let found: Vec<usize> = (0..layers.len()).filter(|i| item_remembers(&layers[*i], names, user)).collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        _ => Err(format!(
            "`{user}` has an `Overlay` with more than one item that remembers (has `Prev`). \
             For now one item of an `Overlay` may remember: join the others in a def of their own")),
    }
}

/// An item that does not remember, sitting beside one that does: it is
/// applied to what came in, which by then is the pass named `before`.
fn item_read_from(layer: &[WarpOp], before: &str, user: &str) -> Result<Vec<WarpOp>, String> {
    let from_before = |ops: Vec<WarpOp>| {
        vec![WarpOp::Mute, WarpOp::Add(Box::new(WarpPipeline { source: Source::SceneOf(before.to_string()), ops }))]
    };
    match layer {
        [WarpOp::Mute, WarpOp::Add(p)] => match &p.source {
            Source::Scene => Ok(from_before(p.ops.clone())),
            Source::SceneOf(other) => Err(format!(
                "`{user}` has an `Overlay` with an item that remembers beside `{other}`, another picture. \
                 For now a pass reads one other picture: join `{other}` in a def of its own")),
            _ => Ok(layer.to_vec()),
        },
        [WarpOp::AsIs] => Ok(from_before(Vec::new())),
        ops => Ok(from_before(ops.to_vec())),
    }
}

/// The pass that holds what came in, for the other items of an `Overlay` to
/// read once the item that remembers has run on it. `Persist` keeps its
/// cover as it came, so a `Stack` over it hides what the marks hide.
fn what_came_in_with_its_cover() -> Vec<WarpOp> {
    vec![WarpOp::Persist]
}

/// Is a def that remembers used anywhere this pass cannot lay out?
fn buried_use(ops: &[WarpOp], names: &Names, user: &str, top: bool) -> Option<String> {
    for (i, op) in ops.iter().enumerate() {
        if !top {
            if let Some((u, _)) = remembering_use(ops, i, names, user) {
                return Some(match u { Use::Pipe(n) | Use::Beside(n, _) => n.to_string() });
            }
        }
        let mut found = None;
        for_each_child(op, &mut |c| {
            if found.is_some() { return; }
            match c {
                // the pipeline of a top-level `Add(Scene(name) …)` is the use itself
                Nested::Pipeline(p) => found = buried_use(&p.ops, names, user, false),
                Nested::Ops(o) => found = buried_use(o, names, user, false),
            }
        });
        if found.is_some() { return found; }
    }
    None
}

/// `Overlay [a, b] | under` is ONE picture through `under`: one memory, and
/// under a rule, what came in is everything that came in. Voices reach
/// `under` by different roads (one through a grade of its own, one bare), and
/// a road is a row of passes with its own pictures, so left alone each road
/// would run its own copy of `under` and the copies would be added: a field
/// grown from one voice would lie over another voice's marks.
///
/// So one road carries `under`, and every other road stops where `under`
/// begins. Its picture is not laid on the frame; a pass at the head of
/// `under` adds it to what the carrier brought. Returns those passes.
///
/// Left as it was (a copy per road) when the roads cannot be told apart by
/// the name they end on, or when a road's picture is also shown by itself.
fn one_picture_for_every_voice_that_reaches(
    name: &str,
    row: &[String],
    chains: &mut HashMap<String, Vec<String>>,
    blend_modes: &mut HashMap<String, super::ast::WarpBlendMode>,
) -> Vec<WarpDef> {
    use std::collections::BTreeSet;
    let split = |chain: &Vec<String>| {
        let at = chain.iter().position(|c| c == name)?;
        Some((chain[..at].to_vec(), chain[at + 1..].to_vec()))
    };
    let roads: BTreeSet<Vec<String>> = chains.values().filter_map(|c| split(c)).map(|(road, _)| road).collect();
    let afters: BTreeSet<Vec<String>> = chains.values().filter_map(|c| split(c)).map(|(_, after)| after).collect();
    if roads.len() < 2 || afters.len() != 1 {
        return Vec::new();
    }
    let after = afters.into_iter().next().unwrap_or_default();
    let carrier = roads.iter().min_by_key(|road| road.len()).cloned().unwrap_or_default();
    let others: Vec<&Vec<String>> = roads.iter().filter(|road| **road != carrier).collect();
    let ends: Vec<&String> = others.iter().filter_map(|road| road.last()).collect();
    let told_apart = ends.len() == others.len() && ends.iter().collect::<BTreeSet<_>>().len() == ends.len();
    let end_is_only_an_end = ends.iter().all(|end| {
        !blend_modes.contains_key(*end)
            && !carrier.contains(*end)
            && !after.contains(*end)
            && chains.values().all(|c| match split(c) {
                Some((road, _)) => road.iter().filter(|w| w == end).count() <= 1 && (road.last() == Some(*end) || !road.contains(*end)),
                None => !c.contains(*end),
            })
    });
    if !told_apart || !end_is_only_an_end {
        return Vec::new();
    }

    let mut joins: Vec<WarpDef> = Vec::new();
    for end in &ends {
        blend_modes.insert((*end).clone(), super::ast::WarpBlendMode::ReadByName);
        joins.push(WarpDef {
            name: format!("{name}__with_{end}"),
            state_names: Vec::new(),
            pipeline: WarpPipeline {
                source: Source::Scene,
                ops: vec![
                    WarpOp::Add(Box::new(WarpPipeline { source: Source::SceneOf((*end).clone()), ops: Vec::new() })),
                    WarpOp::Persist,
                ],
            },
        });
    }
    let mut carried = carrier.clone();
    carried.extend(joins.iter().map(|j| j.name.clone()));
    carried.extend(row.iter().cloned());
    carried.extend(after);
    for chain in chains.values_mut() {
        let Some((road, _)) = split(chain) else { continue };
        *chain = if road == carrier { carried.clone() } else { road };
    }
    joins
}

/// Lay out every def that uses another warp by name. `chains` is the
/// brush → row-of-warps table; a def that becomes a row is replaced in it.
pub fn compose(
    warps: &mut Vec<WarpDef>,
    chains: &mut HashMap<String, Vec<String>>,
    blend_modes: &mut HashMap<String, super::ast::WarpBlendMode>,
) -> Result<(), String> {
    let routed: HashSet<String> = chains.values().flatten().cloned().collect();

    // 1. Defs that do not remember: written in place, to a fixed point.
    for _ in 0..8 {
        let defs: HashMap<String, WarpDef> = warps.iter().map(|d| (d.name.clone(), d.clone())).collect();
        let names = Names { defs: &defs, routed: &routed };
        let mut changed = false;
        for d in warps.iter_mut() {
            let user = d.name.clone();
            changed |= inline_plain(&mut d.pipeline.ops, &names, &user);
        }
        if !changed { break; }
    }

    // 2. Defs that remember: the def that uses them becomes a row of passes.
    let defs: HashMap<String, WarpDef> = warps.iter().map(|d| (d.name.clone(), d.clone())).collect();
    let names = Names { defs: &defs, routed: &routed };
    let mut taken: HashMap<String, usize> = HashMap::new();   // uses so far, per def
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();     // def → its row
    let mut made: Vec<WarpDef> = Vec::new();
    let mut joined_by_rule: HashSet<String> = HashSet::new();

    for d in warps.iter() {
        let user = d.name.as_str();
        let ops = &d.pipeline.ops;
        let mut any = (0..ops.len()).any(|i| remembering_use(ops, i, &names, user).is_some());
        let buried = |n: String| format!(
            "`{user}` uses `{n}` inside a nested bracket or a sub-pipe. `{n}` remembers (it has `Prev`), \
             and for now a def that remembers can be used only in the pipe (`| {n}`) or as an item \
             of an `Overlay` at the top of the def (`Overlay Stack [{n}, AsIs]`)");
        for op in ops.iter() {
            match (remembering_item(op, &names, user)?, op) {
                (Some(which), WarpOp::Overlay { layers, .. }) => {
                    any = true;
                    for (i, layer) in layers.iter().enumerate() {
                        let flat = if i == which { item_as_pipe(layer, &names, user) } else { layer.clone() };
                        if let Some(n) = buried_use(&flat, &names, user, i == which) {
                            return Err(buried(n));
                        }
                    }
                }
                _ => {
                    if let Some(n) = buried_use(std::slice::from_ref(op), &names, user, true) {
                        return Err(buried(n));
                    }
                }
            }
        }
        if !any { continue; }
        if remembers(&d.pipeline) || d.pipeline.source != Source::Scene {
            return Err(format!(
                "`{user}` remembers (it has `Prev`) and also uses another def that remembers. \
                 For now put the `Prev` part in its own def and name it here"));
        }

        let mut row: Vec<String> = Vec::new();
        let mut open: Option<Vec<WarpOp>> = None;
        let mut k = 0usize;
        let fresh = |k: &mut usize| { *k += 1; format!("{user}__{k}") };
        let close = |open: &mut Option<Vec<WarpOp>>, row: &mut Vec<String>, made: &mut Vec<WarpDef>, k: &mut usize| {
            if let Some(ops) = open.take() {
                let name = fresh(k);
                made.push(WarpDef { name: name.clone(), state_names: Vec::new(), pipeline: WarpPipeline { source: Source::Scene, ops } });
                row.push(name);
            }
        };
        // the pass for one use of `n`: the def itself the first time, a copy after
        let mut unit = |n: &str, row: &mut Vec<String>, made: &mut Vec<WarpDef>, k: &mut usize| {
            let uses = taken.entry(n.to_string()).or_insert(0);
            *uses += 1;
            if *uses == 1 {
                row.push(n.to_string());
            } else {
                *k += 1;
                let name = format!("{user}__{k}");
                let mut copy = defs[n].clone();
                copy.name = name.clone();
                made.push(copy);
                row.push(name);
            }
        };

        let mut i = 0;
        while i < ops.len() {
            if let (Some(which), WarpOp::Overlay { rule, layers }) = (remembering_item(&ops[i], &names, user)?, &ops[i]) {
                if open.is_none() && row.is_empty() { open = Some(what_came_in_with_its_cover()); }
                close(&mut open, &mut row, &mut made, &mut k);
                let before = row.last().cloned().expect("a pass before the Overlay");
                let flat = item_as_pipe(&layers[which], &names, user);
                let mut j = 0;
                while j < flat.len() {
                    match remembering_use(&flat, j, &names, user) {
                        Some((Use::Pipe(n), step)) => {
                            close(&mut open, &mut row, &mut made, &mut k);
                            unit(n, &mut row, &mut made, &mut k);
                            j += step;
                        }
                        _ => {
                            open.get_or_insert_with(Vec::new).push(flat[j].clone());
                            j += 1;
                        }
                    }
                }
                let words_after_the_last_memory = open.take().filter(|t| !t.is_empty()).unwrap_or_else(|| vec![WarpOp::AsIs]);
                let mut joined = Vec::with_capacity(layers.len());
                for (n, layer) in layers.iter().enumerate() {
                    joined.push(if n == which {
                        words_after_the_last_memory.clone()
                    } else {
                        item_read_from(layer, &before, user)?
                    });
                }
                open = Some(vec![WarpOp::Overlay { rule: *rule, layers: joined }]);
                joined_by_rule.insert(d.name.clone());
                i += 1;
                continue;
            }
            match remembering_use(ops, i, &names, user) {
                Some((Use::Pipe(n), step)) => {
                    close(&mut open, &mut row, &mut made, &mut k);
                    unit(n, &mut row, &mut made, &mut k);
                    i += step;
                }
                Some((Use::Beside(n, tail), step)) => {
                    // what came in must be a pass of its own, to be added back
                    if open.is_none() && row.is_empty() { open = Some(Vec::new()); }
                    close(&mut open, &mut row, &mut made, &mut k);
                    let before = row.last().cloned().expect("a pass before the use");
                    unit(n, &mut row, &mut made, &mut k);
                    let mut join = tail.to_vec();
                    join.push(WarpOp::Add(Box::new(WarpPipeline { source: Source::SceneOf(before), ops: Vec::new() })));
                    open = Some(join);
                    i += step;
                }
                None => {
                    open.get_or_insert_with(Vec::new).push(ops[i].clone());
                    i += 1;
                }
            }
        }
        close(&mut open, &mut row, &mut made, &mut k);
        rows.push((d.name.clone(), row));
    }

    if rows.is_empty() { return Ok(()); }

    for (name, row) in &rows {
        if let (Some(mode), Some(last)) = (blend_modes.get(name).cloned(), row.last()) {
            blend_modes.insert(last.clone(), mode);
        }
        if joined_by_rule.contains(name) {
            made.extend(one_picture_for_every_voice_that_reaches(name, row, chains, blend_modes));
        }
        for chain in chains.values_mut() {
            let mut out = Vec::with_capacity(chain.len() + row.len());
            for c in chain.drain(..) {
                if &c == name { out.extend(row.iter().cloned()); } else { out.push(c); }
            }
            *chain = out;
        }
    }
    let gone: HashSet<&String> = rows.iter().map(|(n, _)| n).collect();
    warps.retain(|d| !gone.contains(&d.name));
    warps.extend(made);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::ast::{OverlayRule, Source, WarpBlendMode, WarpOp};
    use super::super::preprocess::extract_warps;

    #[test]
    fn a_def_that_does_not_remember_is_written_in_place() {
        let src = "warp drift = { Sm 0.99 }\n\
                   warp air = { Prev | drift | Decay 0.9 | Overlay [AsIs, Scene] }\n\
                   main = { Fm 1 | Color [red] | air }\n";
        let pre = extract_warps(src).expect("loads");
        assert_eq!(pre.color_to_chain["0"], vec!["air".to_string()]);
        let air = pre.warps.iter().find(|w| w.name == "air").expect("air");
        assert!(matches!(air.pipeline.ops[0], WarpOp::Scale(_)), "{:?}", air.pipeline.ops);
    }

    #[test]
    fn a_def_that_remembers_gets_its_own_pass() {
        // the trail, and some of it through the hall
        let src = "warp trail = { Prev | Decay 0.9 | Overlay [AsIs, Scene] }\n\
                   warp hall = { Prev | Blur 3 | Decay 0.98 | Overlay [AsIs, Scene | Bm 0.005] }\n\
                   warp air = { trail | Overlay [AsIs, hall] }\n\
                   main = { Fm 1 | Color [red] | air }\n";
        let pre = extract_warps(src).expect("loads");
        let row: Vec<String> = ["trail", "hall", "air__1"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pre.color_to_chain["0"], row);
        assert!(pre.warps.iter().all(|w| w.name != "air"), "`air` is the row, not a pass");
        let join = pre.warps.iter().find(|w| w.name == "air__1").expect("the pass that adds the trail back");
        assert_eq!(join.pipeline.source, Source::Scene);
        match join.pipeline.ops.as_slice() {
            [WarpOp::Add(p)] => assert_eq!(p.source, Source::SceneOf("trail".to_string())),
            other => panic!("expected one Add of the trail, got {other:?}"),
        }
    }

    const FIELD_AND_LIGHT: &str = "warp field = { Raw { color = Prev(uv) * 0.9 + AsIs(uv); } }\n\
                                   warp lit = { Raw { color = AsIs(uv + vec2<f32>(0.01, 0.0)) * 2.0; } }\n";

    #[test]
    fn a_raw_block_that_calls_prev_remembers() {
        let src = format!("{FIELD_AND_LIGHT}warp both = {{ field | lit }}\nmain = {{ Fm 1 | Color [red] | both }}\n");
        let pre = extract_warps(&src).expect("loads");
        let row: Vec<String> = ["field", "both__1"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pre.color_to_chain["0"], row, "`field` keeps its own pass and its own last frame");
        let lit = pre.warps.iter().find(|w| w.name == "both__1").expect("the pass after the field");
        assert!(matches!(lit.pipeline.ops.as_slice(), [WarpOp::Raw(_)]), "{:?}", lit.pipeline.ops);
    }

    #[test]
    fn a_def_that_remembers_under_a_rule_runs_on_what_came_in_and_is_joined_with_it() {
        let src = format!(
            "{FIELD_AND_LIGHT}warp under = {{ Overlay Stack [field | lit | Bm 0.5, AsIs] }}\n\
             main = {{ Fm 1 | Color [red] | under }}\n");
        let pre = extract_warps(&src).expect("loads");
        let row: Vec<String> = ["under__1", "field", "under__2"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pre.color_to_chain["0"], row);
        let came_in = pre.warps.iter().find(|w| w.name == "under__1").expect("what came in");
        assert_eq!(came_in.pipeline.source, Source::Scene);
        assert!(matches!(came_in.pipeline.ops.as_slice(), [WarpOp::Persist]), "{:?}", came_in.pipeline.ops);
        let join = pre.warps.iter().find(|w| w.name == "under__2").expect("the pass that stacks");
        match join.pipeline.ops.as_slice() {
            [WarpOp::Overlay { rule: OverlayRule::Stack, layers }] => {
                assert!(matches!(layers[0].as_slice(), [WarpOp::Raw(_), WarpOp::Gain(_)]), "the field, lit and turned down: {:?}", layers[0]);
                match layers[1].as_slice() {
                    [WarpOp::Mute, WarpOp::Add(p)] => {
                        assert_eq!(p.source, Source::SceneOf("under__1".to_string()), "`AsIs` is what came in, not the field");
                        assert!(p.ops.is_empty());
                    }
                    other => panic!("expected what came in on top, got {other:?}"),
                }
            }
            other => panic!("expected one Overlay Stack, got {other:?}"),
        }
    }

    #[test]
    fn a_grade_after_paint_is_laid_the_way_the_paint_is() {
        let src = "warp lit over = { Scene | Bm 1.1 }\n\
                   warp glow = { Scene | Bm 1.1 }\n\
                   main = { Fm 1 | Color [red] | lit | ColorGrade }\n";
        let pre = extract_warps(src).expect("loads");
        let chain = &pre.color_to_chain["0"];
        assert_eq!(chain.len(), 2);
        assert_eq!(pre.warp_blend_modes.get(&chain[1]), Some(&WarpBlendMode::Over));

        let src = "warp glow = { Scene | Bm 1.1 }\n\
                   main = { Fm 1 | Color [red] | glow | ColorGrade { exposure: 0.5 } }\n";
        let pre = extract_warps(src).expect("loads");
        assert_eq!(pre.warp_blend_modes.get(&pre.color_to_chain["0"][1]), None, "light stays light");
    }

    #[test]
    fn voices_that_reach_a_rule_by_different_roads_are_one_picture_under_it() {
        let src = format!(
            "{FIELD_AND_LIGHT}warp grade = {{ Scene | Bm 1.1 }}\n\
             a = {{ Fm 1 | Color [red] | grade }}\n\
             b = {{ Fm 2 | Color [blue] }}\n\
             main = {{ Overlay [a, b] | warp {{ Overlay Stack [field | lit, AsIs] }} }}\n");
        let pre = extract_warps(&src).expect("loads");
        let under = "__inline_main_0";
        assert_eq!(pre.color_to_chain["0"], vec!["grade".to_string()], "the graded voice stops where the rule begins");
        assert_eq!(pre.warp_blend_modes.get("grade"), Some(&WarpBlendMode::ReadByName), "and is not laid on the frame");
        let one: Vec<String> = [format!("{under}__with_grade"), format!("{under}__1"), "field".into(), format!("{under}__2")].to_vec();
        assert_eq!(pre.color_to_chain["1"], one, "one field, grown from both voices");
        let with = pre.warps.iter().find(|w| w.name == format!("{under}__with_grade")).expect("the pass that adds the graded voice");
        assert!(matches!(with.pipeline.ops.as_slice(), [WarpOp::Add(p), WarpOp::Persist] if p.source == Source::SceneOf("grade".to_string())), "{:?}", with.pipeline.ops);
        assert_eq!(pre.warps.iter().filter(|w| w.name == "field").count(), 1);
    }

    #[test]
    fn two_items_that_remember_in_one_overlay_are_refused_by_name() {
        let src = format!(
            "{FIELD_AND_LIGHT}warp trail = {{ Prev | Decay 0.9 | Overlay [AsIs, Scene] }}\n\
             warp under = {{ Overlay Stack [field, trail, AsIs] }}\n\
             main = {{ Fm 1 | Color [red] | under }}\n");
        let why = match extract_warps(&src) {
            Err(super::super::preprocess::PreprocessError::Compose(why)) => why,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(why.contains("more than one item that remembers"), "{why}");
    }

    #[test]
    fn a_picture_voices_are_piped_into_is_still_read_as_that_picture() {
        // `veil` has a voice of its own, so `Overlay [AsIs, veil]` taps it
        let src = "warp veil = { Prev | Decay 0.9 | Overlay [AsIs, Scene] }\n\
                   warp both = { Scene | Overlay [AsIs, veil] }\n\
                   a = { Fm 1 | Color [red] | veil }\n\
                   b = { Fm 2 | Color [blue] | both }\n\
                   main = { Overlay [a, b] }\n";
        let pre = extract_warps(src).expect("loads");
        assert_eq!(pre.color_to_chain["1"], vec!["both".to_string()]);
        let both = pre.warps.iter().find(|w| w.name == "both").expect("both");
        assert!(matches!(&both.pipeline.ops[0], WarpOp::Add(p) if p.source == Source::SceneOf("veil".to_string())));
    }
}
