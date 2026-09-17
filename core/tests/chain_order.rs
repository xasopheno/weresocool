//! Chain order is signal order — and not everything in the pipe is a chain.
//!
//! `thing | Drive | Filter` drives and then filters; the other way round it
//! filters and then drives, and those are different sounds. That was documented
//! and never asserted, which is the state a rule is in just before it stops
//! being true.
//!
//! The nuance is that the pipe carries two kinds of thing. A BUS EFFECT is a
//! stage, and stages are ordered — `Room` included. `At` is not a stage: it
//! declares where a voice is, and its position in the pipe carries no meaning.
//! A modulated argument like `Fm Lfo { … }` accumulates into its slot and
//! commutes. These tests pin the difference down so the kinds cannot quietly
//! swap behaviours.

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

fn identical(a: &str, b: &str) -> bool {
    let (x, y) = (render(a), render(b));
    x.0.len() == y.0.len() && x.0 == y.0 && x.1 == y.1
}

const SRC: &str = "Saw | Lm 2 | AD(1/64, 1/8, 2)";

/// Clipping a filtered signal is not the same as filtering a clipped one: the
/// first order makes harmonics the filter never sees.
#[test]
fn swapping_two_bus_effects_changes_the_sound() {
    let drive_then_filter = format!(
        "{SRC} | Drive {{ gain: 8, out: 1/2, shape: Clip }} \
         | Filter {{ cutoff: 3, res: 1/2, drive: 1 }}"
    );
    let filter_then_drive = format!(
        "{SRC} | Filter {{ cutoff: 3, res: 1/2, drive: 1 }} \
         | Drive {{ gain: 8, out: 1/2, shape: Clip }}"
    );
    assert!(
        !identical(&drive_then_filter, &filter_then_drive),
        "order of bus effects must matter"
    );
}

/// The one that is easy to get wrong the other way: a delay into a reverb puts
/// each repeat in the room; a reverb into a delay repeats the room itself.
#[test]
fn a_delay_into_a_reverb_is_not_a_reverb_into_a_delay() {
    let a = format!(
        "{SRC} | Delay {{ time: 1/8, feedback: 1/2 }} | Reverb {{ size: 3/4, mix: 1/2 }}"
    );
    let b = format!(
        "{SRC} | Reverb {{ size: 3/4, mix: 1/2 }} | Delay {{ time: 1/8, feedback: 1/2 }}"
    );
    assert!(!identical(&a, &b), "order of bus effects must matter");
}

/// `At` says WHERE a voice is, not what happens to it next, so its position in
/// the pipe means nothing. It is applied inside the voice, last, whatever the
/// writing order.
#[test]
fn a_placement_is_a_declaration_and_not_a_stage() {
    let before = format!("{SRC} | Xa 1 | Za 1 | Binaural | Reverb {{ size: 3/4, mix: 1/2 }}");
    let after = format!("{SRC} | Reverb {{ size: 3/4, mix: 1/2 }} | Xa 1 | Za 1 | Binaural");
    assert!(
        identical(&before, &after),
        "where a voice is does not depend on where it is written"
    );
}

/// `Room` is a stage, and a stage's position is its meaning: a ceiling written
/// after the room holds the room; one written before it does not.
#[test]
fn a_room_is_a_stage_and_a_limiter_after_it_holds_it() {
    let hall = "Overlay [Gm 1, Gm 1 | Room { size: 4/5, damp: 1/3 }]";
    let peak = |body: &str| {
        let (l, r) = render(body);
        l.iter().chain(r.iter()).fold(0.0_f64, |m, x| m.max(x.abs()))
    };
    let held = peak(&format!(
        "{SRC} | Gm 4 | Za 0 | Binaural | {hall} | Limit {{ gain: 8, ceiling: 1/2 }}"
    ));
    let loose = peak(&format!(
        "{SRC} | Gm 4 | Za 0 | Binaural | Limit {{ gain: 8, ceiling: 1/2 }} | {hall}"
    ));
    assert!(held <= 0.5 + 1e-9, "room then limiter: {held:.4}");
    assert!(loose > 0.5, "limiter then room: the room is not under it: {loose:.4}");
}

/// `Mod` rides the voice's own pitch, gain or place, so several of them
/// accumulate and the order they were written in does not change the sum.
#[test]
fn modulations_accumulate_rather_than_stack_in_order() {
    let a = format!(
        "{SRC} | Mod {{ on: Fm, rate: 1, depth: 1/8 }} | Mod {{ on: Gm, rate: 2, depth: 1/4 }}"
    );
    let b = format!(
        "{SRC} | Mod {{ on: Gm, rate: 2, depth: 1/4 }} | Mod {{ on: Fm, rate: 1, depth: 1/8 }}"
    );
    assert!(identical(&a, &b), "modulations commute");
}
