//! The bus effects must sound the same offline and live.
//!
//! `render_from_voices` (print) and `AudioEngine::render` (play/watch, the
//! DAW) share one `BusTree`, fed per-op segments and a piece clock, so at
//! the same block size their output is bit-identical — including the tail
//! that keeps rendering after the last note. Block size itself still leaks
//! into voice synthesis (see `instrument/tests/buffer_size_changes_the_sound.rs`),
//! which is why both sides here use the same buffer.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_core::manager::{RenderManager, RenderManagerSettings};
use weresocool_instrument::renderable::{nf_to_vec_renderable, render_voice::RenderVoice};
use weresocool_instrument::{Offset, renderables_to_render_voices};
use weresocool_shared::Settings;

const PIECE: &str = "../src/testing/snapshot_tests/bus_effects.socool";
const PLAIN_PIECE: &str = "../src/testing/snapshot_tests/render_op.socool";

fn voices() -> Vec<RenderVoice> {
    voices_of(PIECE)
}

fn voices_of(piece: &str) -> Vec<RenderVoice> {
    let (nf, basis, mut defs) = match InputType::Filename(piece)
        .make(RenderType::NfBasisAndTable, None)
        .expect("piece parses")
    {
        RenderReturn::NfBasisAndTable(nf, basis, defs) => (nf, basis, defs),
        _ => unreachable!(),
    };
    let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    renderables_to_render_voices(renderables)
}

fn trim_trailing_silence(v: &mut Vec<f64>) {
    while v.last().is_some_and(|x| x.abs() < 1e-9) {
        v.pop();
    }
}

/// `Settings::init` lets config files override the buffer size, so read
/// back what actually applies and drive the live path with the same block.
fn init_settings() -> (f64, usize) {
    Settings::init(48_000.0, 1024);
    let s = Settings::global();
    (s.sample_rate, s.buffer_size)
}

#[test]
fn offline_and_live_renders_match_sample_for_sample() {
    let (sample_rate, buffer) = init_settings();

    let offline = render_from_voices(voices());

    let settings = RenderManagerSettings {
        sample_rate,
        buffer_size: buffer,
    };
    let mut rm = RenderManager::init(None, None, false, Some(settings));
    rm.push_render(voices(), false);
    let mut live = weresocool_instrument::StereoWaveform::new(0);
    while let Some((sw, _ramp, _ops)) = rm.read(buffer, Offset::default()) {
        live.append(sw);
    }

    // The bus is a per-sample machine on a shared piece clock, so the two
    // drivers agree exactly while notes sound. Deep in the tail the tree
    // drops nodes whose output has been below 1e-7 for two seconds, and
    // that decision is made per block; the drivers split the final partial
    // block differently, so a node can be dropped one block apart. Compare
    // to well below audibility instead of bit-for-bit there.
    const TOLERANCE: f64 = 1e-6;
    let (mut ol, mut or, mut ll, mut lr) = (
        offline.l_buffer,
        offline.r_buffer,
        live.l_buffer,
        live.r_buffer,
    );
    for v in [&mut ol, &mut or, &mut ll, &mut lr] {
        while v.last().is_some_and(|x| x.abs() < TOLERANCE) {
            v.pop();
        }
    }
    assert!(
        ol.len() > buffer * 4,
        "offline rendered something substantial"
    );
    assert!(
        ol.len().abs_diff(ll.len()) <= buffer,
        "lengths differ by more than a block: offline {} live {}",
        ol.len(),
        ll.len()
    );
    // Each channel is trimmed to its OWN trailing silence, so the four can end
    // at four different samples. Compare across the shortest of them.
    let n = ol.len().min(or.len()).min(ll.len()).min(lr.len());
    let mut first_inexact = None;
    for i in 0..n {
        assert!(
            (ol[i] - ll[i]).abs() < TOLERANCE && (or[i] - lr[i]).abs() < TOLERANCE,
            "sample {i}: offline {} vs live {}",
            ol[i],
            ll[i]
        );
        if first_inexact.is_none() && (ol[i] != ll[i] || or[i] != lr[i]) {
            first_inexact = Some(i);
        }
    }
    // And exactly equal for as long as any voice is sounding.
    let note_samples = (2.0 * sample_rate) as usize;
    assert!(
        first_inexact.is_none_or(|i| i > note_samples),
        "drivers diverged at sample {:?}, before the notes ended",
        first_inexact
    );
}

/// Control: the same comparison on a piece with NO effects. If this
/// differs, the gap is in voice synthesis between the two drivers, not in
/// the bus.
#[test]
fn control_without_effects() {
    let (sample_rate, buffer) = init_settings();
    let offline = render_from_voices(voices_of(PLAIN_PIECE));
    let settings = RenderManagerSettings {
        sample_rate,
        buffer_size: buffer,
    };
    let mut rm = RenderManager::init(None, None, false, Some(settings));
    rm.push_render(voices_of(PLAIN_PIECE), false);
    let mut live = weresocool_instrument::StereoWaveform::new(0);
    while let Some((sw, _ramp, _ops)) = rm.read(buffer, Offset::default()) {
        live.append(sw);
    }
    let first_diff = offline
        .l_buffer
        .iter()
        .zip(&live.l_buffer)
        .position(|(a, b)| a != b);
    eprintln!(
        "control: untrimmed offline {} live {} first diff {:?}",
        offline.l_buffer.len(),
        live.l_buffer.len(),
        first_diff
    );
    if let Some(i) = first_diff {
        eprintln!("offline[{i}..] = {:?}", &offline.l_buffer[i..i + 3]);
        eprintln!("live[{i}..]    = {:?}", &live.l_buffer[i..i + 3]);
    }
    assert_eq!(
        first_diff, None,
        "plain path differs between offline and live"
    );
}

#[test]
fn the_tail_outlives_the_last_note() {
    init_settings();
    let v = voices();
    let note_samples: usize = v[0].ops.iter().map(|op| op.samples).sum();
    let out = render_from_voices(v);
    let mut l = out.l_buffer;
    trim_trailing_silence(&mut l);
    assert!(
        l.len() > note_samples + 4_800,
        "reverb/delay tail should extend past the written notes: {} vs {}",
        l.len(),
        note_samples
    );
}
