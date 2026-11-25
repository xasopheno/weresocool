//! `Fm Lfo { … }`, `Fa`, `Gm`, `Pa`: a note's own pitch, gain and place vary in time.
//!
//! Before this, the smallest wobble you could write was one note long: a
//! voice's parameters were resolved from its `PointOp` once and held flat.
//! These ride the op and are evaluated per sample off the piece clock.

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

/// Zero crossings per second over each window — a cheap pitch meter.
fn pitch_track(buf: &[f64], window: usize) -> Vec<f64> {
    buf.chunks(window)
        .filter(|c| c.len() == window)
        .map(|c| {
            let x = c.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
            x as f64 * 48_000.0 / window as f64 / 2.0
        })
        .collect()
}

fn rms_track(buf: &[f64], window: usize) -> Vec<f64> {
    buf.chunks(window)
        .filter(|c| c.len() == window)
        .map(|c| (c.iter().map(|x| x * x).sum::<f64>() / c.len() as f64).sqrt())
        .collect()
}

#[test]
fn a_flat_note_stays_flat() {
    let (l, _) = render("Sine | Lm 4 | AD(1/32, 1/8, 2)");
    let p = pitch_track(&l[24_000..168_000], 4_800);
    let lo = p.iter().cloned().fold(f64::MAX, f64::min);
    let hi = p.iter().cloned().fold(0.0, f64::max);
    assert!(hi - lo < 5.0, "no modulation written: {lo:.0}..{hi:.0} Hz");
}

#[test]
fn fm_modulation_is_vibrato() {
    // depth 1/4 of f = ±55 Hz around 220.
    let (l, _) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 1, rate: 1, depth: 1/4 }");
    let p = pitch_track(&l[24_000..168_000], 2_400);
    let lo = p.iter().cloned().fold(f64::MAX, f64::min);
    let hi = p.iter().cloned().fold(0.0, f64::max);
    assert!(hi - lo > 60.0, "the pitch should swing: {lo:.0}..{hi:.0} Hz");
    assert!(lo > 140.0 && hi < 300.0, "and stay near 220: {lo:.0}..{hi:.0} Hz");
}

#[test]
fn fa_modulation_is_in_hz() {
    // Same swing as above, written in Hz instead of as a ratio of f.
    let (l, _) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fa Lfo { rate: 1, depth: 55 }");
    let p = pitch_track(&l[24_000..168_000], 2_400);
    let lo = p.iter().cloned().fold(f64::MAX, f64::min);
    let hi = p.iter().cloned().fold(0.0, f64::max);
    assert!(hi - lo > 60.0, "{lo:.0}..{hi:.0} Hz");
}

#[test]
fn gm_modulation_is_tremolo() {
    let flat = render("Sine | Lm 4 | AD(1/32, 1/8, 2)").0;
    let trem = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Gm Lfo { base: 1, rate: 2, depth: 1/2 }").0;
    let spread = |b: &[f64]| {
        let r = rms_track(&b[24_000..168_000], 2_400);
        let lo = r.iter().cloned().fold(f64::MAX, f64::min);
        let hi = r.iter().cloned().fold(0.0, f64::max);
        hi - lo
    };
    assert!(
        spread(&trem) > spread(&flat) * 4.0,
        "the level should pulse: flat {:.4} trem {:.4}",
        spread(&flat),
        spread(&trem)
    );
}

#[test]
fn pa_modulation_moves_it_across() {
    let (l, r) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Pa Lfo { rate: 1, depth: 1 }");
    // Left and right take turns being louder.
    let lt = rms_track(&l[24_000..168_000], 2_400);
    let rt = rms_track(&r[24_000..168_000], 2_400);
    let diff: Vec<f64> = lt.iter().zip(&rt).map(|(a, b)| a - b).collect();
    assert!(diff.iter().cloned().fold(0.0, f64::max) > 0.01, "leans left somewhere");
    assert!(diff.iter().cloned().fold(f64::MAX, f64::min) < -0.01, "and right somewhere");
}

/// Two wobbles on one slot multiply, because the slot is a polynomial and
/// `Fm` is a multiply. `(1 + w/8)(1 + w/8) = 1 + w/4 + w²/64`: the two linear
/// terms carry the same swing as one quarter, and there is a cross term whose
/// wave list is both waves. The two linear terms ride the same wave, so like
/// terms add up and they reach the voice as one term of a quarter: two terms
/// in all, where concatenation would have left two linear ones and no cross.
#[test]
fn two_wobbles_on_one_slot_multiply_and_keep_the_cross_term() {
    let src = format!(
        "{HEAD}wobble = {{ Fm Lfo {{ base: 1, rate: 1, depth: 1/8 }} }}\n\
         main = {{ Sine | Lm 4 | AD(1/32, 1/8, 2) | wobble | Fm Lfo {{ base: 1, rate: 1, depth: 1/8 }} }}\n"
    );
    Settings::init(48_000.0, 1024);
    let (nf, basis, mut defs) = match InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    let ops = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    let mods = &ops[0][0].modulations;
    assert_eq!(mods.len(), 2, "the linear terms added into one, and one cross term");
    assert_eq!(mods.iter().filter(|m| m.waves.len() == 1).count(), 1, "one linear term for both wobbles");
    assert_eq!(mods.iter().filter(|m| m.waves.len() == 2).count(), 1, "the cross term has both waves");

    // The linear part swings like one quarter.
    let two = render_from_voices(renderables_to_render_voices(ops)).l_buffer;
    let one = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 1, rate: 1, depth: 1/4 }").0;
    let spread = |b: &[f64]| {
        let p = pitch_track(&b[24_000..168_000], 2_400);
        p.iter().cloned().fold(0.0, f64::max) - p.iter().cloned().fold(f64::MAX, f64::min)
    };
    // The tracker counts zero crossings per 50 ms window, so its quantum at
    // 220 Hz is 20 Hz; anything under one quantum plus the 3 Hz the cross term
    // adds at the peaks is agreement.
    assert!(
        (spread(&two) - spread(&one)).abs() <= 25.0,
        "product {:.0} vs single {:.0}",
        spread(&two),
        spread(&one)
    );
}

/// The cross term is real and measurable: `(1 + w/2)²` averages `1 + 1/8` over
/// whole cycles, because `w²` averages a half. So the product's MEAN pitch sits
/// an eighth above the carrier, where the concatenation's would sit on it.
#[test]
fn the_cross_term_lifts_the_mean_pitch() {
    let product = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 1, rate: 1, depth: 1/2 } | Fm Lfo { base: 1, rate: 1, depth: 1/2 }").0;
    let sum = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 1, rate: 1, depth: 1 }").0;
    let mean = |b: &[f64]| {
        let p = pitch_track(&b[24_000..168_000], 48_000); // whole cycles at 1 Hz
        p.iter().sum::<f64>() / p.len() as f64
    };
    let (mp, ms) = (mean(&product), mean(&sum));
    assert!((ms - 220.0).abs() < 4.0, "one wobble averages the carrier: {ms:.1}");
    assert!((mp - 247.5).abs() < 4.0, "the product averages 220 × 9/8 = 247.5: {mp:.1}");
}

/// `Fm 2` after a wobble scales base and depth together. `(1 + w/8) × 2` is
/// exactly `2 + w/4`, and the two spellings render bit-for-bit alike.
#[test]
fn a_constant_multiply_scales_the_depth_with_the_base() {
    let a = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 1, rate: 1, depth: 1/8 } | Fm 2");
    let b = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Fm Lfo { base: 2, rate: 1, depth: 1/4 }");
    assert_eq!(a.0.len(), b.0.len());
    assert!(a.0 == b.0 && a.1 == b.1, "the ring composes exactly");
}

/// A wave on the note clock restarts at the note, so the same note at two
/// places in the piece traces the same shape. On the piece clock it does not,
/// which is the whole difference between an envelope and a field.
///
/// Measured through PITCH, not by comparing samples. A voice's gain ramp
/// depends on where the note lands inside a render block — the same note after
/// one second and after two seconds of silence opens at different rates, by a
/// factor of about two on its first sample — which
/// `instrument/tests/buffer_size_changes_the_sound.rs` already documents and
/// which has nothing to do with the clock. A pitch track does not see it.
///
/// Silences of 1 s and 2 s at a rate of 1/2: on the piece clock the second note
/// starts a whole cycle on and the first a half, so one opens at the bottom of
/// the saw and the other in its middle.
#[test]
fn the_note_clock_restarts_at_the_note() {
    let env = "Fa Lfo { rate: 1/2, depth: 100, shape: Saw, clock: Note }";
    let field = "Fa Lfo { rate: 1/2, depth: 100, shape: Saw }";
    let tracks = |mod_: &str| {
        let after_one = render(&format!("Seq [Silence 1 | Lm 1, Sine | Lm 2 | AD(1/32, 1/8, 2) | {mod_}]")).0;
        let after_two = render(&format!("Seq [Silence 1 | Lm 2, Sine | Lm 2 | AD(1/32, 1/8, 2) | {mod_}]")).0;
        (
            pitch_track(&after_one[52_800..96_000], 4_800),
            pitch_track(&after_two[100_800..144_000], 4_800),
        )
    };
    let (a, b) = tracks(env);
    let worst = a.iter().zip(&b).fold(0.0_f64, |m, (x, y)| m.max((x - y).abs()));
    assert!(worst <= 10.0, "note clock: same pitch shape wherever the note falls, worst {worst:.0} Hz\n{a:?}\n{b:?}");
    let (a, b) = tracks(field);
    assert!(
        (a[0] - b[0]).abs() > 60.0,
        "piece clock: the two notes open at different points of the saw: {:.0} vs {:.0}",
        a[0],
        b[0]
    );
}
