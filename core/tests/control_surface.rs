//! The control surface, from source to samples.
//!
//! Promotion is sound-neutral by construction: a knob at its init is a
//! zero term. An offline render seeds every knob from its written init, so
//! a print is what the source says whatever a live session left in the
//! table. And a turned knob reaches the sound.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_core::manager::{prepare_live, RenderManager};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::{ParamTable, Settings};

const HEAD: &str = "{ f: 220, l: 1, g: 1, p: 0 }\n";

/// The knob table is one per process, so these run one at a time.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// An offline render, the way `weresocool print` does it.
fn print(body: &str) -> (Vec<f64>, Vec<f64>) {
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}{body}");
    match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect("parses") {
        RenderReturn::StereoWaveform(sw) => (sw.l_buffer, sw.r_buffer),
        _ => unreachable!(),
    }
}

fn same(a: &str, b: &str) {
    let x = print(a);
    let y = print(b);
    assert_eq!(x.0.len(), y.0.len(), "same length\n a: {a}\n b: {b}");
    if let Some(i) = x.0.iter().zip(&y.0).position(|(p, q)| p != q) {
        let n = x.0.iter().zip(&y.0).filter(|(p, q)| p != q).count();
        panic!("must render identically: first differs at sample {i}: {} vs {} ({n} of {} differ)\n a: {a}\n b: {b}", x.0[i], y.0[i], x.0.len());
    }
    assert!(x.1 == y.1, "right channel differs\n a: {a}\n b: {b}");
}

const PIECE: &str = "pad = { Saw | Gm 2 | Lowpass { cutoff: 30, q: 1 } }\nshimmer = { Sine | Fm Lfo { base: 3/2, rate: 4, depth: 1/8 } | Gm 1/2 }\nhall = { Sine | Delay { time: 1/4, mix: 1/2 } | Lm 1/2 }\nmain = { Overlay [pad, shimmer, hall] | Lm 1/2 }\n";
const KNOBBED: &str = "gain = ^2\npad = { Saw | Gm gain | Lowpass { cutoff: 10 + 10 * gain, q: 1 } }\nshimmer = { Sine | Fm Lfo { base: 3/2, rate: ^4, depth: ^1/8 } | Gm gain / 4 }\nhall = { Sine | Delay Ctl { time: 1/4, mix: 1/2 } | Lm 1/2 }\nmain = { Overlay [pad, shimmer, hall] | Lm 1/2 }\n";

#[test]
fn a_knobbed_piece_renders_as_the_piece() {
    let _serial = serial();
    same(PIECE, KNOBBED);
}

#[test]
fn an_offline_render_ignores_what_a_live_session_left_in_the_table() {
    let _serial = serial();
    let body = KNOBBED.to_string();
    let first = print(&body);
    for slot in 0..8 {
        ParamTable::global().set(slot, 123.456);
    }
    let second = print(&body);
    assert!(first == second, "a print is what the source says");
}

#[test]
fn a_turned_knob_reaches_the_sound() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}pad = {{ Saw | Gm ^2 | Lm 1/4 }}\nmain = {{ pad }}\n");
    let render_at = |gain: f64| {
        let (nf, basis, mut defs) = match InputType::Language(&src).make(RenderType::NfBasisAndTable, None).expect("parses") {
            RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
            _ => unreachable!(),
        };
        let slot = defs.surface.find("pad.Gm").expect("the knob").slot;
        defs.surface.seed(ParamTable::global());
        ParamTable::global().set(slot, gain);
        let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
        render_from_voices(renderables_to_render_voices(renderables)).l_buffer
    };
    let at_init = render_at(2.0);
    let plain = {
        let src = format!("{HEAD}pad = {{ Saw | Gm 2 | Lm 1/4 }}\nmain = {{ pad }}\n");
        match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect("parses") {
            RenderReturn::StereoWaveform(sw) => sw.l_buffer,
            _ => unreachable!(),
        }
    };
    assert!(at_init == plain, "at init the knob is silent");
    let doubled = render_at(4.0);
    assert_eq!(doubled.len(), at_init.len());
    // Past the first grid point the whole voice is twice as loud: the knob
    // term is (4 − 2)/2 = 1 on top of the base 1.
    let (a, b) = (&at_init[2048..4096], &doubled[2048..4096]);
    let peak = a.iter().fold(0f64, |m, v| m.max(v.abs()));
    assert!(peak > 0.01, "something is playing");
    let max_err = a.iter().zip(b).map(|(x, y)| (2.0 * x - y).abs()).fold(0f64, f64::max);
    assert!(max_err < 1e-9, "twice as loud, exactly: max err {max_err}");
}

#[test]
fn adopting_a_surface_keeps_a_live_value_when_its_init_is_unchanged() {
    let _serial = serial();
    Settings::init_test();
    let mut rm = RenderManager::init(None, None, false, None);
    let prep = |body: &str| prepare_live(InputType::Language(&format!("{HEAD}{body}")), None).expect("parses");

    let a = prep("pad = { Saw | Gm ^2 | Lm 1/4 }\nmain = { pad }\n");
    assert!(a.total_samples > 0);
    let slot_a = a.surface.find("pad.Gm").unwrap().slot;
    rm.adopt_surface(a.surface.clone());
    assert_eq!(rm.params().get(slot_a), 2.0, "seeded from init");
    rm.params().set(slot_a, 3.0); // the composer turns it

    // A reload that adds a knob above it: the slot moves, the value follows.
    let b = prep("pad = { Saw | Lowpass { cutoff: ^30, q: 1 } | Gm ^2 | Lm 1/4 }\nmain = { pad }\n");
    let slot_b = b.surface.find("pad.Gm").unwrap().slot;
    assert_ne!(slot_a, slot_b);
    rm.adopt_surface(b.surface.clone());
    assert_eq!(rm.params().get(slot_b), 3.0, "same id, same init: the live value is kept");

    // A reload that changes the written value: the source wins.
    let c = prep("pad = { Saw | Gm ^5/2 | Lm 1/4 }\nmain = { pad }\n");
    rm.adopt_surface(c.surface.clone());
    assert_eq!(rm.params().get(c.surface.find("pad.Gm").unwrap().slot), 2.5);
    assert!(rm.surface().is_some());
    assert_eq!(rm.underruns(), 0);
}


#[test]
fn a_knob_on_a_bus_stage_reaches_the_sound() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}pad = {{ Saw | Lm 1/4 }}\nmain = {{ pad | Reverb {{ size: 3/4, damp: 1/2, mix: ^1/4 }} | Delay {{ time: ^1/8, mix: 1/2 }} }}\n");
    let render_with = |id: &str, v: f64| {
        let (nf, basis, mut defs) = match InputType::Language(&src).make(RenderType::NfBasisAndTable, None).expect("parses") {
            RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
            _ => unreachable!(),
        };
        defs.surface.seed(ParamTable::global());
        let slot = defs.surface.find(id).expect("the knob").slot;
        ParamTable::global().set(slot, v);
        let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
        render_from_voices(renderables_to_render_voices(renderables)).l_buffer
    };
    let dry = render_with("main.Reverb.mix", 0.25);
    let wet = render_with("main.Reverb.mix", 1.0);
    let n = dry.len().min(wet.len());
    let diff = dry[..n].iter().zip(&wet[..n]).filter(|(a, b)| a != b).count();
    assert!(diff > n / 2, "a wetter reverb changes most samples: {diff} of {n}");
    let short = render_with("main.Delay.time", 0.125);
    let long = render_with("main.Delay.time", 0.5);
    let n = short.len().min(long.len());
    let diff = short[..n].iter().zip(&long[..n]).filter(|(a, b)| a != b).count();
    assert!(diff > n / 4, "a longer delay changes the repeats: {diff} of {n}");
}

#[test]
fn the_live_engine_follows_a_knob_turned_mid_play() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}pad = {{ Saw | Gm ^1/2 | Lm 4 }}\nmain = {{ pad | Reverb {{ size: 3/4, damp: 1/2, mix: ^1/4 }} }}\n");
    let run = |turn: Option<(&str, f64)>| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Language(&src), None).expect("parses");
        rm.adopt_surface(p.surface.clone());
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for block in 0..40 {
            if block == 20 {
                if let Some((id, v)) = turn {
                    ParamTable::global().set(p.surface.find(id).unwrap().slot, v);
                }
            }
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out
    };
    let plain = run(None);
    for (id, v) in [("main.Reverb.mix", 1.0), ("pad.Gm", 2.0)] {
        let turned = run(Some((id, v)));
        let before: usize = plain[..20 * 1024].iter().zip(&turned[..20 * 1024]).filter(|(a, b)| a != b).count();
        let after: usize = plain[21 * 1024..].iter().zip(&turned[21 * 1024..]).filter(|(a, b)| a != b).count();
        assert_eq!(before, 0, "{id}: nothing changes before the turn");
        assert!(after > 1024, "{id}: the turn is heard live: {after} samples differ after it");
    }
}

#[test]
fn knobs_socool_knobs_are_heard_live() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../knobs.socool");
    let run = |turn: Option<(&str, f64)>| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Filename(path), None).expect("parses");
        rm.adopt_surface(p.surface.clone());
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for block in 0..60 {
            if block == 30 {
                if let Some((id, v)) = turn {
                    ParamTable::global().set(p.surface.find(id).unwrap().slot, v);
                }
            }
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out
    };
    let plain = run(None);
    for (id, v) in [("bloom", 1.0), ("pulse.Delay.mix", 1.0), ("pad.Lowpass.q", 8.0)] {
        let turned = run(Some((id, v)));
        let after: usize = plain[31 * 1024..].iter().zip(&turned[31 * 1024..]).filter(|(a, b)| a != b).count();
        let energy: f64 = plain[31 * 1024..].iter().zip(&turned[31 * 1024..]).map(|(a, b)| (a - b).powi(2)).sum();
        assert!(after > 1024 && energy > 1e-3, "{id}: {after} samples differ, diff energy {energy}");
    }
}

#[test]
fn a_pushed_render_under_loop_play_starts_now_when_taken() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let mut looping = Settings::global().clone();
    looping.loop_play = true;
    looping.set();
    let mut rm = RenderManager::init(None, None, false, None);
    let load = |body: &str| prepare_live(InputType::Language(&format!("{HEAD}{body}")), None).expect("parses");
    let a = load("main = { Saw | Gm 1/2 | Lm 4 }\n");
    rm.adopt_surface(a.surface.clone());
    rm.push_render(a.voices, false);
    for _ in 0..10 {
        rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
    }
    assert!(rm.samples_processed() >= 10 * 1024);
    let b = load("main = { Sine | Gm 1/2 | Lm 4 }\n");
    rm.adopt_surface(b.surface.clone());
    rm.push_render(b.voices, false);
    // Not taken yet: loop play waits for the end of the current loop…
    rm.take_next_render();
    // …so the host takes it. Playhead at the top.
    assert_eq!(rm.samples_processed(), 0);
    let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
    assert!(sw.l_buffer.iter().any(|v| *v != 0.0));
    assert_eq!(rm.samples_processed(), 1024);
    let mut plain = Settings::global().clone();
    plain.loop_play = false;
    plain.set();
}

#[test]
fn taking_a_render_crossfades_from_the_old_one() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let load = |body: &str| prepare_live(InputType::Language(&format!("{HEAD}{body}")), None).expect("parses");
    let a_src = "main = { Saw | Gm 1/2 | Lm 4 }\n";
    let b_src = "main = { Sine | Fm 3/2 | Gm 1/2 | Lm 4 }\n";
    let read = |rm: &mut RenderManager| rm.read(1024, weresocool_instrument::Offset::default()).expect("audio").0.l_buffer;
    // A alone, 12 blocks.
    let mut rm = RenderManager::init(None, None, false, None);
    rm.push_render(load(a_src).voices, false);
    let a: Vec<f64> = (0..12).flat_map(|_| read(&mut rm)).collect();
    // B alone from its top, 4 blocks.
    let mut rm = RenderManager::init(None, None, false, None);
    rm.push_render(load(b_src).voices, false);
    let b: Vec<f64> = (0..4).flat_map(|_| read(&mut rm)).collect();
    // A for 8 blocks, then B taken with a crossfade.
    let mut rm = RenderManager::init(None, None, false, None);
    rm.push_render(load(a_src).voices, false);
    for _ in 0..8 {
        read(&mut rm);
    }
    rm.push_render(load(b_src).voices, false);
    rm.take_next_render();
    let x: Vec<f64> = (0..4).flat_map(|_| read(&mut rm)).collect();
    // The first sample continues A exactly; by the end of the fade it is B.
    assert_eq!(x[0], a[8 * 1024], "no step at the switch");
    assert!((x[1] - a[8 * 1024 + 1]).abs() < 1e-3);
    assert_eq!(x[3000], b[3000], "after the fade, the new render alone");
    // Halfway, both are in it.
    let mid = 1024;
    let expect = a[8 * 1024 + mid] * 0.5 + b[mid] * 0.5;
    assert!((x[mid] - expect).abs() < 1e-9, "halfway: {} vs {expect}", x[mid]);
}

#[test]
fn a_named_knob_reaches_everything_that_uses_it_live() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}wreck = ^0 {{ max: 1 }}\npad = {{ Saw | Gm 1/2 | Lm 4 }}\nmain = {{ pad | Drive {{ gain: 1 + 8 * wreck, out: 1/2 }} | Reverb {{ mix: wreck }} }}\n");
    let run = |turn: Option<f64>| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Language(&src), None).expect("parses");
        assert_eq!(p.surface.controls.len(), 1);
        rm.adopt_surface(p.surface.clone());
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for block in 0..40 {
            if block == 20 {
                if let Some(v) = turn {
                    ParamTable::global().set(p.surface.find("wreck").unwrap().slot, v);
                }
            }
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out
    };
    let plain = run(None);
    let turned = run(Some(1.0));
    let before = plain[..20 * 1024].iter().zip(&turned[..20 * 1024]).filter(|(a, b)| a != b).count();
    let after = plain[21 * 1024..].iter().zip(&turned[21 * 1024..]).filter(|(a, b)| a != b).count();
    assert_eq!(before, 0);
    assert!(after > 1024, "{after}");
}

#[test]
#[ignore = "spatial sound is unhooked from the voice position words"]
fn unfold_socool_is_heard_live() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../unfold.socool");
    let run = |turn: Option<f64>| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Filename(path), None).expect("parses");
        assert_eq!(p.surface.controls.len(), 1, "one knob: unfold");
        rm.adopt_surface(p.surface.clone());
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for block in 0..60 {
            if block == 30 {
                if let Some(v) = turn {
                    ParamTable::global().set(p.surface.find("unfold").unwrap().slot, v);
                }
            }
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out
    };
    let rest = run(None);
    let open = run(Some(1.0));
    let before = rest[..30 * 1024].iter().zip(&open[..30 * 1024]).filter(|(a, b)| a != b).count();
    let energy_rest: f64 = rest[32 * 1024..].iter().map(|v| v * v).sum();
    let energy_open: f64 = open[32 * 1024..].iter().map(|v| v * v).sum();
    assert_eq!(before, 0, "at rest, the knob is silent");
    assert!(energy_rest > 1e-3, "something plays at rest");
    assert!((energy_open - energy_rest).abs() > 0.2 * energy_rest, "unfolded is a different sound: {energy_rest} vs {energy_open}");
}

#[test]
fn a_density_knob_in_an_fn_gate_is_heard_live() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    // A gate whose chance to sound per cycle is the knob: at 0 the wave is
    // −1 everywhere (silence with depth 1), at 1 it is 0 (untouched).
    let src = format!("{HEAD}density = ^0 {{ max: 1 }}\npad = {{ Saw | Gm 1/2 | Gm Lfo {{ base: 1, rate: 8, depth: 1, shape: Fn `step(1 - density, sh(k)) - 1` }} | Lm 4 }}\nmain = {{ pad }}\n");
    let run = |v: f64| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Language(&src), None).expect("parses");
        rm.adopt_surface(p.surface.clone());
        ParamTable::global().set(p.surface.find("density").unwrap().slot, v);
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for _ in 0..40 {
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out.iter().map(|x| x * x).sum::<f64>()
    };
    let silent = run(0.0);
    let half = run(0.5);
    let full = run(1.0);
    assert!(silent < 1e-6, "density 0: nothing sounds ({silent})");
    assert!(full > 1e-2, "density 1: everything sounds ({full})");
    assert!(half > silent && half < full, "density 1/2: some of it ({half})");
}

/// A live run: `blocks` of 1024, with `turn` applied to the table before
/// block `at`. The left channel.
fn live(src: &str, blocks: usize, at: usize, turn: &[(u32, f64)]) -> Vec<f64> {
    let mut rm = RenderManager::init(None, None, false, None);
    let p = prepare_live(InputType::Language(src), None).expect("parses");
    rm.adopt_surface(p.surface.clone());
    rm.push_render(p.voices, false);
    let mut out = Vec::new();
    for block in 0..blocks {
        if block == at {
            for &(slot, v) in turn {
                ParamTable::global().set(slot, v);
            }
        }
        let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
        out.extend_from_slice(&sw.l_buffer);
    }
    out
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

#[test]
fn a_voice_on_the_mic_is_silent_until_something_is_heard() {
    use weresocool_shared::{MIC_F, MIC_G, MIC_ON};
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}horn = {{ Saw | Fm Mic.f | Gm Mic.g | Lm 4 }}\nmain = {{ horn }}\n");
    for slot in [MIC_F, MIC_G, MIC_ON] {
        ParamTable::global().set(slot, 0.0);
    }
    // A fifth above f, at a level of 1.
    let out = live(&src, 40, 20, &[(MIC_F, 1.5), (MIC_G, 1.0), (MIC_ON, 1.0)]);
    assert_eq!(rms(&out[..20 * 1024]), 0.0, "nothing heard, nothing played");
    let heard = &out[22 * 1024..40 * 1024];
    assert!(rms(heard) > 0.02, "the horn sounds once the mic does: {}", rms(heard));
    // Zero crossings say the pitch: 330 Hz over 18 blocks of 1024 at 48k.
    let crossings = heard.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f64;
    let hz = crossings / 2.0 / (heard.len() as f64 / 48_000.0);
    assert!((hz - 330.0).abs() < 20.0, "a saw at 330 Hz, not {hz}");
    for slot in [MIC_F, MIC_G, MIC_ON] {
        ParamTable::global().set(slot, 0.0);
    }
}

/// A drum's macro knobs are read at each note's start, not at parse, so
/// turning one is heard on the next hit with no reparse and no reload —
/// while the numbers underneath them stay structural.
#[test]
fn a_drum_macro_is_heard_without_reparsing() {
    let _serial = serial();
    Settings::init(48_000.0, 1024);
    let src = format!("{HEAD}hit = {{ Kick 909 Ctl {{ attack: 1/2, tune: 1 }} | Lm 1 }}\nmain = {{ hit | Repeat 4 }}\n");
    let p = prepare_live(InputType::Language(&src), None).expect("parses");
    let attack = p.surface.find("hit.Kick.attack").expect("the macro is on the surface");
    let tune = p.surface.find("hit.Kick.tune").expect("and so is the override");
    assert!(!attack.structural, "a macro is live");
    assert!(tune.structural, "an override is not");

    // One render of the piece, at two settings of the same knob, with
    // nothing reparsed between them.
    let run = |v: f64| {
        let mut rm = RenderManager::init(None, None, false, None);
        let p = prepare_live(InputType::Language(&src), None).expect("parses");
        rm.adopt_surface(p.surface.clone());
        ParamTable::global().set(p.surface.find("hit.Kick.attack").unwrap().slot, v);
        rm.push_render(p.voices, false);
        let mut out = Vec::new();
        for _ in 0..24 {
            let (sw, _, _) = rm.read(1024, weresocool_instrument::Offset::default()).expect("audio");
            out.extend_from_slice(&sw.l_buffer);
        }
        out
    };
    let soft = run(0.0);
    let hard = run(1.0);
    ParamTable::global().set(attack.slot, attack.init);
    let n = soft.len().min(hard.len());
    let differ = soft[..n].iter().zip(&hard[..n]).filter(|(a, b)| a != b).count();
    assert!(differ > n / 20, "the drum changed: {differ} of {n} samples");
}
