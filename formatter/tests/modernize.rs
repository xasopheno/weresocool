//! `weresocool fmt` moves a piece to the one spelling, and what it prints
//! means what the old text meant.

use weresocool_formatter::{format_source, FormatConfig};
use weresocool_parser::parser::{language_to_vec_string, parse_file};

fn main_of(src: &str) -> weresocool_ast::NormalForm {
    let parsed = parse_file(language_to_vec_string(src), None, None, None).expect("parses");
    match parsed.defs.ops.get("main").expect("main") {
        weresocool_ast::Term::Nf(nf) => nf.clone(),
        _ => panic!("main is not normalized"),
    }
}

#[test]
fn old_spellings_are_printed_the_one_way_and_mean_the_same() {
    let old = "{ f: 220, l: 1, g: 1, p: 0 }\n\nvoice = { O[ (3/2, 0, 1/2, 1), (1/1, 2, 1, -1) ] }\n\nline = { voice | Sequence [Tm 1, Tm 9/8 | Length 1/2, Ta 3] | Gain 1/2 | PanA 1/4 | Lowpass 30 1 | Reverb 1/2 }\n\nspace = { At { x: 1/2, y: 0, z: 3/2 } | Delay { time: 1/8 ~ Lfo { rate: 1/4, depth: 1/64 } } }\n\nwobble = { Mod { on: Fm, rate: 1/4, depth: 1/16 } | Mod { on: PanA, rate: 1, depth: 1, shape: Triangle } }\n\nmain = { line | space | wobble }\n";
    let new = format_source(old, &FormatConfig::default()).unwrap();
    for gone in ["O[", "Sequence", "Tm ", "Ta ", "Length", "Gain", "PanA", "Lowpass 30", "Reverb 1/2", "At {", "~ Lfo", "Mod {", "Triangle"] {
        assert!(!new.contains(gone), "{gone} should be gone:\n{new}");
    }
    for now in ["Overlay [{ 3/2, 0, 1/2, 1 }, { 1/1, 2, 1, -1 } ]", "Seq [Fm 1, Fm 9/8 | Lm 1/2, Fa 3]", "Gm 1/2 | Pa 1/4", "Lowpass { cutoff: 30, q: 1 }", "Reverb { mix: 1/2 }", "Xa 1/2 | Ya 0 | Za 1/2 | Binaural", "Lfo { base: 1/8, rate: 1/4, depth: 1/64 }", "Fm Lfo { base: 1, rate: 1/4, depth: 1/16 }", "Pa Lfo { base: 0, rate: 1, depth: 1, shape: Tri }"] {
        assert!(new.contains(now), "{now} expected in:\n{new}");
    }
    assert_eq!(main_of(old), main_of(&new), "the print means the same");
    assert_eq!(format_source(&new, &FormatConfig::default()).unwrap(), new, "stable");
}
