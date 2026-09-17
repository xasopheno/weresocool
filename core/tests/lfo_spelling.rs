//! A modulated parameter is an ordinary block, and the old infix spelling means
//! exactly the same thing.
//!
//! `~` was the only infix operator in the language besides the pipe. Every
//! other value is either a number or a `Name { key: value }` block, so a
//! modulated parameter is one too:
//!
//!     size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 }
//!
//! `3/4 ~ Lfo { … }` still parses, because pieces exist in other repositories
//! that use it. These assert the two render bit-for-bit alike, which is the
//! only promise worth making about a syntax change.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

fn render(body: &str) -> (Vec<f64>, Vec<f64>) {
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}main = {{ {body} }}\n");
    let (nf, basis, mut defs) = match InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    let out = render_from_voices(renderables_to_render_voices(renderables));
    (out.l_buffer, out.r_buffer)
}

fn same(old: &str, new: &str) {
    let a = render(old);
    let b = render(new);
    assert_eq!(a.0.len(), b.0.len(), "same length\n old: {old}\n new: {new}");
    assert!(
        a.0 == b.0 && a.1 == b.1,
        "the two spellings must render identically\n old: {old}\n new: {new}"
    );
}

#[test]
fn a_bus_parameter_means_the_same_either_way() {
    same(
        "Saw | Lm 2 | Reverb { size: 3/4 ~ Lfo { rate: 1/4, depth: 1/2 } }",
        "Saw | Lm 2 | Reverb { size: Lfo { base: 3/4, rate: 1/4, depth: 1/2 } }",
    );
}

#[test]
fn every_lfo_key_survives_the_move_inside_the_block() {
    same(
        "Saw | Lm 2 | Filter { cutoff: 8 ~ Lfo { rate: 1/3, depth: 4, shape: Tri, phase: 1/4 } }",
        "Saw | Lm 2 | Filter { cutoff: Lfo { base: 8, rate: 1/3, depth: 4, shape: Tri, phase: 1/4 } }",
    );
}

#[test]
fn a_placement_means_the_same_either_way() {
    same(
        "Noise | Lm 2 | Xa 0 ~ Lfo { rate: 1/2, depth: 2 } | Za 1 | Binaural",
        "Noise | Lm 2 | Xa Lfo { rate: 1/2, depth: 2 } | Za 1 | Binaural",
    );
}

/// A zero base needs no `base` key, which is why the formatter leaves it out.
#[test]
fn an_omitted_base_is_zero() {
    same(
        "Noise | Lm 2 | Xa Lfo { base: 0, rate: 1/2, depth: 2 } | Za 1 | Binaural",
        "Noise | Lm 2 | Xa Lfo { rate: 1/2, depth: 2 } | Za 1 | Binaural",
    );
}

/// Writing the base twice is a mistake, not a sum. The parser says so rather
/// than silently picking one.
#[test]
fn the_base_cannot_be_written_twice() {
    let src = format!(
        "{HEAD}main = {{ Saw | Reverb {{ size: 1/2 ~ Lfo {{ base: 3/4, rate: 1, depth: 1/8 }} }} }}\n"
    );
    let err = InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .err()
        .expect("writing the base twice is an error");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("write the base once"),
        "and the message says which to pick: {msg}"
    );
}

/// `Mod { on: Fm, … }` parses to `Fm Lfo { base: 1, … }` and renders alike.
#[test]
fn the_legacy_mod_op_means_the_same_as_the_argument_form() {
    same(
        "Sine | Lm 2 | Mod { on: Fm, rate: 1, depth: 1/4 }",
        "Sine | Lm 2 | Fm Lfo { base: 1, rate: 1, depth: 1/4 }",
    );
    same(
        "Sine | Lm 2 | Mod { on: Pa, rate: 1/2, depth: 1, shape: Tri, phase: 1/4 }",
        "Sine | Lm 2 | Pa Lfo { rate: 1/2, depth: 1, shape: Tri, phase: 1/4 }",
    );
    same(
        "Saw | Lm 2 | Mod { on: Gm, rate: 2, depth: 1/2, shape: Sh }",
        "Saw | Lm 2 | Gm Lfo { base: 1, rate: 2, depth: 1/2, shape: Sh }",
    );
}

/// `At { x, y, z }` is the old spelling of the axes with `z` absolute.
#[test]
fn the_legacy_at_means_the_axes_with_z_absolute() {
    same(
        "Noise | Lm 2 | At { x: 1/2, y: 1/4, z: 2 }",
        "Noise | Lm 2 | Xa 1/2 | Ya 1/4 | Za 1 | Binaural",
    );
    same(
        "Noise | Lm 2 | At { x: Lfo { rate: 1/2, depth: 2 }, z: 3 }",
        "Noise | Lm 2 | Xa Lfo { rate: 1/2, depth: 2 } | Za 2 | Binaural",
    );
}
