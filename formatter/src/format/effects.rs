//! How the block-shaped ops are printed: drums, effects, `Mod`, the
//! oscillator, and a voice's filters and bodies.
use super::*;

pub(super) fn format_drum_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    waves: Option<&weresocool_ast::DrumWaves>,
    name: &'a str,
    preset: Option<&str>,
    params: Option<Vec<(&'a str, &Rational64)>>,
) -> DocBuilder<'a, Arena<'a>> {
    // `Kick`, `Kick 808`, `Kick { ... }`, or `Kick 808 { ... }`. A params
    // struct that only carries a preset must print WITHOUT braces so the
    // output round-trips through the parser unchanged.
    let head = match preset {
        Some(p) => arena.text(name).append(arena.text(" ")).append(arena.text(p.to_string())),
        None => arena.text(name),
    };
    // An argument written as a name, a cell, a draw or a wave prints as
    // written; its number field is unset.
    let written: Vec<_> = waves.map(|w| w.0.iter().collect()).unwrap_or_default();
    match params {
        Some(params) if !params.is_empty() || !written.is_empty() => {
            let mut param_docs: Vec<_> = params
                .into_iter()
                .map(|(pname, val)| {
                    arena
                        .text(pname)
                        .append(arena.text(": "))
                        .append(format_rational(arena, val))
                })
                .collect();
            for a in written {
                param_docs.push(arena.text(a.key.clone()).append(arena.text(": ")).append(format_full_value(arena, surface, &a.value)));
            }
            let inner = arena.intersperse(param_docs, arena.text(", "));
            head.append(arena.text(" { "))
                .append(inner)
                .append(arena.text(" }"))
        }
        _ => head,
    }
}

/// `Delay`, or `Delay { time: 3/8 ~ Lfo { rate: 1/4, depth: 1/16 }, mix: 1/2 }`.
/// Only keys that were written are printed, so output round-trips.
pub(super) enum FxPrint<'p> {
    Mod(&'p weresocool_ast::ModParam),
    Word(&'static str),
    Str(&'p str),
}

pub(super) fn format_effect_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    name: &str,
    params: Vec<(&'static str, FxPrint<'_>)>,
) -> DocBuilder<'a, Arena<'a>> {
    let name = name.to_string();
    if params.is_empty() {
        return arena.text(name);
    }
    let docs: Vec<_> = params
        .into_iter()
        .map(|(key, p)| {
            let value = match p {
                FxPrint::Mod(m) => format_mod_param(arena, surface, m),
                FxPrint::Word(w) => arena.text(w),
                FxPrint::Str(s) => arena.text(format!("\"{s}\"")),
            };
            arena.text(key).append(arena.text(": ")).append(value)
        })
        .collect();
    arena
        .text(name)
        .append(arena.text(" { "))
        .append(arena.intersperse(docs, arena.text(", ")))
        .append(arena.text(" }"))
}

/// `Plugin(terra)` where the unit's name can be written bare, and
/// `Plugin("Pro-L 2")` where it cannot.
pub(super) fn plugin_head(name: &str) -> String {
    let mut chars = name.chars();
    let bare = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if bare { format!("Plugin({name})") } else { format!("Plugin(\"{name}\")") }
}

/// `Fm 3/2`, or `Fm Lfo { base: 3/2, … }`: a core op whose argument may vary.
pub(super) fn format_mod_op<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    name: &'static str,
    p: &weresocool_ast::ModParam,
) -> DocBuilder<'a, Arena<'a>> {
    arena.text(name).append(arena.text(" ")).append(format_mod_param(arena, surface, p))
}

pub(super) fn format_osc_op<'a>(
    arena: &'a Arena<'a>,
    name: &'static str,
    param: &Option<Rational64>,
) -> DocBuilder<'a, Arena<'a>> {
    if let Some(val) = param {
        arena
            .text(name)
            .append(arena.text(" "))
            .append(format_rational(arena, val))
    } else {
        arena.text(name)
    }
}

pub(super) fn format_voice_filter<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    f: &weresocool_ast::effects::VoiceFilter,
) -> DocBuilder<'a, Arena<'a>> {
    let unit = weresocool_ast::ModParam::constant(Rational64::new(1, 1));
    let doc = arena
        .text(f.mode.name())
        .append(arena.text(" { cutoff: "))
        .append(format_mod_param(arena, surface, &f.cutoff))
        .append(arena.text(", q: "))
        .append(format_mod_param(arena, surface, &f.q));
    let doc = if f.gain == unit { doc } else { doc.append(arena.text(", gain: ")).append(format_mod_param(arena, surface, &f.gain)) };
    doc.append(arena.text(" }"))
}

/// `Body { … }` with only the keys that differ from the defaults; bare
/// `Body` when none do.
pub(super) fn format_voice_body<'a>(
    arena: &'a Arena<'a>,
    surface: &weresocool_ast::control::Surface,
    b: &weresocool_ast::VoiceBody,
) -> DocBuilder<'a, Arena<'a>> {
    let d = weresocool_ast::VoiceBody::default();
    let mut parts: Vec<DocBuilder<'a, Arena<'a>>> = vec![];
    for (key, v, dv) in [("fm", &b.fm, &d.fm), ("modes", &b.modes, &d.modes), ("decay", &b.decay, &d.decay), ("bright", &b.bright, &d.bright), ("spread", &b.spread, &d.spread), ("mix", &b.mix, &d.mix), ("drive", &b.drive, &d.drive), ("strike", &b.strike, &d.strike)] {
        if v != dv {
            parts.push(arena.text(key).append(arena.text(": ")).append(format_mod_param(arena, surface, v)));
        }
    }
    if b.shape != d.shape {
        let w = match b.shape {
            weresocool_ast::DriveShape::Tanh => "Tanh",
            weresocool_ast::DriveShape::Fold => "Fold",
            weresocool_ast::DriveShape::Clip => "Clip",
        };
        parts.push(arena.text("shape: ").append(arena.text(w)));
    }
    if b.ratios != d.ratios {
        parts.push(arena.text("ratios: ").append(arena.text(b.ratios.name())));
    }
    if parts.is_empty() {
        return arena.text("Body");
    }
    arena.text("Body { ").append(arena.intersperse(parts, arena.text(", "))).append(arena.text(" }"))
}
