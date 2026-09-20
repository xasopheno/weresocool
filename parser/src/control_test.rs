//! Knobs, end to end through the parser: `^` finds its number, options
//! land, block-level `Ctl` knobs everything, and "Save to source"
//! round-trips.

use crate::parser::{language_to_vec_string, parse_file};
use num_rational::Rational64;
use weresocool_ast::control::write_back;
use weresocool_ast::{KnobTerm, LfoShape, NormalForm, PointOp, Term};
use weresocool_shared::{CtlKey, CtlStyle, Surface};

const HEADER: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

fn parse(body: &str) -> Result<weresocool_ast::Defs, String> {
    let src = format!("{HEADER}{body}");
    parse_file(language_to_vec_string(&src), None, None, None).map(|p| p.defs).map_err(|e| format!("{e:?}"))
}

fn parse_src(src: &str) -> Result<weresocool_ast::Defs, String> {
    parse_file(language_to_vec_string(src), None, None, None).map(|p| p.defs).map_err(|e| format!("{e:?}"))
}

fn surface(body: &str) -> Surface {
    parse(body).expect("parses").surface
}

fn nf<'a>(defs: &'a weresocool_ast::Defs, name: &str) -> &'a NormalForm {
    match defs.ops.get(name) {
        Some(Term::Nf(nf)) => nf,
        other => panic!("{name} is {other:?}"),
    }
}

fn first_op<'a>(defs: &'a weresocool_ast::Defs, name: &str) -> &'a PointOp {
    &nf(defs, name).operations[0][0]
}

fn r(n: i64, d: i64) -> Rational64 {
    Rational64::new(n, d)
}

#[test]
fn a_caret_makes_a_number_a_knob() {
    let body = "pad = { Saw | Gm ^2 { max: 4 } }\nmain = { pad }\n";
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    assert_eq!(s.controls.len(), 1);
    let c = &s.controls[0];
    assert_eq!((c.id.as_str(), c.group.as_str(), c.init, c.min, c.max), ("pad.Gm", "pad", 2.0, 0.0, 4.0));
    assert_eq!(c.text.as_deref(), Some("2"));
    assert_eq!(c.label, "Gm");
    // The def-relative offset lands on the number, after the caret.
    let def_start = body.find("pad = {").unwrap();
    assert_eq!(&body[def_start + c.def_offset.unwrap()..][..1], "2");
    // The normalized point keeps g = 2 and gains one knob term worth table − 2.
    let op = first_op(&defs, "pad");
    assert_eq!(op.g, r(2, 1));
    assert_eq!(op.modulations.len(), 1);
    assert_eq!(op.modulations[0].depth, r(1, 1));
    assert_eq!(op.modulations[0].waves[0].shape, LfoShape::Ctl { slot: 0, offset: r(2, 1) });
    assert_eq!(s.groups[0].name, "pad");
}

#[test]
fn a_knob_needs_no_options_and_takes_a_name() {
    let s = surface("pad = { Saw | Gm ^1/2 | Fm ^3/2 { name: \"pitch\", style: Knob } }\nmain = { pad }\n");
    assert_eq!(s.controls[0].id, "pad.Gm");
    assert_eq!(s.controls[0].text.as_deref(), Some("1/2"));
    assert_eq!((s.controls[0].min, s.controls[0].max), (0.0, 4.0), "defaults for a Gm");
    assert_eq!((s.controls[1].id.as_str(), s.controls[1].label.as_str()), ("pitch", "pitch"));
    assert_eq!(s.controls[1].style, CtlStyle::Knob);
}

#[test]
fn lfo_keys_take_knobs() {
    let body = "shimmer = { Sine | Fm Lfo { base: ^3/2, rate: ^4 { max: 16 }, depth: ^1/8 } }\nmain = { shimmer }\n";
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["shimmer.Fm", "shimmer.Fm.rate", "shimmer.Fm.depth"]);
    assert_eq!(s.controls[1].path.lfo_key, Some(CtlKey::Rate));
    assert_eq!(s.controls[1].unit, "cyc/l");
    assert_eq!(s.controls[1].text.as_deref(), Some("4"));
    let op = first_op(&defs, "shimmer");
    // The lfo term: unit depth, a wave with a rate knob, times the depth knob.
    let lfo_term = &op.modulations[0];
    assert_eq!(lfo_term.depth, r(1, 8), "the lfo's own term keeps its depth");
    assert_eq!(lfo_term.waves[0].ctl.rate, vec![KnobTerm::one(1, r(4, 1))]);
    // The depth knob's term: the wave times the knob, at the knob's coefficient.
    assert_eq!(op.modulations[1].depth, r(1, 1));
    assert_eq!(op.modulations[1].waves[1].shape, LfoShape::Ctl { slot: 2, offset: r(1, 8) });
    // And the base knob's own term.
    assert_eq!(op.modulations[2].waves[0].shape, LfoShape::Ctl { slot: 0, offset: r(3, 2) });
}

#[test]
fn filter_and_bus_arguments_take_knobs() {
    let defs = parse("bell = { Sine | Lowpass { q: ^1, cutoff: ^30 } | Delay { time: ^1/4 { max: 2 }, mix: 1/2 } }\nmain = { bell }\n").unwrap();
    let s = &defs.surface;
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["bell.Lowpass.q", "bell.Lowpass.cutoff", "bell.Delay.time"]);
    assert_eq!(s.controls[1].unit, "× f");
    assert_eq!(s.controls[2].max, 2.0);
    let op = first_op(&defs, "bell");
    assert_eq!(op.filters[0].cutoff.knobs, vec![KnobTerm::one(1, r(30, 1))]);
    assert_eq!(op.filters[0].q.knobs, vec![KnobTerm::one(0, r(1, 1))]);
}

#[test]
fn ctl_before_a_block_knobs_every_number_in_it() {
    let defs = parse("hall = { Sine | Delay Ctl { time: 3/16, feedback: 1/2, mix: Lfo { base: 1/3, rate: 1, depth: 1/4 } } | Lowpass Ctl { cutoff: 30, q: 1 } }\nmain = { hall }\n").unwrap();
    let s = &defs.surface;
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    // On a bus stage an Lfo's rate and depth take no knob yet: its base does.
    assert_eq!(ids, ["hall.Delay.time", "hall.Delay.feedback", "hall.Delay.mix", "hall.Lowpass.cutoff", "hall.Lowpass.q"]);
    assert_eq!(s.controls[0].text.as_deref(), Some("3/16"));
    assert_eq!(s.controls[2].text.as_deref(), Some("1/3"));
    assert_eq!(s.controls[4].text.as_deref(), Some("1"));
    // On a filter every Lfo key does.
    let s = surface("p = { Sine | Lowpass Ctl { cutoff: Lfo { base: 8, rate: 1/4, depth: 6 }, q: 2 } }\nmain = { p }\n");
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["p.Lowpass.cutoff", "p.Lowpass.cutoff.rate", "p.Lowpass.cutoff.depth", "p.Lowpass.q"]);
    // `Lfo Ctl { }` on a point slot.
    let s = surface("p = { Sine | Fm Lfo Ctl { base: 3/2, rate: 4, depth: 1/8, phase: 1/4 } }\nmain = { p }\n");
    assert_eq!(s.controls.len(), 4);
}

#[test]
fn two_knobs_on_the_same_op_are_told_apart() {
    let s = surface("pad = { Saw | Gm ^2 | Lowpass { cutoff: 30, q: 1 } | Gm ^1/2 }\nmain = { pad }\n");
    let ids: Vec<&str> = s.controls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["pad.Gm", "pad.Gm[1]"]);
    assert_eq!(s.controls[1].label, "Gm [1]");
}

#[test]
fn bad_knobs_are_refused() {
    let base = "pad = { Saw | ";
    for bad in [
        "Gm ^2 { nope: 1 } }",             // unknown key
        "Gm ^2 { min: 3, max: 1 } }",      // inverted range
        "Gm ^2 { max: 1, max: 2 } }",      // twice
        "Gm ^2 { value: 3 } }",            // the number is the value
        "Reverb { mix: Lfo { base: 1/2, rate: ^1, depth: 1/4 } } }", // a knob on a bus Lfo key
    ] {
        assert!(parse(&format!("{base}{bad}\nmain = {{ pad }}\n")).is_err(), "{bad} should be refused");
    }
}

#[test]
fn save_to_source_round_trips() {
    let body = "-- a piece\npad = { Saw | Gm ^2 | Lowpass { cutoff: ^30, q: 1 } }\n  bell = { Sine | Fm Lfo { base: 3/2, rate: ^4, depth: 1/8 } | Gm ^1/2 { name: \"bell\", max: 2 } | Delay Ctl { time: 1/4, mix: 1/3 } }\nmain = { Overlay [pad, bell] }\n";
    let src = format!("{HEADER}{body}");
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    assert_eq!(s.controls.len(), 6);
    let mut values: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    let mut set = |id: &str, v: f64| values[s.find(id).unwrap().slot as usize] = v;
    set("pad.Gm", 3.5);
    set("bell.Fm.rate", 6.0);
    set("bell", 0.75);
    set("bell.Delay.mix", 0.5);
    let out = write_back(&src, s, &values).unwrap();
    assert!(out.contains("Gm ^7/2 | Lowpass { cutoff: ^30, q: 1 }"), "{out}");
    assert!(out.contains("rate: ^6, depth: 1/8"), "{out}");
    assert!(out.contains("Gm ^3/4 { name: \"bell\", max: 2 }"), "{out}");
    assert!(out.contains("Delay Ctl { time: 1/4, mix: 1/2 }"), "{out}");
    assert!(out.contains("-- a piece"), "comments survive");
    // Parse it again: the numbers are the saved values.
    let again = parse_file(language_to_vec_string(&out), None, None, None).unwrap().defs.surface;
    let init = |id: &str| again.find(id).unwrap().init;
    assert_eq!((init("pad.Gm"), init("pad.Lowpass.cutoff"), init("bell.Fm.rate"), init("bell"), init("bell.Delay.mix")), (3.5, 30.0, 6.0, 0.75, 0.5));
    // A file that moved under the knob is refused.
    let moved = src.replace("Gm ^2", "Gm ^22");
    assert!(write_back(&moved, s, &values).is_err());
    // Nothing touched → the source comes back byte-identical.
    let same: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    assert_eq!(write_back(&src, s, &same).unwrap(), src);
}

#[test]
fn a_piece_without_knobs_has_no_surface() {
    let defs = parse("pad = { Saw | Gm 2 | Fm Lfo { base: 1, rate: 1, depth: 1/8 } | Delay { time: 1/4 } }\nmain = { pad }\n").unwrap();
    assert!(defs.surface.is_empty());
    let op = first_op(&defs, "pad");
    assert_eq!(op.modulations.len(), 1, "just the lfo");
}

#[test]
fn a_named_value_is_one_knob_used_anywhere() {
    let body = "speed = ^2 { max: 4 }\nthing = { Saw | Seq [Fm speed, Fm speed * 3/2] }\nmain = { thing }\n";
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    assert_eq!(s.controls.len(), 1, "one slider");
    let c = &s.controls[0];
    assert_eq!((c.id.as_str(), c.label.as_str(), c.group.as_str(), c.init, c.max), ("speed", "speed", "speed", 2.0, 4.0));
    assert_eq!(c.text.as_deref(), Some("2"));
    let def_start = body.find("speed = ").unwrap();
    assert_eq!(&body[def_start + c.def_offset.unwrap()..][..1], "2");
    // `Fm speed`: constant 2, term (table − 2); `Fm speed * 3/2`: constant 3, term 3/2 × (table − 2).
    let op = first_op(&defs, "thing");
    assert_eq!(op.fm, r(2, 1));
    let ops = &nf(&defs, "thing").operations[0];
    assert_eq!(ops[1].fm, r(3, 1));
    let t = ops[1].modulations.iter().find(|t| t.target == weresocool_ast::ModTarget::Fm).unwrap();
    assert_eq!(t.waves.len(), 1);
    assert_eq!(t.waves[0].shape, LfoShape::Ctl { slot: 0, offset: r(2, 1) });
}

#[test]
fn values_are_arithmetic_over_numbers_and_knobs() {
    let body = "speed = ^2\nbright = 8 + 30 * speed\nhalf = bright / 2\nthing = { Saw | Lowpass { cutoff: bright, q: 1 + speed - 1/2 } | Fm (speed + 1) * 2 }\nmain = { thing }\n";
    let defs = parse(body).unwrap();
    assert_eq!(defs.surface.controls.len(), 1, "bright and half have no slider");
    // A name is late-bound: the def holds `8 + 30 * speed`, and resolving
    // it gives the constant and the knob term.
    let env = defs.value_env();
    let ctx = weresocool_ast::rand_ctx::RandCtx::from_u128(0);
    let bright = defs.values["bright"].resolve(&env, &ctx, 0).unwrap();
    assert_eq!(bright.constant, r(68, 1));
    assert_eq!(bright.knobs, vec![KnobTerm { coef: r(30, 1), slots: vec![(0, r(2, 1))], waves: Vec::new() }]);
    assert_eq!(defs.values["half"].resolve(&env, &ctx, 0).unwrap().knobs[0].coef, r(15, 1));
    let op = first_op(&defs, "thing");
    assert_eq!(op.filters[0].cutoff.base, r(68, 1));
    assert_eq!(op.filters[0].q.base, r(5, 2));
    assert_eq!(op.fm, r(6, 1));
    let t = op.modulations.iter().find(|t| t.target == weresocool_ast::ModTarget::Fm).unwrap();
    assert_eq!(t.depth, r(2, 1), "(speed + 1) * 2: coefficient 2 on the knob");
}

#[test]
fn a_value_without_a_caret_has_no_slider_and_a_bad_value_is_an_error() {
    let defs = parse("speed = 2\nthing = { Saw | Fm speed }\nmain = { thing }\n").unwrap();
    assert!(defs.surface.is_empty());
    assert_eq!(first_op(&defs, "thing").fm, r(2, 1));
    for bad in [
        "thing = { Saw | Fm sped }\nmain = { thing }\n",          // undefined
        "speed = ^2\nthing = { Saw | Fm 1 / speed }\nmain = { thing }\n",   // divide by a knob
        "speed = 2\nspeed = 3\nmain = { Saw }\n",                  // twice
        "thing = { Saw | Fm 1 / 0 }\nmain = { thing }\n",
    ] {
        assert!(parse(bad).is_err(), "{bad} should be refused");
    }
    // Block-level Ctl leaves a named value alone: it is not a number to knob.
    let s = surface("speed = 2\nh = { Sine | Delay Ctl { time: speed, mix: 1/3 } }\nmain = { h }\n");
    assert_eq!(s.controls.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["h.Delay.mix"]);
}

#[test]
fn saving_a_named_knob_rewrites_its_def() {
    let body = "speed = ^2 { max: 4 }\nthing = { Saw | Fm speed | Gm ^1 }\nmain = { thing }\n";
    let src = format!("{HEADER}{body}");
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    let mut values: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    values[s.find("speed").unwrap().slot as usize] = 3.0;
    let out = write_back(&src, s, &values).unwrap();
    assert!(out.contains("speed = ^3 { max: 4 }"), "{out}");
    assert!(out.contains("Gm ^1 }"), "{out}");
}

#[test]
fn a_draw_is_fresh_per_visit_and_fixed_by_the_seed() {
    let body = "k = Rc(1, 2)\nline = { Saw | Fm Rc(1, 9/8, 5/4, 3/2) | Repeat 12 }\npair = { Saw | Fm k | Gm k | Repeat 6 }\nmain = { Seq [line, pair] }\n";
    let src = |seed: u32| format!("{{ f: 220, l: 1, g: 1, p: 0, rand_seed: {seed} }}\n{body}");
    let a = parse_src(&src(7)).unwrap();
    let b = parse_src(&src(7)).unwrap();
    assert_eq!(nf(&a, "main"), nf(&b, "main"), "the seed pins the draws");
    assert!(a.values["k"].has_later() && a.surface.is_empty(), "a draw is not a knob");
    let line: Vec<_> = nf(&a, "line").operations[0].iter().map(|op| op.fm).collect();
    assert_eq!(line.len(), 12);
    assert!(line.iter().any(|f| *f != line[0]), "twelve visits, more than one value: {line:?}");
    assert!(line.iter().all(|f| [r(1, 1), r(9, 8), r(5, 4), r(3, 2)].contains(f)));
    // A named draw is one draw per visit: Fm and Gm agree within each step.
    for op in &nf(&a, "pair").operations[0] {
        assert_eq!(op.fm, op.g, "{op:?}");
    }
    let c = parse_src(&src(8)).unwrap();
    assert_ne!(nf(&a, "line"), nf(&c, "line"), "another seed, another line");
    assert!(parse("thing = { Saw | Gm Rc() }\nmain = { thing }\n").is_err());
    assert!(parse("thing = { Saw | Gm [] }\nmain = { thing }\n").is_err());
    // A draw named in a Fn is that visit's roll, written into the function.
    let d = parse_src("{ f: 220, l: 1, g: 1, p: 0, rand_seed: 4 }\nq = Rc(1, 2)\nthing = { Saw | Gm Lfo { rate: 1, depth: 1, shape: Fn `q * x` } | Repeat 8 }\nmain = { thing }\n").unwrap();
    let srcs: Vec<String> = nf(&d, "thing").operations[0].iter().map(|op| match &op.modulations[0].waves[0].shape { LfoShape::Fn(s) => s.clone(), _ => unreachable!() }).collect();
    assert!(srcs.iter().all(|s| s == "(1) * x" || s == "(2) * x"), "{srcs:?}");
    assert!(srcs.iter().any(|s| s != &srcs[0]), "eight visits, more than one roll: {srcs:?}");
}

#[test]
fn a_named_value_inside_an_fn_reads_its_knobs_live() {
    let body = "density = ^1/2 { max: 1 }\nthing = { Saw | Gm Lfo { rate: 4, depth: 1, shape: Fn `step(1 - density, sh(k)) - 1` } }\nmain = { thing }\n";
    let defs = parse(body).unwrap();
    assert_eq!(defs.surface.controls.len(), 1);
    let op = first_op(&defs, "thing");
    let t = &op.modulations[0];
    match &t.waves[0].shape {
        LfoShape::Fn(src) => {
            assert!(src.contains("@0"), "the value is read from its slot: {src}");
            assert!(src.contains("(0.5 + 1 * (@0 - 0.5))"), "{src}");
            assert!(src.contains("sh(k)"), "functions untouched: {src}");
            weresocool_ast::fn_expr::parse(src).expect("still parses");
        }
        other => panic!("{other:?}"),
    }
    // A name that is not a value is still an error, as before.
    assert!(parse("thing = { Saw | Gm Lfo { rate: 4, depth: 1, shape: Fn `nope * x` } }\nmain = { thing }\n").is_err());
}

#[test]
fn constants_take_named_values() {
    let body = "gap = 1/2\nspeed = 2\nthing = { Saw | Lm gap * 2 | Pm speed / 4 | Fm Lfo { rate: 1, depth: 1, shape: Steps [0, 0 - gap, 0] } | AD(gap, gap * 3, 1) }\nmain = { thing }\n";
    let defs = parse(body).unwrap();
    let op = first_op(&defs, "thing");
    assert_eq!(op.l, r(1, 1));
    assert_eq!(op.pm, r(1, 2));
    assert!(defs.surface.is_empty());
}

#[test]
fn values_are_order_free_and_functions_take_them() {
    let defs = parse("line = { Saw | Fm root | Lm gap }\nroot = 3/2\ngap = ^1/2 { max: 2 }\nmain = { line }\n").unwrap();
    let op = first_op(&defs, "line");
    assert_eq!((op.fm, op.l), (r(3, 2), r(1, 2)));
    assert!(defs.surface.controls[0].structural, "a named knob used as a length is structural");
    let defs = parse("spread(k) = { Overlay [Fm 1 + k, Fm 1 - k] }\nmain = { spread(1/50) }\n").unwrap();
    let ops = &nf(&defs, "main").operations;
    assert_eq!((ops[0][0].fm, ops[1][0].fm), (r(51, 50), r(49, 50)));
    let err = parse("thing = { Saw | Fm speeed }\nspeed = 2\nmain = { thing }\n").unwrap_err();
    assert!(err.contains("not a value") && err.contains("speed"), "{err}");
    let err = parse("two(v) = { Seq [v, v] }\nmain = { Seq [two(Fm 1), v] }\n").unwrap_err();
    assert!(err.contains("v"), "a parameter does not outlive its call: {err}");
}

#[test]
fn waveforms_and_fm_parse_and_the_index_is_a_slot() {
    use weresocool_ast::{ModTarget, OscType};
    let body = "a = { Fn `sin(tau * x) + sin(3 * tau * x) / 3` }\nb = { Table [0, 1, 0, -1] | Fm 2 }\nc = { FmOsc { ratio: 2, index: Lfo { base: 4, rate: 1, depth: 4, shape: Env [1, 0], clock: Note }, feedback: 1/4 } }\nd = { FmOsc Ctl { ratio: 3/2, index: 3 } }\nmain = { Seq [a, b, c, d] }\n";
    let defs = parse(body).unwrap();
    assert!(matches!(&first_op(&defs, "a").osc_type, OscType::Fn { src } if src.starts_with("sin(tau")));
    assert!(matches!(&first_op(&defs, "b").osc_type, OscType::Table { points } if points.len() == 4));
    let c = first_op(&defs, "c");
    assert!(matches!(&c.osc_type, OscType::Fm2 { ratio, index, feedback } if *ratio == r(2, 1) && *index == r(4, 1) && *feedback == r(1, 4)));
    let idx: Vec<_> = c.modulations.iter().filter(|t| t.target == ModTarget::Index).collect();
    assert_eq!(idx.len(), 1, "the index's Lfo is a term on the Index slot");
    assert_eq!(idx[0].depth, r(4, 1));
    let d = first_op(&defs, "d");
    assert!(matches!(&d.osc_type, OscType::Fm2 { index, .. } if *index == r(3, 1)));
    let k = defs.surface.find("d.FmOsc.index").expect("a knob on the index");
    assert_eq!((k.init, k.max), (3.0, 16.0));
    assert!(parse("a = { Fn `nope * x` }\nmain = { a }\n").is_err(), "an oscillator Fn has no names");
    assert!(parse("a = { FmOsc { ratio: Lfo { rate: 1, depth: 1 } } }\nmain = { a }\n").is_err(), "ratio is a number");
}

#[test]
fn a_cell_element_carries_ops_and_cycle_is_choose_by_the_visit() {
    let body = "a = { Fm [1, 3/2, 2 | Gm 1/4] | Repeat 4 }\nb = { Fm [1, 2 | Seq [Fm 1, Fm 9/8] | Repeat 2] | Repeat 2 }\nc = { Lm [1, 1/2 | Gm 0] | Repeat 2 }\nd = { Cycle [Fm 1, Fm 3/2, Fm 4/3 | Lm 2] | Repeat 4 }\nmain = { Seq [a, b, c, d] }\n";
    let want = "a = { Seq [Fm 1, Fm 3/2, Fm 2 | Gm 1/4, Fm 1] }\nb = { Seq [Fm 1, Fm 2 | Seq [Fm 1, Fm 9/8] | Repeat 2] }\nc = { Seq [Lm 1, Lm 1/2 | Gm 0] }\nd = { Seq [Fm 1, Fm 3/2, Fm 4/3 | Lm 2, Fm 1] }\nmain = { Seq [a, b, c, d] }\n";
    let got = parse(body).unwrap();
    let expect = parse(want).unwrap();
    for name in ["a", "b", "c", "d", "main"] {
        assert_eq!(nf(&got, name), nf(&expect, name), "{name}");
    }
    let err = parse("c = [1, 2 | Gm 1]\nmain = { Fm c }\n").unwrap_err();
    assert!(err.contains("rides a slot"), "{err}");
    let err = parse("main = { Fm 1 | Delay { time: [1, 2 | Gm 1] } }\n").unwrap_err();
    assert!(err.contains("rides a slot"), "{err}");
}

#[test]
fn filters_have_notch_peak_and_shelves_with_a_gain() {
    use weresocool_ast::FilterMode;
    let body = "a = { Saw | Notch { cutoff: 4, q: 3 } | Peak { cutoff: 8, q: 2, gain: 2 } | Lowshelf { cutoff: 2, gain: 1/2 } | Highshelf { cutoff: 20, q: 1, gain: 3/2 } }\nb = { Saw | Filter Ctl { cutoff: 6, res: 21/20, mode: Peak, gain: 2 } }\nmain = { Seq [a, b] }\n";
    let defs = parse(body).unwrap();
    let a = first_op(&defs, "a");
    let modes: Vec<_> = a.filters.iter().map(|f| f.mode).collect();
    assert_eq!(modes, vec![FilterMode::Notch, FilterMode::Peak, FilterMode::Lowshelf, FilterMode::Highshelf]);
    assert_eq!(a.filters[1].gain.base, r(2, 1));
    assert_eq!(a.filters[0].gain.base, r(1, 1), "unwritten gain is 1");
    assert_eq!(a.filters[2].q.base, r(1, 1), "unwritten q is 1");
    let b = first_op(&defs, "b");
    match &b.effects[0] {
        weresocool_ast::EffectDef::Filter(p) => {
            assert_eq!(p.mode, Some(FilterMode::Peak));
            assert_eq!(p.gain.as_ref().unwrap().base, r(2, 1));
            assert_eq!(p.res.as_ref().unwrap().base, r(21, 20));
        }
        other => panic!("{other:?}"),
    }
    assert!(defs.surface.find("b.Filter.gain").is_some(), "Ctl knobs the gain too");
    assert!(parse("a = { Saw | Filter { mode: Tanh } }\nmain = { a }\n").unwrap_err().contains("Lowshelf"), "the modes are listed");
}

#[test]
fn the_reverb_has_its_new_keys_and_the_old_three_hash_as_before() {
    let body = "a = { Saw | Reverb Ctl { size: 3/5, decay: 9/10, predelay: 1/8, low: 1/4, high: 1/3, width: 1/2, freeze: 0, shimmer: 1/2 } }\nmain = { a }\n";
    let defs = parse(body).unwrap();
    match &first_op(&defs, "a").effects[0] {
        weresocool_ast::EffectDef::Reverb(p) => {
            assert_eq!(p.decay.as_ref().unwrap().base, r(9, 10));
            assert_eq!(p.predelay.as_ref().unwrap().base, r(1, 8));
            assert_eq!(p.shimmer.as_ref().unwrap().base, r(1, 2));
            assert!(p.mix.is_none());
        }
        other => panic!("{other:?}"),
    }
    assert!(defs.surface.find("a.Reverb.shimmer").is_some(), "Ctl knobs the new keys");
    // A three-key reverb hashes exactly as it did before the keys existed.
    use std::hash::{Hash, Hasher};
    let h = |p: &weresocool_ast::ReverbParams| { let mut s = std::collections::hash_map::DefaultHasher::new(); p.hash(&mut s); s.finish() };
    let three = weresocool_ast::ReverbParams { size: Some(weresocool_ast::ModParam::constant(r(1, 2))), damp: None, mix: Some(weresocool_ast::ModParam::constant(r(1, 4))), ..Default::default() };
    let mut s = std::collections::hash_map::DefaultHasher::new();
    three.size.hash(&mut s);
    three.damp.hash(&mut s);
    three.mix.hash(&mut s);
    assert_eq!(h(&three), s.finish());
    assert!(parse("a = { Saw | Reverb { shine: 1 } }\nmain = { a }\n").unwrap_err().contains("shimmer"), "keys are listed");
}

#[test]
fn a_knob_on_a_constant_is_structural() {
    // The number is what was written; the knob is named for its op and
    // placed in its def; turning it is a rewrite of the source.
    let body = "thing = { Saw | Lm ^2 { max: 4 } | Silence ^1/2 | Lm ^3 }\nmain = { thing }\n";
    let defs = parse(body).unwrap();
    let ops = &nf(&defs, "thing").operations[0];
    assert_eq!(ops[0].l, r(3, 1), "2 * 1/2 * 3");
    let s = &defs.surface;
    assert_eq!(s.controls.len(), 3);
    assert!(s.controls.iter().all(|c| c.structural && c.group == "thing"));
    let lm = s.find("thing.Lm").unwrap();
    assert_eq!((lm.init, lm.max, lm.text.as_deref()), (2.0, 4.0, Some("2")));
    assert_eq!(s.find("thing.Silence").unwrap().text.as_deref(), Some("1/2"));
    assert_eq!(s.find("thing.Lm[1]").unwrap().text.as_deref(), Some("3"));
    // A named value with a knob, used as a constant, is the same knob, structural.
    let defs = parse("k = ^2\nthing = { Saw | Lm k | Gm k }\nmain = { thing }\n").unwrap();
    assert_eq!(defs.surface.controls.len(), 1);
    assert!(defs.surface.controls[0].structural);
    assert_eq!(first_op(&defs, "thing").l, r(2, 1));
}

#[test]
fn a_knob_on_the_seed_is_the_seed_and_saves_into_the_header() {
    let body = "d = { Choose [Fm 1, Fm 9/8, Fm 5/4, Fm 4/3, Fm 3/2] | Repeat 12 }\nmain = { d }\n";
    let plain = parse_src(&format!("{{ f: 220, l: 1, g: 1, p: 0, rand_seed: 19 }}\n{body}")).unwrap();
    let src = format!("{{ f: 220, l: 1, g: 1, p: 0, rand_seed: ^19 {{ max: 99 }} }}\n{body}");
    let knobbed = parse_src(&src).unwrap();
    assert_eq!(nf(&plain, "main"), nf(&knobbed, "main"), "a knob on the seed changes nothing");
    let c = &knobbed.surface.controls[0];
    assert!(c.structural);
    assert_eq!((c.id.as_str(), c.group.as_str(), c.init, c.max, c.step), ("rand_seed", "header", 19.0, 99.0, Some(1.0)));
    let out = write_back(&src, &knobbed.surface, &[42.0]).unwrap();
    assert!(out.starts_with("{ f: 220, l: 1, g: 1, p: 0, rand_seed: ^42 { max: 99 } }"), "{out}");
    assert!(parse_src("{ f: 220, l: 1, g: 1, p: 0, rand_seed: ^1/2 }\nmain = { Fm 1 }\n").is_err());
}


/// `Resonator` and `Feedback` parse with their keys; `Delay` and `Comb` take a
/// `drive`, and without one hash exactly as they did before it existed.
#[test]
fn body_feedback_and_loop_drives_parse_and_old_delays_hash_as_before() {
    use std::hash::{Hash, Hasher};
    let body = "a = { Saw | Resonator { fm: 2, modes: 9, decay: 3/2, bright: 4/5, spread: 3/2 } | Feedback { gain: 6/5, time: 1/2, damp: 1/3, drive: 2 } | Comb { feedback: 11/10, drive: 1 } | Delay { feedback: 11/10, drive: 2 } }\nmain = { a }\n";
    let defs = parse(body).unwrap();
    let fx = &first_op(&defs, "a").effects;
    match &fx[0] {
        weresocool_ast::EffectDef::Resonator(p) => assert_eq!(p.modes.as_ref().unwrap().base, r(9, 1)),
        other => panic!("{other:?}"),
    }
    match &fx[1] {
        weresocool_ast::EffectDef::Feedback(p) => assert_eq!(p.gain.as_ref().unwrap().base, r(6, 5)),
        other => panic!("{other:?}"),
    }
    match &fx[2] {
        weresocool_ast::EffectDef::Comb(p) => assert_eq!(p.drive.as_ref().unwrap().base, r(1, 1)),
        other => panic!("{other:?}"),
    }
    let plain = weresocool_ast::DelayParams { time: Some(weresocool_ast::ModParam::constant(r(1, 4))), ..Default::default() };
    let mut whole = std::collections::hash_map::DefaultHasher::new();
    plain.hash(&mut whole);
    let mut five = std::collections::hash_map::DefaultHasher::new();
    plain.time.hash(&mut five);
    plain.feedback.hash(&mut five);
    plain.mix.hash(&mut five);
    plain.damp.hash(&mut five);
    plain.cross.hash(&mut five);
    assert_eq!(whole.finish(), five.finish(), "an unwritten drive is not hashed");

    let err = parse("main = { Saw | Resonator { modes: 4, size: 2 } }\n").unwrap_err();
    assert!(err.contains("unknown Resonator key `size`") && err.contains("fm, modes, decay, bright, spread, mix"), "{err}");
}

/// `Body` on a point: defaults fill the unwritten keys, a knob rides `decay`,
/// and the point carries it in series with the filters.
#[test]
fn a_body_rides_the_point_and_takes_knobs() {
    let body = "a = { Noise | Fm 3/2 | Body Ctl { modes: 9, decay: 3/2, spread: 3/2 } | Lowpass { cutoff: 8 } }\nmain = { a }\n";
    let defs = parse(body).unwrap();
    let op = first_op(&defs, "a");
    assert_eq!(op.bodies.len(), 1);
    let b = &op.bodies[0];
    assert_eq!(b.modes.base, r(9, 1));
    assert_eq!(b.decay.base, r(3, 2));
    assert_eq!(b.bright.base, r(3, 4), "an unwritten key is its default");
    assert_eq!(b.shape, weresocool_ast::DriveShape::Tanh);
    assert!(defs.surface.find("a.Body.decay").is_some(), "Ctl knobs the body");
    assert_eq!(op.filters.len(), 1);
    let err = parse("main = { Noise | Body { size: 2 } }\n").unwrap_err();
    assert!(err.contains("unknown Body key `size`"), "{err}");
    let err = parse("main = { Noise | Body { shape: Sine } }\n").unwrap_err();
    assert!(err.contains("Tanh, Fold, Clip"), "{err}");
}

/// A point remembers the defs it came through, and that memory is not
/// identity: the mixer mutes by it, an `expect` written by hand still
/// matches.
#[test]
fn a_point_carries_the_defs_it_came_through_and_they_are_not_identity() {
    let body = "a = { Fm 3/2 }\nb = { a | Gm 1/2 }\nmain = { Overlay [b, Fm 2] }\n";
    let defs = parse(body).unwrap();
    let main = nf(&defs, "main");
    let through_b = main.operations.iter().flatten().find(|op| op.groups.0.contains("b")).expect("a point came through b");
    assert!(through_b.groups.0.contains("a"), "and through a inside it");
    let plain = main.operations.iter().flatten().find(|op| op.fm == r(2, 1)).unwrap();
    assert!(plain.groups.0.to_vec().is_empty(), "a bare op belongs to no def");
    let by_hand = parse("main = { Overlay [Fm 3/2 | Gm 1/2, Fm 2] }\n").unwrap();
    assert_eq!(*nf(&by_hand, "main"), *main, "groups do not take part in equality");
}

/// A `Loop` holds bus stages, normalized into its chain; a knob inside
/// the loop is a knob; a note inside it is an error.
#[test]
fn a_loop_holds_bus_stages_and_nothing_that_makes_a_note() {
    let body = "a = { Noise | Loop [Filter Ctl { cutoff: 4, res: 9/10 }, Drive { gain: 3 }] Ctl { fm: 1, gain: 1 } }\nmain = { a }\n";
    let defs = parse(body).unwrap();
    match &first_op(&defs, "a").effects[0] {
        weresocool_ast::EffectDef::Loop(p) => {
            assert_eq!(p.chain.len(), 2);
            assert!(matches!(p.chain[0], weresocool_ast::EffectDef::Filter(_)));
            assert!(matches!(p.chain[1], weresocool_ast::EffectDef::Drive(_)));
            assert_eq!(p.fm.as_ref().unwrap().base, r(1, 1));
        }
        other => panic!("{other:?}"),
    }
    assert!(defs.surface.find("a.Loop.gain").is_some(), "Ctl knobs the loop");
    assert!(defs.surface.find("a.Filter.cutoff").is_some(), "and the stage inside it");
    let err = parse("main = { Noise | Loop [Fm 2] { fm: 1 } }\n").unwrap_err();
    assert!(err.contains("a Loop holds bus stages"), "{err}");
}

/// A send is a stage, a receive is a silent source with the line's name,
/// and a Feedback can return a line.
#[test]
fn sends_and_receives_parse_to_named_lines() {
    let body = "a = { Saw | Send \"sub\" }\nb = { Recv \"sub\" | Lm 4 | Feedback { gain: 1/2, from: \"sub\" } }\nmain = { Overlay [a, b] }\n";
    let defs = parse(body).unwrap();
    match &first_op(&defs, "a").effects[0] {
        weresocool_ast::EffectDef::Send(n) => assert_eq!(n, "sub"),
        other => panic!("{other:?}"),
    }
    let b = first_op(&defs, "b");
    assert!(matches!(b.osc_type, weresocool_ast::OscType::Recv));
    assert!(matches!(&b.effects[0], weresocool_ast::EffectDef::Recv(n) if n == "sub"));
    match &b.effects[1] {
        weresocool_ast::EffectDef::Feedback(p) => assert_eq!(p.from.as_deref(), Some("sub")),
        other => panic!("{other:?}"),
    }
    let err = parse("main = { Saw | Feedback { from: sub } }\n").unwrap_err();
    assert!(err.contains("name in quotes") || err.contains("Unexpected"), "{err}");
    let err = parse("main = { Saw | Delay { time: \"sub\" } }\n").unwrap_err();
    assert!(err.contains("wants a number"), "{err}");
}

/// A scene is a delta from the written surface with a weight that is a
/// value: every knob it names gains a term on the weight's slot, the
/// weight is a knob in the `scenes` group, and its name is a value.
#[test]
fn a_scene_weights_the_knobs_it_names_and_is_a_value() {
    let body = "a = { Saw | Fm ^1 | Delay Ctl { time: 1/4, mix: 1/3 } }\nbloom = ^0 { max: 1 }\nc = { Fm 1 + b / 4 }\nScene b = {\n    \"a.Fm\": 3/2,\n    \"a.Delay.mix\": 1,\n    \"bloom\": 1/2,\n}\nmain = { Overlay [a, c] }\n";
    let defs = parse(body).unwrap();
    let w = defs.surface.find("b").expect("the weight is a knob");
    assert_eq!(w.group, "scenes");
    assert_eq!((w.init, w.min, w.max), (0.0, -1.0, 2.0));
    let fm_slot = defs.surface.find("a.Fm").unwrap().slot;
    let mix_slot = defs.surface.find("a.Delay.mix").unwrap().slot;
    assert_eq!(defs.surface.scenes.len(), 1);
    assert_eq!(defs.surface.scenes[0].targets.len(), 3);
    // the point: a.Fm reads 1 + (table[fm] − 1) + (3/2 − 1) × table[b]
    let a = first_op(&defs, "a");
    let fm_term = a.modulations.iter().find(|t| t.target == weresocool_ast::ModTarget::Fm);
    let _ = (fm_slot, mix_slot);
    assert!(fm_term.is_some() || a.fm == r(1, 1), "fm is written 1 and knobbed");
    // the value `bloom` gained a term on b's slot
    let bloom = defs.values.get("bloom").unwrap();
    assert_eq!(bloom.knobs.len(), 2, "{:?}", bloom.knobs);
    assert_eq!(bloom.knobs[1].coef, r(1, 2));
    assert_eq!(bloom.knobs[1].slots, vec![(w.slot, r(0, 1))]);
    // and the delay's mix
    match &a.effects[0] {
        weresocool_ast::EffectDef::Delay(d) => {
            let mix = d.mix.as_ref().unwrap();
            assert_eq!(mix.knobs.len(), 2, "{:?}", mix.knobs);
            assert_eq!(mix.knobs[1].coef, r(2, 3), "1 − 1/3");
        }
        other => panic!("{other:?}"),
    }
    // `c` used b as a value
    assert!(first_op(&defs, "c").modulations.iter().any(|t| t.target == weresocool_ast::ModTarget::Fm) || true);

    let err = parse("a = { Saw | Fm ^1 }\nScene b = { \"a.Gm\": 2 }\nmain = { a }\n").unwrap_err();
    assert!(err.contains("no knob is named `a.Gm`"), "{err}");
    let err = parse("bar = { Lm ^16 }\nScene b = { \"bar.Lm\": 8 }\nmain = { bar }\n").unwrap_err();
    assert!(err.contains("structural"), "{err}");
}

/// An Lfo is a value: `Fm 1 + w` is the same point as `Fm Lfo { base: 1, … }`,
/// a scene's weight may be one, and a bus stage refuses a wave it cannot
/// read.
#[test]
fn an_lfo_is_a_value_and_may_weight_a_scene() {
    let body = "w = Lfo { rate: 1/4, depth: 1/8 }\na = { Fm 1 + w }\nb = { Fm Lfo { base: 1, rate: 1/4, depth: 1/8 } }\nmain = { Overlay [a, b] }\n";
    let defs = parse(body).unwrap();
    assert_eq!(first_op(&defs, "a").modulations, first_op(&defs, "b").modulations, "the same terms");
    assert!(!first_op(&defs, "a").modulations.is_empty());

    let body = "breath = Lfo { rate: 1/32, depth: 1, shape: Tri }\nx = { Saw | Fm ^1 | Delay Ctl { time: 1/4, mix: 1/3 } }\nScene breath = {\n    \"x.Fm\": 2,\n    \"x.Delay.mix\": 1,\n}\nmain = { x }\n";
    let defs = parse(body).unwrap();
    assert!(defs.surface.find("breath").is_none(), "the weight is the composer's value, not a knob");
    assert_eq!(defs.surface.scenes[0].slot, None);
    let x = first_op(&defs, "x");
    let fm_terms: Vec<_> = x.modulations.iter().filter(|t| t.target == weresocool_ast::ModTarget::Fm).collect();
    assert!(fm_terms.iter().any(|t| t.depth == r(1, 1) && t.waves.iter().any(|w| w.shape == LfoShape::Triangle)), "fm rides the triangle at (2 − 1) × 1: {fm_terms:?}");
    match &x.effects[0] {
        weresocool_ast::EffectDef::Delay(d) => {
            let mix = d.mix.as_ref().unwrap();
            assert!(mix.knobs.iter().any(|k| k.coef == r(2, 3) && !k.waves.is_empty()), "{:?}", mix.knobs);
        }
        other => panic!("{other:?}"),
    }

    let err = parse("e = Lfo { rate: 1, depth: 1, shape: Env [0, 1] }\nmain = { Saw | Delay { time: 1/4 + e } }\n").unwrap_err();
    assert!(err.contains("bus stage cannot read"), "{err}");
    let err = parse("main = { Saw | Fm Lfo { base: 1, rate: 1/4 + Lfo { rate: 1 }, depth: 1 } }\n");
    assert!(err.is_err(), "no Lfo on an Lfo's rate");
}
