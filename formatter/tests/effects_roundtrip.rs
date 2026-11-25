//! Tests for the bus-effect syntax: `Delay`, `Reverb`, their `{ key: value }`
//! blocks and `Lfo { base, rate, depth }` modulation.
//!
//! `format_source` preserves each definition's original text, so the
//! AST-printing arms are exercised through `format_parsed`, which has no
//! source to copy from (its output is checked for content only: that
//! printer drops a bare def's braces, a pre-existing limitation). The
//! source path must re-parse and be idempotent.

use weresocool_formatter::{FormatConfig, format_parsed, format_source};
use weresocool_parser::parse_for_format;

fn wrap(body: &str) -> String {
    format!("{{ f: 220, l: 1, g: 1, p: 0 }}\n\nmain = {{ {} }}\n", body)
}

fn fmt_source(src: &str) -> String {
    format_source(src, &FormatConfig::default()).unwrap_or_else(|e| panic!("format should succeed for:\n{}\n{:?}", src, e))
}

/// Print from the AST alone (no source spans to copy).
fn fmt_ast(src: &str) -> String {
    let lines: Vec<String> = src.lines().map(|s| s.to_string()).collect();
    let parsed =
        parse_for_format(lines).unwrap_or_else(|e| panic!("parse failed for:\n{}\n{:?}", src, e));
    format_parsed(&parsed.composition, &FormatConfig::default())
}

/// format → re-parse → format must be a fixed point.
fn assert_roundtrip(body: &str) {
    let once = fmt_source(&wrap(body));
    let twice = fmt_source(&once);
    assert_eq!(once, twice, "source format not idempotent for `{}`", body);
    // and the AST printer's text must itself be parseable inside a def
    let printed = fmt_ast(&wrap(body));
    // The def may print over several lines; take it whole, on one.
    let body_line = printed
        .lines()
        .skip_while(|l| !l.starts_with("main = "))
        .map(|l| l.trim())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!body_line.is_empty(), "main printed");
    let body_line = body_line.as_str();
    // `main = { a | b }` → `a | b`: the grammar has no nested brace block, so
    // the printed chain goes back inside a fresh def, not inside its braces.
    let block = body_line.trim_start_matches("main = ").trim();
    let inner = block.strip_prefix('{').and_then(|b| b.strip_suffix('}')).unwrap_or(block).trim();
    let reparse = wrap(inner);
    let _ = fmt_source(&reparse);
}

#[test]
fn bare_effects_print_without_braces() {
    for body in ["Delay", "Reverb"] {
        let out = fmt_ast(&wrap(body));
        assert!(out.contains(body), "output:\n{}", out);
        assert!(
            !out.contains(&format!("{} {{", body)),
            "no empty braces:\n{}",
            out
        );
        assert_roundtrip(body);
    }
}

#[test]
fn params_print_as_written() {
    let out = fmt_ast(&wrap("Delay { time: 3/8, feedback: 1/2 }"));
    assert!(
        out.contains("Delay { time: 3/8, feedback: 1/2 }"),
        "output:\n{}",
        out
    );
    assert!(
        !out.contains("mix"),
        "unwritten keys stay unwritten:\n{}",
        out
    );
    assert_roundtrip("Delay { time: 3/8, feedback: 1/2, mix: 0.25, damp: 1, cross: 1 }");
    assert_roundtrip("Reverb { size: 4/5, damp: 1/3, mix: 1/4 }");
}

#[test]
fn legacy_reverb_prints_as_a_mix_key() {
    let out = fmt_ast(&wrap("Reverb 1"));
    assert!(out.contains("Reverb { mix: 1 }"), "output:\n{}", out);
    assert_roundtrip("Reverb 1");
}

#[test]
fn lfo_prints_only_non_default_keys() {
    let out = fmt_ast(&wrap(
        "Delay { time: Lfo { base: 1/8, rate: 1/4, depth: 1/64 } }",
    ));
    assert!(
        out.contains("time: Lfo { base: 1/8, rate: 1/4, depth: 1/64 }"),
        "output:\n{}",
        out
    );
    assert!(
        !out.contains("shape"),
        "default shape is not printed:\n{}",
        out
    );
    assert!(
        !out.contains("phase"),
        "zero phase is not printed:\n{}",
        out
    );
    assert_roundtrip("Delay { time: Lfo { base: 1/8, rate: 1/4, depth: 1/64 } }");

    let out = fmt_ast(&wrap(
        "Delay { time: Lfo { base: 1/8, rate: 1/4, depth: 1/64, shape: Tri, phase: 1/4 } }",
    ));
    assert!(out.contains("shape: Tri"), "output:\n{}", out);
    assert!(out.contains("phase: 1/4"), "output:\n{}", out);
    assert_roundtrip("Reverb { mix: Lfo { base: 1/4, rate: 1/16, depth: 1/8, shape: Square } }");
}

#[test]
fn filter_drive_ring_print_words_and_roundtrip() {
    let out = fmt_ast(&wrap("Filter { cutoff: Lfo { base: 4, rate: 1/4, depth: 3, shape: Sh }, res: 4/5, mode: Bandpass }"));
    assert!(out.contains("shape: Sh"), "output:\n{}", out);
    assert!(out.contains("mode: Bandpass"), "output:\n{}", out);
    assert_roundtrip("Filter { cutoff: Lfo { base: 4, rate: 1/4, depth: 3, shape: Sh }, res: 4/5, drive: 2, mode: Bandpass }");
    assert_roundtrip("Drive { gain: 4, out: 1/2, shape: Fold }");
    assert_roundtrip("Ring { fm: Lfo { base: 7/4, rate: 1/32, depth: 1/4, shape: Tri }, depth: 4/5 }");
    for body in ["Filter", "Drive", "Ring"] {
        assert_roundtrip(body);
    }
}

#[test]
fn comb_crush_grain_roundtrip() {
    assert_roundtrip("Comb { fm: 3/2, feedback: 19/20, damp: 1/3, mix: 1/2 }");
    assert_roundtrip("Crush { bits: Lfo { base: 6, rate: 1/8, depth: 4, shape: Walk }, rate: 8, mix: 1 }");
    assert_roundtrip("Grain { size: 1/8, density: 8, pitch: -1, spray: 1/2, freeze: 1, mix: 1/2 }");
    for body in ["Comb", "Crush", "Grain"] {
        assert_roundtrip(body);
    }
}

#[test]
fn a_voice_body_prints_only_what_was_written() {
    assert_roundtrip("Body { modes: 9, decay: 3/2, spread: 3/2 }");
    assert_roundtrip("Body { fm: 2, modes: 4, decay: 1/2, bright: 9/10, spread: 2, mix: 1, drive: 4, shape: Fold }");
    assert_roundtrip("Body { modes: 7, ratios: Bell, strike: 1/3 }");
    assert_roundtrip("Strike { hard: 9/10 } | Body { ratios: Marimba }");
    assert_roundtrip("Bow { pressure: 3/4, velocity: 1/4 } | Body");
    assert_roundtrip("Strike | Bow");
    assert_roundtrip("Loop [Filter { cutoff: 4, res: 9/10 }, Drive { gain: 3 }] { fm: 1, gain: 1, damp: 1/3, drive: 2, shape: Fold, mix: 1 }");
    assert_roundtrip("Loop [] { fm: 1, gain: 49/50 }");
    assert_roundtrip("Loop [Ring { fm: 3/2 }]");
    assert_roundtrip("Resonator { fm: 2, ratios: Marimba, strike: 1/2 }");
    assert_roundtrip("Body");
    let out = fmt_ast(&wrap("Body { modes: 12, bright: 3/4 }"));
    assert!(out.contains("main = Body"), "defaults are not printed:\n{}", out);
    assert!(!out.contains("modes"), "a default is not printed:\n{}", out);
}

/// A plugin's unit is named in brackets, bare where it can be; its state
/// is quoted; its numbers are numbers.
#[test]
fn a_plugin_roundtrips() {
    assert_roundtrip("Plugin(terra)");
    assert_roundtrip("Plugin(\"Neutone Terra\")");
    assert_roundtrip("Plugin(terra) { state: \"kit\", key: 36 }");
    assert_roundtrip("Plugin(\"DLSMusicDevice\") { bend: 12, level: 1/2 }");
    assert_roundtrip("Plugin(terra) { key: 38, pad_3_lpf: 1/2, pad_1_x: 1/4, gain: 6 }");
    assert_roundtrip("Plugin(terra) | Key 36");
}

/// A recording is named in quotes; the part played is in seconds.
#[test]
fn a_sample_roundtrips() {
    assert_roundtrip("Sample(\"take.wav\")");
    assert_roundtrip("Sample(\"takes/three.wav\") { from: 1/2, to: 2 }");
    assert_roundtrip("Sample(\"take.wav\") | Fm 2 | Lm 2");
    assert_roundtrip("Video(\"clips/rain.mp4\")");
    assert_roundtrip("Sample(\"take.wav\") { fine: 1, formant: 1 }");
    assert_roundtrip("Sample(\"kick.wav\") { hit: 1 }");
}

#[test]
fn body_feedback_and_the_loop_drives_roundtrip() {
    assert_roundtrip("Resonator { fm: 2, modes: 9, decay: 3/2, bright: 4/5, spread: 3/2, mix: 1 }");
    assert_roundtrip("Comb { fm: 1, feedback: 11/10, drive: 1, shape: Fold }");
    assert_roundtrip("Delay { time: 1/4, feedback: 11/10, drive: 2, shape: Clip }");
    assert_roundtrip("Filter { cutoff: 6, res: 11/10, drive: 2, mode: Ladder }");
    assert_roundtrip("Resonator { fm: 2, drive: 4, shape: Fold }");
    for body in ["Resonator"] {
        assert_roundtrip(body);
    }
}

#[test]
fn limit_roundtrips() {
    let out = fmt_ast(&wrap("Limit { gain: 2, ceiling: 49/50 }"));
    assert!(out.contains("Limit { gain: 2, ceiling: 49/50 }"), "output:\n{}", out);
    assert!(!out.contains("release"), "unwritten keys stay unwritten:\n{}", out);
    assert_roundtrip("Limit { gain: 2, ceiling: 49/50, release: 1/16, lookahead: 1/64 }");
    assert_roundtrip("Limit");
}

#[test]
fn a_modulated_core_op_prints_as_the_op_with_an_lfo_argument() {
    let out = fmt_ast(&wrap("Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }"));
    assert!(out.contains("Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }"), "output:\n{}", out);
    assert!(!out.contains("shape"), "a sine shape is not printed:\n{}", out);
    assert_roundtrip("Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }");
    assert_roundtrip("PanA Lfo { rate: 1/8, depth: 1, shape: Tri, phase: 1/4 }");
    assert_roundtrip("Gain Lfo { base: 1, rate: 2, depth: 1/2, shape: Sh }");
    assert_roundtrip("Fa Lfo { rate: 1, depth: 55, clock: Note }");
    let out = fmt_ast(&wrap("Fa Lfo { rate: 1, depth: 55, clock: Note }"));
    assert!(out.contains("clock: Note"), "the note clock is printed:\n{}", out);
    assert!(!fmt_ast(&wrap("Fa Lfo { rate: 1, depth: 55 }")).contains("clock"), "the piece clock is not");
}

/// `Mod { on: Fm, … }` is the old spelling and parses to the op itself, so it
/// prints as the op. Nothing prints `Mod` any more.
#[test]
fn the_legacy_mod_spelling_prints_as_the_op() {
    let out = fmt_ast(&wrap("Mod { on: Fm, rate: 1/4, depth: 1/16 }"));
    assert!(out.contains("Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }"), "output:\n{}", out);
    assert!(!out.contains("Mod"), "output:\n{}", out);
    let out = fmt_ast(&wrap("Mod { on: Pa, rate: 1/8, depth: 1 }"));
    assert!(out.contains("Pa Lfo { rate: 1/8, depth: 1 }"), "an additive target has base 0, unprinted:\n{}", out);
}

#[test]
fn position_ops_roundtrip() {
    assert_roundtrip("Xa 1/2");
    assert_roundtrip("Za Lfo { base: 3/2, rate: 1/4, depth: 2, phase: 1/4 }");
    assert_roundtrip("Ry Lfo { rate: 1/12, depth: 1 }");
    assert_roundtrip("Xm -1");
    assert_roundtrip("Binaural");
    let out = fmt_ast(&wrap("Xa 1/2 | Ya -3/2 | Za 2 | Binaural"));
    assert!(out.contains("Xa 1/2 | Ya -3/2 | Za 2 | Binaural"), "output:\n{}", out);
}

/// Legacy `At { … }` prints as the axes it parses to, `z` shifted onto the
/// reference distance.
#[test]
fn the_legacy_at_prints_as_axes() {
    let out = fmt_ast(&wrap("At { x: 1/2, z: 4 }"));
    assert!(out.contains("Xa 1/2 | Za 3 | Binaural"), "output:\n{}", out);
    assert!(!out.contains("At"), "output:\n{}", out);
}

/// The layer ops live on their own words now that the point owns `Xa`/`Ya`.
#[test]
fn layer_ops_roundtrip_on_their_new_words() {
    assert_roundtrip("LayerX 1/4");
    assert_roundtrip("LayerY -1/4");
    assert_roundtrip("LayerR 1/8");
    assert_roundtrip("LayerS 1/2");
}

#[test]
fn room_roundtrips() {
    let out = fmt_ast(&wrap("Room { size: 3/4 }"));
    assert!(out.contains("Room { size: 3/4 }"), "output:\n{}", out);
    assert!(!out.contains("damp"), "an omitted key is not invented:\n{}", out);
    assert_roundtrip("Room { size: 3/4, damp: 1/2 }");
    assert_roundtrip("Room");
}

/// A modulated parameter is an ordinary `Name { key: value }` block. It used to
/// be written `Lfo { base: 3/4, … }`, which was the only infix operator in the
/// language besides the pipe, and the one thing an `Lfo` block could not say
/// was the value it was wobbling.
#[test]
fn a_modulated_parameter_is_an_ordinary_block() {
    let out = fmt_ast(&wrap("Reverb { size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 } }"));
    assert!(
        out.contains("size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 }"),
        "output:\n{}",
        out
    );
    assert!(!out.contains('~'), "no infix operator survives:\n{}", out);
    assert_roundtrip("Reverb { size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 } }");
    assert_roundtrip("Filter { cutoff: Lfo { base: 8, rate: 1/4, depth: 4, shape: Tri, phase: 1/4 } }");
    // A zero base is left out, like an unwritten phase or a Sine shape.
    assert_roundtrip("At { x: Lfo { rate: 1/4, depth: 2 } }");
}

/// The old spelling still parses, and means the same thing — old pieces, and
/// pieces in the repos that depend on this one, keep working.
#[test]
fn the_old_infix_spelling_still_parses_and_normalises() {
    let out = fmt_ast(&wrap("Reverb { size: 3/4 ~ Lfo { rate: 1/4, depth: 1/2 } }"));
    assert!(
        out.contains("size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 }"),
        "the old form reprints as the new one:\n{}",
        out
    );
}

#[test]
fn env_table_and_fn_shapes_roundtrip() {
    assert_roundtrip("Gm Lfo { base: 1/2, rate: 1/4, depth: 1/2, shape: Env [-1, 1, 0, -1], clock: Note }");
    assert_roundtrip("Xa Lfo { rate: 1/4, depth: 2, shape: Table [0, 1, 1/2, -1] }");
    assert_roundtrip("Gm Lfo { base: 1/2, rate: 1/2, depth: 1/2, shape: Steps [1, -1, -1, 1] }");
    assert_roundtrip("Fa Lfo { rate: 1/2, depth: 20, shape: Fn `sin(tau * x) * exp(-3 * x)` }");
    let out = fmt_ast(&wrap("Gm Lfo { base: 1/2, rate: 1/4, depth: 1/2, shape: Env [-1, 1, -1] }"));
    assert!(out.contains("shape: Env [-1, 1, -1]"), "output:\n{}", out);
}

#[test]
fn voice_filters_are_blocks() {
    assert_roundtrip("Lowpass { cutoff: 30, q: 1 }");
    assert_roundtrip("Highpass { cutoff: Lfo { base: 12, rate: 1/4, depth: 4, shape: Env [-1, 1], clock: Note }, q: 3/2 }");
    let out = fmt_ast(&wrap("Lowpass 30 1"));
    assert!(out.contains("Lowpass { cutoff: 30, q: 1 }"), "the old spelling prints as the block:\n{}", out);
}

/// A comment block that belongs to no def — a file's description under
/// its header, a note between defs — stays where it was, and a def's name
/// inside a comment is not the def.
#[test]
fn free_standing_comments_survive_and_a_name_in_a_comment_is_not_the_def() {
    let src = "{ f: 220, l: 1, g: 1, p: 0 }\n\n-- kit: the pieces.\n--   kit.kick([1, 0])\n\nkick(p) = { Gm p | Saw }\n\n-- a note between defs\n\nsidekick = { Fm 2 }\n\n-- glued to main\nmain = { kick([1, 0]) | Lm 2 }\n";
    let once = fmt_source(src);
    assert!(once.contains("-- kit: the pieces.\n--   kit.kick([1, 0])"), "{once}");
    assert!(once.contains("-- a note between defs"), "{once}");
    assert!(once.contains("-- glued to main\nmain = {"), "{once}");
    assert!(once.contains("kick(p) = { Gm p | Saw }"), "the def is the def, not the comment:\n{once}");
    assert!(once.contains("sidekick = { Fm 2 }"), "{once}");
    assert_eq!(once, fmt_source(&once), "idempotent:\n{once}");
    assert_eq!(once.matches("-- kit: the pieces.").count(), 1, "printed once:\n{once}");
}
