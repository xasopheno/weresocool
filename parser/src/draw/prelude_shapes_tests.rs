//! The shapes of the library (`std/prelude.socool`: `line`, `ring`, `arc`,
//! `burst`, `grid`, `spiral`, `rings`, `mirror`, `echo`, `dots`): that each
//! is there without a `use`, becomes the brackets it is written as, and
//! stays out of the way of a piece that has a def of the same name. Where
//! the marks land is tested where they are made, in kintaro's draw compiler.

use crate::draw::ast::{rule_has_span, DrawDef, DrawOp, MoveKind};
use crate::draw_warp_ops::lower;
use crate::dsl_params::{expand, PRELUDE};
use crate::front_end::{inline_imports, run, FrontEnd, Options};

const SHAPES: [&str; 10] = ["line", "ring", "arc", "burst", "grid", "spiral", "rings", "mirror", "echo", "dots"];

/// One call of every shape, with as many arguments as it takes.
const ONE_OF_EACH: [&str; 10] = [
    "line(8, 0.2, 0.1)",
    "ring(12, 0.1)",
    "arc(5, 0.1, 0, 1/4)",
    "burst(5, 4, 0.03)",
    "grid(3, 2, 0.1)",
    "spiral(9, 0.3, 2)",
    "rings(3, 0.6)",
    "mirror()",
    "echo(3, 1/8)",
    "dots(5, 0.1)",
];

fn front_end(piece: &str) -> FrontEnd {
    run(piece, Options::for_visuals())
        .unwrap_or_else(|e| panic!("{piece}\n{e}\n{}", e.report.clone().unwrap_or_default()))
}

fn draw_named<'a>(front: &'a FrontEnd, starts_with: &str) -> &'a DrawDef {
    let names: Vec<&String> = front.draws.draws.iter().map(|d| &d.name).collect();
    front
        .draws
        .draws
        .iter()
        .find(|d| d.name.starts_with(starts_with))
        .unwrap_or_else(|| panic!("no draw `{starts_with}…` among {names:?}"))
}

/// The body a draw is left with once the library's words in it are written
/// out.
fn written_out(body: &str) -> String {
    let expanded = expand(&format!("draw d = {{ {body} }}\n")).unwrap_or_else(|e| panic!("{body}: {e}"));
    let open = expanded.find('{').unwrap();
    let close = expanded.rfind('}').unwrap();
    expanded[open + 1..close].trim().to_string()
}

#[test]
fn every_shape_is_there_without_a_use() {
    for (name, call) in SHAPES.iter().zip(ONE_OF_EACH) {
        assert!(call.starts_with(&format!("{name}(")), "{call} is not a call of {name}");
        let on_a_voice = front_end(&format!("main = {{ Fm 1 | {call} }}\n"));
        let def = draw_named(&on_a_voice, &format!("{name}__"));
        assert!(!def.pipeline.ops.is_empty(), "{call}");
        assert!(!on_a_voice.audio_source.contains(call), "{call} reached the audio grammar:\n{}", on_a_voice.audio_source);
    }
}

#[test]
fn called_inside_a_draw_a_shape_joins_the_chain_it_is_in() {
    for call in ONE_OF_EACH {
        let front = front_end(&format!("main = {{ Fm 1 | Draw {{ Lm 2 | {call} | Sm 2 }} }}\n"));
        assert_eq!(front.draws.draws.len(), 1, "{call}");
        let ops = &front.draws.draws[0].pipeline.ops;
        assert!(matches!(ops.first(), Some(DrawOp::Lm(_))), "{call}: {ops:?}");
        assert!(matches!(ops.last(), Some(DrawOp::Move(MoveKind::Sm, _))), "{call}: {ops:?}");
        assert!(ops.len() >= 3, "{call}: {ops:?}");
    }
}

#[test]
fn each_shape_is_the_brackets_a_composer_would_write() {
    assert_eq!(written_out("line(8, 0.2, 0.1)"), "Overlay 8 [(0, 0)..(0.2, 0.1)]");
    assert_eq!(written_out("ring(12, 0.1)"), "Overlay 12 [Xa 0.1 | Rz 0..<1]");
    assert_eq!(written_out("arc(5, 0.1, 0, 0.25)"), "Overlay 5 [Xa 0.1 | Rz 0..0.25]");
    assert_eq!(written_out("burst(5, 4, 0.03)"), "Overlay [Overlay 4 [Xa (0.03 / 4)..0.03] | Overlay 5 [Rz 0..<1]]");
    assert_eq!(
        written_out("grid(3, 2, 0.1)"),
        "Overlay 3 [Xa ((1 - 3) * 0.1 / 2)..((3 - 1) * 0.1 / 2)] | Overlay 2 [Ya ((1 - 2) * 0.1 / 2)..((2 - 1) * 0.1 / 2)]"
    );
    assert_eq!(written_out("spiral(9, 0.3, 2)"), "Overlay 9 [Xa 0..0.3 | Rz 0..2]");
    assert_eq!(written_out("rings(3, 0.6)"), "Overlay 3 [Xm 0.6 | Ym 0.6 | Sm 0.6]");
    assert_eq!(written_out("mirror()"), "Overlay [AsIs, Xm -1]");
    assert_eq!(written_out("echo(3, 0.125)"), "Overlay 3 [Ta 0.125]");
    assert_eq!(written_out("dots(5, 0.1)"), "Overlay 5 [Xa ((1 - 5) * 0.1 / 2)..((5 - 1) * 0.1 / 2)]");
}

#[test]
fn an_argument_that_is_arithmetic_stays_whole() {
    assert_eq!(written_out("arc(5, 0.1, -1/8, 1/8)"), "Overlay 5 [Xa 0.1 | Rz (-1/8)..(1/8)]");
    assert_eq!(
        written_out("ring(Note.l * 8, 0.1 + Note.gain)"),
        "Overlay (Note.l * 8) [Xa (0.1 + Note.gain) | Rz 0..<1]"
    );
    assert_eq!(
        written_out("dots(2 + 3, 0.1)"),
        "Overlay (2 + 3) [Xa ((1 - (2 + 3)) * 0.1 / 2)..(((2 + 3) - 1) * 0.1 / 2)]"
    );
    let read_by_the_grammar = [
        "arc(5, 0.1, -1/8, 1/8)",
        "ring(Note.l * 8, 0.1 + Note.gain)",
        "dots(2 + 3, 0.1)",
        "line(4, Note.x * 0.2, 0.15 - Note.y)",
    ];
    for body in read_by_the_grammar {
        front_end(&format!("main = {{ Fm 1 | Draw {{ {body} }} }}\n"));
    }
}

#[test]
fn shapes_join_by_the_pipe_on_a_voice_and_inside_a_bracket() {
    let on_a_voice = front_end("main = { Fm 1 | ring(12, 0.1) | burst(5, 4, 0.03) }\n");
    assert_eq!(on_a_voice.draws.draws.len(), 2);
    draw_named(&on_a_voice, "ring__");
    draw_named(&on_a_voice, "burst__");
    assert_eq!(
        written_out("Overlay [line(8, 0.2, 0) | mirror() | rings(3, 0.6)]"),
        "Overlay [Overlay 8 [(0, 0)..(0.2, 0)] | Overlay [AsIs, Xm -1] | Overlay 3 [Xm 0.6 | Ym 0.6 | Sm 0.6]]"
    );
}

fn is_about_the_note(def: &DrawDef) -> bool {
    matches!(def.pipeline.ops.as_slice(), [DrawOp::AboutNote(_)])
}

#[test]
fn on_a_voice_every_shape_is_a_brush_and_each_keeps_its_own_block() {
    for (name, call) in SHAPES.iter().zip(ONE_OF_EACH) {
        let front = front_end(&format!("main = {{ Fm 1 | {call} }}\n"));
        assert!(is_about_the_note(draw_named(&front, &format!("{name}__"))), "{call}");
    }
    let piped = front_end("main = { Fm 1 | ring(12, 0.1) | mirror() }\n");
    assert_eq!(piped.draws.draws.len(), 2);
    assert!(piped.draws.draws.iter().all(is_about_the_note));
    let tags_in_order = piped.audio_source.find("kdraw_ring__").unwrap() < piped.audio_source.find("kdraw_mirror__").unwrap();
    assert!(tags_in_order, "{}", piped.audio_source);
}

#[test]
fn called_inside_a_block_a_shape_is_read_by_that_blocks_rule() {
    let in_a_draw = front_end("main = { Fm 1 | Draw { ring(12, 0.1) | mirror() } }\n");
    let ops = &in_a_draw.draws.draws[0].pipeline.ops;
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert!(ops.iter().all(|op| !matches!(op, DrawOp::AboutNote(_))), "{ops:?}");
    let in_a_brush = front_end("main = { Fm 1 | Brush { ring(12, 0.1) | mirror() } }\n");
    let ops = &in_a_brush.draws.draws[0].pipeline.ops;
    assert!(matches!(ops.as_slice(), [DrawOp::AboutNote(body)] if body.len() == 2 && !body.iter().any(|op| matches!(op, DrawOp::AboutNote(_)))), "{ops:?}");
}

#[test]
fn a_brush_is_written_wherever_a_draw_is() {
    let piece = "\
halo = { Brush { Overlay 6 [Xa 0.1 | Rz 0..<1] } }
petal(n, r) = {
    Brush {
        Overlay n [Xa r | Rz 0..<1]
    }
}
both = { Brush { halo | petal(3, 0.2) } }
old = { Draw { Xm 1/2 } }
main = { Fm 1 | old | halo | petal(5, 0.3) | Brush { Color [red] | Sm 2 } | Brush{Xm -1} | both }
";
    let front = front_end(piece);
    assert!(is_about_the_note(draw_named(&front, "halo")));
    assert!(is_about_the_note(draw_named(&front, "petal__")));
    assert!(!is_about_the_note(draw_named(&front, "old")));
    let both = &draw_named(&front, "both").pipeline.ops;
    assert!(matches!(both.as_slice(), [DrawOp::AboutNote(body)] if body.len() == 2 && body.iter().all(|op| matches!(op, DrawOp::Count { .. }))), "{both:?}");
    let inline: Vec<&DrawDef> = front.draws.draws.iter().filter(|d| d.name.starts_with("__inline_draw_main")).collect();
    assert_eq!(inline.len(), 2);
    assert!(inline.iter().all(|d| is_about_the_note(d)));
    assert!(matches!(&inline[0].pipeline.ops[0], DrawOp::AboutNote(body) if matches!(body.as_slice(), [DrawOp::Move(MoveKind::Sm, _)])), "the palette went to the voice: {:?}", inline[0]);
    for word in ["Brush", "draw {", "draw{", "Sm", "@"] {
        assert!(!front.audio_source.contains(word), "`{word}` reached the audio grammar:\n{}", front.audio_source);
    }
    assert!(front.audio_source.contains("Color"), "{}", front.audio_source);
}

#[test]
fn a_shape_sets_no_life() {
    for name in SHAPES {
        let header = PRELUDE
            .lines()
            .position(|l| l.starts_with(&format!("{name}(")))
            .unwrap_or_else(|| panic!("`{name}` is not in the library"));
        let body = PRELUDE.lines().skip(header).take_while(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ");
        for life in ["Lm", "Vm", "Direction", "Bm", "Am", "Age"] {
            let written = body.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == life);
            assert!(!written, "`{name}` writes `{life}`: {body}");
        }
    }
}

#[test]
fn a_piece_with_a_ring_of_its_own_gets_its_own() {
    let piece = "ring = { Draw { Overlay 30 [Xa 0.1 | Rz 0..29/30] } }\nmain = { Fm 1 | ring }\n";
    let front = front_end(piece);
    assert_eq!(front.draws.draws.len(), 1);
    assert_eq!(front.draws.draws[0].name, "ring");
    let ops = &front.draws.draws[0].pipeline.ops;
    assert!(matches!(&ops[0], DrawOp::Count { rule, .. } if matches!(rule[1], DrawOp::Span(MoveKind::Rz, _))), "{ops:?}");
    assert_eq!(expand(piece).unwrap(), lower(piece), "the text is left as it was written");
}

#[test]
fn a_piece_with_an_arc_of_one_argument_gets_its_own() {
    let piece = "arc(turn) = { Draw { Overlay 48 [Xa -0.16..0.16] | Ya (0.05 * turn) } }\n\
                 main = { Seq [Fm 1 | arc(0), Fm 2 | arc(1)] }\n";
    let front = front_end(piece);
    assert_eq!(front.draws.draws.len(), 2, "one per argument, and nothing of the library's");
    for def in &front.draws.draws {
        assert!(def.name.starts_with("arc__"), "{}", def.name);
        let ops = &def.pipeline.ops;
        assert!(matches!(&ops[0], DrawOp::Count { rule, .. } if rule.len() == 1), "{ops:?}");
        assert!(matches!(&ops[1], DrawOp::Move(MoveKind::Ya, _)), "{ops:?}");
    }
}

#[test]
fn a_piece_def_of_any_kind_and_any_number_of_arguments_wins() {
    let piece = "\
burst(n, len) = { Draw { Overlay n [Rz 1/n | Xa len] } }
line = { Draw { Sm 2 } }
mirror(len) = { Draw { Overlay [Overlay 8 [Xa 0..len] | Overlay [AsIs, Xm -1]] } }
echo = { Warp { Scene | Decay 0.9 } }
dots = ^0..0.1
mark = { Draw { mirror(0.05) | Xa dots } }
main = { Fm 1 | burst(9, 0.06) | line | mark | echo }
";
    let front = front_end(piece);
    let burst = &draw_named(&front, "burst__").pipeline.ops;
    assert!(matches!(&burst[0], DrawOp::Count { rule, .. } if rule.len() == 2 && !rule_has_span(rule)), "{burst:?}");
    assert_eq!(draw_named(&front, "line").pipeline.ops.len(), 1);
    let mark = &draw_named(&front, "mark").pipeline.ops;
    assert!(matches!(&mark[0], DrawOp::Overlay { items } if items.len() == 1 && items[0].len() == 2), "{mark:?}");
    assert!(front.warps.warps.iter().any(|w| w.name == "echo"));
    let from_the_library = front.draws.draws.iter().any(|d| d.name.starts_with("echo") || d.name.starts_with("dots"));
    assert!(!from_the_library, "{:?}", front.draws.draws.iter().map(|d| &d.name).collect::<Vec<_>>());
}

#[test]
fn a_def_brought_in_by_a_use_wins_as_the_pieces_own_does() {
    let dir = std::env::temp_dir().join(format!("weresocool_prelude_shapes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let library = "ring(n, r) = { Draw { Lm 12 | Overlay (n) [Rz 1/n | Xa r] } }\n\
                   grid(n, gap) = { Draw { Overlay (n) [Xa gap] } }\n";
    std::fs::write(dir.join("lib.socool"), library).unwrap();
    let piece = "use \"lib\"\nmain = { Fm 1 | ring(12, 0.05) | grid(4, 0.05) }\n";
    let inlined = inline_imports(piece, &dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let front = front_end(&inlined);
    let ring = &draw_named(&front, "ring__").pipeline.ops;
    assert!(matches!(ring[0], DrawOp::Lm(_)), "the imported ring sets a life, the built-in one does not: {ring:?}");
    assert_eq!(draw_named(&front, "grid__").pipeline.ops.len(), 1, "two arguments, where the built-in one takes three");
}

#[test]
fn a_piece_that_names_no_shape_is_left_as_it_was_written() {
    let piece = "draw d = { Overlay 12 [Xa 0.1 | Rz 0..11/12] }\nmain = { Fm 1 | d }\n";
    assert_eq!(expand(piece).unwrap(), piece);
    let words_that_only_look_like_shapes =
        "draw d = { Xa 0.1 }\nlines = { Fm 1 }\nmy_ring = { Fm 2 | d }\nmain = { Overlay [lines, my_ring] }\n";
    assert_eq!(expand(words_that_only_look_like_shapes).unwrap(), words_that_only_look_like_shapes);
}

#[test]
fn a_shape_called_with_the_wrong_number_of_arguments_says_so() {
    let refused = expand("main = { Fm 1 | ring(12) }\n").unwrap_err();
    assert_eq!(refused, "parameterized `ring` expects 2 arg(s), got 1");
}
