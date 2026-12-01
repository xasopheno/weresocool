//! Knobs, end to end through the parser: `^` finds its number, options
//! land, block-level `Ctl` knobs everything, and "Save to source"
//! round-trips.

use crate::parser::{language_to_vec_string, parse_file};
use num_rational::Rational64;
use weresocool_ast::control::write_back;
use weresocool_ast::{KnobTerm, LfoShape, NormalForm, PointOp, Term};
use weresocool_shared::{CtlKey, CtlStyle, Surface};

const HEADER: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

/// How long recordings are is one answer for the whole process. A test that
/// gives its own answer holds this until it ends, so another test's answer
/// does not arrive in the middle of it.
static RECORDINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn recordings_last(seconds: weresocool_ast::effects::SecondsOf) -> std::sync::MutexGuard<'static, ()> {
    let held = RECORDINGS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    weresocool_ast::effects::set_sample_seconds(seconds);
    held
}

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


/// `Resonator` parses with its keys; `Delay` and `Comb` take a
/// `drive`, and without one hash exactly as they did before it existed.
#[test]
fn resonator_and_drives_parse_and_old_delays_hash_as_before() {
    use std::hash::{Hash, Hasher};
    let body = "a = { Saw | Resonator { fm: 2, modes: 9, decay: 3/2, bright: 4/5, spread: 3/2 } | Comb { feedback: 11/10, drive: 1 } | Delay { feedback: 11/10, drive: 2 } }\nmain = { a }\n";
    let defs = parse(body).unwrap();
    let fx = &first_op(&defs, "a").effects;
    match &fx[0] {
        weresocool_ast::EffectDef::Resonator(p) => assert_eq!(p.modes.as_ref().unwrap().base, r(9, 1)),
        other => panic!("{other:?}"),
    }
    match &fx[1] {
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

/// `Plugin(terra)` names the unit bare or in quotes, with or without keys;
/// `Key` pins the notes of the `Plugin` before it.
#[test]
fn a_plugin_is_named_in_brackets_and_a_key_pins_it() {
    let defs = parse("terra = { Plugin(terra) { state: \"kit\" } }\nkick = { Fm 1 | terra | Key 36 }\nbare = { Fm 1 | terra }\nlim = { Fm 1 | Plugin(\"Pro-L 2\") }\nmain = { Overlay [kick, bare, lim] }\n").unwrap();
    let plugin_of = |name: &str| match first_op(&defs, name).effects.last() {
        Some(weresocool_ast::EffectDef::Plugin(p)) => p.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let kick = plugin_of("kick");
    assert_eq!((kick.name.as_str(), kick.state.as_deref(), kick.key.map(|k| k.base)), ("terra", Some("kit"), Some(r(36, 1))));
    assert_eq!(plugin_of("bare").key, None, "without `Key` the notes keep their pitch");
    assert_eq!(plugin_of("lim").name, "Pro-L 2");
}

/// A `Sample` makes its note as long as its recording, in the piece's own
/// `l`; a part of it is that part's length; `Lm` then scales it.
#[test]
fn a_sample_is_a_note_as_long_as_its_recording() {
    let _held = recordings_last(|_| Ok(3.0));
    let defs = parse_src("{ f: 220, l: 1/2, g: 1, p: 0 }
whole = { Sample(\"take.wav\") }
part = { Sample(\"take.wav\") { from: 1, to: 2.5 } | Lm 2 }
main = { Overlay [whole, part] }
").unwrap();
    assert_eq!(first_op(&defs, "whole").l, r(6, 1), "three seconds of half-second units");
    assert_eq!(first_op(&defs, "part").l, r(6, 1), "a second and a half, twice as long");
    match first_op(&defs, "part").effects.last() {
        Some(weresocool_ast::EffectDef::Sample(p)) => assert_eq!((p.file.as_str(), p.from, p.to), ("take.wav", Some(r(1, 1)), Some(r(5, 2)))),
        other => panic!("not a sample: {other:?}"),
    }
    assert!(parse("a = { Sample(\"take.wav\") { speed: 2 } }\nmain = { a }\n").is_err(), "an unknown key is refused");
    let struck = parse("a = { Lm 1/4 | Sample(\"kick.wav\") { hit: 1 } }\nmain = { a }\n").unwrap();
    assert_eq!(first_op(&struck, "a").l, r(1, 4), "a hit keeps the note's own length");
}

/// The pattern in the brackets is a passage, and its notes are the grains:
/// a line for each of its voices and a step for each of its notes. The
/// note the stage is on gives the cloud its pitch and how long it lasts.
#[test]
fn a_grain_pattern_is_its_notes_as_steps() {
    let defs = parse("a = { Lm 4 | Saw | Grain [Overlay [Seq [Fm 1, Fm 3/2 | Lm 2, Fm 0], Fm 2 | Pa 1/2 | Gm 1/3]] { density: 12 } }\nmain = { a }\n").unwrap();
    let note = first_op(&defs, "a");
    assert_eq!((note.l, note.fm), (r(4, 1), r(1, 1)));
    let Some(weresocool_ast::EffectDef::Grain(p)) = note.effects.last() else { panic!("not a grain: {:?}", note.effects) };
    assert_eq!(p.file, None, "plain notes are grains of what passes through");
    assert_eq!(p.rounds.len(), 1, "a pattern that draws nothing is written out once");
    let steps: Vec<Vec<_>> = p.rounds[0].iter().map(|line| line.iter().map(|s| (s.l, s.fm, s.g, s.pan)).collect()).collect();
    assert_eq!(steps, vec![
        vec![(r(1, 1), r(1, 1), r(1, 1), r(0, 1)), (r(2, 1), r(3, 2), r(1, 1), r(0, 1)), (r(1, 1), r(0, 1), r(1, 1), r(0, 1))],
        vec![(r(1, 1), r(2, 1), r(1, 3), r(1, 2)), (r(3, 1), r(0, 1), r(0, 1), r(0, 1))],
    ], "the shorter voice rests to the end, as in any Overlay, so the pattern comes round as one");
    let behind = parse("a = { Saw | Grain [Seq [Fm 1, Fm 2 | Lag 1/4 | Reverse]] { density: 8 } }\nmain = { a }\n").unwrap();
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&behind, "a").effects.last() else { panic!("not a grain") };
    assert_eq!(p.rounds[0][0].iter().map(|s| (s.fm, s.ago, s.back)).collect::<Vec<_>>(), vec![(r(1, 1), r(0, 1), false), (r(2, 1), r(1, 4), true)], "`Lag` is how far back a grain of what passes is cut, and `Reverse` plays it backwards");
    let drawn = parse("a = { Saw | Grain [Fm Rr 1..2 | Pa Rr -1..1 | Lag Rr 1/5 | Lm Rr(1/2..3/2)] }\nmain = { a }\n").unwrap();
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&drawn, "a").effects.last() else { panic!("not a grain") };
    let tunings: std::collections::BTreeSet<_> = p.rounds.iter().map(|round| round[0][0].fm).collect();
    assert!(p.rounds.len() > 100 && tunings.len() > 50, "what a pattern draws at random it draws again each time round: {} rounds, {} tunings", p.rounds.len(), tunings.len());
    assert!(p.rounds.iter().all(|round| round[0][0].ago >= r(0, 1) && round[0][0].ago <= r(1, 5)));
    for refused in ["Saw | Grain [Fm 2] { mix: 1/2 }", "Saw | Grain [Fm 2] { scan: 1 }", "Saw | Grain { sync: 1 }", "Saw | Grain [Fm 2] { spray: 1 }", "Saw | Grain [Fm -1]", "Saw | Grain [Fa Lfo { base: 0, rate: 1, depth: 1/10 }]", "Saw | Grain [Fm 2 | Lowpass { cutoff: 4 }]", "Saw | Grain [Fm 2 | Reverb 1/2]", "Saw | Grain(\"take.wav\") { size: 2 }"] {
        assert!(parse(&format!("a = {{ {refused} }}\nmain = {{ a }}\n")).is_err(), "`{refused}` is refused");
    }
    let waved = parse("a = { Saw | Grain [Fm Lfo { base: 1, rate: 1, depth: 1/10 }] }\nmain = { a }\n").unwrap();
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&waved, "a").effects.last() else { panic!("not a grain") };
    assert_eq!(p.rounds[0][0][0].moves.len(), 1, "a wave on a grain's pitch is read as each grain starts");
}

/// A note of the pattern that is a slice of a recording is a grain cut
/// from the recording there: where it is cut is the slice, and how long
/// until the next is the slice's length. Nothing is taken from the left,
/// which gives the notes, and a recording to the left is a sound like any
/// other, cut into grains as it passes.
#[test]
fn a_grain_of_a_recording_is_a_slice_of_it() {
    let _held = recordings_last(|_| Ok(3.0));
    let piece = "{ f: 220, l: 1, g: 1, p: 0 }\nheld = { Sample(\"take.wav\") { from: 1, to: 2.5, formant: 1 } }\n";
    let defs = parse_src(&format!("{piece}a = {{ Fm 3/2 | Lm 4 | Grain [Seq [held | Slice 1/2..3/4, held | Slice 1..5/4 | Fm 2 | Pa 1/2 | Reverse]] {{ size: 2 }} }}\nmain = {{ a }}\n")).unwrap();
    let note = first_op(&defs, "a");
    assert_eq!((note.l, note.fm, note.effects.len()), (r(4, 1), r(3, 2), 1), "the note is as it was written, and plays nothing but the grains");
    let Some(weresocool_ast::EffectDef::Grain(p)) = note.effects.last() else { panic!("not a grain: {:?}", note.effects) };
    assert_eq!((p.file.as_deref(), p.from.as_ref().map(|f| f.base), p.to.as_ref().map(|t| t.base), p.formant.is_some()), (Some("take.wav"), Some(r(1, 1)), Some(r(5, 2)), true));
    assert_eq!(
        p.rounds[0][0].iter().map(|s| (s.l, s.at, s.fm, s.pan, s.back)).collect::<Vec<_>>(),
        vec![(r(1, 4), r(1, 2), r(1, 1), r(0, 1), false), (r(1, 4), r(1, 1), r(2, 1), r(1, 2), true)],
        "each a quarter long, cut half a second and a second into the stretch"
    );
    let anywhere = parse_src(&format!("{}\nx = Rr(0..1)\n{}a = {{ Fm 1 | Grain [held | Slice (x)..(x + 1/8)] }}\nmain = {{ a }}\n", piece.lines().next().unwrap(), piece.lines().nth(1).unwrap().to_string() + "\n")).unwrap();
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&anywhere, "a").effects.last() else { panic!("not a grain") };
    let places: std::collections::BTreeSet<_> = p.rounds.iter().map(|round| round[0][0].at).collect();
    assert!(places.len() > 50 && p.rounds.iter().all(|round| round[0][0].l == r(1, 8) && round[0][0].at <= r(1, 1)), "a value at both ends is an eighth from anywhere, drawn again each round: {} places", places.len());
    let passing = parse_src(&format!("{piece}a = {{ held | Grain [Seq [Fm 1, Fm 2]] }}\nmain = {{ a }}\n")).unwrap();
    let note = first_op(&passing, "a");
    assert!(matches!(note.effects.as_slice(), [weresocool_ast::EffectDef::Sample(_), weresocool_ast::EffectDef::Grain(g)] if g.file.is_none()), "a recording to the left plays, and its sound is cut into grains: {:?}", note.effects);
    assert_eq!(note.l, r(3, 2), "and its note is as long as the recording, as it is with no Grain");
    for refused in ["Fm 1 | Grain [Seq [held | Slice 1/4, Sample(\"other.wav\") | Slice 1/4]]", "Fm 1 | Grain [Seq [held | Slice 1/4, Fm 2]]", "Fm 1 | Grain [held | Slice 1/4] { mix: 1/2 }", "Fm 1 | Grain [held | Slice 1/4] { freeze: 1 }"] {
        assert!(parse_src(&format!("{piece}a = {{ {refused} }}\nmain = {{ a }}\n")).is_err(), "`{refused}` is refused");
    }
}

/// `Reverse` turns a passage round, and each note of it; `Fm` is pitch and
/// has no direction.
#[test]
fn reverse_turns_a_passage_and_each_note_of_it() {
    let turned = parse("a = { Seq [Fm 1, Fm 2 | Reverse, Fm 3] | Reverse }\nmain = { a }\n").unwrap();
    let notes: Vec<_> = nf(&turned, "a").operations[0].iter().map(|p| (p.fm, p.backwards)).collect();
    assert_eq!(notes, vec![(r(3, 1), true), (r(2, 1), false), (r(1, 1), true)], "the passage the other way round, and each note of it");
}

/// Every number of a recording and of a grain's pattern is read once, when
/// the piece is, so a knob on one rewrites the source: `from` and `to` reach
/// across the recording, and what is on or off is a switch.
#[test]
fn a_recording_s_keys_and_a_pattern_s_numbers_take_knobs() {
    let _held = recordings_last(|_| Ok(3.0));
    let defs = parse("held = { Sample(\"take.wav\") Ctl { from: 1, to: 2.5, formant: 1 } }\na = { Fm 1 | Grain [held | Slice 1/4 | Fm ^3/2] }\nmain = { a }\n").unwrap();
    let found = |id: &str| defs.surface.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no `{id}` among {:?}", defs.surface.controls.iter().map(|c| &c.id).collect::<Vec<_>>()));
    let (from, to, formant) = (found("held.Sample.from"), found("held.Sample.to"), found("held.Sample.formant"));
    assert_eq!((from.init, from.min, from.max, from.unit.as_str(), from.structural), (1.0, 0.0, 3.0, "s", true));
    assert_eq!((to.init, to.min, to.max, to.structural), (2.5, 0.0, 3.0, true));
    assert_eq!((formant.style, formant.min, formant.max, formant.structural), (weresocool_ast::control::CtlStyle::Toggle, 0.0, 1.0, true));
    let live: Vec<_> = defs.surface.controls.iter().filter(|c| !c.structural).map(|c| c.id.as_str()).collect();
    assert_eq!(live.len(), 1, "a grain reads its pitch as it starts, so the knob on it is live and no other is: {live:?}");
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&defs, "a").effects.last() else { panic!("not a grain") };
    assert_eq!((p.from.as_ref().map(|f| f.base), p.rounds[0][0][0].fm, p.rounds[0][0][0].moves.len()), (Some(r(1, 1)), r(3, 2), 1));
}

/// Where a grain is cut moves with a knob and rewrites nothing, when the
/// slice is as long whatever the knob does.
#[test]
fn a_knob_on_where_a_grain_is_cut_is_live() {
    let _held = recordings_last(|_| Ok(4.0));
    let defs = parse("reach = ^1 { min: 0, max: 2, name: \"reach\" }\nheld = { Sample(\"take.wav\") }\na = { Fm 1 | Grain [held | Slice (reach)..(reach + 1) | Pa (reach / 4)] }\nb = { held | Slice (reach)..(reach + 1) }\nmain = { a }\n").unwrap();
    let Some(weresocool_ast::EffectDef::Grain(p)) = first_op(&defs, "a").effects.last() else { panic!("not a grain") };
    let step = &p.rounds[0][0][0];
    assert_eq!((step.at, step.at_moves.len(), step.at_moves[0].depth, step.moves.len()), (r(1, 1), 1, r(1, 1), 1));
}

/// A note whose sound is a cloud of a recording, cut by a modulator, is
/// one pass in pieces too: each piece knows which share of the note it is.
#[test]
fn a_cloud_cut_by_a_modulator_is_one_pass_in_pieces() {
    let _held = recordings_last(|_| Ok(3.0));
    let defs = parse("held = { Sample(\"take.wav\") }\na = { Lm 3 | Grain [held | Slice 3] | ModBy [Fm 1, Fm 3/2, Fm 2] }\nmain = { a }\n").unwrap();
    let parts: Vec<_> = nf(&defs, "a").operations[0]
        .iter()
        .map(|op| match op.effects.last() {
            Some(weresocool_ast::EffectDef::Grain(p)) => p.part,
            _ => None,
        })
        .collect();
    assert_eq!(parts, vec![Some((r(0, 1), r(1, 3))), Some((r(1, 3), r(2, 3))), Some((r(2, 3), r(1, 1)))]);
}

/// In a pattern a slice with no end is a grain cut from there on for as
/// long as its note lasts: where is the slice's, how long is the note's.
#[test]
fn a_slice_with_no_end_is_a_grain_as_long_as_its_note() {
    let _held = recordings_last(|_| Ok(10.0));
    let defs = parse("held = { Sample(\"take.wav\") }\na = { Grain [held | Slice 2..] }\nb = { Grain [held | Slice 2..5] }\nmain = { a }\n").unwrap();
    let step = |name: &str| match first_op(&defs, name).effects.last() {
        Some(weresocool_ast::EffectDef::Grain(p)) => (p.rounds[0][0][0].at, p.rounds[0][0][0].on),
        _ => panic!("not a grain"),
    };
    assert_eq!((step("a"), step("b")), ((r(2, 1), true), (r(2, 1), false)));
}

/// A recording is a sound: a slice says where, and the note how
/// long and how fast. A piece cut from its note by a modulator goes on
/// from where the note had got to.
#[test]
fn a_recording_is_cut_in_time_by_a_modulator_and_in_place_by_a_slice() {
    let _held = recordings_last(|_| Ok(10.0));
    let defs = parse("held = { Sample(\"take.wav\") }\na = { held | Slice 2..3 | Lm 6 | ModBy [Fm 1, Fm 3/2, Fm 2] }\nmain = { a }\n").unwrap();
    let pieces: Vec<_> = nf(&defs, "a").operations[0]
        .iter()
        .map(|op| match op.effects.last() {
            Some(weresocool_ast::EffectDef::Sample(p)) => (op.l, p.tape(), p.part, p.gone),
            _ => panic!("not a sample"),
        })
        .collect();
    let place = Some((r(1, 5), r(3, 10)));
    assert_eq!(pieces, vec![(r(2, 1), true, place, r(0, 1)), (r(2, 1), true, place, r(2, 1)), (r(2, 1), true, place, r(4, 1))]);
}

/// Where a slice of a recording starts, written as a knob, is a time in
/// the recording: it reaches from the start to the end with no range
/// written, and says how long its slice is, so a host can draw it on the
/// recording. Handed to a function, it is still that.
#[test]
fn a_knob_on_where_a_slice_of_a_recording_starts_is_a_time_in_it() {
    let _held = recordings_last(|_| Ok(10.0));
    let piece = "{ f: 220, l: 1, g: 1, p: 0 }\nheld = { Sample(\"take.wav\") }\nnote(from, long) = { held | Slice (from)..(from + long) }\nd_at = ^6.25\nnear = ^2 { min: 1, max: 3 }\nd = { note(d_at, 1/3) }\nrest = { held | Slice (near).. }\nmain = { Seq [d, rest, d] }\n";
    let defs = parse_src(piece).unwrap();
    let knob = |init: f64| defs.surface.controls.iter().find(|c| c.init == init).unwrap();
    let (place, near) = (knob(6.25), knob(2.0));
    assert_eq!((place.recording.as_deref(), place.min, place.max, place.unit.as_str(), place.structural), (Some("take.wav"), 0.0, 10.0, "s", true));
    assert!((place.lasts.unwrap() - 1.0 / 3.0).abs() < 1e-9, "{:?}", place.lasts);
    assert_eq!(place.written(7.1234), "7.123");
    assert_eq!((near.recording.as_deref(), near.min, near.max, near.lasts), (Some("take.wav"), 1.0, 3.0, None), "a written range is kept, and a slice with no end lasts to the end");
    let scaled = parse_src(&piece.replace("l: 1,", "l: 1/2,")).unwrap();
    assert!(scaled.surface.controls.iter().all(|c| c.recording.is_none()), "with another length to the second the number is not seconds");
}

/// `ModBy` cuts a note at each of its steps; a recording on the note is cut
/// with it, each piece playing its own share, so the pieces are one pass.
#[test]
fn a_sample_cut_by_a_modulator_is_one_pass_in_pieces() {
    let _held = recordings_last(|_| Ok(3.0));
    let defs = parse("a = { Sample(\"take.wav\") { stretch: 1 } | ModBy [Fm 1, Fm 3/2, Fm 2] }\nmain = { a }\n").unwrap();
    let parts: Vec<_> = nf(&defs, "a").operations[0]
        .iter()
        .map(|op| match op.effects.last() {
            Some(weresocool_ast::EffectDef::Sample(p)) => p.part,
            other => panic!("not a sample: {other:?}"),
        })
        .collect();
    assert_eq!(parts, vec![Some((r(0, 1), r(1, 3))), Some((r(1, 3), r(2, 3))), Some((r(2, 3), r(1, 1)))]);
}

/// A piece kept out of a cut recording (`$name`) plays its own share of
/// the recording, as the pieces of any cut do, and not all of it squeezed.
#[test]
fn a_kept_piece_of_a_sample_is_that_part_of_the_recording() {
    let _held = recordings_last(|_| Ok(4.0));
    let defs = parse("a = { Sample(\"take.wav\") { stretch: 1 } | ModBy [Lm 1, $held | Lm 1, Lm 2] }\nmain = { a }\n").unwrap();
    let kept: Vec<_> = nf(&defs, "a").operations[0]
        .iter()
        .map(|op| match op.effects.last() {
            Some(weresocool_ast::EffectDef::Sample(p)) => p.part,
            other => panic!("not a sample: {other:?}"),
        })
        .collect();
    assert_eq!(kept, vec![Some((r(1, 4), r(1, 2)))], "one piece: the second quarter of the recording");
}

/// `Slice 2..3` is the part of what is to its left between two points in
/// time, in lengths: a note that crosses either is cut there, and a
/// recording on it plays its part. `Slice [ … ]` is what is to the left
/// once through each slice, in the order written, each with what is done
/// to it. An end may be a value, in round brackets.
#[test]
fn slice_is_a_part_of_a_passage() {
    let tune = "Seq [Fm 1, Fm 3/2, Fm 5/4, Fm 2]";
    let notes = |piece: &str| -> Vec<(Rational64, Rational64)> {
        let defs = parse(&format!("x = Rr(0..3)\na = {{ {piece} }}\nmain = {{ a }}\n")).unwrap_or_else(|e| panic!("{piece}: {e:?}"));
        nf(&defs, "a").operations[0].iter().map(|p| (p.fm, p.l)).collect()
    };
    assert_eq!(notes(&format!("{tune} | Slice 3/2")), vec![(r(1, 1), r(1, 1)), (r(3, 2), r(1, 2))], "the first one and a half: the note at the end is cut");
    assert_eq!(notes(&format!("{tune} | Slice 5/2..")), vec![(r(5, 4), r(1, 2)), (r(2, 1), r(1, 1))]);
    assert_eq!(notes(&format!("{tune} | Slice 1..3")), vec![(r(3, 2), r(1, 1)), (r(5, 4), r(1, 1))]);
    assert_eq!(notes(&format!("{tune} | Slice 2.. | Slice 1")), notes(&format!("{tune} | Slice 2..3")), "from two on, and of that the first one");
    assert_eq!(
        notes(&format!("{tune} | Slice [3..4, 0..1 | Fm 2 | Lm 3, 3..4]")),
        vec![(r(2, 1), r(1, 1)), (r(2, 1), r(3, 1)), (r(2, 1), r(1, 1))],
        "in the order written, each with what is done to it, and as often as it is written"
    );
    let anywhere: Vec<_> = (0..8).map(|_| notes(&format!("{tune} | Slice (x)..(x + 1) | Repeat 6"))).collect();
    assert!(anywhere.iter().all(|notes| notes.iter().map(|n| n.1).sum::<Rational64>() == r(6, 1)), "a value read at both ends is one number: each slice is exactly 1 long");
    assert!(anywhere.iter().any(|notes| notes.iter().map(|n| n.0).collect::<std::collections::BTreeSet<_>>().len() > 2), "and it is drawn again each time round: {anywhere:?}");
    for backwards in ["Slice 3..2", "Slice 0"] {
        assert!(parse(&format!("a = {{ {tune} | {backwards} }}\nmain = {{ a }}\n")).is_err(), "`{backwards}` is no part of anything and is refused");
    }
    assert_eq!(notes(&format!("{tune} | Slice 3..9")), vec![(r(2, 1), r(1, 1))], "past the end there is nothing, and a slice that reaches past it is what there is");
    for nothing in ["Slice 4..", "Slice 9..10", "Slice [9..10, 0..1]"] {
        let played = parse(&format!("a = {{ {tune} | {nothing} }}\nmain = {{ a }}\n"));
        assert!(format!("{played:?}").contains("takes nothing"), "`{nothing}` takes nothing, and a piece that plays it is told so: {played:?}");
    }
    let turned = parse(&format!("turn = {{ Slice [3..4, 0..1] }}\ninside = {{ Lm 4 | turn | Lm 1/4 }}\na = {{ {tune} | turn }}\nb = {{ Fm 3 | inside }}\nmain = {{ Seq [a, b] }}\n")).unwrap();
    assert_eq!(nf(&turned, "a").operations[0].iter().map(|p| p.fm).collect::<Vec<_>>(), vec![r(2, 1), r(1, 1)], "a def that is only a slice is used like any other");
    assert_eq!(nf(&turned, "b").operations[0].iter().map(|p| p.l).collect::<Vec<_>>(), vec![r(1, 4), r(1, 4)], "and the same slice four times smaller: stretched, sliced and put back");
    let _held = recordings_last(|_| Ok(4.0));
    let defs = parse_src("{ f: 220, l: 1, g: 1, p: 0 }\na = { Sample(\"take.wav\") | Slice [1..2, 3..4 | Fm 2] }\nmain = { a }\n").unwrap();
    let parts: Vec<_> = nf(&defs, "a").operations[0]
        .iter()
        .map(|p| match p.effects.last() {
            Some(weresocool_ast::EffectDef::Sample(sample)) => (p.fm, p.l, sample.part),
            other => panic!("not a sample: {other:?}"),
        })
        .collect();
    assert_eq!(parts, vec![(r(1, 1), r(1, 1), Some((r(1, 4), r(1, 2)))), (r(2, 1), r(1, 1), Some((r(3, 4), r(1, 1))))], "the second second of four, then the fourth an octave up");
}

/// `Video` is a rest as long as its film, for a piece to be fitted to.
#[test]
fn a_piece_is_fitted_to_a_film() {
    weresocool_ast::effects::set_film_seconds(|_| Ok(7.5));
    let defs = parse_src("{ f: 220, l: 1/2, g: 1, p: 0 }\nfilm = { Video(\"rain.mp4\") }\nmain = { Seq [Fm 1, Fm 2, Fm 3] | FitLength film }\n").unwrap();
    let film = first_op(&defs, "film");
    assert_eq!((film.l, film.g), (r(15, 1), r(0, 1)), "seven and a half seconds of half-second units, silent");
    let total: Rational64 = nf(&defs, "main").operations[0].iter().map(|op| op.l).sum();
    assert_eq!(total, r(15, 1));
}

/// `Plugin` wants its unit named, in quotes; `key` and `state` ride along.
#[test]
fn a_plugin_names_its_unit() {
    let defs = parse("a = { Fm 1 | Plugin { name: \"Neutone Terra\", state: \"kit\", key: 36 } }\nmain = { a }\n").unwrap();
    match &first_op(&defs, "a").effects[0] {
        weresocool_ast::EffectDef::Plugin(p) => {
            assert_eq!(p.name, "Neutone Terra");
            assert_eq!(p.state.as_deref(), Some("kit"));
            assert_eq!(p.key.as_ref().unwrap().base, r(36, 1));
        }
        other => panic!("not a plugin: {other:?}"),
    }
    let defs = parse("a = { Fm 1 | Plugin { name: \"Neutone Terra\", pad_3_lpf: ^1/2, pad_1_x: 1/4 } }\nmain = { a }\n").unwrap();
    match &first_op(&defs, "a").effects[0] {
        weresocool_ast::EffectDef::Plugin(p) => {
            assert_eq!(p.params.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["pad_3_lpf", "pad_1_x"], "the unit's own keys, in order");
            assert_eq!(p.params[1].1.base, r(1, 4));
        }
        other => panic!("not a plugin: {other:?}"),
    }
    assert_eq!(defs.surface.controls[0].id, "a.Plugin.pad_3_lpf", "a knob on a unit's own parameter");
    let err = parse("main = { Fm 1 | Plugin { key: 36 } }\n").unwrap_err();
    assert!(err.contains("Plugin wants a `name`"), "{err}");
    let err = parse("main = { Fm 1 | Plugin { name: 3 } }\n").unwrap_err();
    assert!(err.contains("wants a name in quotes"), "{err}");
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

/// A word where a number goes is refused with a message that says so.
#[test]
fn a_word_in_a_number_slot_is_refused() {
    let err = parse("main = { Saw | Delay { time: \"sub\" } }\n").unwrap_err();
    assert!(err.contains("wants a number"), "{err}");
}


/// An Lfo is a value: `Fm 1 + w` is the same point as `Fm Lfo { base: 1, … }`,
/// and a bus stage refuses a wave it cannot read.
#[test]
fn an_lfo_is_a_value() {
    let body = "w = Lfo { rate: 1/4, depth: 1/8 }\na = { Fm 1 + w }\nb = { Fm Lfo { base: 1, rate: 1/4, depth: 1/8 } }\nmain = { Overlay [a, b] }\n";
    let defs = parse(body).unwrap();
    assert_eq!(first_op(&defs, "a").modulations, first_op(&defs, "b").modulations, "the same terms");
    assert!(!first_op(&defs, "a").modulations.is_empty());

    // Any shape rides a bus key now, on either clock.
    parse("e = Lfo { rate: 1, depth: 1, shape: Env [0, 1], clock: Note }\nmain = { Saw | Delay { time: 1/4 + e } }\n").unwrap();
    let err = parse("main = { Saw | Fm Lfo { base: 1, rate: 1/4 + Lfo { rate: 1 }, depth: 1 } }\n");
    assert!(err.is_err(), "no Lfo on an Lfo's rate");
}


#[test]
fn the_mic_is_three_values_on_reserved_slots() {
    use weresocool_shared::{MIC_F, MIC_G, MIC_ON};
    let body = "horn = { Saw | Fm Mic.f | Gm Mic.g }\ngate = { Saw | Gm Mic.on }\nmain = { Overlay [horn, gate] }\n";
    let defs = parse(body).unwrap();
    assert!(defs.surface.controls.is_empty(), "the mic is not a knob on the surface");
    let slots = |name: &str| -> Vec<u32> {
        first_op(&defs, name).modulations.iter().flat_map(|t| t.waves.iter().filter_map(|w| match w.shape { LfoShape::Ctl { slot, .. } => Some(slot), _ => None })).collect()
    };
    assert!(slots("horn").contains(&MIC_F) && slots("horn").contains(&MIC_G), "{:?}", slots("horn"));
    assert!(slots("gate").contains(&MIC_ON), "{:?}", slots("gate"));
    // `Mic.f` and `Mic.g` are written 1, so a point on them is not a rest
    // and a print renders the piece at `f`.
    let horn = first_op(&defs, "horn");
    assert_eq!((horn.fm, horn.g), (r(1, 1), r(1, 1)));
    // `Mic.on` is written 0: a gated point is silent where it is written,
    // and the gate is its whole gain.
    assert_eq!(first_op(&defs, "gate").g, r(0, 1));
}

/// `Ctl` on a drum block puts a knob on every number written, each named
/// for its def, its drum and its key, in the drum's own ranges. A macro
/// key is read at each hit, so its knob is live and turning it does not
/// reload; any other key is read at parse, so its knob is structural.
#[test]
fn a_drum_block_takes_knobs_named_for_its_keys() {
    let body = "snare = { Snare 909 Ctl { attack: 1/2, wires: 3/5 } | Gm 1 }\nkick = { Kick { tune: ^1/2 } }\nmain = { Overlay [snare, kick] }\n";
    let defs = parse(body).unwrap();
    let s = &defs.surface;
    assert_eq!(s.controls.len(), 3, "{:?}", s.controls.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
    let attack = s.find("snare.Snare.attack").expect("named for def, drum and key");
    assert!(!attack.structural, "`attack` is a macro, so it is live");
    assert_eq!((attack.init, attack.min, attack.max), (0.5, 0.0, 1.0));
    assert_eq!(attack.text.as_deref(), Some("1/2"));
    assert_eq!(attack.group, "snare");
    let wires = s.find("snare.Snare.wires").unwrap();
    assert_eq!(wires.init, 0.6);
    let tune = s.find("kick.Kick.tune").unwrap();
    assert!(tune.structural, "`tune` is not a macro, so it is read at parse");
    assert_eq!((tune.min, tune.max), (0.25, 4.0));
    // The drum reads the written numbers.
    match &first_op(&defs, "snare").osc_type {
        weresocool_ast::OscType::Snare { params: Some(p) } => {
            assert_eq!(p.attack, Some(r(1, 2)));
            assert_eq!(p.wires, Some(r(3, 5)));
        }
        other => panic!("{other:?}"),
    }
}

/// Turning a drum's knob writes the number back where it was written, so
/// the tweak is the new starting point.
#[test]
fn a_drum_knob_writes_its_number_back() {
    let src = format!("{HEADER}snare = {{ Snare 909 Ctl {{ attack: 1/2, wires: 3/5 }} | Gm 1 }}\nmain = {{ snare }}\n");
    let defs = parse_src(&src).unwrap();
    let s = &defs.surface;
    let mut values: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    values[s.find("snare.Snare.attack").unwrap().slot as usize] = 0.75;
    let out = write_back(&src, s, &values).unwrap();
    assert!(out.contains("Snare 909 Ctl { attack: 3/4, wires: 3/5 }"), "{out}");
    let again = parse_src(&out).unwrap();
    assert_eq!(again.surface.find("snare.Snare.attack").unwrap().init, 0.75);
}

/// An import brings a whole file's knobs, and a piece's surface is what
/// the piece uses: an unused import shows nothing, a used one shows the
/// defs it reaches and not the library's own audition `main`.
#[test]
fn an_import_puts_only_what_the_piece_uses_on_the_surface() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let groups = |src: &str| -> Vec<String> {
        let defs = parse_file(language_to_vec_string(src), None, Some(root.clone()), None).map(|p| p.defs).unwrap();
        defs.surface.groups.iter().map(|g| g.name.clone()).collect()
    };
    let head = "import lib/drums/kit.socool\n\n{ f: 110, l: 1/2, g: 1, p: 0 }\n\n";
    assert_eq!(
        groups(&format!("{head}main = {{ Saw | Gm ^1/2 {{ name: \"mine\" }} }}\n")),
        vec!["main".to_string()],
        "an import the piece never uses brings nothing"
    );
    let used = groups(&format!("{head}beat = {{ kit.snare([1, 0]) }}\nmain = {{ beat | Gm ^1/2 {{ name: \"mine\" }} }}\n"));
    assert!(used.contains(&"kit.snare".to_string()), "what it uses is there: {used:?}");
    assert!(!used.contains(&"kit.main".to_string()), "the library's own main is not: {used:?}");
    assert!(!used.contains(&"kit.ride".to_string()), "nor a def it does not touch: {used:?}");
}

/// A def an import reaches only from inside its own file still counts:
/// `drill.boom` is written here, `drill.kick` only in drill, and the kick's
/// knobs are the piece's. So are the value defs the kick reads.
#[test]
fn an_imports_own_references_reach_through_it() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let src = "import lib/styles/drill.socool\n\n{ f: 55, l: 1/2, g: 1, p: 0 }\n\nmain = { Seq [drill.boom, drill.back] }\n";
    let defs = parse_file(language_to_vec_string(src), None, Some(root), None).map(|p| p.defs).unwrap();
    let groups: Vec<String> = defs.surface.groups.iter().map(|g| g.name.clone()).collect();
    for g in ["drill.kick", "drill.snare", "drill.hat", "drill.drift", "drill.sway"] {
        assert!(groups.contains(&g.to_string()), "{g} reached through drill.boom: {groups:?}");
    }
    for g in ["drill.bell", "drill.throw", "drill.main"] {
        assert!(!groups.contains(&g.to_string()), "{g} is not reached: {groups:?}");
    }
    assert!(defs.refs.get("drill.boom").is_some_and(|r| r.iter().any(|x| x == "drill.kick")), "{:?}", defs.refs.get("drill.boom"));
}

/// A point slot that moves folds like a drum's macro: one `Gm` row for
/// the centre, its amount and the draw's ends under it as depths.
#[test]
fn a_point_slot_on_a_draw_folds_like_a_macro() {
    let defs = parse("ping = { Strike { hard: 1 } | Gm ^3/2 + ^1/4 * Rr(^-1..^1) | Lm 1/2 }\nmain = { ping }\n").unwrap();
    let gms: Vec<_> = defs.surface.controls.iter().filter(|c| c.group == "ping" && c.path.op == "Gm").collect();
    assert_eq!(gms.len(), 4, "{gms:?}");
    let centre: Vec<_> = gms.iter().filter(|c| c.path.lfo_key.is_none()).collect();
    assert_eq!(centre.len(), 1, "one row: {gms:?}");
    assert_eq!((centre[0].init, centre[0].moves.as_deref()), (1.5, Some("draw")));
    let mut amounts: Vec<(String, f64, f64, f64)> = gms
        .iter()
        .filter(|c| c.path.lfo_key == Some(weresocool_shared::CtlKey::Depth))
        .map(|c| (c.moves.clone().unwrap(), c.init, c.min, c.max))
        .collect();
    amounts.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(amounts, vec![("draw".to_string(), 0.25, -1.0, 1.0), ("draw from".to_string(), -1.0, -1.0, 1.0), ("draw to".to_string(), 1.0, -1.0, 1.0)]);
    // A plain knob on a slot is just a knob.
    let plain = parse("pad = { Saw | Gm ^1/2 }\nmain = { pad }\n").unwrap();
    assert!(plain.surface.controls.iter().all(|c| c.moves.is_none()));
}

/// A def may hold any number of draws: the third one's key wraps rather
/// than overflowing.
#[test]
fn a_def_with_many_draws_keys_them_all() {
    let defs = parse("snare = { Snare crush Ctl { tone: ^1/2 + ^1/10 * Rr(-1..1), length: ^1/2 + ^1/10 * Rr(-1..1), wires: ^1/2 + ^1/10 * Rr(-1..1), attack: ^1/2 + ^1/10 * Rr(-1..1) } }\nmain = { snare }\n").unwrap();
    assert_eq!(defs.surface.controls.iter().filter(|c| c.group == "snare").count(), 8, "four centres and four amounts, none lost to an overflowing key");
}

/// A shape on its own is the wave: one cycle per `l`, its own numbers as
/// the value, and the clock the shape is for. It is exactly the `Lfo`
/// block it stands for, and prints back as itself.
#[test]
fn a_shape_on_its_own_is_the_wave() {
    use weresocool_ast::{LfoClock, LfoShape};
    let defs = parse("pad = { Saw | Gm Env [0, 1, 0] | Fm Table [1, 3/2] }\nmain = { pad }\n").unwrap();
    let op = first_op(&defs, "pad");
    let waves: Vec<_> = op.modulations.iter().flat_map(|t| t.waves.iter()).collect();
    assert_eq!(waves.len(), 2, "{waves:?}");
    // `Env` is a one shot, so it reads the note's clock; `Table` repeats
    // on the piece's, which is the language's default.
    let env = waves.iter().find(|w| matches!(w.shape, LfoShape::Env(_))).expect("the Env");
    assert_eq!(env.clock, LfoClock::Note);
    assert_eq!((env.rate, env.phase), (r(1, 1), r(0, 1)));
    let table = waves.iter().find(|w| matches!(w.shape, LfoShape::Table(_))).expect("the Table");
    assert_eq!(table.clock, LfoClock::Piece);
    // Written long, it is the same point.
    let long = parse("pad = { Saw | Gm Lfo { rate: 1, depth: 1, shape: Env [0, 1, 0], clock: Note } | Fm Lfo { rate: 1, depth: 1, shape: Table [1, 3/2] } }\nmain = { pad }\n").unwrap();
    assert_eq!(first_op(&long, "pad"), op);
}

/// A pulse width is a slot like any other, so it takes a wave and a
/// pulse can sweep.
#[test]
fn a_pulse_width_takes_a_wave() {
    use weresocool_ast::{LfoShape, ModTarget, OscType};
    let defs = parse("p = { Square Lfo { base: 1/4, rate: 1/3, depth: 4/5, shape: Tri } }\nmain = { p }\n").unwrap();
    let op = first_op(&defs, "p");
    assert!(matches!(op.osc_type, OscType::Square { width: Some(w) } if w == r(1, 4)), "{:?}", op.osc_type);
    let w: Vec<_> = op.modulations.iter().filter(|t| t.target == ModTarget::Width).collect();
    assert_eq!(w.len(), 1, "the wave rides the width slot: {:?}", op.modulations);
    assert!(matches!(w[0].waves[0].shape, LfoShape::Triangle));
    // A written number alone is still a written number.
    let plain = parse("p = { Square 1/2 }\nmain = { p }\n").unwrap();
    let op = first_op(&plain, "p");
    assert!(matches!(op.osc_type, OscType::Square { width: Some(w) } if w == r(1, 2)));
    assert!(op.modulations.iter().all(|t| t.target != ModTarget::Width));
}

/// A knob travels in the measure the ear uses for its quantity: ratios for
/// a cutoff, a pitch, a gain; differences for a pan, a mix, a drum macro.
#[test]
fn each_slot_travels_in_its_own_measure() {
    use weresocool_shared::CtlScale;
    let s = surface(
        "main = { Sine | Fm ^1 | Gm ^1/2 | Pa ^0 | Lowpass { cutoff: ^8, q: ^1 } | Delay { time: ^1/4, mix: ^1/3 } | Kick 808 { length: ^1/2, tune: ^1 } }\n",
    );
    let scale = |id: &str| s.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} in {:?}", s.controls.iter().map(|c| &c.id).collect::<Vec<_>>())).scale;
    assert_eq!(scale("main.Fm"), Some(CtlScale::Log));
    assert_eq!(scale("main.Gm"), Some(CtlScale::Log));
    assert_eq!(scale("main.Pa"), Some(CtlScale::Linear));
    assert_eq!(scale("main.Lowpass.cutoff"), Some(CtlScale::Log));
    assert_eq!(scale("main.Lowpass.q"), Some(CtlScale::Log));
    assert_eq!(scale("main.Delay.time"), Some(CtlScale::Log));
    assert_eq!(scale("main.Delay.mix"), Some(CtlScale::Linear));
    assert_eq!(scale("main.Kick.length"), Some(CtlScale::Linear));
    assert_eq!(scale("main.Kick.tune"), Some(CtlScale::Log));
}

/// A named value knows nothing of its quantity, so the composer says.
#[test]
fn a_knob_can_declare_its_scale() {
    use weresocool_shared::CtlScale;
    let s = surface("speed = ^2 { max: 8, scale: Log }\ndepth = ^1/2 { scale: Linear }\nmain = { Sine | Fm speed | Gm depth }\n");
    let by = |id: &str| s.controls.iter().find(|c| c.id == id).unwrap().scale;
    assert_eq!(by("speed"), Some(CtlScale::Log));
    assert_eq!(by("depth"), Some(CtlScale::Linear));
    assert!(parse("x = ^1 { scale: Slider }\nmain = { Sine | Gm x }\n").is_err());
}

/// A drum macro written as a knob plus something that moves — a cell, a
/// draw — says so to the surface, and a knob on the amount is a `depth` on
/// the macro's path, either side of the centre.
#[test]
fn a_moving_macro_says_what_moves_it() {
    let s = surface(
        "strong = [1, 1/3, 2/3, 1/3]\nhat = { HiHat pop { length: ^1/2 + ^1/3 * strong, metal: 1/2 + Rr(-1..1) / 4, tone: ^1/2 + 1/5 * Rr(-1..1) } }\nmain = { hat }\n",
    );
    let by = |id: &str| s.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} in {:?}", s.controls.iter().map(|c| &c.id).collect::<Vec<_>>())).clone();
    let len = by("hat.HiHat.length");
    assert_eq!(len.moves.as_deref(), Some("strong"));
    assert!(!len.structural, "a macro is read at each hit");
    let amount = by("hat.HiHat.length.depth");
    assert_eq!(amount.moves.as_deref(), Some("strong"), "the amount knob says what it scales");
    assert_eq!(amount.path.lfo_key, Some(CtlKey::Depth));
    assert_eq!((amount.min, amount.max, amount.init), (-1.0, 1.0, 1.0 / 3.0));
    assert_eq!(by("hat.HiHat.tone").moves.as_deref(), Some("draw"));
    // A macro with no knob has no row.
    assert!(!s.controls.iter().any(|c| c.id.contains("metal")));
    // Knobs on a draw's ends: how far it goes each way, live, under the centre.
    let s2 = surface("hat = { HiHat pop { length: ^1/2 + ^1/3 * Rr(^-1..^1/2), tone: Rr(^1/4..^3/4) } }\nmain = { hat }\n");
    let by2 = |id: &str| s2.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} in {:?}", s2.controls.iter().map(|c| &c.id).collect::<Vec<_>>())).clone();
    assert_eq!(by2("hat.HiHat.length.depth").moves.as_deref(), Some("draw"));
    let (from, to) = (by2("hat.HiHat[1].length.depth"), by2("hat.HiHat[2].length.depth"));
    assert_eq!((from.moves.as_deref(), from.init, from.min), (Some("draw from"), -1.0, -1.0));
    assert_eq!((to.moves.as_deref(), to.init, to.max), (Some("draw to"), 0.5, 1.0));
    // With no centre, the ends are the macro's own knobs, each a row.
    let (a, b) = (by2("hat.HiHat.tone"), by2("hat.HiHat[1].tone"));
    assert!(a.path.lfo_key.is_none() && b.path.lfo_key.is_none());
    assert_eq!((a.moves.as_deref(), b.moves.as_deref()), (Some("draw"), Some("draw")));
    // `tune` is read once: a draw is fine, a wave is refused.
    assert!(parse("hat = { HiHat pop { tune: 1 + Rr(0..1) } }\nmain = { hat }\n").is_ok(), "tune takes a draw");
    assert!(parse("w = Lfo { rate: 1, depth: 1, shape: Walk }\nhat = { HiHat pop { tune: 1 + w } }\nmain = { hat }\n").is_err(), "tune refuses a wave");
    // A named wave's own knobs belong to it, named for it.
    let s3 = surface("drift = Lfo { rate: ^1/8, depth: ^1, shape: Walk }\nkick = { Kick pop { tone: ^1/2 + ^1/4 * drift } }\nmain = { kick }\n");
    let by3 = |id: &str| s3.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id} in {:?}", s3.controls.iter().map(|c| &c.id).collect::<Vec<_>>())).clone();
    assert_eq!((by3("drift.rate").group.as_str(), by3("drift.rate").label.as_str(), by3("drift.rate").path.lfo_key), ("drift", "drift rate", Some(CtlKey::Rate)));
    assert_eq!((by3("drift.depth").group.as_str(), by3("drift.depth").label.as_str(), by3("drift.depth").path.lfo_key), ("drift", "drift depth", Some(CtlKey::Depth)));
    assert_eq!(by3("kick.Kick.tone.depth").moves.as_deref(), Some("drift"));
}

#[test]
fn a_value_chosen_in_a_range_is_low_here_high() {
    let s = surface("thing = { Sine | Fm ^0..1..4 }\nmain = { thing }\n");
    let c = &s.controls[0];
    assert_eq!((c.min, c.init, c.max), (0.0, 1.0, 4.0));
    assert_eq!(c.step, Some(1.0), "written in whole numbers, it moves by whole numbers");
}

#[test]
fn a_range_of_two_rests_at_its_low_end_and_moves_smoothly_when_written_with_a_decimal() {
    let s = surface("thing = { Sine | Fm ^1/2..2 | Gm ^0.0..1.0 }\nmain = { thing }\n");
    let fm = &s.controls[0];
    assert_eq!((fm.min, fm.init, fm.max, fm.step), (0.5, 0.5, 2.0, None));
    let gm = &s.controls[1];
    assert_eq!((gm.min, gm.init, gm.max, gm.step), (0.0, 0.0, 1.0, None));
}

#[test]
fn a_range_can_be_named_and_without_a_caret_nothing_moves() {
    let named = surface("size = ^0.4..0.6..0.8\nthing = { Sine | Gm size }\nmain = { thing }\n");
    let c = &named.controls[0];
    assert_eq!((c.min, c.max), (0.4, 0.8));
    assert!((c.init - 0.6).abs() < 1e-6);
    assert_eq!(c.step, None);
    assert!(parse("thing = { Sine | Fm 0..1..4 }\nmain = { thing }\n").is_err(), "a range with no `^` is not a value in the score");
}

#[test]
fn a_chosen_value_outside_its_range_is_refused_and_a_draw_still_reads_its_ends() {
    let outside = parse("thing = { Sine | Fm ^0..5..4 }\nmain = { thing }\n").unwrap_err();
    assert!(outside.contains("outside its range"), "{outside}");
    let draw = surface("thing = { Sine | Fm 1 + 1/4 * Rr(^-1..^1) }\nmain = { thing }\n");
    assert_eq!(draw.controls.len(), 2, "the two ends of the draw, as before");
}

#[test]
fn a_chosen_value_saves_onto_the_number_in_the_middle() {
    let src = format!("{HEADER}thing = {{ Sine | Fm ^0..1..4 }}\nmain = {{ thing }}\n");
    let defs = parse_src(&src).unwrap();
    let mut turned: Vec<f64> = defs.surface.controls.iter().map(|c| c.init).collect();
    turned[0] = 3.0;
    let saved = write_back(&src, &defs.surface, &turned).unwrap();
    assert!(saved.contains("Fm ^0..3..4"), "{saved}");
}

/// A piece as the renderer reads it: the front end first, then the notes.
fn surface_as_the_renderer_reads(src: &str) -> Surface {
    let read = crate::front_end::run(src, crate::front_end::Options::for_audio()).expect("front end");
    parse_src(&read.audio_source).expect("parses").surface
}

#[test]
fn a_knob_saves_before_a_palette_and_after_one() {
    let before = format!("{HEADER}paint = {{ Color [#000000, #ffffff] }}\nthing = {{ Sine | Gm ^1/3 {{ max: 2 }} | paint | Choose }}\nmain = {{ thing }}\n");
    let s = surface_as_the_renderer_reads(&before);
    let mut turned: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    turned[0] = 1.0;
    let saved = write_back(&before, &s, &turned).unwrap();
    assert!(saved.contains("Gm ^1 { max: 2 } | paint | Choose"), "{saved}");

    let after = format!("{HEADER}paint = {{ Color [#000000, #ffffff] }}\nthing = {{ Sine | paint | Choose | Gm ^1/3 {{ max: 2 }} }}\nmain = {{ thing }}\n");
    let s = surface_as_the_renderer_reads(&after);
    let mut turned: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    turned[0] = 1.0;
    let saved = write_back(&after, &s, &turned).unwrap();
    assert!(saved.contains("| paint | Choose | Gm ^1 { max: 2 }"), "{saved}");
}

#[test]
fn a_knob_written_after_a_brush_and_a_warp_saves() {
    let src = format!("{HEADER}wet = {{ Warp {{ Prev | Decay 0.9 }} }}\nthing = {{ Sine | Color [#ffffff] | Brush {{ Sm 2 }} | wet | Gm ^1/3 {{ max: 2 }} }}\nmain = {{ thing }}\n");
    let s = surface_as_the_renderer_reads(&src);
    let mut turned: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    turned[0] = 1.0;
    let saved = write_back(&src, &s, &turned).unwrap();
    assert!(saved.contains("| wet | Gm ^1 { max: 2 }"), "{saved}");
}

#[test]
fn of_two_knobs_that_read_alike_after_a_brush_the_one_turned_is_written() {
    let src = format!("{HEADER}thing = {{ Sine | Color [#ffffff] | Brush {{ Sm 2 }} | Overlay [Gm ^1/3 {{ max: 2 }}, Gm ^1/3 {{ max: 2 }}] }}\nmain = {{ thing }}\n");
    let s = surface_as_the_renderer_reads(&src);
    let untouched: Vec<f64> = s.controls.iter().map(|c| c.init).collect();
    let mut first = untouched.clone();
    first[s.controls[0].slot as usize] = 1.0;
    let saved = write_back(&src, &s, &first).unwrap();
    assert!(saved.contains("Overlay [Gm ^1 { max: 2 }, Gm ^1/3 { max: 2 }]"), "{saved}");
    let mut second = untouched;
    second[s.controls[1].slot as usize] = 1.0;
    let saved = write_back(&src, &s, &second).unwrap();
    assert!(saved.contains("Overlay [Gm ^1/3 { max: 2 }, Gm ^1 { max: 2 }]"), "{saved}");
}
