//! Helpers for the lalrpop-generated warp grammar.
//!
//! Several warp ops accept order-independent named arguments with defaults
//! (`Bloom { threshold: 0.5, strength: 0.6 }`, `Fade { at: 30, dur: 1 }` etc.).
//! Encoding this in lalrpop directly would mean a combinatorial explosion of
//! grammar rules. Instead, the grammar parses a flat `Vec<(String, WarpExpr)>`
//! per call site and these helpers do the name lookup + default application.
//!
//! The semantics MUST match the hand-written parser in `parser.rs` exactly so
//! that every existing `cull_*.socool` composition parses identically.

use crate::warp::ast::{Chan, WarpExpr};

/// Parse a channel selector for the substance verbs (`r/g/b/a/rg/gb/rgb`).
/// Unknown → `R` with a loud warning (a typo'd channel mustn't fail silently).
pub fn parse_chan(s: &str) -> Chan {
    // CASE LAW v2: channels are language-provided → UPPERCASE. Lowercase
    // falls through to Named — the composer's own `state {}` field names.
    match s {
        "R" => Chan::R, "G" => Chan::G, "B" => Chan::B, "A" => Chan::A,
        "RG" => Chan::Rg, "GB" => Chan::Gb, "RGB" => Chan::Rgb,
        "Sx" => Chan::Sx, "Sy" => Chan::Sy, "Sz" => Chan::Sz, "Sw" => Chan::Sw,
        "Sxy" => Chan::Sxy, "Sxyz" => Chan::Sxyz, "Szw" => Chan::Szw,
        // Anything else is (potentially) a `state {}`-declared field name —
        // kintaro's resolve-fields pass maps it to a concrete channel, and
        // warns loudly if the name is unknown there.
        _ => Chan::Named(s.to_string()),
    }
}

/// Pull one named knob (with a default) for a single-arg substance verb, and
/// warn about any leftover keys.
pub fn take_medium_arg(mut args: Vec<(String, WarpExpr)>, op: &str, key: &str, default: f32) -> WarpExpr {
    let v = take_named_or(&mut args, key, || WarpExpr::DefaultLit(default));
    warn_leftover(op, &args, &[key]);
    v
}

/// Like `take_medium_arg` but for an op with two named scalar knobs — pull both
/// from one arg bag so leftover-checking sees them both (calling the single
/// version twice would spuriously flag the second key as unknown).
pub fn take_medium_arg2(
    mut args: Vec<(String, WarpExpr)>, op: &str,
    k1: &str, d1: f32, k2: &str, d2: f32,
) -> (WarpExpr, WarpExpr) {
    let a = take_named_or(&mut args, k1, || WarpExpr::DefaultLit(d1));
    let b = take_named_or(&mut args, k2, || WarpExpr::DefaultLit(d2));
    warn_leftover(op, &args, &[k1, k2]);
    (a, b)
}

/// Three-knob variant (`Deposit { gain, grain, cap }`).
pub fn take_medium_arg3(
    mut args: Vec<(String, WarpExpr)>, op: &str,
    k1: &str, d1: f32, k2: &str, d2: f32, k3: &str, d3: f32,
) -> (WarpExpr, WarpExpr, WarpExpr) {
    let a = take_named_or(&mut args, k1, || WarpExpr::DefaultLit(d1));
    let b = take_named_or(&mut args, k2, || WarpExpr::DefaultLit(d2));
    let c = take_named_or(&mut args, k3, || WarpExpr::DefaultLit(d3));
    warn_leftover(op, &args, &[k1, k2, k3]);
    (a, b, c)
}

fn take_named(args: &mut Vec<(String, WarpExpr)>, key: &str) -> Option<WarpExpr> {
    if let Some(pos) = args.iter().position(|(n, _)| n == key) {
        Some(args.remove(pos).1)
    } else {
        None
    }
}

fn take_named_or<F: FnOnce() -> WarpExpr>(args: &mut Vec<(String, WarpExpr)>, key: &str, default: F) -> WarpExpr {
    take_named(args, key).unwrap_or_else(default)
}

/// Fold a `RATIONAL` token (`"a/b"`) to `a/b` as f32 — same arithmetic the hand
/// tokenizer used when it collapsed `INT/INT` into one rational literal.
/// Warn (loudly, once per call) about named args no extractor consumed —
/// a typo'd key (`frq:`) must not vanish silently.
fn warn_leftover(op: &str, args: &[(String, WarpExpr)], known: &[&str]) {
    for (k, _) in args {
        eprintln!(
            "[warp] {}: unknown arg `{}:` ignored (known args: {})",
            op, k, known.join(", ")
        );
    }
}

pub use crate::dsl_expr::parse_rational;

/// Extract two named args by name (order-independent). If both are missing,
/// returns `(Lit(0.0), Lit(0.0))` — matches the hand-parser fallback shape.
pub fn extract_named_pair(args: Vec<(String, WarpExpr)>, name_a: &str, name_b: &str) -> (WarpExpr, WarpExpr) {
    let mut args = args;
    let a = take_named_or(&mut args, name_a, || WarpExpr::DefaultLit(0.0));
    let b = take_named_or(&mut args, name_b, || WarpExpr::DefaultLit(0.0));
    (a, b)
}





/// Relief(height: 4, lx: 0.4, ly: 0.6, ambient: 0.35) — all optional.
pub fn extract_relief_args(mut args: Vec<(String, WarpExpr)>) -> (WarpExpr, WarpExpr, WarpExpr, WarpExpr) {
    let height = take_named_or(&mut args, "height", || WarpExpr::DefaultLit(4.0));
    let lx = take_named_or(&mut args, "lx", || WarpExpr::DefaultLit(0.4));
    let ly = take_named_or(&mut args, "ly", || WarpExpr::DefaultLit(0.6));
    let ambient = take_named_or(&mut args, "ambient", || WarpExpr::DefaultLit(0.35));
    warn_leftover("Relief", &args, &["height", "lx", "ly", "ambient"]);
    (height, lx, ly, ambient)

}

/// Stain(r: 0.93, g: 0.90, b: 0.84, strength: 2.2) — all optional.
pub fn extract_stain_args(mut args: Vec<(String, WarpExpr)>) -> (WarpExpr, WarpExpr, WarpExpr, WarpExpr, WarpExpr) {
    let r = take_named_or(&mut args, "r", || WarpExpr::DefaultLit(0.93));
    let g = take_named_or(&mut args, "g", || WarpExpr::DefaultLit(0.90));
    let b = take_named_or(&mut args, "b", || WarpExpr::DefaultLit(0.84));
    let strength = take_named_or(&mut args, "strength", || WarpExpr::DefaultLit(2.2));
    let opacity = take_named_or(&mut args, "opacity", || WarpExpr::DefaultLit(0.35));
    warn_leftover("Stain", &args, &["r", "g", "b", "strength", "opacity"]);
    (r, g, b, strength, opacity)

}

/// Watercolor { wetness: 0.9, drying: 0.006, bleed: 2.0, deposit: 0.11, lift: 0.0 } — all optional.
pub fn extract_watercolor_args(mut args: Vec<(String, WarpExpr)>) -> (WarpExpr, WarpExpr, WarpExpr, WarpExpr, WarpExpr) {
    // Every knob points the intuitive way (bigger = more of the word):
    // wetness = water per note, drying = per-frame water loss, bleed =
    // how hard pigment chases water, deposit = pigment per note, lift =
    // per-frame pigment loss (0 = the canvas keeps everything).
    // Old knob names get a SPECIFIC migration message — a generic
    // "unknown arg" would silently substitute defaults with inverted
    // semantics (fade 0.963 ≠ lift default 0 — a never-fading canvas).
    for (old, new_name, invert) in [
        ("wet", "wetness", false),
        ("evap", "drying", true),
        ("flow", "bleed", false),
        ("gain", "deposit", false),
        ("fade", "lift", true),
    ] {
        if let Some(i) = args.iter().position(|(k, _)| k == old) {
            args.remove(i);
            eprintln!(
                "[warp] Watercolor: `{old}:` was renamed to `{new_name}:`{} — \
                 the old value is IGNORED and the default used; update the piece",
                if invert { " (inverted: new = 1 - old)" } else { "" }
            );
        }
    }
    let wetness = take_named_or(&mut args, "wetness", || WarpExpr::DefaultLit(0.9));
    let drying = take_named_or(&mut args, "drying", || WarpExpr::DefaultLit(0.006));
    let bleed = take_named_or(&mut args, "bleed", || WarpExpr::DefaultLit(2.0));
    let deposit = take_named_or(&mut args, "deposit", || WarpExpr::DefaultLit(0.11));
    let lift = take_named_or(&mut args, "lift", || WarpExpr::DefaultLit(0.0));
    warn_leftover("Watercolor", &args, &["wetness", "drying", "bleed", "deposit", "lift"]);
    (wetness, drying, bleed, deposit, lift)
}


pub fn extract_osc_args(args: Vec<(String, WarpExpr)>) -> (WarpExpr, WarpExpr, WarpExpr) {
    let mut args = args;
    let freq   = take_named_or(&mut args, "freq",   || WarpExpr::DefaultLit(60.0));
    let sync   = take_named_or(&mut args, "sync",   || WarpExpr::DefaultLit(0.1));
    let offset = take_named_or(&mut args, "offset", || WarpExpr::DefaultLit(0.0));
    (freq, sync, offset)
}

/// `Noise { scale: 10.0, offset: 0.1 }`.
pub fn extract_noise_args(args: Vec<(String, WarpExpr)>) -> (WarpExpr, WarpExpr) {
    let mut args = args;
    let scale  = take_named_or(&mut args, "scale",  || WarpExpr::DefaultLit(10.0));
    let offset = take_named_or(&mut args, "offset", || WarpExpr::DefaultLit(0.1));
    (scale, offset)
}


/// The key a channel is written under inside a `slope:`/`gradx:`/`grady:`
/// marker. A declared `state {}` name keeps its NAME so kintaro's
/// resolve-fields pass can canonicalise it like every other channel
/// reference; a builtin keeps its spelling. Stringifying the Debug repr
/// instead — which is what this did first — produced `Named("h")`, which no
/// resolver recognises, so `slope(h)` silently read the wrong channel.
pub fn chan_key(c: &crate::warp::ast::Chan) -> String {
    match c {
        crate::warp::ast::Chan::Named(n) => n.clone(),
        other => format!("{:?}", other),
    }
}


// ── Overlay ────────────────────────────────────────────────────────────────

use crate::warp::ast::{WarpOp, WarpPipeline};

/// An `Overlay` item that begins with a source: none of the current image
/// (`Mute`), plus that one.
pub fn sourced_item(p: WarpPipeline) -> Vec<WarpOp> {
    vec![WarpOp::Mute, WarpOp::Add(Box::new(p))]
}

/// `Overlay [AsIs, <an image>]` is the commonest shape there is — the
/// picture plus this frame — and it is exactly `WarpOp::Add`, which the
/// feedback lint, the loop guard and the canvas passes all know by sight.
/// Every other shape is a general `Overlay`.
pub fn overlay(rule: crate::warp::ast::OverlayRule, mut layers: Vec<Vec<WarpOp>>) -> WarpOp {
    let plain_sum = rule == crate::warp::ast::OverlayRule::Sum
        && layers.len() == 2
        && matches!(layers[0].as_slice(), [WarpOp::AsIs])
        && matches!(layers[1].as_slice(), [WarpOp::Mute, WarpOp::Add(_)]);
    if plain_sum {
        if let Some(WarpOp::Add(p)) = layers.pop().and_then(|mut l| l.pop()) {
            return WarpOp::Add(p);
        }
        unreachable!("shape checked above");
    }
    WarpOp::Overlay { rule, layers }
}

/// The most copies a counted `Overlay` makes. Each copy is one more read of
/// the picture, and copy k does the item's words k times.
pub const OVERLAY_COUNT_MAX: usize = 64;

/// `Overlay <rule> n [item]`: n copies of each item, copy k being the item
/// done k times, so `Overlay 5 [Rz 1/5]` is five turns a fifth apart, as in
/// a draw. Copy 0 is the picture as it is (an item that is its own image
/// starts from that image instead).
#[allow(clippy::needless_pass_by_value)]
pub fn counted_overlay(rule: crate::warp::ast::OverlayRule, count: &str, layers: Vec<Vec<WarpOp>>) -> WarpOp {
    let n = count.parse::<f64>().map(|c| c.max(1.0) as usize).unwrap_or(1).min(OVERLAY_COUNT_MAX);
    let mut copies: Vec<Vec<WarpOp>> = Vec::with_capacity(n * layers.len());
    for item in layers {
        for k in 0..n {
            copies.push(match item.as_slice() {
                [WarpOp::Mute, WarpOp::Add(p)] => {
                    let ops: Vec<WarpOp> = std::iter::repeat(p.ops.clone()).take(k).flatten().collect();
                    sourced_item(WarpPipeline { source: p.source.clone(), ops })
                }
                _ if k == 0 => vec![WarpOp::AsIs],
                _ => std::iter::repeat(item.clone()).take(k).flatten().collect(),
            });
        }
    }
    overlay(rule, copies)
}

// ── Set ────────────────────────────────────────────────────────────────────

/// `Set F (…)`. Inside the expression the field's own name means "this
/// channel's value", so one expression can be a curve applied to every
/// channel (`Set RGB (pow(RGB, 0.9))`).
pub fn set(field: crate::warp::ast::Chan, mut value: Vec<WarpExpr>) -> WarpOp {
    fn own(e: &mut WarpExpr, field: &crate::warp::ast::Chan) {
        if let WarpExpr::Field(name) = e {
            if &parse_chan(name) == field {
                *name = "Self".to_string();
            }
            return;
        }
        crate::dsl_expr::for_each_child_mut(e, &mut |c| own(c, field));
    }
    for v in value.iter_mut() {
        own(v, &field);
    }
    WarpOp::Set { field, value }
}

/// `ColorGrade { … }`: its keys as written, each one known and written
/// once. `Err` names the key that is not one, and lists the ones that are.
pub fn color_grade(keys: Vec<(String, WarpExpr)>) -> Result<WarpOp, String> {
    use super::ast::COLOR_GRADE_KEYS;
    for (i, (key, _)) in keys.iter().enumerate() {
        if !COLOR_GRADE_KEYS.iter().any(|(known, _)| known == key) {
            let known: Vec<&str> = COLOR_GRADE_KEYS.iter().map(|(k, _)| *k).collect();
            return Err(format!("ColorGrade has no `{key}`: it takes {}", known.join(", ")));
        }
        if keys[..i].iter().any(|(earlier, _)| earlier == key) {
            return Err(format!("ColorGrade is given `{key}` twice"));
        }
    }
    Ok(WarpOp::ColorGrade(keys))
}

/// `Color [name]` in a warp: a `Tint` by that colour's r, g, b. `Err` says
/// the word is not a colour.
pub fn colour(name: &str) -> Result<(f32, f32, f32), String> {
    use weresocool_ast::{color::ColorValue, CssOrHex};
    let written = if name.starts_with('#') { CssOrHex::Hex(name.to_string()) } else { CssOrHex::Css(name.to_string()) };
    match weresocool_ast::color::parse_color_set(vec![written], None) {
        Ok(ColorValue::ColorSet { colors, .. }) if !colors.is_empty() => {
            let c = &colors[0];
            Ok((c.r, c.g, c.b))
        }
        _ => Err(format!("`{name}` is not a colour")),
    }
}

/// The picture through a colour. Its three numbers are not written in the
/// source (a colour is one word there), so they are `DefaultLit`: a knob is
/// found by counting the numbers that are written.
pub fn colour_through(c: (f32, f32, f32)) -> WarpOp {
    WarpOp::Tint(WarpExpr::DefaultLit(c.0), WarpExpr::DefaultLit(c.1), WarpExpr::DefaultLit(c.2))
}

/// A colour with no picture before it: that colour, everywhere.
pub fn colour_everywhere(c: (f32, f32, f32)) -> WarpOp {
    set(crate::warp::ast::Chan::Rgb, vec![WarpExpr::DefaultLit(c.0), WarpExpr::DefaultLit(c.1), WarpExpr::DefaultLit(c.2)])
}
