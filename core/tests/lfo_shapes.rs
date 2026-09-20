//! `Env`, `Table` and `Fn`: a wave is any pure function of its clock.
//!
//! Language-level — parse `.socool`, render, measure.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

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

/// Amplitude over a tenth of a second starting at `t`.
fn amp(v: &[f64], t: f64) -> f64 {
    let a = (t * 48_000.0) as usize;
    let w = &v[a..a + 4_800];
    (w.iter().map(|x| x * x).sum::<f64>() / w.len() as f64).sqrt() * 2f64.sqrt()
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * b.abs().max(1e-9)
}

const NOTE: &str = "Sine | Fm 1 | Gm 1/2 | Lm 4";

/// `Env [-1, 1, -1]` over a four-second cycle on the note clock: nothing at
/// 0, full at 2, nothing at 4 — and the rest that follows CONTINUES the
/// note's clock past the cycle's end, where the last point holds. One shot.
#[test]
fn env_is_a_one_shot_that_holds_its_last_point() {
    let plain = amp(&render(NOTE), 2.0);
    let l = render(&format!(
        "Seq [{NOTE} | Gm Lfo {{ base: 1/2, depth: 1/2, shape: Env [-1, 1, -1], rate: 1/4, clock: Note }}, Silence 1 | Lm 2]"
    ));
    assert!(close(amp(&l, 1.95), plain, 0.03), "peak {:.4} vs {plain:.4}", amp(&l, 1.95));
    assert!(close(amp(&l, 0.95), plain / 2.0, 0.05), "half way up {:.4}", amp(&l, 0.95));
    assert!(amp(&l, 5.0) < plain * 0.01, "held at the last point through the rest: {:.4}", amp(&l, 5.0));
}

/// The same points as a `Table` are periodic: a rest at 4 is a fresh peak
/// at 6, because the shape wraps.
#[test]
fn table_is_the_same_points_made_periodic() {
    let l = render(&format!(
        "{NOTE} | Lm 3 | Gm Lfo {{ base: 1/2, depth: 1/2, shape: Table [-1, 1], rate: 1/4 }}"
    ));
    // Two points: -1 at 0, 1 at 2, back to -1 at 4, 1 again at 6.
    assert!(amp(&l, 0.05) < 0.02, "trough at 0: {:.4}", amp(&l, 0.05));
    let at2 = amp(&l, 1.95);
    let at6 = amp(&l, 5.95);
    assert!(at2 > 0.05 && close(at6, at2, 0.05), "peaks at 2 and 6: {at2:.4} {at6:.4}");
    assert!(amp(&l, 3.95) < 0.02, "trough at 4: {:.4}", amp(&l, 3.95));
}

/// `Fn` on the phase: `2 * x - 1` is the saw, and renders as the saw.
#[test]
fn a_function_of_the_phase_is_a_wave() {
    let saw = render(&format!("{NOTE} | Fa Lfo {{ rate: 1/2, depth: 20, shape: Saw }}"));
    let f = render(&format!("{NOTE} | Fa Lfo {{ rate: 1/2, depth: 20, shape: Fn `2 * x - 1` }}"));
    let diff = saw.iter().zip(&f).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(diff < 1e-9, "a function that is the saw renders as the saw: max diff {diff}");
}

/// `t` is seconds on the clock, so a function can shape time itself.
#[test]
fn a_function_can_read_seconds() {
    let l = render(&format!("{NOTE} | Gm Lfo {{ base: 1/2, depth: 1/2, shape: Fn `1 - 2 * exp(-t)`, rate: 1 }}"));
    // 1 - 2e^-t: -1 at t=0 (silent), rising toward 1 (full).
    assert!(amp(&l, 0.02) < 0.02, "silent at the start: {:.4}", amp(&l, 0.02));
    let plain = amp(&render(NOTE), 3.5);
    assert!(close(amp(&l, 3.5), plain * (1.0 - 3.5f64.exp().recip()), 0.05), "{:.4}", amp(&l, 3.5));
}

#[test]
fn a_bad_function_is_a_parse_error_that_says_where() {
    let err = try_render(&format!("{NOTE} | Gm Lfo {{ base: 1, depth: 1/2, shape: Fn `sin(x`, rate: 1 }}")).unwrap_err();
    assert!(err.contains("expected `)`"), "{err}");
    let err = try_render(&format!("{NOTE} | Gm Lfo {{ base: 1, depth: 1/2, shape: Fn `foo(x)`, rate: 1 }}")).unwrap_err();
    assert!(err.contains("unknown name `foo`"), "{err}");
}

#[test]
fn a_bus_stage_takes_every_shape_on_either_clock() {
    assert!(try_render(&format!("{NOTE} | Delay {{ time: Lfo {{ base: 1/4, rate: 1, depth: 1/16, shape: Env [0, 1] }} }}")).is_ok());
    assert!(try_render(&format!("{NOTE} | Delay {{ time: Lfo {{ base: 1/4, rate: 1, depth: 1/16, shape: Env [0, 1], clock: Note }} }}")).is_ok());
    assert!(try_render(&format!("{NOTE} | Delay {{ time: Lfo {{ base: 1/4, rate: 1, depth: 1/16, shape: Tri }} }}")).is_ok());
}

/// Two functions on one line are two functions. The backtick token used to
/// be greedy and ran from the first backtick to the last on the line.
#[test]
fn two_functions_on_one_line_are_two_functions() {
    let l = render("Sine | Fm 1 | Gm 1/2 | Lm 2 | Xa Lfo { depth: 1, rate: 1, shape: Fn `sin(tau * x)` } | Za Lfo { depth: 1, rate: 1, shape: Fn `cos(tau * x)` } | Binaural");
    assert!(amp(&l, 1.0) > 0.01);
}

/// `Steps` holds each value for its share of the cycle: a gate pattern is
/// exactly on or exactly off, with no glide between.
#[test]
fn steps_are_held() {
    let plain = render(NOTE);
    let l = render(&format!("{NOTE} | Gm Lfo {{ base: 1/2, depth: 1/2, shape: Steps [1, -1, -1, 1], rate: 1/4 }}"));
    // 4 steps of 1 s: on, off, off, on. Compared at the same instant, because
    // the plain note's own gain ramps across the op.
    assert!(close(amp(&l, 0.45), amp(&plain, 0.45), 0.03), "on {:.4} vs {:.4}", amp(&l, 0.45), amp(&plain, 0.45));
    assert!(amp(&l, 1.45) < 0.01, "off {:.4}", amp(&l, 1.45));
    assert!(amp(&l, 2.45) < 0.01, "off {:.4}", amp(&l, 2.45));
    assert!(close(amp(&l, 3.45), amp(&plain, 3.45), 0.03), "on {:.4} vs {:.4}", amp(&l, 3.45), amp(&plain, 3.45));
}
