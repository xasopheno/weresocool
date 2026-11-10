//! A cell written before a `Seq`, `Overlay` or `Accum` in a pipe steps with
//! that op's children: `x | Lm [2, 1] | Seq [a, b, c]` is
//! `x | Seq [Lm 2 | a, Lm 1 | b, Lm 2 | c]`.

use weresocool_ast::{Defs, NormalForm, Normalize};
use weresocool_parser::parser::*;

fn normalize(body: &str) -> NormalForm {
    let src = format!("{{ f: 200, l: 1.0, g: 1.0, p: 0.0 }}\n{body}");
    let mut defs: Defs = Default::default();
    socool::SoCoolParser::new().parse(&mut defs, &src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    let main = defs.ops.get("main").unwrap().clone();
    let mut nf = NormalForm::init();
    main.apply_to_normal_form(&mut nf, &mut defs).unwrap();
    nf
}

fn same(written: &str, meant: &str) {
    // Debug-build normalization frames are large and a nested piece goes
    // deep: run on a roomy stack, as the renderer's own threads do.
    let (written, meant) = (written.to_string(), meant.to_string());
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let a = normalize(&written);
            let b = normalize(&meant);
            assert_eq!(a.length_ratio, b.length_ratio, "length\n{written}\nvs\n{meant}");
            assert_eq!(a.operations, b.operations, "points\n{written}\nvs\n{meant}");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_cell_before_seq_steps_with_its_children() {
    same(
        "main = { Lm [2, 1] | Seq [Fm 1, Fm 3/2, Fm 2] }",
        "main = { Seq [Fm 1 | Lm 2, Fm 3/2 | Lm 1, Fm 2 | Lm 2] }",
    );
}

#[test]
fn a_cell_before_overlay_steps_with_its_children() {
    same(
        "main = { Fm [1, 3/2] | Overlay [AsIs, AsIs] }",
        "main = { Overlay [Fm 1, Fm 3/2] }",
    );
}

#[test]
fn a_cell_before_accum_steps_with_its_steps() {
    same(
        "main = { Lm [1, 2] | Accum [Fm 2, Fm 3] }",
        "main = { Seq [Lm 1 | Fm 2, Lm 2 | Fm 2 | Fm 3] }",
    );
}

#[test]
fn the_ops_after_the_cell_keep_their_order() {
    // `Fa` then `Fm` is not `Fm` then `Fa`: the op between the cell and the
    // Seq must ride inside with it, after it.
    same(
        "main = { Fa [1, 2] | Fm 2 | Seq [AsIs, AsIs] }",
        "main = { Seq [Fa 1 | Fm 2, Fa 2 | Fm 2] }",
    );
}

#[test]
fn a_named_cell_steps_too() {
    same(
        "alt = [2, 1]\nmain = { Lm alt | Seq [Fm 1, Fm 3/2, Fm 2] }",
        "main = { Seq [Fm 1 | Lm 2, Fm 3/2 | Lm 1, Fm 2 | Lm 2] }",
    );
}

#[test]
fn a_cell_in_a_def_steps_too() {
    same(
        "alt = { Lm [2, 1] }\nmain = { alt | Seq [Fm 1, Fm 3/2, Fm 2] }",
        "main = { Seq [Fm 1 | Lm 2, Fm 3/2 | Lm 1, Fm 2 | Lm 2] }",
    );
}

#[test]
fn a_cell_with_nothing_after_it_is_its_first_element() {
    same("main = { Lm [2, 1] | Fm 2 }", "main = { Lm 2 | Fm 2 }");
}

#[test]
fn repeat_still_owns_the_cell_before_it() {
    same("main = { Fm [1, 2] | Repeat 2 }", "main = { Seq [Fm 1, Fm 2] }");
    // and a Seq after the Repeat sees no cell: it is inside the Repeat.
    same(
        "main = { Fm [1, 2] | Repeat 2 | Seq [AsIs, Fm 3] }",
        "main = { Seq [Seq [Fm 1, Fm 2], Seq [Fm 1, Fm 2] | Fm 3] }",
    );
}

#[test]
fn a_cell_inside_a_child_still_reads_the_child() {
    same(
        "main = { Seq [Fm [1, 2], Fm [1, 2], Fm [1, 2]] }",
        "main = { Seq [Fm 1, Fm 2, Fm 1] }",
    );
}

#[test]
fn the_user_case() {
    // The pipe that started this: a cell of lengths against a melody.
    same(
        "main = {
            Overlay [ { 3/1, 0, 1/3, 0 }, { 1/1, 4, 1, 1 } ]
            | Lm 1/4
            | Lm [2, 1]
            | Seq [ Fm 1/5, Fm 3/8, Fm 5/4 | Overlay [Fm 1, Fm 3/4 | Pa 1], Fm 1/4, Fm 4/5, Fm 25/24 ]
        }",
        "main = {
            Overlay [ { 3/1, 0, 1/3, 0 }, { 1/1, 4, 1, 1 } ]
            | Lm 1/4
            | Seq [ Fm 1/5 | Lm 2, Fm 3/8 | Lm 1, Fm 5/4 | Overlay [Fm 1, Fm 3/4 | Pa 1] | Lm 2, Fm 1/4 | Lm 1, Fm 4/5 | Lm 2, Fm 25/24 | Lm 1 ]
        }",
    );
}

#[test]
fn a_repeat_after_the_seq_does_not_steal_the_cell() {
    // `Repeat` binds the whole pipe to its left; the cell inside that pipe
    // still belongs to the `Seq` that follows it, not to the repeat.
    same(
        "main = { Lm [2, 1] | Seq [Fm 1, Fm 3/2, Fm 2] | Repeat 2 }",
        "main = { Seq [Fm 1 | Lm 2, Fm 3/2 | Lm 1, Fm 2 | Lm 2] | Repeat 2 }",
    );
    // ircam.socool's thing1, as written.
    same(
        "main = {
            Fm 2
            | Overlay [ { 3/1, 0, 1/3, 0 }, { 1/1, 4, 1, 1 } ]
            | Lm 1/4
            | Lm [2, 1]
            | Seq [ Fm 1/5, Fm 3/8, Fm 5/4 | Overlay [Fm 1, Fm 3/4 | Pa 1], Fm 1/4, Fm 4/5, Fm 25/24 ]
            | Repeat 4
        }",
        "main = {
            Fm 2
            | Overlay [ { 3/1, 0, 1/3, 0 }, { 1/1, 4, 1, 1 } ]
            | Lm 1/4
            | Seq [ Fm 1/5 | Lm 2, Fm 3/8 | Lm 1, Fm 5/4 | Overlay [Fm 1, Fm 3/4 | Pa 1] | Lm 2, Fm 1/4 | Lm 1, Fm 4/5 | Lm 2, Fm 25/24 | Lm 1 ]
            | Repeat 4
        }",
    );
}
