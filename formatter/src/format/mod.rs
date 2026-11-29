//! Core formatting logic using pretty.rs

/// Indentation size (number of spaces per level)
const INDENT: isize = 4;

use crate::FormatConfig;
use num_rational::Rational64;
use pretty::{Arena, DocAllocator, DocBuilder};
use std::collections::HashSet;
use weresocool_ast::{
    ExtOp,
    FunDef, Op, Term,
    color::{ColorValue, CssOrHex},
    operations::Defs,
};
use weresocool_parser::{Init, ParsedComposition};

mod effects;
mod source_text;
mod structure;
mod values;

use effects::*;
pub(crate) use source_text::normalize_def_whitespace;
use source_text::*;
use structure::*;
use values::*;

/// Context for formatting that carries defs for lookups (colors, wgsl, etc.)
struct FormatContext<'a> {
    defs: &'a Defs,
    /// Original source text (for final output)
    original_source: Option<&'a str>,
    /// Span source (processed, for span lookups - may differ from original if WGSL was processed)
    span_source: Option<&'a str>,
}

/// Append stems syntax to a definition if it's "main" and stems exist
fn append_stems_if_main<'a>(
    arena: &'a Arena<'a>,
    base_doc: DocBuilder<'a, Arena<'a>>,
    name: &str,
    stems: &HashSet<String>,
) -> DocBuilder<'a, Arena<'a>> {
    if name == "main" && !stems.is_empty() {
        let mut stems_vec: Vec<_> = stems.iter().collect();
        stems_vec.sort();
        let stems_str = stems_vec.into_iter().cloned().collect::<Vec<_>>().join(", ");
        base_doc
            .append(arena.text(" -> ["))
            .append(arena.text(stems_str))
            .append(arena.text("]"))
    } else {
        base_doc
    }
}

/// Format a complete parsed composition
pub fn format_composition(parsed: &ParsedComposition, config: &FormatConfig) -> String {
    format_composition_with_source(parsed, "", "", config)
}

/// Format with access to original source for better preservation
/// Comments are preserved through normalize_def_whitespace - no separate extraction needed
pub fn format_composition_with_source(parsed: &ParsedComposition, original_source: &str, span_source: &str, config: &FormatConfig) -> String {
    let arena = Arena::new();
    let doc = format_composition_doc(&arena, parsed, original_source, span_source, config);
    let mut output = String::new();
    doc.render_fmt(config.max_width, &mut output).unwrap();
    output
}

/// Format just an init block
pub fn format_init_block(init: &Init, config: &FormatConfig) -> String {
    let arena = Arena::new();
    let doc = format_init(&arena, init, None);
    let mut output = String::new();
    doc.render_fmt(config.max_width, &mut output).unwrap();
    output
}

fn format_composition_doc<'a>(
    arena: &'a Arena<'a>,
    parsed: &ParsedComposition,
    original_source: &'a str,
    span_source: &'a str,
    _config: &FormatConfig,
) -> DocBuilder<'a, Arena<'a>> {
    let ctx = FormatContext {
        defs: &parsed.defs,
        original_source: if original_source.is_empty() { None } else { Some(original_source) },
        span_source: if span_source.is_empty() { None } else { Some(span_source) },
    };
    let init_doc = format_init(arena, &parsed.init, Some(&parsed.defs.surface));
    // Comments above the header ride along with it.
    let init_doc = match ctx.original_source.and_then(|src| leading_comments(src, src.find('{')?)) {
        Some(c) => arena.text(c).append(arena.hardline()).append(init_doc),
        None => init_doc,
    };

    // Get definitions from global scope
    // (source position, doc): op defs and value defs, emitted in source order.
    let mut defs_docs: Vec<(usize, DocBuilder<'a, Arena<'a>>)> = Vec::new();
    let start_of = |name: &str| parsed.defs.spans.get_def(name).map(|s| s.start).unwrap_or(usize::MAX);
    for (scope_name, scope) in parsed.defs.ops.iter() {
        // Only format global scope definitions
        if scope_name == "global" {
            for (name, term) in scope.iter() {
                // Try to use span-based source preservation first
                // Use span_source for lookups (it matches the spans), but original_source for content
                if let (Some(orig_src), Some(span_src)) = (ctx.original_source, ctx.span_source) {
                    if let Some(span) = parsed.defs.spans.get_def(name) {
                        if span.end <= span_src.len() {
                            // Find corresponding position in original source
                            // For now, use original source directly since we need the WGSL content
                            // This works because definition names are the same in both sources
                            if let Some(orig_span) = find_def_in_source(orig_src, name) {
                                let def_text = crate::modernize::modernize(&orig_src[orig_span.0..orig_span.1]);
                                let normalized = normalize_def_whitespace(&def_text);
                                // The comment block just above a def belongs to it.
                                let normalized = match leading_comments(orig_src, orig_span.0) {
                                    Some(c) => format!("{c}\n{normalized}"),
                                    None => normalized,
                                };
                                let base_doc = arena.text(normalized);
                                // Append stems from parsed data (not from source string)
                                let def_doc = append_stems_if_main(arena, base_doc, name, &parsed.defs.ops.stems);
                                defs_docs.push((start_of(name), def_doc));
                                continue;
                            }
                        }
                    }
                }

                // Fallback to AST-based formatting
                let def_doc = match term {
                    Term::FunDef(fun) => format_fundef(arena, &ctx, fun),
                    _ => {
                        let term_doc = format_term(arena, &ctx, term);
                        let base_doc = arena
                            .text(name.clone())
                            .append(arena.text(" = "))
                            .append(term_doc);
                        append_stems_if_main(arena, base_doc, name, &parsed.defs.ops.stems)
                    }
                };
                defs_docs.push((start_of(name), def_doc));
            }
        }
    }

    // Value defs: `speed = ^2 { max: 4 }`. Kept as written; a value's knobs
    // and arithmetic are not reconstructed from the polynomial.
    for name in parsed.defs.values.keys() {
        let doc = match (ctx.span_source, parsed.defs.spans.get_def(name)) {
            (Some(src), Some(span)) if span.end <= src.len() => {
                let text = normalize_def_whitespace(&src[span.start..span.end]);
                arena.text(match leading_comments(src, span.start) {
                    Some(c) => format!("{c}\n{text}"),
                    None => text,
                })
            }
            _ => {
                let v = &parsed.defs.values[name];
                arena.text(format!("{} = ", name)).append(format_rational(arena, &v.constant))
            }
        };
        defs_docs.push((start_of(name), doc));
    }
    // Comment blocks that belong to nothing — a note between defs, a
    // file's description under its header — are kept where they were.
    if let Some(src) = ctx.span_source {
        let spans: Vec<(usize, usize)> = parsed.defs.spans.defs.values().map(|s| (s.start, s.end)).collect();
        for (at, text) in orphan_comment_blocks(src, &spans) {
            defs_docs.push((at, arena.text(text)));
        }
    }
    defs_docs.sort_by_key(|(at, _)| *at);

    // Build final document: init block, then definitions separated by blank lines
    let mut result = init_doc;
    for (_, def) in defs_docs {
        result = result
            .append(arena.hardline())
            .append(arena.hardline())
            .append(def);
    }
    result.append(arena.hardline())
}

fn format_init<'a>(arena: &'a Arena<'a>, init: &Init, surface: Option<&weresocool_ast::control::Surface>) -> DocBuilder<'a, Arena<'a>> {
    // { f: 311.127, l: 1, g: 1/1, p: 0 }
    let f_doc = arena
        .text("f: ")
        .append(format_rational(arena, &init.f));
    let l_doc = arena
        .text("l: ")
        .append(format_rational(arena, &init.l));
    let g_doc = arena
        .text("g: ")
        .append(format_rational(arena, &init.g));
    let p_doc = arena
        .text("p: ")
        .append(format_rational(arena, &init.p));

    let mut docs = vec![f_doc, l_doc, g_doc, p_doc];
    // The listener's frame, kept through a reformat when it was written.
    // The visual basis too (`w`, `h`, `d`): a reformat that dropped them
    // would silently hand the frame back to the render resolution.
    for (name, v) in [("x: ", init.x), ("y: ", init.y), ("z: ", init.z), ("w: ", init.w), ("h: ", init.h), ("d: ", init.d)] {
        if let Some(r) = v {
            docs.push(arena.text(name).append(format_rational(arena, &r)));
        }
    }
    if let Some((x, y, z)) = init.light {
        docs.push(
            arena
                .text("light: (")
                .append(format_rational(arena, &x))
                .append(arena.text(", "))
                .append(format_rational(arena, &y))
                .append(arena.text(", "))
                .append(format_rational(arena, &z))
                .append(arena.text(")")),
        );
    }
    let base_fields = arena.intersperse(docs, arena.text(",").append(arena.space()));

    // Add background_color if present
    let fields = if let Some(ref bg_color) = init.background_color {
        let bg_doc = arena
            .text("background_color: ")
            .append(format_background_color(arena, bg_color));
        base_fields
            .append(arena.text(","))
            .append(arena.space())
            .append(bg_doc)
    } else {
        base_fields
    };

    // Keep the piece's seed through a reformat — dropping it would silently
    // turn a pinned composition back into a random one.
    let fields = if let Some(seed) = init.rand_seed {
        // A seed on a knob prints as its knob: `rand_seed: ^19 { max: 99 }`.
        let knob = surface.and_then(|s| s.controls.iter().find(|c| c.group == "header" && c.path.op == "rand_seed"));
        let seed_doc = match knob {
            Some(c) => format_knob(arena, surface.unwrap(), c.slot, &Rational64::from_integer(seed as i64)),
            None => arena.text(seed.to_string()),
        };
        fields
            .append(arena.text(","))
            .append(arena.space())
            .append(arena.text("rand_seed: "))
            .append(seed_doc)
    } else {
        fields
    };

    arena
        .text("{ ")
        .append(fields)
        .append(arena.text(" }"))
}

/// Format background_color value (just the color name, not wrapped in Color [...])
fn format_background_color<'a>(
    arena: &'a Arena<'a>,
    color: &ColorValue,
) -> DocBuilder<'a, Arena<'a>> {
    match color {
        ColorValue::Color(css_or_hex) => {
            let name = match css_or_hex {
                CssOrHex::Css(name) => name.clone(),
                CssOrHex::Hex(hex) => hex.clone(),
            };
            arena.text(name)
        }
        ColorValue::ColorSet { colors, .. } => {
            // For color sets, just use the first color as hex
            if let Some(c) = colors.first() {
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    (c.r * 255.0).round() as u8,
                    (c.g * 255.0).round() as u8,
                    (c.b * 255.0).round() as u8
                );
                arena.text(hex)
            } else {
                arena.text("black")
            }
        }
    }
}

fn format_term<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, term: &Term) -> DocBuilder<'a, Arena<'a>> {
    match term {
        Term::Op(op) => format_op(arena, ctx, op),
        Term::Nf(_) => arena.text("<NormalForm>"), // NormalForms shouldn't appear in source
        Term::FunDef(fun) => format_fundef(arena, ctx, fun),
    }
}

fn format_fundef<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, fun: &FunDef) -> DocBuilder<'a, Arena<'a>> {
    // name(arg1, arg2) = { ... }
    let args = arena.intersperse(
        fun.vars.iter().map(|v| arena.text(v.clone())),
        arena.text(", "),
    );
    let body = format_term(arena, ctx, &fun.term);

    // Check if body is simple (single op) or complex
    let is_simple = matches!(&*fun.term, Term::Op(Op::Id(_)) | Term::Op(Op::AsIs));

    if is_simple {
        // Simple body: f(a) = { a }
        arena
            .text(fun.name.clone())
            .append(arena.text("("))
            .append(args)
            .append(arena.text(") = { "))
            .append(body)
            .append(arena.text(" }"))
    } else {
        // Complex body: wrap in braces with proper nesting
        arena
            .text(fun.name.clone())
            .append(arena.text("("))
            .append(args)
            .append(arena.text(") = {"))
            .append(arena.line().append(body).nest(2).group())
            .append(arena.line())
            .append(arena.text("}"))
            .group()
    }
}

fn format_op<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, op: &Op) -> DocBuilder<'a, Arena<'a>> {
    match op {
        // Simple ops
        Op::AsIs => arena.text("AsIs"),
        Op::Start => arena.text("Start"),
        Op::Mute => arena.text("None"),
        Op::Out => arena.text("Out"),
        Op::Reverse => arena.text("Reverse"),
        Op::FInvert => arena.text("Invert"),
        Op::Noise => arena.text("Noise"),
        Op::Saw => arena.text("Saw"),
        Op::Kick { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Kick", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.body { v.push(("body", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.pitch_decay { v.push(("pitch_decay", val)); }
            if let Some(ref val) = p.pitch_range { v.push(("pitch_range", val)); }
            if let Some(ref val) = p.amp_decay { v.push(("amp_decay", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.hump { v.push(("hump", val)); }
            if let Some(ref val) = p.shell { v.push(("shell", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.click_amount { v.push(("click_amount", val)); }
            if let Some(ref val) = p.click_freq { v.push(("click_freq", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Snare { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Snare", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.wires { v.push(("wires", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.shell_decay { v.push(("shell_decay", val)); }
            if let Some(ref val) = p.wire_decay { v.push(("wire_decay", val)); }
            if let Some(ref val) = p.wire_mix { v.push(("wire_mix", val)); }
            if let Some(ref val) = p.shell_tune { v.push(("shell_tune", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.shell_pitch_decay { v.push(("shell_pitch_decay", val)); }
            if let Some(ref val) = p.shell_pitch_range { v.push(("shell_pitch_range", val)); }
            if let Some(ref val) = p.head_damping_ratio { v.push(("head_damping_ratio", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.crack { v.push(("crack", val)); }
            if let Some(ref val) = p.crack_freq { v.push(("crack_freq", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::HiHat { open, params } => {
            let name = if *open { "OpenHat" } else { "HiHat" };
            format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), name, params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
                let mut v = vec![];
                // Spectrum macros
                if let Some(ref val) = p.attack { v.push(("attack", val)); }
                if let Some(ref val) = p.metal { v.push(("metal", val)); }
                if let Some(ref val) = p.length { v.push(("length", val)); }
                // Specific overrides
                if let Some(ref val) = p.tune { v.push(("tune", val)); }
                if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
                if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
                if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
                if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
                if let Some(ref val) = p.ping_amount { v.push(("ping_amount", val)); }
                if let Some(ref val) = p.pitch_drop { v.push(("pitch_drop", val)); }
                if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
                v
            }))
        }
        Op::Clap { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Clap", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.spread { v.push(("spread", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Rimshot { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Rimshot", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Tom { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Tom", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.body { v.push(("body", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.pitch_decay { v.push(("pitch_decay", val)); }
            if let Some(ref val) = p.pitch_range { v.push(("pitch_range", val)); }
            if let Some(ref val) = p.amp_decay { v.push(("amp_decay", val)); }
            if let Some(ref val) = p.saturation { v.push(("saturation", val)); }
            if let Some(ref val) = p.ks_mix { v.push(("ks_mix", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.shell { v.push(("shell", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Ride { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Ride", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.metal { v.push(("metal", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
            if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.bell_amount { v.push(("bell_amount", val)); }
            if let Some(ref val) = p.wash { v.push(("wash", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Crash { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Crash", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.metal { v.push(("metal", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay_rate { v.push(("decay_rate", val)); }
            if let Some(ref val) = p.shimmer { v.push(("shimmer", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.swell { v.push(("swell", val)); }
            if let Some(ref val) = p.wash { v.push(("wash", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Shaker { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Shaker", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.attack { v.push(("attack", val)); }
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay { v.push(("decay", val)); }
            if let Some(ref val) = p.density { v.push(("density", val)); }
            if let Some(ref val) = p.brightness { v.push(("brightness", val)); }
            if let Some(ref val) = p.jingle { v.push(("jingle", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),
        Op::Cowbell { params } => format_drum_op(arena, &ctx.defs.surface, params.as_ref().map(|p| &p.waves), "Cowbell", params.as_ref().and_then(|p| p.preset.as_deref()), params.as_ref().map(|p| {
            let mut v = vec![];
            // Spectrum macros
            if let Some(ref val) = p.tone { v.push(("tone", val)); }
            if let Some(ref val) = p.length { v.push(("length", val)); }
            // Specific overrides
            if let Some(ref val) = p.tune { v.push(("tune", val)); }
            if let Some(ref val) = p.decay { v.push(("decay", val)); }
            if let Some(ref val) = p.ratio { v.push(("ratio", val)); }
            if let Some(ref val) = p.attack_amount { v.push(("attack_amount", val)); }
            if let Some(ref val) = p.velocity_tilt { v.push(("velocity_tilt", val)); }
            v
        })),

        // Identifiers
        Op::Id(name) => arena.text(name.clone()),
        Op::Tag(name) => arena.text(format!("#{}", name)),
        Op::Keeper(name) => arena.text(format!("${}", name)),
        Op::Part { from, to } => format_span(arena, ctx, from.as_ref(), to.as_ref()),

        // Sine, Triangle, Square with optional parameters
        Op::Sine { pow } => format_osc_op(arena, "Sine", pow),
        Op::Triangle { pow } => format_osc_op(arena, "Tri", pow),
        Op::Square { width } => match width {
            // The width is a slot like any other, so it prints like one.
            Some(w) => arena.text("Square ").append(format_mod_param(arena, &ctx.defs.surface, w)),
            None => arena.text("Square"),
        },

        // Single rational parameter ops
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::TransposeM { m } => format_mod_op(arena, &ctx.defs.surface, "Fm", m),
        Op::TransposeA { a } => format_mod_op(arena, &ctx.defs.surface, "Fa", a),
        Op::PanM { m } => format_const_op(arena, ctx, "Pm", m),
        Op::PanA { a } => format_mod_op(arena, &ctx.defs.surface, "Pa", a),
        Op::Gain { m } => format_mod_op(arena, &ctx.defs.surface, "Gm", m),
        Op::Length { m } => format_const_op(arena, ctx, "Lm", m),
        Op::Lag { m } => format_const_op(arena, ctx, "Lag", m),
        Op::Silence { m } => format_const_op(arena, ctx, "Silence", m),
        Op::Portamento { m } => format_single_rational_op(arena, "Portamento", m),
        Op::Key { key } => format_single_rational_op(arena, "Key", key),
        Op::Ext(ExtOp::Fade { m }) => format_single_rational_op(arena, "Fade", m),
        Op::Ext(ExtOp::Layer { name }) => arena.text(format!("Layer(\"{}\")", name)),
        Op::Ext(ExtOp::Attach { name }) => arena.text(format!("Attach(\"{}\")", name)),
        Op::Ext(ExtOp::LayerSm { m }) => format_single_rational_op(arena, "LayerS", m),
        Op::Ext(ExtOp::LayerXa { a }) => format_single_rational_op(arena, "LayerX", a),
        Op::Ext(ExtOp::LayerYa { a }) => format_single_rational_op(arena, "LayerY", a),
        Op::Ext(ExtOp::LayerRz { a }) => format_single_rational_op(arena, "LayerR", a),
        Op::Xa { a } => format_mod_op(arena, &ctx.defs.surface, "Xa", a),
        Op::Ya { a } => format_mod_op(arena, &ctx.defs.surface, "Ya", a),
        Op::Za { a } => format_mod_op(arena, &ctx.defs.surface, "Za", a),
        Op::Xm { m } => format_const_op(arena, ctx, "Xm", m),
        Op::Ym { m } => format_const_op(arena, ctx, "Ym", m),
        Op::Zm { m } => format_const_op(arena, ctx, "Zm", m),
        Op::Ry { a } => format_mod_op(arena, &ctx.defs.surface, "Ry", a),
        Op::Binaural => arena.text("Binaural"),

        Op::Reverb { params } => format_effect_op(arena, &ctx.defs.surface, "Reverb", {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.decay { v.push(("decay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.predelay { v.push(("predelay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.low { v.push(("low", FxPrint::Mod(p))); }
            if let Some(ref p) = params.high { v.push(("high", FxPrint::Mod(p))); }
            if let Some(ref p) = params.width { v.push(("width", FxPrint::Mod(p))); }
            if let Some(ref p) = params.freeze { v.push(("freeze", FxPrint::Mod(p))); }
            if let Some(ref p) = params.shimmer { v.push(("shimmer", FxPrint::Mod(p))); }
            v
        }),
        Op::Delay { params } => format_effect_op(arena, &ctx.defs.surface, "Delay", {
            let mut v = vec![];
            if let Some(ref p) = params.time { v.push(("time", FxPrint::Mod(p))); }
            if let Some(ref p) = params.feedback { v.push(("feedback", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.cross { v.push(("cross", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Filter { params } => format_effect_op(arena, &ctx.defs.surface, "Filter", {
            let mut v = vec![];
            if let Some(ref p) = params.cutoff { v.push(("cutoff", FxPrint::Mod(p))); }
            if let Some(ref p) = params.res { v.push(("res", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(m) = params.mode {
                v.push(("mode", FxPrint::Word(m.name())));
            }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Drive { params } => format_effect_op(arena, &ctx.defs.surface, "Drive", {
            let mut v = vec![];
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.out { v.push(("out", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Ring { params } => format_effect_op(arena, &ctx.defs.surface, "Ring", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.depth { v.push(("depth", FxPrint::Mod(p))); }
            v
        }),
        Op::Comb { params } => format_effect_op(arena, &ctx.defs.surface, "Comb", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.feedback { v.push(("feedback", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            v
        }),
        Op::Resonator { params } => format_effect_op(arena, &ctx.defs.surface, "Resonator", {
            let mut v = vec![];
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.modes { v.push(("modes", FxPrint::Mod(p))); }
            if let Some(ref p) = params.decay { v.push(("decay", FxPrint::Mod(p))); }
            if let Some(ref p) = params.bright { v.push(("bright", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            if let Some(m) = params.ratios {
                v.push(("ratios", FxPrint::Word(m.name())));
            }
            if let Some(ref p) = params.strike { v.push(("strike", FxPrint::Mod(p))); }
            v
        }),
        Op::Loop { chain, params } => {
            let inner = format_term_list(arena, ctx, chain);
            let mut v = vec![];
            if let Some(ref p) = params.time { v.push(("time", FxPrint::Mod(p))); }
            if let Some(ref p) = params.fm { v.push(("fm", FxPrint::Mod(p))); }
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            if let Some(ref p) = params.drive { v.push(("drive", FxPrint::Mod(p))); }
            if let Some(sh) = params.shape {
                v.push(("shape", FxPrint::Word(match sh {
                    weresocool_ast::DriveShape::Tanh => "Tanh",
                    weresocool_ast::DriveShape::Fold => "Fold",
                    weresocool_ast::DriveShape::Clip => "Clip",
                })));
            }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            let head = arena.text("Loop ").append(inner);
            if v.is_empty() {
                head
            } else {
                head.append(format_effect_op(arena, &ctx.defs.surface, "", v))
            }
        }
        Op::Crush { params } => format_effect_op(arena, &ctx.defs.surface, "Crush", {
            let mut v = vec![];
            if let Some(ref p) = params.bits { v.push(("bits", FxPrint::Mod(p))); }
            if let Some(ref p) = params.rate { v.push(("rate", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            v
        }),
        // Legacy `At { … }` prints as the ops it parses to. `z` was absolute,
        // so it comes out as an offset from the reference distance of 1.
        Op::At { placement } => {
            let mut parts = vec![];
            if let Some(ref x) = placement.x { parts.push(format_mod_op(arena, &ctx.defs.surface, "Xa", x)); }
            if let Some(ref y) = placement.y { parts.push(format_mod_op(arena, &ctx.defs.surface, "Ya", y)); }
            if let Some(ref z) = placement.z {
                let mut shifted = z.clone();
                shifted.base -= Rational64::new(1, 1);
                parts.push(format_mod_op(arena, &ctx.defs.surface, "Za", &shifted));
            }
            parts.push(arena.text("Binaural"));
            arena.intersperse(parts, arena.text(" | "))
        }
        Op::Room { params } => format_effect_op(arena, &ctx.defs.surface, "Room", {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.damp { v.push(("damp", FxPrint::Mod(p))); }
            v
        }),
        Op::Plugin { params } => format_effect_op(arena, &ctx.defs.surface, weresocool_ast::effects::intern(&plugin_head(&params.name)), {
            let mut v = vec![];
            if let Some(ref s) = params.state { v.push(("state", FxPrint::Str(s))); }
            if let Some(ref p) = params.key { v.push(("key", FxPrint::Mod(p))); }
            if let Some(ref p) = params.bend { v.push(("bend", FxPrint::Mod(p))); }
            if let Some(ref p) = params.level { v.push(("level", FxPrint::Mod(p))); }
            for (key, p) in &params.params { v.push((weresocool_ast::effects::intern(key), FxPrint::Mod(p))); }
            v
        }),
        Op::Limit { params } => format_effect_op(arena, &ctx.defs.surface, "Limit", {
            let mut v = vec![];
            if let Some(ref p) = params.gain { v.push(("gain", FxPrint::Mod(p))); }
            if let Some(ref p) = params.ceiling { v.push(("ceiling", FxPrint::Mod(p))); }
            if let Some(ref p) = params.release { v.push(("release", FxPrint::Mod(p))); }
            if let Some(ref p) = params.lookahead { v.push(("lookahead", FxPrint::Mod(p))); }
            v
        }),
        Op::Grain { params, pattern } => {
            let mut head = arena.text("Grain");
            if let Some(pattern) = pattern {
                head = head.append(arena.text(" [")).append(format_term(arena, ctx, pattern)).append(arena.text("]"));
            }
            let keys = {
            let mut v = vec![];
            if let Some(ref p) = params.size { v.push(("size", FxPrint::Mod(p))); }
            if let Some(ref p) = params.density { v.push(("density", FxPrint::Mod(p))); }
            if let Some(ref p) = params.pitch { v.push(("pitch", FxPrint::Mod(p))); }
            if let Some(ref p) = params.spray { v.push(("spray", FxPrint::Mod(p))); }
            if let Some(ref p) = params.freeze { v.push(("freeze", FxPrint::Mod(p))); }
            if let Some(ref p) = params.mix { v.push(("mix", FxPrint::Mod(p))); }
            if let Some(ref p) = params.scan { v.push(("scan", FxPrint::Mod(p))); }
            if let Some(ref p) = params.attack { v.push(("attack", FxPrint::Mod(p))); }
            if let Some(ref p) = params.sync { v.push(("sync", FxPrint::Mod(p))); }
            v
            };
            if keys.is_empty() { head } else { head.append(format_effect_op(arena, &ctx.defs.surface, "", keys)) }
        }

        // AD envelope
        Op::AD { attack, decay, asr } => {
            // The grammar reads `AD(a, d, 2)` for a long release, any
            // other number for a short one.
            let asr_num = match asr {
                weresocool_ast::ASR::Short => "1",
                weresocool_ast::ASR::Long => "2",
            };
            arena
                .text("AD(")
                .append(format_rational(arena, attack))
                .append(arena.text(", "))
                .append(format_rational(arena, decay))
                .append(arena.text(", "))
                .append(arena.text(asr_num))
                .append(arena.text(")"))
        }

        // Collections
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::Sequence { operations } => {
            // Check if this is a Repeat (all AsIs)
            let all_asis = operations.iter().all(|op| matches!(op, Term::Op(Op::AsIs)));
            if all_asis && !operations.is_empty() {
                arena
                    .text("Repeat ")
                    .append(arena.text(operations.len().to_string()))
            } else {
                format_collection(arena, ctx, "Seq", operations)
            }
        }
        Op::Overlay { operations } => format_collection(arena, ctx, "Overlay", operations),
        Op::Choose { operations } => format_collection(arena, ctx, "Choose", operations),
        Op::Slice { operations } => {
            let slices = operations.iter().map(|slice| match slice {
                Term::Op(Op::Part { from, to }) => format_range(arena, ctx, from.as_ref(), to.as_ref()),
                Term::Op(Op::Compose { operations }) => match operations.split_first() {
                    Some((Term::Op(Op::Part { from, to }), then)) => then.iter().fold(format_range(arena, ctx, from.as_ref(), to.as_ref()), |doc, op| doc.append(arena.text(" | ")).append(format_term(arena, ctx, op))),
                    _ => format_term(arena, ctx, slice),
                },
                other => format_term(arena, ctx, other),
            });
            arena.text("Slice [").append(arena.intersperse(slices, arena.text(", "))).append(arena.text("]"))
        }

        // Compose (pipe chains)
        // NOTE: Syntax preservation will be implemented in Phase 4 using FormatTree
        Op::Compose { operations } => format_compose(arena, ctx, operations),

        // Repeat
        Op::Repeat { operations, count } => {
            // Check if it's a single AsIs (meaning "repeat previous in pipe")
            let is_single_asis = operations.len() == 1
                && matches!(&operations[0], Term::Op(Op::AsIs));

            if is_single_asis {
                // Just output "Repeat N" - used in pipe context
                arena
                    .text("Repeat ")
                    .append(arena.text(count.to_string()))
            } else if operations.len() == 1 {
                // Single operation: format as { op | Repeat N }
                let op_doc = format_term(arena, ctx, &operations[0]);
                arena
                    .text("{")
                    .append(arena.line())
                    .append(op_doc)
                    .append(arena.line())
                    .append(arena.text("| Repeat "))
                    .append(arena.text(count.to_string()))
                    .append(arena.line())
                    .append(arena.text("}"))
                    .nest(2)
                    .group()
            } else {
                // Multiple operations: format as pipe chain ending with Repeat N
                // NO braces here - let the outer Compose handle braces
                let formatted: Vec<_> = operations.iter().map(|t| format_term(arena, ctx, t)).collect();
                let sep = arena.line().append(arena.text("| "));
                let inner = arena.intersperse(formatted, sep);

                // Add Repeat at the end
                inner
                    .append(arena.line())
                    .append(arena.text("| Repeat "))
                    .append(arena.text(count.to_string()))
            }
        }

        Op::ValueArg(v) => format_full_value(arena, &ctx.defs.surface, v),
        Op::Cycle { operations } => arena.text("Cycle ").append(format_term_list(arena, ctx, operations)),

        Op::Accum { operations, count } => {
            let word = match count {
                Some(n) => format!("Accum {n} "),
                None => "Accum ".to_string(),
            };
            arena.text(word).append(format_term_list(arena, ctx, operations))
        }

        // ModulateBy
        Op::ModulateBy { operations, output } => {
            let inner = format_term_list(arena, ctx, operations);
            let base = arena.text("ModBy ").append(inner);
            if let Some(out) = output {
                let out_doc = format_term_list(arena, ctx, out);
                base.append(arena.text(" -> ")).append(out_doc)
            } else {
                base
            }
        }

        // Function call
        Op::FunctionCall { name, args } => {
            let args_doc = arena.intersperse(
                args.iter().map(|t| format_term(arena, ctx, t)),
                arena.text(", "),
            );
            arena
                .text(name.clone())
                .append(arena.text("("))
                .append(args_doc)
                .append(arena.text(")"))
        }

        // Lambda
        Op::Lambda { input_name, term, .. } => {
            let body = format_term(arena, ctx, term);
            if let Some(name) = input_name {
                arena
                    .text("|")
                    .append(arena.text(name.clone()))
                    .append(arena.text("| "))
                    .append(body)
            } else {
                arena.text("|| ").append(body)
            }
        }

        // Filters
        Op::VoiceFilter { filter } => format_voice_filter(arena, &ctx.defs.surface, filter),
        Op::Body { body } => format_voice_body(arena, &ctx.defs.surface, body),

        // never written by hand (the front end adds it to the parsed copy)
        Op::Ext(ExtOp::Brush(id)) => arena.text(format!("__Brush {}", id)),
        // Color operations - lookup from defs
        Op::Ext(ExtOp::Color(id)) => {
            if let Some(color) = ctx.defs.colors.get_by_hash(id.to_string()) {
                format_color_value(arena, color)
            } else {
                arena.text(format!("Color {}", id))
            }
        }
        Op::Ext(ExtOp::Hue { value }) => format_single_rational_op(arena, "Hue", value),
        Op::Ext(ExtOp::Saturation { value }) => format_single_rational_op(arena, "Saturation", value),
        Op::Ext(ExtOp::Brightness { value }) => format_single_rational_op(arena, "Brightness", value),
        Op::Ext(ExtOp::Vibrance { value }) => format_single_rational_op(arena, "Vibrance", value),
        Op::Ext(ExtOp::Gamma { value }) => format_single_rational_op(arena, "Gamma", value),
        Op::Ext(ExtOp::ColorBlend { color_id, amount }) => {
            arena
                .text("ColorBlend ")
                .append(arena.text(color_id.to_string()))
                .append(arena.text(", "))
                .append(format_rational(arena, amount))
        }
        Op::Ext(ExtOp::ColorAdd { color_id }) => {
            arena.text("ColorAdd ").append(arena.text(color_id.to_string()))
        }
        Op::Ext(ExtOp::ColorGradient { x, y, z }) => {
            arena.text(format!("Gradient({}, {}, {})", x, y, z))
        }
        Op::Ext(ExtOp::ColorMix { amount }) => {
            format_single_rational_op(arena, "Mix", amount)
        }
        Op::Ext(ExtOp::FitVis { axis, a, b }) => {
            let kw = match axis { 0 => "FitX", 1 => "FitY", _ => "FitZ" };
            arena.text(format!("{} {} {}", kw, a, b))
        }

        // MIDI
        Op::Ext(ExtOp::Midi { channels }) => {
            let chs = channels.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(", ");
            arena.text(format!("Midi [{}]", chs))
        }

        // FM Oscillator
        Op::FmOsc2 { ratio, index, feedback } => {
            let mut parts = vec![arena.text("ratio: ").append(format_rational(arena, ratio)), arena.text("index: ").append(format_mod_param(arena, &ctx.defs.surface, index))];
            if *feedback.numer() != 0 {
                parts.push(arena.text("feedback: ").append(format_rational(arena, feedback)));
            }
            arena.text("FmOsc { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
        }
        Op::FnWave { src } => arena.text(format!("Fn `{src}`")),
        Op::Strike { hard } => {
            if *hard == Rational64::new(1, 2) {
                arena.text("Strike")
            } else {
                arena.text("Strike { hard: ").append(format_rational(arena, hard)).append(arena.text(" }"))
            }
        }
        Op::Bow { pressure, velocity } => {
            let half = Rational64::new(1, 2);
            let mut parts = vec![];
            if *pressure != half {
                parts.push(arena.text("pressure: ").append(format_rational(arena, pressure)));
            }
            if *velocity != half {
                parts.push(arena.text("velocity: ").append(format_rational(arena, velocity)));
            }
            if parts.is_empty() {
                arena.text("Bow")
            } else {
                arena.text("Bow { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
            }
        }
        Op::TableWave { points } => {
            let items: Vec<_> = points.iter().map(|r| format_rational(arena, r)).collect();
            arena.text("Table [").append(arena.intersperse(items, arena.text(", "))).append(arena.text("]"))
        }
        Op::FMOsc { defs } => {
            let defs_str = defs
                .iter()
                .map(|d| format!("({}, {})", d.fm, d.depth))
                .collect::<Vec<_>>()
                .join(", ");
            arena.text(format!("FMOsc [{}]", defs_str))
        }

        // Distortion effects - use function call syntax
        Op::Wavefolder { threshold, stages, input_gain, output_gain } => {
            arena.text(format!(
                "Wavefolder({}, {}, {}, {})",
                threshold, stages, input_gain, output_gain
            ))
        }
        Op::SoftClip { threshold, input_gain, output_gain } => {
            arena.text(format!(
                "SoftClip({}, {}, {})",
                threshold, input_gain, output_gain
            ))
        }
        Op::Overdrive { input_gain, output_gain } => {
            arena.text(format!(
                "Overdrive({}, {})",
                input_gain, output_gain
            ))
        }
        Op::Bitcrusher { bits, input_gain, output_gain } => {
            arena.text(format!(
                "Bitcrusher({}, {}, {})",
                bits, input_gain, output_gain
            ))
        }
        Op::Tanh { input_gain, output_gain } => {
            arena.text(format!(
                "Tanh({}, {})",
                input_gain, output_gain
            ))
        }

        // CSV ops
        Op::CSV1d { path, scale } => {
            if let Some(s) = scale {
                arena.text(format!("Csv1d({}) {}", s, path))
            } else {
                arena.text(format!("Csv1d {}", path))
            }
        }
        Op::CSV2d { path, scales } => {
            let axes: Vec<String> = scales
                .iter()
                .map(|s| {
                    let axis = match s.axis {
                        weresocool_ast::Axis::F => "f",
                        weresocool_ast::Axis::G => "g",
                        weresocool_ast::Axis::L => "l",
                        weresocool_ast::Axis::P => "p",
                    };
                    format!("{axis}: {}", s.value)
                })
                .collect();
            arena.text(format!("Csv2d({}) {}", axes.join(", "), path))
        }
        Op::FromSound { path, voices, fps } => arena.text(format!("FromSound({}, {}) {}", voices, fps, path)),
        Op::FromSoundYin { path, fps } => arena.text(format!("FromSoundYin({}) {}", fps, path)),
        Op::Perform { name } => arena.text(format!("Perform(\"{}\")", name)),
        Op::Video { file } => arena.text(format!("Video(\"{}\")", file)),
        Op::Sample { params } => {
            let mut doc = arena.text(format!("Sample(\"{}\")", params.file));
            let one = Some(Rational64::from_integer(1));
            let (fine, formant, hit, stretch) = (if params.fine { &one } else { &None }, if params.formant { &one } else { &None }, if params.hit { &one } else { &None }, if params.stretch { &one } else { &None });
            let keys: Vec<_> = [("from", &params.from), ("to", &params.to), ("fine", fine), ("formant", formant), ("hit", hit), ("stretch", stretch)].into_iter().filter_map(|(k, v)| v.as_ref().map(|v| (k, v))).collect();
            if !keys.is_empty() {
                doc = doc.append(arena.text(" { "));
                for (i, (key, value)) in keys.into_iter().enumerate() {
                    if i > 0 {
                        doc = doc.append(arena.text(", "));
                    }
                    doc = doc.append(arena.text(format!("{key}: "))).append(format_rational(arena, value));
                }
                doc = doc.append(arena.text(" }"));
            }
            doc
        }

        // WithLengthRatioOf
        // Note: When this appears in a Compose, the `main` content is already
        // formatted as a preceding element in the pipe chain (due to how
        // handle_fit_length_recursively works), so we just output "FitLength X"
        Op::WithLengthRatioOf { main: _, with_length_of } => {
            let length_of_doc = format_term(arena, ctx, with_length_of);
            arena.text("FitLength ").append(length_of_doc)
        }

        // Focus
        Op::Focus { name, main, op_to_apply } => {
            let main_doc = format_term(arena, ctx, main);
            let op_doc = format_term(arena, ctx, op_to_apply);
            arena
                .text("Focus ")
                .append(arena.text(name.clone()))
                .append(arena.text(" "))
                .append(main_doc)
                .append(arena.text(" "))
                .append(op_doc)
        }

    }
}

/// Extract overtone values (fm, fa, g, p) from a Compose's operations

fn format_color_value<'a>(arena: &'a Arena<'a>, color: &ColorValue) -> DocBuilder<'a, Arena<'a>> {
    match color {
        ColorValue::Color(css_or_hex) => {
            let name = match css_or_hex {
                CssOrHex::Css(name) => name.clone(),
                CssOrHex::Hex(hex) => hex.clone(),
            };
            arena.text(format!("Color [{}]", name))
        }
        ColorValue::ColorSet { colors, gradient } => {
            let color_part = if colors.len() == 1 {
                // Single color - format as hex
                let c = &colors[0];
                let hex = format!(
                    "#{:02x}{:02x}{:02x}",
                    (c.r * 255.0).round() as u8,
                    (c.g * 255.0).round() as u8,
                    (c.b * 255.0).round() as u8
                );
                format!("Color [{}]", hex)
            } else {
                // Multiple colors - format as list
                let color_strs: Vec<String> = colors.iter().map(|c| {
                    format!(
                        "#{:02x}{:02x}{:02x}",
                        (c.r * 255.0).round() as u8,
                        (c.g * 255.0).round() as u8,
                        (c.b * 255.0).round() as u8
                    )
                }).collect();
                format!("Color [{}]", color_strs.join(", "))
            };

            // Add gradient if present
            if let Some((gx, gy, gz)) = gradient {
                arena.text(format!("{} | Gradient({}, {}, {})", color_part, gx, gy, gz))
            } else {
                arena.text(color_part)
            }
        }
    }
}


/// A `ModParam` that is exactly a shape written on its own.
fn is_bare_shape(p: &weresocool_ast::ModParam, lfo: &weresocool_ast::Lfo) -> bool {
    use weresocool_ast::{LfoClock, LfoShape};
    let one = Rational64::new(1, 1);
    let zero = Rational64::new(0, 1);
    let data = matches!(lfo.shape, LfoShape::Env(_) | LfoShape::Table(_) | LfoShape::Steps(_) | LfoShape::Fn(_));
    let want = if matches!(lfo.shape, LfoShape::Env(_)) { LfoClock::Note } else { LfoClock::Piece };
    data
        && lfo.clock == want
        && lfo.rate == one
        && lfo.depth == one
        && lfo.phase == zero
        && lfo.ctl.is_empty()
        && p.base == zero
        && p.knobs.is_empty()
        && p.later.is_empty()
}

/// `2..3`, `3` (from the start), `2..` (to the end).
fn format_range<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, from: Option<&weresocool_ast::Const>, to: Option<&weresocool_ast::Const>) -> DocBuilder<'a, Arena<'a>> {
    let end = |end: &weresocool_ast::Const| match end {
        weresocool_ast::Const::Fixed(r) => format_rational(arena, r),
        weresocool_ast::Const::Later(v) => format_full_value(arena, &ctx.defs.surface, v),
    };
    match (from, to) {
        (None, Some(to)) => end(to),
        (Some(from), Some(to)) => end(from).append(arena.text("..")).append(end(to)),
        (Some(from), None) => end(from).append(arena.text("..")),
        (None, None) => arena.text("0.."),
    }
}

fn format_span<'a>(arena: &'a Arena<'a>, ctx: &FormatContext, from: Option<&weresocool_ast::Const>, to: Option<&weresocool_ast::Const>) -> DocBuilder<'a, Arena<'a>> {
    arena.text("Slice ").append(format_range(arena, ctx, from, to))
}
