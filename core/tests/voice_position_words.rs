//! `Xa Ya Za Xm Ym Zm Ry` on a voice say where the note is DRAWN.
//!
//! They are the picture's only: a piece sounds the same with them deleted,
//! with or without `Binaural`. What they say rides to the visualiser on the
//! `Op4D` as a `NotePlace` — what multiplies where pan and pitch put the
//! note, and what is added — read at each slice's own time, so a moving `Xa`
//! moves.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{NotePlace, Normalizer, Op4D, RenderReturn, RenderType};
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

fn heard(body: &str) -> (Vec<f64>, Vec<f64>) {
    let out = render_from_voices(renderables_to_render_voices(ops(body)));
    (out.l_buffer, out.r_buffer)
}

fn drawn(body: &str) -> Vec<Op4D> {
    let voices = ops(body);
    let op = voices.iter().flatten().find(|o| o.f > 0.0).expect("the note");
    VisualizationAdapter::render_op_to_normalized_op4d_list(op, &Normalizer::default(), 1.0 / 30.0)
}

const A_NOTE: &str = "Noise | Lm 1 | AD(1/64, 1/8, 2) | Pa 1/4";
const EVERY_WORD: &str = "Xm 1/2 | Ym 2 | Zm 3 | Xa 2 | Ya -1/4 | Za 3 | Ry 1/8";

#[test]
fn a_voice_sounds_the_same_with_its_position_words_deleted() {
    let plain = heard(A_NOTE);
    assert!(plain.0.iter().any(|s| *s != 0.0), "the note is heard at all");
    for words in ["Xm 1/2", "Xa 2", EVERY_WORD, "Xa Lfo { rate: 3, depth: 1 }"] {
        let placed = heard(&format!("{A_NOTE} | {words}"));
        assert!(plain == placed, "`{words}` changed the sound");
    }
}

#[test]
fn under_binaural_too_the_position_words_change_no_sample() {
    let for_a_head = heard(&format!("{A_NOTE} | Binaural"));
    assert!(for_a_head != heard(A_NOTE), "`Binaural` is still heard");
    for words in ["Xm 1/2", "Xa 2", EVERY_WORD] {
        let before = heard(&format!("{A_NOTE} | {words} | Binaural"));
        let after = heard(&format!("{A_NOTE} | Binaural | {words}"));
        assert!(for_a_head == before && for_a_head == after, "`{words}` moved a `Binaural` voice for the ear");
    }
}

#[test]
fn the_words_reach_the_picture_as_what_multiplies_and_what_is_added() {
    let slices = drawn(&format!("Sine | Lm 2 | Pa 1/4 | {EVERY_WORD}"));
    let want = NotePlace { add: [2.0, -0.25, 3.0], mul: [0.5, 2.0, 3.0], ry: 0.125 };
    assert_eq!(slices[0].place, Some(want));
    assert!(slices.iter().all(|slice| slice.place == Some(want)), "nothing in it moves");
    assert!(slices.iter().all(|slice| slice.pos.is_none()), "the listener's frame is not where these words go");
}

#[test]
fn pan_and_pitch_are_what_they_were_under_the_words() {
    let bare = drawn("Sine | Lm 2 | Pa 1/4");
    let placed = drawn(&format!("Sine | Lm 2 | Pa 1/4 | {EVERY_WORD}"));
    assert_eq!(bare.len(), placed.len());
    for (b, p) in bare.iter().zip(&placed) {
        assert_eq!((b.x, b.y, b.z, b.t, b.l), (p.x, p.y, p.z, p.t, p.l));
    }
    assert!(bare.iter().all(|slice| slice.place.is_none() && slice.pos.is_none()), "no word, no place");
}

#[test]
fn what_is_added_is_not_scaled_by_what_multiplies_in_either_order() {
    let m_then_a = drawn("Sine | Lm 2 | Xm 3 | Xa 1/2")[0].place.unwrap();
    let a_then_m = drawn("Sine | Lm 2 | Xa 1/2 | Xm 3")[0].place.unwrap();
    assert_eq!(m_then_a, a_then_m);
    assert_eq!((m_then_a.mul[0], m_then_a.add[0]), (3.0, 0.5));
    let twice = drawn("Sine | Lm 2 | Xm 3 | Xa 1/2 | Xm 1/2 | Xa 1/4")[0].place.unwrap();
    assert_eq!((twice.mul[0], twice.add[0]), (1.5, 0.75), "offsets add, scales multiply");
}

#[test]
fn a_moving_xa_moves_the_note_slice_by_slice() {
    let slices = drawn("Sine | Lm 2 | Xm 4 | Xa Lfo { rate: 1/2, depth: 1 }");
    assert!(slices.len() > 40, "{}", slices.len());
    let x_at = |i: usize| slices[i].place.expect("placed").add[0];
    assert!(x_at(0).abs() < 0.05, "starts where pan put it: {}", x_at(0));
    assert!((x_at(15) - 1.0).abs() < 0.1, "a quarter cycle later it is a whole depth across, not four: {}", x_at(15));
}
