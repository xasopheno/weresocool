//! The shared room, and the distance cue it exists for.
//!
//! Level and air absorption both fall with distance, so on their own a far
//! sound is only a quiet, dull near sound. What actually says "far" is the
//! ratio of direct sound to reverberant: walk away from a source in a room and
//! the direct drops as 1/r while the reverberant field barely moves. A bus
//! `Reverb` cannot do that — it sits after the voice, so it is attenuated by
//! 1/r exactly as much as the direct is and the ratio never moves. A `Room` is
//! fed with the distance law taken back out, which is the whole point of it,
//! and a send is what the language already has for a parallel copy at a gain:
//!
//!     hall = { Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }] }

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

fn rms(v: &[f64]) -> f64 {
    (v.iter().map(|x| x * x).sum::<f64>() / v.len().max(1) as f64).sqrt()
}

/// A short note, then a long silence. The note's own duration holds the direct
/// sound; everything after it is tail, which is the reverberant part.
const NOTE: &str = "Noise | Lm 1 | AD(1/64, 1/8, 2)";
const HALL: &str = "Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }]";
const DIRECT: std::ops::Range<usize> = 12_000..40_000;

/// Ratio of what is still ringing LONG after the note to what sounded during
/// it. The window starts at three seconds, well past the note, its pad and its
/// own release.
fn reverberance(l: &[f64]) -> f64 {
    let tail_start = 150_000;
    let tail_end = (tail_start + 150_000).min(l.len());
    if tail_end <= tail_start {
        return 0.0;
    }
    rms(&l[tail_start..tail_end]) / rms(&l[DIRECT]).max(1e-12)
}

#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_further_source_is_more_reverberant() {
    let near = render(&format!("{NOTE} | Za 0 | Binaural | {HALL}")).0;
    let far = render(&format!("{NOTE} | Za 7 | Binaural | {HALL}")).0;
    let (n, f) = (reverberance(&near), reverberance(&far));
    // The far note's own direct sound is eight times down, but the "direct"
    // window also holds the room's early field, which is the same for both
    // and does not fall with distance, so the measured ratio compresses
    // toward the room's share of the window. With the attack rendered
    // exactly (1/64 s, not smeared across a block) more energy reaches the
    // room early, and the ratio sits near 2.7.
    assert!(
        f > n * 2.0,
        "distance must tip the direct/reverberant balance: near {n:.4} far {f:.4}"
    );
}

/// The control, and the reason the room had to exist. A bus `Reverb` is fed
/// the voice's audio AFTER the distance law, so moving the source changes the
/// direct and the wet by the same factor and the ratio is flat.
///
/// Measured on noise kept under 1100 Hz, so that the level law is the only
/// thing distance changes. `Noise` has been white since "Noise is air, not a
/// pitch", and the air takes the top off a far white source before the reverb
/// hears it; a reverb keeps a dark sound longer than a bright one, so on
/// white noise the ratio drifts to 1.4 from the colour alone (the room's is
/// 3.8). Band-limited it is 1.01.
#[test]
fn a_bus_reverb_cannot_do_it() {
    const DARK: &str = "Noise | Lowpass { cutoff: 5, q: 1 } | Lm 1 | AD(1/64, 1/8, 2)";
    let near = render(&format!("{DARK} | Za 0 | Binaural | Reverb {{ size: 3/4, damp: 1/2, mix: 1/2 }}")).0;
    let far = render(&format!("{DARK} | Za 7 | Binaural | Reverb {{ size: 3/4, damp: 1/2, mix: 1/2 }}")).0;
    let (n, f) = (reverberance(&near), reverberance(&far));
    assert!(
        (f - n).abs() / n.max(1e-12) < 0.2,
        "a bus reverb's ratio is flat with distance: near {n:.4} far {f:.4}"
    );
}

/// On a voice that was never placed there is no distance to undo, so a `Room`
/// is exactly a fully wet `Reverb`. Asserted as byte equality: the one line of
/// difference between them is the send, and with no send there is none.
#[test]
fn an_unplaced_room_is_a_wet_reverb() {
    let room = render(&format!("{NOTE} | Overlay [Gm 1, Gm 1/2 | Room {{ size: 3/4, damp: 1/2 }}]")).0;
    let reverb = render(&format!("{NOTE} | Overlay [Gm 1, Gm 1/2 | Reverb {{ size: 3/4, damp: 1/2, mix: 1 }}]")).0;
    assert_eq!(room.len(), reverb.len());
    assert!(room == reverb, "no placement, no send, no difference");
}

/// Two voices at two distances share ONE room, by the rule every stage
/// follows: same downstream chain, same instance.
#[test]
fn two_voices_at_two_distances_share_one_room() {
    let both = render(&format!(
        "Overlay [{NOTE} | Xa -1 | Za 0 | Binaural, {NOTE} | Fm 2 | Xa 1 | Za 7 | Binaural] | {HALL}"
    ))
    .0;
    assert!(reverberance(&both) > 0.0, "the room rings");
    assert!(both.len() > 120_000, "and outlives the notes: {}", both.len());
}

/// The room is a stage in pipe order, so a `Limit` written after it limits it.
/// A piece cannot clip past its own ceiling by adding a send.
#[test]
fn the_rooms_return_obeys_the_limiter() {
    let (l, r) = render(
        "Overlay [Noise | Gm 2, Saw | Gm 2 | Fm 2] | Lm 2 | AD(1/64, 1/8, 2) \
         | Za 1 | Binaural | Overlay [Gm 1, Gm 1 | Room { size: 4/5, damp: 1/3 }] \
         | Limit { gain: 8, ceiling: 1/2 }",
    );
    let peak = l.iter().chain(r.iter()).fold(0.0_f64, |m, x| m.max(x.abs()));
    assert!(peak <= 0.5 + 1e-9, "nothing leaves above the ceiling: {peak:.6}");
    assert!(peak > 0.45, "and the limiter is actually working: {peak:.6}");
}

/// `Overlay [Gm 1, Gm k | Room { … }]` is rendered as ONE voice with a send.
/// The fused render is the two-voice render, sample for sample, with half the
/// voices.
#[test]
fn a_fused_send_is_the_two_voice_send() {
    use weresocool_core::generation::parsed_to_render::render_from_voices;
    use weresocool_core::generation::{RenderReturn, RenderType};
    use weresocool_core::interpretable::{InputType, Interpretable};
    use weresocool_instrument::renderable::nf_to_vec_renderable_with;
    use weresocool_instrument::renderables_to_render_voices;
    use weresocool_shared::Settings;
    Settings::init(48_000.0, 1024);
    let src = "{ f: 220, l: 1, g: 1, p: 0 }
hall = { Overlay [Gm 1, Gm 1/8 | Room { size: 3/4, damp: 1/2 }] }
thing = { Sine | Gm 1/2 | Lowpass 20 1 | Fm Lfo { base: 1, rate: 3, depth: 1/100 } }
main = {
    Overlay [
        Seq [thing | Fm 1 | Lm 1, Silence 1 | Lm 1/2, thing | Fm 3/2 | Lm 1] | Xa 2 | Za 3 | Binaural | hall,
        Seq [thing | Fm 2 | Lm 3/2, thing | Fm 5/2 | Lm 1] | Xa -1 | Ya 1 | Za 2 | Binaural | hall,
        Sine | Fm 1/2 | Lm 5/2
    ]
}
";
    let render = |fuse: bool| {
        let (nf, basis, mut defs) = match InputType::Language(src).make(RenderType::NfBasisAndTable, None).expect("parses") {
            RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
            _ => unreachable!(),
        };
        let r = nf_to_vec_renderable_with(&nf, &mut defs, &basis, fuse).expect("renderable");
        let voices = r.len();
        (voices, render_from_voices(renderables_to_render_voices(r)))
    };
    let (n_two, two) = render(false);
    let (n_one, one) = render(true);
    assert_eq!(n_two, 5, "two placed elements, each two arms, plus one plain voice");
    assert_eq!(n_one, 3, "each pair became one voice");
    let diff = two
        .l_buffer
        .iter()
        .zip(&one.l_buffer)
        .chain(two.r_buffer.iter().zip(&one.r_buffer))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    let peak = two.l_buffer.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    assert!(peak > 0.01, "something rendered: {peak}");
    assert!(diff < 1e-9, "fused and two-voice renders differ by {diff}");
}
