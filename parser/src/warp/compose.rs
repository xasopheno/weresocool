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
            let mut found = false;
            for_each_child(op, &mut |c| match c {
                Nested::Pipeline(p) => found |= p.source == Source::Prev || in_ops(&p.ops),
                Nested::Ops(o) => found |= in_ops(o),
            });
            found
        })
    }
    p.source == Source::Prev || in_ops(&p.ops)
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

    for d in warps.iter() {
        let user = d.name.as_str();
        let ops = &d.pipeline.ops;
        let any = (0..ops.len()).any(|i| remembering_use(ops, i, &names, user).is_some());
        if let Some(n) = buried_use(ops, &names, user, true) {
            return Err(format!(
                "`{user}` uses `{n}` inside a bracket or a sub-pipe. `{n}` remembers (it has `Prev`), \
                 and for now a def that remembers can be used only in the pipe (`| {n}`) or as \
                 `Overlay [AsIs, {n}]`"));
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
    use super::super::ast::{Source, WarpOp};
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
