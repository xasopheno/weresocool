//! The eye and the ear read one position.
//!
//! A placed point carries its listener-space position onto the `Op4D` the
//! visualiser consumes, evaluated at each slice's own time, so a moving point
//! moves frame by frame. The ear renders that same position only when the
//! point is `Binaural`; the eye needs no ears.
//!
//! The voice position words (`Xa Ya Za Xm Ym Zm Ry`) no longer make that
//! position: they say where the note is drawn and reach the eye as
//! `Op4D::place` (see `voice_position_words.rs`). The tests here that asked
//! for `Op4D::pos` from those words are ignored, not deleted, until spatial
//! sound comes back.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{Normalizer, RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_core::manager::VisualizationAdapter;
use weresocool_instrument::renderable::{nf_to_vec_renderable, RenderOp};
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

fn ops(body: &str) -> Vec<Vec<RenderOp>> {
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}main = {{ {body} }}\n");
    let (nf, basis, mut defs) = match InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable")
}

fn render(body: &str) -> (Vec<f64>, Vec<f64>) {
    let out = render_from_voices(renderables_to_render_voices(ops(body)));
    (out.l_buffer, out.r_buffer)
}

#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_placed_point_carries_its_position_to_the_eye() {
    let voices = ops("Sine | Lm 2 | Xa 1/2 | Ya -1/4 | Za 2");
    let op = voices.iter().flatten().find(|o| o.f > 0.0).expect("the note");
    let slices = VisualizationAdapter::render_op_to_normalized_op4d_list(op, &Normalizer::default(), 1.0 / 30.0);
    let pos = slices[0].pos.expect("placed, so positioned");
    // Header z is 1, so Za 2 is z = 3.
    assert!((pos[0] - 0.5).abs() < 1e-9 && (pos[1] + 0.25).abs() < 1e-9 && (pos[2] - 3.0).abs() < 1e-9, "{pos:?}");
}

#[test]
fn an_unplaced_point_has_no_position_and_keeps_the_old_projection() {
    let voices = ops("Sine | Lm 2 | Pa 1/4");
    let op = voices.iter().flatten().find(|o| o.f > 0.0).expect("the note");
    let slices = VisualizationAdapter::render_op_to_normalized_op4d_list(op, &Normalizer::default(), 1.0 / 30.0);
    assert!(slices[0].pos.is_none());
}

/// A moving point moves: each slice is evaluated at its own time.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_moving_point_moves_slice_by_slice() {
    let voices = ops("Sine | Lm 2 | Xa Lfo { rate: 1/2, depth: 1 } | Za 1");
    let op = voices.iter().flatten().find(|o| o.f > 0.0).expect("the note");
    let slices = VisualizationAdapter::render_op_to_normalized_op4d_list(op, &Normalizer::default(), 1.0 / 30.0);
    assert!(slices.len() > 40, "{}", slices.len());
    let x0 = slices[0].pos.unwrap()[0];
    let x15 = slices[15].pos.unwrap()[0]; // half a second in: a quarter cycle, the peak
    assert!(x0.abs() < 0.05, "starts at the origin: {x0}");
    assert!((x15 - 1.0).abs() < 0.1, "peaks a quarter cycle later: {x15}");
}

/// Position without `Binaural` is for the eye only: the audio is untouched.
#[test]
fn a_placed_point_without_binaural_sounds_unplaced() {
    let plain = render("Noise | Lm 1 | AD(1/64, 1/8, 2)");
    let placed = render("Noise | Lm 1 | AD(1/64, 1/8, 2) | Xa 2 | Za 3");
    assert!(plain.0 == placed.0 && plain.1 == placed.1, "no ears, no change");
    let heard = render("Noise | Lm 1 | AD(1/64, 1/8, 2) | Xa 2 | Za 3 | Binaural");
    assert!(heard.0 != plain.0, "with ears, it is somewhere");
}
