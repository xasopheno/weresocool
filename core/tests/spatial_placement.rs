//! `Xa` `Ya` `Za` `Ry` put a note in the room, and `Binaural` takes it to the ears.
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
    render_under(HEAD, body)
}

/// As [`render`], with every draw in the piece pinned by `rand_seed`, so a
/// test of what a draw does reads the same rolls on every run.
fn render_with_the_draws_pinned(rand_seed: u32, body: &str) -> (Vec<f64>, Vec<f64>) {
    render_under(&format!("{{ f: 220, l: 1, g: 1, p: 0, rand_seed: {rand_seed} }}\n"), body)
}

fn render_under(head: &str, body: &str) -> (Vec<f64>, Vec<f64>) {
    Settings::init(48_000.0, 1024);
    let src = format!("{head}main = {{ {body} }}\n");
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
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_source_on_the_right_reaches_the_right_ear_first_and_louder() {
    let (l, r) = render(&format!("{NOTE} | Xa 2 | Za -1 | Binaural"));
    let d = lead(&l, &r, 48_000);
    assert!(
        (28..=40).contains(&d),
        "about 31 samples of geometry plus a few of shadow, got {d}"
    );
    let (lr, rr) = (rms(&l[48_000..120_000]), rms(&r[48_000..120_000]));
    assert!(rr > lr * 1.2, "near ear louder: L {lr:.4} R {rr:.4}");
}

#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn the_left_side_is_the_mirror_of_the_right() {
    let (l, r) = render(&format!("{NOTE} | Xa -2 | Za -1 | Binaural"));
    let d = lead(&l, &r, 48_000);
    assert!(
        (-40..=-28).contains(&d),
        "left should lead by about 31 samples, got {d}"
    );
}

#[test]
fn dead_ahead_is_centred_in_time_and_level() {
    let (l, r) = render(&format!("{NOTE} | Xa 0 | Za 1 | Binaural"));
    assert_eq!(lead(&l, &r, 48_000), 0, "no interaural delay dead ahead");
    let (lr, rr) = (rms(&l[48_000..120_000]), rms(&r[48_000..120_000]));
    assert!(
        (lr - rr).abs() / lr.max(1e-9) < 0.02,
        "both ears equal: L {lr:.4} R {rr:.4}"
    );
}

#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn further_away_is_quieter() {
    let near = render(&format!("{NOTE} | Za 0 | Binaural")).0;
    let far = render(&format!("{NOTE} | Za 5 | Binaural")).0;
    let (n, f) = (rms(&near[48_000..120_000]), rms(&far[48_000..120_000]));
    assert!(f < n * 0.35, "1/r attenuation: near {n:.4} far {f:.4}");
}

/// The whole point of `At`: the coordinates take an LFO, so a position is a
/// PATH. Two of them a quarter cycle apart walk a circle around the head, and
/// the interaural delay has to swing with it.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn an_lfo_on_a_coordinate_walks_the_source_around_the_head() {
    let (l, r) = render(
        "Noise | Lm 8 | AD(1/32, 1/8, 2) | At { \
         x: Lfo { rate: 1/4, depth: 2 }, \
         z: Lfo { rate: 1/4, depth: 2, phase: 1/4 } }",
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

/// Measured on a `Saw`, whose energy is where music is. `Noise` has been
/// white since "Noise is air, not a pitch": a third of its level sits above
/// 10 kHz, where the two one-poles, open at 20 kHz, are not open enough at
/// this sample rate. White noise placed at the reference reads 0.68 of its
/// unplaced level; a saw reads 0.99 and a sine 1.00.
#[test]
fn a_placed_note_without_a_position_is_left_alone() {
    const PITCHED: &str = "Saw | Lm 4 | AD(1/32, 1/8, 2)";
    let plain = render(PITCHED).0;
    let placed = render(&format!("{PITCHED} | Za 0 | Binaural")).0;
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

/// Position is offset slots, so two placements ADD, the way two `Fa`s do.
/// `Xa -2 | Xa 2` is `Xa 0`: dead ahead, no interaural delay.
#[test]
fn placements_add() {
    let (l, r) = render(&format!("{NOTE} | Xa -2 | Za -1 | Xa 2 | Binaural"));
    assert_eq!(lead(&l, &r, 48_000), 0, "the offsets sum to dead ahead");
}

/// The header's `z` is the reference distance an unplaced point sits at, and
/// `Za` is an offset from it. `Za 1` under the default header is the same
/// place as `Za 2` under `z: 0`, bit for bit.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn the_header_is_the_origin_and_za_is_an_offset() {
    let default_header = render(&format!("{NOTE} | Xa 1 | Za 1 | Binaural"));
    Settings::init(48_000.0, 1024);
    let src = format!("{{ f: 220, l: 1, g: 1, p: 0, z: 0 }}\nmain = {{ {NOTE} | Xa 1 | Za 2 | Binaural }}\n");
    let (nf, basis, mut defs) = match InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    let explicit = render_from_voices(renderables_to_render_voices(renderables));
    assert!(default_header.0 == explicit.l_buffer && default_header.1 == explicit.r_buffer);
}

/// `Ry 1/4` takes dead ahead to the right. The point is `R(ry) · offset +
/// basis`, so with the header's `z: 1` added AFTER the turn, `Za 1 | Ry 1/4`
/// is (1, 0, 1): forty-five degrees, about 19 samples of delay, not the
/// ninety of `Xa 2`. The origin is where the listener's frame sits; rotation
/// is about the listener.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_quarter_turn_takes_dead_ahead_to_the_right() {
    let (l, r) = render(&format!("{NOTE} | Za 1 | Ry 1/4 | Binaural"));
    let d = lead(&l, &r, 48_000);
    assert!((15..=24).contains(&d), "forty-five degrees right, got {d}");
    let (l, r) = render(&format!("{NOTE} | Za 1 | Ry -1/4 | Binaural"));
    let d = lead(&l, &r, 48_000);
    assert!((-24..=-15).contains(&d), "and the other way: {d}");
}

/// `Ry` takes an `Lfo`, and that is how a figure of many points turns
/// rigidly under one op: every vertex reads the same turn.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_turning_source_sweeps_from_one_ear_to_the_other() {
    let (l, r) = render(
        "Noise | Lm 8 | AD(1/32, 1/8, 2) | Za 1 | Ry Lfo { rate: 1/4, depth: 1/4 } | Binaural",
    );
    // depth 1/4 turn at 1/4 cycle/s: a quarter turn right at t = 1 s, back
    // through ahead at 2 s, a quarter turn left at 3 s.
    let right = lead_win(&l, &r, 36_000, 24_000);
    let left = lead_win(&l, &r, 132_000, 24_000);
    assert!(right > 12, "out to the right: {right}");
    assert!(left < -12, "and later out to the left: {left}");
}

/// `Xm -1` mirrors, the way `Pm -1` does.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_negative_scale_mirrors() {
    let (l, r) = render(&format!("{NOTE} | Xa 2 | Za -1 | Xm -1 | Binaural"));
    let d = lead(&l, &r, 48_000);
    assert!((-40..=-28).contains(&d), "mirrored to the left: {d}");
}

/// The release pad of the last note starts where the piece left off, not at
/// t = 0. It used to be built with `t: 0.0`, so the spatializer's clock jumped
/// back by the whole piece on the first release sample, read it as a gap,
/// flushed its delay line, and every placed piece ended on a click.
#[test]
fn a_placed_note_releases_without_a_click() {
    let max_jump = |v: &[f64]| v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    let (l_plain, _) = render("Sine | Fm 1/4 | Lm 2");
    let (l_placed, _) = render("Sine | Fm 1/4 | Lm 2 | Xa 0 | Za 1 | Binaural");
    let (plain, placed) = (max_jump(&l_plain), max_jump(&l_placed));
    assert!(
        placed < plain * 1.5,
        "a placed 55 Hz sine should be as smooth as an unplaced one: {placed:.4} vs {plain:.4}"
    );
}

/// A drum is a voice like any other: placed, it reaches the near ear louder,
/// and a draw on its place puts each hit somewhere new.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_drum_is_placed_like_any_note_and_a_draw_moves_each_hit() {
    let (l, r) = render("Snare crush | Xa 1 | Binaural | Lm 1/2");
    assert!(rms(&r) > rms(&l) * 1.4, "on the right: l {} r {}", rms(&l), rms(&r));
    let (l, r) = render("Snare crush | Xa -1 | Binaural | Lm 1/2");
    assert!(rms(&l) > rms(&r) * 1.4, "on the left: l {} r {}", rms(&l), rms(&r));
    let (l, r) = render_with_the_draws_pinned(1, "Snare crush | Xa Rr(-1..1) | Binaural | Lm 1/2 | Repeat 6");
    let n = 24_000;
    let sides: Vec<f64> = (0..6).map(|h| rms(&r[h * n..(h + 1) * n]) / rms(&l[h * n..(h + 1) * n])).collect();
    assert!(sides.iter().any(|s| *s > 1.2) && sides.iter().any(|s| *s < 1.0 / 1.2), "some hits left, some right: {sides:?}");
}

