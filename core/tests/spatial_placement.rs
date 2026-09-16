//! `At` puts a note in the room, and the room reaches the ears.
//!
//! These are language-level: they parse `.socool` source and measure the
//! rendered stereo, so they cover the whole path — grammar, the point op, the
//! render op, and the two voices that are the two ears. The DSP itself is
//! tested in `weresocool_synth::spatial`.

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

/// Positive means the right channel arrives first, in samples.
///
/// Measured, not derived, so it reads a little LARGER than Woodworth's
/// geometric delay: the head-shadow lowpass on the far ear has its own group
/// delay, a few samples at these cutoffs, and it lands on the same side as the
/// geometry. Real heads do this too, which is why the measured interaural
/// delay of a broadband source exceeds the sphere model at high frequency.
fn lead_win(l: &[f64], r: &[f64], from: usize, win: usize) -> i64 {
    let span = 64i64;
    let score = |shift: i64| -> f64 {
        (0..win)
            .map(|i| {
                let li = (from + i) as i64;
                l[li as usize] * r[(li + shift) as usize]
            })
            .sum()
    };
    -(-span..=span)
        .max_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap())
        .unwrap()
}

fn lead(l: &[f64], r: &[f64], from: usize) -> i64 {
    lead_win(l, r, from, 24_000)
}

/// A steady note with a fixed position. Noise, because an interaural delay is
/// only measurable on something broadband — a sine correlates with itself at
/// every period, so its own cycle length is indistinguishable from a lead.
const NOTE: &str = "Noise | Lm 4 | AD(1/32, 1/8, 2)";

#[test]
fn a_source_on_the_right_reaches_the_right_ear_first_and_louder() {
    let (l, r) = render(&format!("{NOTE} | At {{ x: 2, z: 0 }}"));
    let d = lead(&l, &r, 48_000);
    assert!(
        (28..=40).contains(&d),
        "about 31 samples of geometry plus a few of shadow, got {d}"
    );
    let (lr, rr) = (rms(&l[48_000..120_000]), rms(&r[48_000..120_000]));
    assert!(rr > lr * 1.2, "near ear louder: L {lr:.4} R {rr:.4}");
}

#[test]
fn the_left_side_is_the_mirror_of_the_right() {
    let (l, r) = render(&format!("{NOTE} | At {{ x: -2, z: 0 }}"));
    let d = lead(&l, &r, 48_000);
    assert!(
        (-40..=-28).contains(&d),
        "left should lead by about 31 samples, got {d}"
    );
}

#[test]
fn dead_ahead_is_centred_in_time_and_level() {
    let (l, r) = render(&format!("{NOTE} | At {{ x: 0, z: 2 }}"));
    assert_eq!(lead(&l, &r, 48_000), 0, "no interaural delay dead ahead");
    let (lr, rr) = (rms(&l[48_000..120_000]), rms(&r[48_000..120_000]));
    assert!(
        (lr - rr).abs() / lr.max(1e-9) < 0.02,
        "both ears equal: L {lr:.4} R {rr:.4}"
    );
}

#[test]
fn further_away_is_quieter() {
    let near = render(&format!("{NOTE} | At {{ z: 1 }}")).0;
    let far = render(&format!("{NOTE} | At {{ z: 6 }}")).0;
    let (n, f) = (rms(&near[48_000..120_000]), rms(&far[48_000..120_000]));
    assert!(f < n * 0.35, "1/r attenuation: near {n:.4} far {f:.4}");
}

/// The whole point of `At`: the coordinates take an LFO, so a position is a
/// PATH. Two of them a quarter cycle apart walk a circle around the head, and
/// the interaural delay has to swing with it.
#[test]
fn an_lfo_on_a_coordinate_walks_the_source_around_the_head() {
    let (l, r) = render(
        "Noise | Lm 8 | AD(1/32, 1/8, 2) | At { \
         x: 0 ~ Lfo { rate: 1/4, depth: 2 }, \
         z: 0 ~ Lfo { rate: 1/4, depth: 2, phase: 1/4 } }",
    );
    // `rate` is cycles per `l`, and `l` is one second, so this is a quarter
    // turn per second: a four-second circle. `x` peaks at t = 1 s and bottoms
    // at t = 3 s. Measure a quarter second either side of each, where the
    // source is turning but barely translating, so the delay holds still long
    // enough to correlate.
    let right = lead_win(&l, &r, 36_000, 24_000);
    let left = lead_win(&l, &r, 132_000, 24_000);
    assert!(right > 12, "source out to the right: {right}");
    assert!(left < -12, "and later out to the left: {left}");
}

#[test]
fn a_placed_note_without_a_position_is_left_alone() {
    let plain = render(NOTE).0;
    let placed = render(&format!("{NOTE} | At {{ z: 1 }}")).0;
    let a = rms(&plain[48_000..120_000]);
    let b = rms(&placed[48_000..120_000]);
    // At the reference distance, dead ahead, the only thing left is the
    // air/shadow one-poles, which are wide open. Not bit-identical, but the
    // same sound.
    assert!(
        (a - b).abs() / a < 0.1,
        "reference position is near-transparent: {a:.4} vs {b:.4}"
    );
}

/// A point is in ONE place, so the outer `At` replaces the inner rather than
/// stacking — the rule `osc_type` follows, not the rule `Mod` follows.
#[test]
fn the_outer_placement_wins() {
    let (l, r) = render(&format!("{NOTE} | At {{ x: -2, z: 0 }} | At {{ x: 2, z: 0 }}"));
    let d = lead(&l, &r, 48_000);
    assert!(d > 12, "the second At is the one that counts: {d}");
}
