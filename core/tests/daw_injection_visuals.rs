//! The DAW writes two copies of `main` beside a piece: one to measure the
//! loop, one for the live monitor. They are there for their length and
//! their sound. What a piece draws with is still written once.

use weresocool_core::daw::inject::{
    apply_injection, InjectedDef, LayerInjection, MONITOR_DEF, MONITOR_MAIN,
};
use weresocool_parser::dsl_extract::find_matching_brace;
use weresocool_parser::front_end::{self, FrontEnd};
use weresocool_parser::parser::{language_to_vec_string, parse_file};

const PIECE: &str = "{ f: 220, l: 1, g: 1, p: 0 }

air = { Warp { Prev | Decay 0.9 | Overlay [AsIs, Scene] } }
ring = { Draw { Xa 0.3 | Overlay 8 [Rz 1/8] } }
layer halo = { Scene | Blur 3 }

voice = { Fm 1 | Color [red] }
bass = { Fm 1/2 }
daw = { Fm 0 }

main = {
    Overlay [voice, bass | halo, daw]
    | air
    | Warp { Prev | Decay 0.5 }
    | ring
    | Draw { Xa 0.1 }
}
";

/// The piece as the DAW hands it on with a sound armed: `main` as written,
/// the loop-length copy and the monitor's copy after it.
fn with_a_monitor_armed(piece: &str) -> String {
    let piece = piece.replace("daw = { Fm 0 }\n", "");
    let injection = LayerInjection {
        registry: Default::default(),
        defs: vec![
            InjectedDef {
                name: MONITOR_DEF.to_string(),
                body: "{ voice | Fm Mic.f | Gm Mic.g | FitLength __daw_len | #daw_monitor }"
                    .to_string(),
            },
            InjectedDef { name: "daw".to_string(), body: "{ Fm 0 }".to_string() },
        ],
        slot: "daw".to_string(),
        has_content: true,
    };
    let injected = apply_injection(&piece, &injection);
    assert!(injected.contains("\n__daw_len = {"), "no loop-length copy:\n{injected}");
    assert!(injected.contains(&format!("\n{MONITOR_MAIN} = {{")), "no monitor copy:\n{injected}");
    injected
}

fn read(piece: &str) -> FrontEnd {
    front_end::run(piece, front_end::Options::for_visuals()).expect("the piece reads")
}

fn sorted<V: Clone + Ord>(map: &std::collections::HashMap<String, V>) -> Vec<(String, V)> {
    let mut pairs: Vec<(String, V)> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    pairs.sort();
    pairs
}

#[test]
fn a_warp_on_main_is_in_a_brush_s_chain_once_with_a_monitor_armed() {
    let armed = read(&with_a_monitor_armed(PIECE));
    assert_eq!(
        armed.warps.color_to_chain["0"],
        vec!["air".to_string(), "__inline_main_1".to_string()],
    );
}

#[test]
fn an_injected_piece_has_the_visual_defs_and_routing_of_the_piece_as_written() {
    let plain = read(PIECE);
    let armed = read(&with_a_monitor_armed(PIECE));

    let names = |f: &FrontEnd| f.warps.warps.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&armed), names(&plain), "warps");
    assert_eq!(sorted(&armed.warps.color_to_chain), sorted(&plain.warps.color_to_chain), "chains");
    assert_eq!(armed.warps.weak_brushes, plain.warps.weak_brushes, "brushes for uncoloured warps");
    assert_eq!(
        sorted(&armed.warps.inline_warp_attachments),
        sorted(&plain.warps.inline_warp_attachments),
        "inline warps",
    );

    let draws = |f: &FrontEnd| f.draws.draws.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
    assert_eq!(draws(&armed), draws(&plain), "draws");
    assert_eq!(sorted(&armed.draws.color_to_draw), sorted(&plain.draws.color_to_draw), "draw routing");

    assert_eq!(armed.layers.attachments, plain.layers.attachments, "layer attachments");
}

#[test]
fn a_note_through_the_monitor_s_copy_carries_the_tags_it_would_through_main() {
    let armed = read(&with_a_monitor_armed(PIECE));
    let tags_in = |def: &str| -> Vec<String> {
        let written = format!("\n{def} = {{");
        let open = armed.audio_source.find(&written).expect("the def is there") + written.len() - 1;
        let close = find_matching_brace(armed.audio_source.as_bytes(), open).expect("the def closes");
        let body = &armed.audio_source[open..close];
        let mut tags: Vec<String> = body
            .split(|c: char| c.is_whitespace() || c == '|')
            .filter(|word| word.starts_with("#k"))
            .map(str::to_string)
            .collect();
        tags.sort();
        tags
    };
    let through_main = tags_in("main");
    assert_eq!(through_main.len(), 4, "{through_main:?}");
    assert_eq!(tags_in(MONITOR_MAIN), through_main);
    assert_eq!(tags_in("__daw_len"), through_main);
}

#[test]
fn the_copies_still_parse_as_sound() {
    let armed = read(&with_a_monitor_armed(PIECE));
    let parsed = parse_file(language_to_vec_string(&armed.audio_source), None, None, None);
    assert!(parsed.is_ok(), "{:?}\n{}", parsed.err(), armed.audio_source);
}
