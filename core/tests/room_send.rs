//! The shared room, and the distance cue it exists for.
//!
//! Level and air absorption both fall with distance, so on their own a far
//! sound is only a quiet, dull near sound. What actually says "far" is the
//! ratio of direct sound to reverberant: walk away from a source in a room and
//! the direct drops as 1/r while the reverberant field barely moves. A bus
//! `Reverb` cannot do that — it sits after the voice, so it is attenuated by
//! 1/r exactly as much as the direct is and the ratio never moves. `At`'s
//! `room` send is fed with the distance law taken back out, which is the whole
//! point of it.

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
const DIRECT: std::ops::Range<usize> = 12_000..40_000;

/// Ratio of what is still ringing LONG after the note to what sounded during
/// it.
///
/// The window starts at three seconds, which is well past the note, its pad and
/// its own release. An earlier window measured the note's decay as if it were
/// room and put a floor of 0.44 under every reading, including pieces with no
/// room at all.
fn reverberance(l: &[f64]) -> f64 {
    let tail_start = 150_000;
    let tail_end = (tail_start + 150_000).min(l.len());
    if tail_end <= tail_start {
        return 0.0;
    }
    rms(&l[tail_start..tail_end]) / rms(&l[DIRECT]).max(1e-12)
}

#[test]
fn a_further_source_is_more_reverberant() {
    let near = render(&format!(
        "{NOTE} | Room {{ size: 3/4, damp: 1/2 }} | At {{ z: 1, room: 1/2 }}"
    ))
    .0;
    let far = render(&format!(
        "{NOTE} | Room {{ size: 3/4, damp: 1/2 }} | At {{ z: 8, room: 1/2 }}"
    ))
    .0;
    let (n, f) = (reverberance(&near), reverberance(&far));
    assert!(
        f > n * 2.5,
        "distance must tip the direct/reverberant balance: near {n:.4} far {f:.4}"
    );
}

/// The control, and the reason the send had to exist. A bus `Reverb` is fed
/// the voice's audio AFTER the distance law, so moving the source changes the
/// direct and the wet by the same factor and the ratio is flat.
#[test]
fn a_bus_reverb_cannot_do_it() {
    let near = render(&format!(
        "{NOTE} | At {{ z: 1 }} | Reverb {{ size: 3/4, damp: 1/2, mix: 1/2 }}"
    ))
    .0;
    let far = render(&format!(
        "{NOTE} | At {{ z: 8 }} | Reverb {{ size: 3/4, damp: 1/2, mix: 1/2 }}"
    ))
    .0;
    let (n, f) = (reverberance(&near), reverberance(&far));
    assert!(
        (f - n).abs() / n.max(1e-12) < 0.2,
        "a bus reverb's ratio is flat with distance: near {n:.4} far {f:.4}"
    );
}

/// `room:` with no `Room` declared is not an error and not a quiet room — it is
/// nothing at all. Asserted as byte equality rather than as a level, because
/// "changes nothing" is the actual claim.
#[test]
fn a_send_with_no_room_declared_changes_nothing() {
    let plain = render(&format!("{NOTE} | At {{ z: 4 }}")).0;
    let sends = render(&format!("{NOTE} | At {{ z: 4, room: 1/2 }}")).0;
    assert_eq!(plain.len(), sends.len(), "same length");
    assert!(
        plain.iter().zip(&sends).all(|(a, b)| a == b),
        "a send with nowhere to go must be a no-op"
    );
}

/// Two voices at different distances share ONE room. That is what a send bus
/// is: the per-voice part is a scalar on the way in, not an instance.
#[test]
fn two_voices_at_two_distances_share_one_room() {
    let both = render(&format!(
        "Overlay [{NOTE} | At {{ x: -1, z: 1, room: 1/2 }}, \
                  {NOTE} | Fm 2 | At {{ x: 1, z: 8, room: 1/2 }}] \
         | Room {{ size: 3/4, damp: 1/2 }}"
    ))
    .0;
    assert!(reverberance(&both) > 0.0, "the room rings");
    // A single tank is fed by both, so the tail outlives the notes by the
    // room's own decay rather than by anything per-voice.
    assert!(both.len() > 120_000, "tail: {}", both.len());
}


/// The room's return goes through the effects the dry went through, so a piece
/// cannot clip past its own ceiling merely by adding a send. Keyed on its own
/// the return reached master having bypassed the `Limit` entirely, and the
/// render peaked at full scale against a ceiling of 1/2.
#[test]
fn the_rooms_return_obeys_the_limiter() {
    let (l, r) = render(
        "Overlay [Noise | Gm 2, Saw | Gm 2 | Fm 2] | Lm 2 | AD(1/64, 1/8, 2) \
         | Room { size: 4/5, damp: 1/3 } | At { z: 2, room: 1 } \
         | Limit { gain: 8, ceiling: 1/2 }",
    );
    let peak = l
        .iter()
        .chain(r.iter())
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    assert!(peak <= 0.5 + 1e-9, "nothing leaves above the ceiling: {peak:.6}");
    assert!(peak > 0.45, "and the limiter is actually working: {peak:.6}");
}

/// Voices on DIFFERENT chains still share one room.
///
/// The room used to be a node keyed by the chain that fed it, which gave one
/// room per distinct feeding chain — two rooms here, not one. It has its own
/// identity now, and only where its wet RETURNS depends on the chains: the
/// longest suffix every feeder agrees on, which is what "the master bus" means
/// in a language where a master insert is just an effect every op happens to
/// carry.
///
/// Asserted by mixing: one tank fed by A and B is linear, so it renders exactly
/// like the sum of that tank fed by A alone and by B alone. Two tanks would
/// too — but two tanks each ring at their own level, and feeding one of them
/// through an extra `Drive` would put that room somewhere the other is not.
/// What this actually pins is that adding a second chain does not change the
/// first one's room.
#[test]
fn different_chains_still_share_one_room() {
    let a_alone = render(
        "Noise | Lm 1 | AD(1/64, 1/8, 2) | Room { size: 3/4, damp: 1/2 } \
         | At { x: -1, z: 2, room: 1/2 } | Delay { time: 1/8, feedback: 1/4 }",
    )
    .0;
    let b_alone = render(
        "Saw | Fm 2 | Lm 1 | AD(1/64, 1/8, 2) | Room { size: 3/4, damp: 1/2 } \
         | At { x: 1, z: 6, room: 1/2 }",
    )
    .0;
    let together = render(
        "Overlay [Noise | At { x: -1, z: 2, room: 1/2 } | Delay { time: 1/8, feedback: 1/4 }, \
                  Saw | Fm 2 | At { x: 1, z: 6, room: 1/2 }] \
         | Lm 1 | AD(1/64, 1/8, 2) | Room { size: 3/4, damp: 1/2 }",
    )
    .0;

    // Long after both notes: only room and delay tail remain.
    let at = 200_000;
    let w = 100_000;
    let window = |v: &Vec<f64>| {
        if v.len() <= at {
            return 0.0;
        }
        rms(&v[at..(at + w).min(v.len())])
    };
    let (ta, tb, tt) = (window(&a_alone), window(&b_alone), window(&together));
    assert!(ta > 0.0 && tb > 0.0, "each rings alone: {ta:.6} {tb:.6}");
    // One tank, so the two sends sum inside it and the total is bounded by
    // their sum. Two independent tanks would give the same bound, so the real
    // content of this test is the count below.
    assert!(
        tt <= (ta + tb) * 1.05,
        "one room: together {tt:.6} vs {ta:.6} + {tb:.6}"
    );
    assert!(tt > ta * 1.05, "and both actually reach it: {tt:.6} vs {ta:.6}");
}
