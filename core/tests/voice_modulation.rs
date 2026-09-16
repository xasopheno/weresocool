//! `Mod` moves a note's own pitch, gain and place.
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
    let (l, _) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Mod { on: Fm, rate: 1, depth: 1/4 }");
    let p = pitch_track(&l[24_000..168_000], 2_400);
    let lo = p.iter().cloned().fold(f64::MAX, f64::min);
    let hi = p.iter().cloned().fold(0.0, f64::max);
    assert!(hi - lo > 60.0, "the pitch should swing: {lo:.0}..{hi:.0} Hz");
    assert!(lo > 140.0 && hi < 300.0, "and stay near 220: {lo:.0}..{hi:.0} Hz");
}

#[test]
fn fa_modulation_is_in_hz() {
    // Same swing as above, written in Hz instead of as a ratio of f.
    let (l, _) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Mod { on: Fa, rate: 1, depth: 55 }");
    let p = pitch_track(&l[24_000..168_000], 2_400);
    let lo = p.iter().cloned().fold(f64::MAX, f64::min);
    let hi = p.iter().cloned().fold(0.0, f64::max);
    assert!(hi - lo > 60.0, "{lo:.0}..{hi:.0} Hz");
}

#[test]
fn gm_modulation_is_tremolo() {
    let flat = render("Sine | Lm 4 | AD(1/32, 1/8, 2)").0;
    let trem = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Mod { on: Gm, rate: 2, depth: 1/2 }").0;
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
    let (l, r) = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Mod { on: Pa, rate: 1, depth: 1 }");
    // Left and right take turns being louder.
    let lt = rms_track(&l[24_000..168_000], 2_400);
    let rt = rms_track(&r[24_000..168_000], 2_400);
    let diff: Vec<f64> = lt.iter().zip(&rt).map(|(a, b)| a - b).collect();
    assert!(diff.iter().cloned().fold(0.0, f64::max) > 0.01, "leans left somewhere");
    assert!(diff.iter().cloned().fold(f64::MAX, f64::min) < -0.01, "and right somewhere");
}

#[test]
fn modulations_stack_and_compose_down_the_pipe() {
    // Two `Mod`s concatenate the way filters do, and one written on a def
    // reaches the notes it is piped into.
    let src = format!(
        "{HEAD}wobble = {{ Mod {{ on: Fm, rate: 1, depth: 1/8 }} }}\n\
         main = {{ Sine | Lm 4 | AD(1/32, 1/8, 2) | wobble | Mod {{ on: Fm, rate: 1, depth: 1/8 }} }}\n"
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
    assert_eq!(ops[0][0].modulations.len(), 2, "both survive to the render op");

    // Two eighths in phase swing the same as one quarter.
    let two = render_from_voices(renderables_to_render_voices(ops)).l_buffer;
    let one = render("Sine | Lm 4 | AD(1/32, 1/8, 2) | Mod { on: Fm, rate: 1, depth: 1/4 }").0;
    let spread = |b: &[f64]| {
        let p = pitch_track(&b[24_000..168_000], 2_400);
        p.iter().cloned().fold(0.0, f64::max) - p.iter().cloned().fold(f64::MAX, f64::min)
    };
    assert!(
        (spread(&two) - spread(&one)).abs() < 12.0,
        "stacked {:.0} vs single {:.0}",
        spread(&two),
        spread(&one)
    );
}
