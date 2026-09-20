//! The mic as values: they compose like any other value. Every op that
//! takes a value takes the mic, and what it makes is what the ring says.

use weresocool_core::interpretable::InputType;
use weresocool_core::manager::{prepare_live, RenderManager};
use weresocool_shared::{ParamTable, Settings, MIC_F, MIC_G, MIC_ON};

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// `blocks` of 1024 of the left channel, the mic hearing `ratio` at level 1
/// from the start.
fn hear(body: &str, ratio: f64, blocks: usize) -> Vec<f64> {
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}{body}");
    let mut rm = RenderManager::init(None, None, false, None);
    let p = prepare_live(InputType::Language(&src), None).expect("parses");
    rm.adopt_surface(p.surface.clone());
    let t = ParamTable::global();
    t.set(MIC_F, ratio);
    t.set(MIC_G, 1.0);
    t.set(MIC_ON, 1.0);
    rm.push_render(p.voices, false);
    let mut out = Vec::new();
    for _ in 0..blocks {
        let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
        out.extend_from_slice(&sw.l_buffer);
    }
    for s in [MIC_F, MIC_G, MIC_ON] {
        t.set(s, 0.0);
    }
    out
}

fn hz(x: &[f64]) -> f64 {
    let crossings = x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f64;
    crossings / 2.0 / (x.len() as f64 / 48_000.0)
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < b * 0.04, "{what}: {a} Hz, wanted {b}");
}

#[test]
fn the_mic_transposes_like_any_value() {
    let _serial = serial();
    // A fifth heard (330 Hz); an octave written on top of it.
    let out = hear("horn = { Saw | Fm Mic.f | Gm Mic.g }\nmain = { horn | Fm 2 | Lm 2 }\n", 1.5, 24);
    near(hz(&out[4 * 1024..]), 660.0, "Fm 2 on the horn");
}

#[test]
fn a_function_takes_the_mic_as_an_argument_rides() {
    let _serial = serial();
    let out = hear("part(k) = { Saw | Fm k * Mic.f | Gm Mic.g }\nmain = { part(3/2) | Lm 2 }\n", 1.5, 24);
    near(hz(&out[4 * 1024..]), 495.0, "part(3/2)");
}

#[test]
fn a_seq_of_transpositions_walks_the_note_played() {
    let _serial = serial();
    // Two quarter-second steps, twice: the note, then its octave.
    let out = hear("horn = { Saw | Fm Mic.f | Gm Mic.g }\nmain = { Seq [horn, horn | Fm 2] | Lm 1/4 | Repeat 2 }\n", 1.5, 48);
    let step = 12 * 1024;
    near(hz(&out[2 * 1024..step - 1024]), 330.0, "first step");
    near(hz(&out[step + 2 * 1024..2 * step - 1024]), 660.0, "second step");
    near(hz(&out[2 * step + 2 * 1024..3 * step - 1024]), 330.0, "third step");
}

#[test]
fn a_cell_steps_over_the_note_played() {
    let _serial = serial();
    let out = hear("main = { Saw | Fm [1, 2] * Mic.f | Gm Mic.g | Lm 1/4 | Repeat 2 }\n", 1.5, 48);
    let step = 12 * 1024;
    near(hz(&out[2 * 1024..step - 1024]), 330.0, "cell 1");
    near(hz(&out[step + 2 * 1024..2 * step - 1024]), 660.0, "cell 2");
}

#[test]
fn an_fn_gate_reads_the_mic_through_a_named_value() {
    let _serial = serial();
    // Sounds below f, silent above it.
    let body = "pitch = Mic.f\nmain = { Saw | Fm Mic.f | Gm Lfo { base: 1, rate: 1, depth: 1, shape: Fn `step(pitch, 1) - 1` } | Lm 2 }\n";
    let below = hear(body, 0.75, 24);
    let above = hear(body, 1.5, 24);
    assert!(rms(&below[4 * 1024..]) > 0.005, "below f it sounds: {}", rms(&below[4 * 1024..]));
    assert_eq!(rms(&above[4 * 1024..]), 0.0, "above f it is silent");
}

#[test]
fn a_filter_cutoff_and_a_level_ride_the_mic() {
    let _serial = serial();
    // The same noise, a bandpass on the mic's pitch times four: the louder
    // the mic, the louder; a different pitch, a different colour.
    let body = "main = { Noise | Gm Mic.g | Filter { cutoff: 4 * Mic.f, res: 9/10 } | Lm 2 }\n";
    let a = hear(body, 1.0, 24);
    let b = hear(body, 2.0, 24);
    assert!(rms(&a[4 * 1024..]) > 0.001, "noise through the filter sounds");
    assert!(hz(&b[4 * 1024..]) > hz(&a[4 * 1024..]) * 1.3, "a higher note is a higher colour: {} vs {}", hz(&b[4 * 1024..]), hz(&a[4 * 1024..]));
}
