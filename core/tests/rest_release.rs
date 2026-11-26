//! A rest is the release of the note before it.
//!
//! The voice renders a note's tail under the op that FOLLOWS it. So a rest has
//! to be that note's space — its placement, its bus chain, its filters, its
//! modulations — and has to keep the note's own clock running, or the tail
//! comes out somewhere else at some other gain.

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

fn peak(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// A note sixteen units away releases into a rest. The tail must still be
/// sixteen units away: it used to be rendered unplaced, with no distance law
/// at all, and came out seventeen times louder than the note it was the end of.
#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn a_far_note_releases_far() {
    let l = render("Seq [Sine | Fm 1/4 | Za 16 | Binaural | Lm 1, Silence 1 | Lm 1]");
    let (note, rest) = (peak(&l[..48_000]), peak(&l[48_000..]));
    assert!(rest <= note, "the release is louder than the note: {rest:.4} > {note:.4}");
}

/// A `clock: Note` square on the gain is up for the first half of its period
/// and down for the second. A two-second note under a four-second square is
/// up throughout; the rest that follows must be DOWN — the clock continues.
/// It used to restart, and the note's fade-out ran at full gain.
#[test]
fn a_note_clock_gain_continues_into_the_rest() {
    let l = render(
        "Seq [Sine | Fm 1/4 | Gm Lfo { base: 1/2, depth: 1/2, shape: Square, rate: 1/4, clock: Note } | Lm 2, Silence 1 | Lm 1]",
    );
    let (note, rest) = (peak(&l[48_000..96_000]), peak(&l[96_000..]));
    assert!(note > 0.2, "the note itself sounds: {note:.4}");
    assert!(rest < 0.01, "the rest should be silent, got {rest:.4}");
}

/// Two rests in a row: the second is still the same note's release, on the
/// same clock.
#[test]
fn rests_chain() {
    let l = render(
        "Seq [Sine | Fm 1/4 | Gm Lfo { base: 1/2, depth: 1/2, shape: Square, rate: 1/4, clock: Note } | Lm 2, Silence 1 | Lm 1/2, Silence 1 | Lm 1/2]",
    );
    assert!(peak(&l[96_000..]) < 0.01, "{:.4}", peak(&l[96_000..]));
}

/// An `AD` note decays to nothing by its last sample. Its rest has to start
/// from THAT — the gain the voice actually rendered — not from the note's
/// written gain. It used to restart from the written gain and fade from
/// there: a re-attack on the first block of every rest after every `AD` note,
/// one block wide, which at a live block size is a click.
#[test]
fn a_decayed_note_does_not_come_back_in_its_rest() {
    let l = render("Seq [Sine | Fm 5 | Gm 1/2 | Lm 1/2 | AD(1/16, 1/4, 1), Silence 1 | Lm 1]");
    let (note, rest) = (peak(&l[..24_000]), peak(&l[25_000..]));
    assert!(note > 0.02, "the note sounds: {note:.4}");
    assert!(rest < 0.01, "the rest should be silent after a decayed note, got {rest:.4}");
}

/// A pitch change is not a level change. Loudness normalisation differs
/// between the two notes; the second starts its ramp from the level the
/// first actually reached, so there is no step at the boundary.
#[test]
fn a_pitch_change_does_not_step_the_level() {
    let l = render("Seq [Sine | Fm 1/4 | Gm 1/2 | Lm 2, Sine | Fm 2 | Gm 1/2 | Lm 2]");
    // Around the boundary at 2 s: the largest sample-to-sample jump must be
    // no more than a 1 kHz sine's own slope at this level.
    let at = 96_000usize;
    let jump = l[at - 200..at + 200].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    let slope = 0.2 * std::f64::consts::TAU * 440.0 / 48_000.0;
    assert!(jump < slope * 1.5, "step at the boundary: {jump:.4} (slope {slope:.4})");
}
