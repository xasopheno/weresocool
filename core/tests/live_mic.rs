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

/// `blocks` of 1024, the mic hearing `ratio` from block `at` on.
fn hear_from(body: &str, ratio: f64, blocks: usize, at: usize) -> Vec<f64> {
    Settings::init(48_000.0, 1024);
    // The history is one per process: a lagged voice must not hear the
    // test before this one.
    weresocool_shared::History::global().reset();
    let src = format!("{HEAD}{body}");
    let mut rm = RenderManager::init(None, None, false, None);
    let p = prepare_live(InputType::Language(&src), None).expect("parses");
    rm.adopt_surface(p.surface.clone());
    let t = ParamTable::global();
    for s in [MIC_F, MIC_G, MIC_ON] {
        t.set(s, 0.0);
    }
    rm.push_render(p.voices, false);
    let mut out = Vec::new();
    for block in 0..blocks {
        if block == at {
            t.set(MIC_F, ratio);
            t.set(MIC_G, 1.0);
            t.set(MIC_ON, 1.0);
        }
        let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
        out.extend_from_slice(&sw.l_buffer);
    }
    for s in [MIC_F, MIC_G, MIC_ON] {
        t.set(s, 0.0);
    }
    out
}

#[test]
fn a_lagged_point_hears_the_mic_that_much_later() {
    let _serial = serial();
    // A note that hears the mic 1/4 l lag: 12000 samples, near 12 blocks.
    let body = "main = { Saw | Fm Mic.f | Gm Mic.g | Lag 1/4 | Lm 2 }\n";
    let out = hear_from(body, 1.5, 40, 10);
    let block = |i: usize| &out[i * 1024..(i + 1) * 1024];
    let plain = hear_from("main = { Saw | Fm Mic.f | Gm Mic.g | Lm 2 }\n", 1.5, 40, 10);
    assert!(rms(&plain[10 * 1024..11 * 1024]) > 0.0, "the plain voice sounds as soon as the mic does");
    assert_eq!(rms(&out[..21 * 1024]), 0.0, "the lagged one is silent for 1/4 l after");
    let first = (10..40).find(|&i| rms(block(i)) > 0.0).unwrap();
    assert!((21..=22).contains(&first), "it starts 1/4 l after the mic did: block {first}");
    near(hz(&out[24 * 1024..40 * 1024]), 330.0, "at the pitch heard");
    // And from then on it is the plain voice: the mic it hears is the mic
    // of a beat ago, but its envelope is its own, on its own clock, so the
    // two are at the same level at the same time.
    for i in 24..40 {
        let a = rms(block(i));
        let b = rms(&plain[i * 1024..(i + 1) * 1024]);
        assert!((a - b).abs() < b * 0.1, "block {i}: lagged {a} vs plain {b}");
    }
}

#[test]
fn a_print_hears_the_mic_hold_f_and_lag_is_the_same_note() {
    use weresocool_core::generation::{RenderReturn, RenderType};
    use weresocool_core::interpretable::Interpretable;
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let print = |body: &str| {
        let src = format!("{HEAD}{body}");
        match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect("parses") {
            RenderReturn::StereoWaveform(sw) => sw.l_buffer,
            _ => unreachable!(),
        }
    };
    // In a print the mic holds f at a level of 1.
    let mic = print("main = { Saw | Fm Mic.f | Gm Mic.g | Lm 1 }\n");
    let written = print("main = { Saw | Fm 1 | Gm 1 | Lm 1 }\n");
    let differ = |a: &[f64], b: &[f64]| a.len() != b.len() || a.iter().zip(b).any(|(x, y)| x != y);
    assert!(!differ(&mic, &written), "a print of a mic piece is the piece at f");
    // And nothing changes when it is heard lag: the past is the present.
    let lagged = print("main = { Saw | Fm Mic.f | Gm Mic.g | Lag 1/2 | Lm 1 }\n");
    let n = lagged.iter().zip(&written).filter(|(x, y)| x != y).count();
    assert!(!differ(&lagged, &written), "a print of a lagged mic piece is the same: {n} of {} samples differ", written.len());
}
