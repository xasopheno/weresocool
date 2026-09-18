//! `Lowpass { cutoff: 30, q: 1 }`: a voice filter is a block like every other
//! op, its parameters take an `Lfo`, and the old positional spelling is the
//! same filter.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

const HEAD: &str = "{ f: 110, l: 1, g: 1, p: 0 }\n";

fn try_render(body: &str) -> Result<Vec<f64>, String> {
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}main = {{ {body} }}\n");
    let (nf, basis, mut defs) = match InputType::Language(&src)
        .make(RenderType::NfBasisAndTable, None)
        .map_err(|e| format!("{e:?}"))?
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    Ok(render_from_voices(renderables_to_render_voices(renderables)).l_buffer)
}

fn render(body: &str) -> Vec<f64> {
    try_render(body).expect("parses")
}

/// How much of the signal in a window is high-frequency: the RMS of the first
/// difference over the RMS of the signal.
fn brightness(v: &[f64], t: f64) -> f64 {
    let a = (t * 48_000.0) as usize;
    let w = &v[a..a + 4_800];
    let rms = |x: &[f64]| (x.iter().map(|s| s * s).sum::<f64>() / x.len() as f64).sqrt();
    let d: Vec<f64> = w.windows(2).map(|p| p[1] - p[0]).collect();
    rms(&d) / rms(w).max(1e-12)
}

#[test]
fn the_old_spelling_is_the_new_spelling() {
    let old = render("Saw | Lowpass 4 1 | Lm 1");
    let new = render("Saw | Lowpass { cutoff: 4, q: 1 } | Lm 1");
    assert_eq!(old, new);
    let old = render("Saw | Bandpass 6 3 | Lm 1");
    let new = render("Saw | Bandpass { cutoff: 6, q: 3 } | Lm 1");
    assert_eq!(old, new);
}

#[test]
fn q_defaults_to_one() {
    assert_eq!(render("Saw | Highpass { cutoff: 4 } | Lm 1"), render("Saw | Highpass 4 1 | Lm 1"));
}

/// A cutoff on an `Env` from low to high, on the note clock: the note opens
/// up. Brightness at the end well above brightness at the start.
#[test]
fn a_cutoff_can_sweep() {
    let l = render("Saw | Lowpass { cutoff: Lfo { base: 12, depth: 10, shape: Env [-1, 1], rate: 1/2, clock: Note }, q: 1 } | Lm 2");
    let (dark, bright) = (brightness(&l, 0.3), brightness(&l, 1.85));
    assert!(bright > dark * 1.5, "opens: {dark:.4} → {bright:.4}");
    // And a constant filter at the end value matches the swept filter's end.
    let end = render("Saw | Lowpass { cutoff: 22, q: 1 } | Lm 2");
    let b_end = brightness(&end, 1.85);
    assert!((bright - b_end).abs() < b_end * 0.1, "sweep lands on 22: {bright:.4} vs {b_end:.4}");
}

#[test]
fn a_voice_filter_takes_any_shape_and_either_clock() {
    assert!(try_render("Saw | Lowpass { cutoff: Lfo { base: 8, depth: 4, shape: Fn `sin(tau * x)`, rate: 1 }, q: 1 } | Lm 1").is_ok());
    assert!(try_render("Saw | Lowpass { cutoff: Lfo { base: 8, depth: 4, shape: Steps [1, -1], rate: 1, clock: Note }, q: 1 } | Lm 1").is_ok());
}

#[test]
fn errors_name_the_filter() {
    let err = try_render("Saw | Lowpass { q: 1 } | Lm 1").unwrap_err();
    assert!(err.contains("Lowpass needs `cutoff`"), "{err}");
    let err = try_render("Saw | Bandpass { cutoff: 4, res: 1 } | Lm 1").unwrap_err();
    assert!(err.contains("unknown Bandpass key `res`"), "{err}");
}
