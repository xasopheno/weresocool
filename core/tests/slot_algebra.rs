//! A slot is one value: a constant plus the sum of its terms, applied once.
//!
//! `Gm Lfo{…} | Gm Lfo{…}` is three terms after the multiply law distributes
//! it — two linear and one cross term — and they SUM. Rendering them as a
//! product, or letting the modulated gain of one block seed the ramp of the
//! next, both put a window far above its written height. Measured amplitudes
//! against the unmodulated note, at the LFO's peak, zero and trough.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

fn render(body: &str) -> Vec<f64> {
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
    render_from_voices(renderables_to_render_voices(renderables)).l_buffer
}

/// Amplitude over a tenth of a second starting at `t`.
fn amp(v: &[f64], t: f64) -> f64 {
    let a = (t * 48_000.0) as usize;
    let w = &v[a..a + 4_800];
    (w.iter().map(|x| x * x).sum::<f64>() / w.len() as f64).sqrt() * 2f64.sqrt()
}

/// A triangle of period 13 s, phase 3/4: -1 at t = 0, 0 at 3.25, +1 at 6.5.
const WIN: &str = "Gm Lfo { base: 1/2, depth: 1/2, shape: Tri, phase: 3/4, rate: 1/13 }";
const NOTE: &str = "Sine | Fm 1 | Gm 1/2 | Lm 14";

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * b.abs().max(1e-9)
}

#[test]
fn one_window_peaks_at_the_written_gain() {
    let plain = amp(&render(NOTE), 6.45);
    let one = render(&format!("{NOTE} | {WIN}"));
    assert!(close(amp(&one, 6.45), plain, 0.03), "peak {:.4} vs {plain:.4}", amp(&one, 6.45));
    assert!(close(amp(&one, 3.2), plain / 2.0, 0.05), "half {:.4} vs {:.4}", amp(&one, 3.2), plain / 2.0);
    assert!(amp(&one, 12.95) < plain * 0.02, "trough {:.4}", amp(&one, 12.95));
}

#[test]
fn two_windows_multiply_to_a_squared_window() {
    let plain = amp(&render(NOTE), 6.45);
    let two = render(&format!("{NOTE} | {WIN} | {WIN}"));
    assert!(close(amp(&two, 6.45), plain, 0.03), "peak {:.4} vs {plain:.4}", amp(&two, 6.45));
    assert!(close(amp(&two, 3.2), plain / 4.0, 0.08), "quarter {:.4} vs {:.4}", amp(&two, 3.2), plain / 4.0);
}

#[test]
fn a_window_and_a_vibrato_do_not_disturb_each_other() {
    // A gain window with an unrelated frequency term on the same note: the
    // gain at the window's peak is still the written gain.
    let plain = amp(&render(NOTE), 6.45);
    let both = render(&format!("{NOTE} | {WIN} | Fm Lfo {{ base: 1, rate: 5, depth: 1/100 }}"));
    assert!(close(amp(&both, 6.45), plain, 0.03), "peak {:.4} vs {plain:.4}", amp(&both, 6.45));
}


/// `Gm Lfo { base: 0, … }`: the written gain is zero, so the wave IS the gain
/// — at the point's unit gain, from the first sample, with no attack ramp of
/// its own. `Env [1, 0]` over two seconds on the note clock is a two-second
/// fade from full.
#[test]
fn a_gain_wave_with_base_zero_is_the_whole_gain() {
    let plain = render("Sine | Fm 1 | Gm 1/2 | Lm 4");
    let full = amp(&plain, 3.0);
    let w = render("Sine | Fm 1 | Gm 1/2 | Gm Lfo { base: 0, depth: 1, shape: Env [1, 0], rate: 1/2, clock: Note } | Lm 2");
    assert!(close(amp(&w, 0.05), full * 0.95, 0.06), "full at once: {:.4} vs {:.4}", amp(&w, 0.05), full * 0.95);
    assert!(close(amp(&w, 0.95), full * 0.5, 0.06), "half at one second: {:.4} vs {:.4}", amp(&w, 0.95), full * 0.5);
    assert!(amp(&w, 1.9) < full * 0.08, "gone at two: {:.4}", amp(&w, 1.9));
}

/// The rest after it carries the wave on, at its last point: silent.
#[test]
fn a_base_zero_note_rests_where_its_wave_left_it() {
    let l = render("Seq [Sine | Fm 1 | Gm 1/2 | Gm Lfo { base: 0, depth: 1, shape: Env [1, 0], rate: 1/2, clock: Note } | Lm 2, Silence 1 | Lm 1]");
    assert!(amp(&l, 2.5) < 0.005, "{:.4}", amp(&l, 2.5));
}

/// A periodic wave at `base: 0` is the unit gain times the wave: at its
/// peak it stands where the relative form stands at its wave's zero.
#[test]
fn base_zero_and_base_half_agree() {
    let rel = render("Sine | Fm 1 | Gm 1/2 | Lm 4 | Gm Lfo { base: 1/2, depth: 1/2, shape: Tri, phase: 3/4, rate: 1/13 }");
    let abs = render("Sine | Fm 1 | Gm 1/2 | Lm 4 | Gm Lfo { base: 0, depth: 1/2, shape: Tri, rate: 1/13 }");
    // Relative: g·(1/2)(1 + T), T = 0 at 3.25 s. Absolute: g·(1/2)·T', T' = 1 at 3.25 s.
    let (a, b) = (amp(&rel, 3.2), amp(&abs, 3.2));
    assert!(close(a, b, 0.05), "{a:.4} vs {b:.4}");
    assert!(b > 0.02, "the base-zero note sounds: {b:.4}");
}
