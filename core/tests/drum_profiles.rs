//! How each drum preset measures, in the terms the produced reference kits
//! were measured in (`weresocool_analyze::drum_profile`). Rendered in memory;
//! nothing is written.
//!
//!     cargo test --release -p weresocool_core --test drum_profiles -- --nocapture --ignored

use weresocool_analyze::drum_profile::{profile, DrumProfile};
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_ast::drum_presets::{CLAP_PRESETS, HIHAT_PRESETS, KICK_PRESETS, RIMSHOT_PRESETS, SNARE_PRESETS};
use weresocool_shared::Settings;

/// The knob table is one per process and a render seeds it from its piece,
/// so two renders at once would turn each other's knobs: one at a time.
static RENDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn hit(op: &str) -> DrumProfile {
    let _one = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    Settings::init(48_000.0, 1024);
    let src = format!("{{ f: 60, l: 1, g: 1, p: 0 }}\n\nmain = {{ {op} | Gm 1 }}\n");
    let sw = match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect(op) {
        RenderReturn::StereoWaveform(sw) => sw,
        _ => unreachable!(),
    };
    profile(&sw.l_buffer, &sw.r_buffer, Settings::global().sample_rate)
}

#[test]
#[ignore]
fn print_produced_profiles() {
    for (drum, presets) in [
        ("Kick", &["pop", "hiphop", "club", "sub"][..]),
        ("Snare", &["pop", "hiphop", "club"][..]),
        ("Clap", &["pop", "hiphop", "club"][..]),
        ("HiHat", &["pop", "hiphop", "club"][..]),
        ("OpenHat", &["pop", "hiphop", "club"][..]),
        ("Rimshot", &["pop", "hiphop", "club"][..]),
    ] {
        for p in presets {
            println!("{:18} {}", format!("{drum} {p}"), hit(&format!("{drum} {p}")));
        }
    }
}

#[test]
#[ignore]
fn print_drum_profiles() {
    for (drum, presets) in [
        ("Kick", KICK_PRESETS),
        ("Snare", SNARE_PRESETS),
        ("Clap", CLAP_PRESETS),
        ("HiHat", HIHAT_PRESETS),
        ("OpenHat", HIHAT_PRESETS),
        ("Rimshot", RIMSHOT_PRESETS),
    ] {
        println!("=== {drum}");
        for p in presets {
            println!("{:34} {}", format!("{drum} {p}"), hit(&format!("{drum} {p}")));
        }
    }
}

// ─── The produced presets against the produced records ─────────────────
//
// The ranges below are what the reference one-shots measured (Logic's Trap
// Door, Atlanta, Platinum Cuts, Trap Heat, Snapback, Boom Bap, Silverlake and
// Video Star kits, profiled with this same code), widened a little at the
// edges. A produced preset that drifts out of them no longer measures like a
// record, whatever it sounds like on its own.

fn sum(p: &DrumProfile, bands: std::ops::Range<usize>) -> f64 {
    p.bands[bands].iter().sum()
}

fn within(what: &str, v: f64, lo: f64, hi: f64) {
    assert!((lo..=hi).contains(&v), "{what}: {v:.3} not in {lo}..{hi}");
}

#[test]
fn produced_kicks_are_held_clipped_and_low() {
    for preset in ["pop", "hiphop", "club"] {
        let p = hit(&format!("Kick {preset}"));
        let n = format!("Kick {preset}");
        within(&format!("{n} crest dB"), p.crest_db, 1.5, 7.0);
        within(&format!("{n} 40 dB down, ms"), p.t40_ms, 120.0, 300.0);
        within(&format!("{n} level at 50 ms"), p.env_db[3], -8.0, 0.0);
        within(&format!("{n} level at 200 ms"), p.env_db[5], -80.0, -15.0);
        within(&format!("{n} 40-80 Hz"), p.bands[1], 0.45, 0.9);
        within(&format!("{n} 40-160 Hz"), sum(&p, 1..3), 0.85, 1.0);
        within(&format!("{n} above 640 Hz"), sum(&p, 5..10), 0.0, 0.03);
        within(&format!("{n} pitch at 10 ms"), p.f0[1].unwrap(), 90.0, 200.0);
        within(&format!("{n} pitch at 50 ms"), p.f0[3].unwrap(), 45.0, 85.0);
        within(&format!("{n} side dB"), p.side_db, -200.0, -60.0);
    }
    let p = hit("Kick sub");
    within("Kick sub 40 dB down, ms", p.t40_ms, 800.0, 3000.0);
    within("Kick sub 40-80 Hz", p.bands[1], 0.85, 1.0);
    within("Kick sub crest dB", p.crest_db, 1.5, 7.0);
    within("Kick sub side dB", p.side_db, -200.0, -60.0);
}

#[test]
fn produced_snares_are_a_fat_tone_and_a_bright_spray() {
    for preset in ["pop", "hiphop", "club"] {
        let n = format!("Snare {preset}");
        let p = hit(&n);
        within(&format!("{n} crest dB"), p.crest_db, 5.0, 15.0);
        within(&format!("{n} 40 dB down, ms"), p.t40_ms, 60.0, 300.0);
        within(&format!("{n} 160-640 Hz"), sum(&p, 3..5), 0.08, 0.5);
        within(&format!("{n} 1.25-10 kHz"), sum(&p, 6..9), 0.4, 0.85);
        within(&format!("{n} under 160 Hz"), sum(&p, 0..3), 0.0, 0.03);
        within(&format!("{n} side dB"), p.side_db, -22.0, -4.0);
    }
}

#[test]
fn produced_claps_are_short_and_upper_mid() {
    for preset in ["pop", "hiphop", "club"] {
        let n = format!("Clap {preset}");
        let p = hit(&n);
        within(&format!("{n} 40 dB down, ms"), p.t40_ms, 55.0, 260.0);
        within(&format!("{n} 640 Hz-5 kHz"), sum(&p, 5..8), 0.75, 1.0);
        within(&format!("{n} 1.25-2.5 kHz"), p.bands[6], 0.2, 0.65);
        within(&format!("{n} side dB"), p.side_db, -18.0, -2.0);
    }
}

#[test]
fn produced_hats_live_above_5k_and_under_20k() {
    for preset in ["pop", "hiphop", "club"] {
        for (drum, lo, hi) in [("HiHat", 35.0, 170.0), ("OpenHat", 300.0, 750.0)] {
            let n = format!("{drum} {preset}");
            let p = hit(&n);
            within(&format!("{n} 40 dB down, ms"), p.t40_ms, lo, hi);
            within(&format!("{n} above 5 kHz"), sum(&p, 8..10), 0.75, 1.0);
            // What the bands miss is above 20 kHz: energy nobody hears.
            within(&format!("{n} under 20 kHz"), sum(&p, 0..10), 0.95, 1.001);
            within(&format!("{n} side dB"), p.side_db, -22.0, 0.0);
        }
    }
}

#[test]
fn produced_rims_are_a_short_wooden_tock() {
    for preset in ["pop", "hiphop", "club"] {
        let n = format!("Rimshot {preset}");
        let p = hit(&n);
        within(&format!("{n} 40 dB down, ms"), p.t40_ms, 45.0, 210.0);
        within(&format!("{n} 640-1250 Hz"), p.bands[5], 0.25, 0.8);
    }
}

fn render(src_body: &str) -> Vec<f64> {
    let _one = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    Settings::init(48_000.0, 1024);
    let src = format!("{{ f: 60, l: 1, g: 1, p: 0 }}\n\nmain = {{ {src_body} }}\n");
    match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect(src_body) {
        RenderReturn::StereoWaveform(sw) => sw.l_buffer,
        _ => unreachable!(),
    }
}

/// A kick written on a sixteenth still sounds its whole hold and release
/// through the rests after it, like every other drum in the engine.
#[test]
fn a_produced_kick_rings_through_the_rests_after_it() {
    // A list is a cell: one element per visit, so four visits are a hit and
    // three rests.
    let x = render("Gm [1, 0, 0, 0] | Kick hiphop | Lm 1/16 | Repeat 4");
    let sr = 48_000.0;
    let rms = |a: f64, b: f64| {
        let w = &x[(a * sr) as usize..(b * sr) as usize];
        (w.iter().map(|v| v * v).sum::<f64>() / w.len() as f64).sqrt()
    };
    let head = rms(0.0, 0.06);
    let after = rms(0.07, 0.12);
    assert!(after > head * 0.3, "cut at the note's end: {head:.4} then {after:.4}");
}

/// Velocity is timbre, not just level: a soft hit is quieter AND rounder.
/// (`hiphop` is slammed hard enough that a soft hit is still square; `pop`
/// is the one that plays dynamics.)
#[test]
fn a_soft_produced_kick_is_rounder() {
    let hard = hit("Kick pop");
    let soft = hit("Kick pop | Gm 1/3");
    // The clippers compress the range, so a third of the velocity is not a
    // third of the level; it is still clearly quieter.
    assert!(soft.peak_dbfs < hard.peak_dbfs - 3.0, "{} vs {}", soft.peak_dbfs, hard.peak_dbfs);
    assert!(soft.crest_db > hard.crest_db, "crest: soft {} hard {}", soft.crest_db, hard.crest_db);
    assert!(soft.flat_top < hard.flat_top * 0.7, "clipped: soft {} hard {}", soft.flat_top, hard.flat_top);
}

// ─── How far each macro moves its drum ─────────────────────────────────

/// Every family, its macros, and all of them at one half (the neutral
/// written form for a sweep).
pub const FAMILIES: &[(&str, &[&str])] = &[
    ("Kick", &["attack", "body", "tone", "length"]),
    ("Snare", &["attack", "wires", "tone", "length"]),
    ("HiHat", &["attack", "metal", "length"]),
    ("OpenHat", &["attack", "metal", "length"]),
    ("Clap", &["attack", "spread", "tone", "length"]),
    ("Rimshot", &["tone", "length"]),
    ("Tom", &["attack", "body", "tone", "length"]),
    ("Ride", &["attack", "metal", "length"]),
    ("Crash", &["attack", "metal", "length"]),
    ("Shaker", &["attack", "tone", "length"]),
    ("Cowbell", &["tone", "length"]),
];

pub fn presets_of(drum: &str) -> &'static [&'static str] {
    use weresocool_ast::drum_presets::*;
    match drum {
        "Kick" => KICK_PRESETS,
        "Snare" => SNARE_PRESETS,
        "HiHat" | "OpenHat" => HIHAT_PRESETS,
        "Clap" => CLAP_PRESETS,
        "Rimshot" => RIMSHOT_PRESETS,
        "Tom" => TOM_PRESETS,
        "Ride" => RIDE_PRESETS,
        "Crash" => CRASH_PRESETS,
        "Shaker" => SHAKER_PRESETS,
        _ => COWBELL_PRESETS,
    }
}

/// The drum with one macro written at `m` and the rest left to the preset.
pub fn at(drum: &str, preset: &str, key: &str, m: &str) -> DrumProfile {
    hit(&format!("{drum} {preset} {{ {key}: {m} }}"))
}

/// What moving `key` from 0 to 1 does, in the measure that macro names,
/// and a general distance (mean dB across bands and envelope points).
pub fn span(key: &str, a: &DrumProfile, b: &DrumProfile) -> (f64, f64) {
    let oct = |x: f64, y: f64| (y.max(1.0) / x.max(1.0)).log2();
    let named = match key {
        "length" => b.t40_ms.max(1.0) / a.t40_ms.max(1.0),
        "tone" | "metal" => oct(a.centroid, b.centroid),
        "attack" => oct(a.centroid_head, b.centroid_head),
        "body" => b.crest_db - a.crest_db,
        "wires" => (b.bands[8] + b.bands[9]) / (a.bands[8] + a.bands[9]).max(1e-6),
        "spread" => b.env_db[2] - a.env_db[2],
        _ => 0.0,
    };
    (named, most_moved_db(a, b))
}

/// The most the sound moved anywhere: the largest change in dB in any band
/// that holds at least a thousandth of either hit's energy, or at any point
/// of the envelope above -60 dB in either. A turn you can push and pull on
/// moves something by 6 dB or more; one under 1 dB is not heard.
pub fn most_moved_db(a: &DrumProfile, b: &DrumProfile) -> f64 {
    let db = |x: f64| 10.0 * x.max(1e-9).log10();
    let bands = a.bands.iter().zip(&b.bands).filter(|(x, y)| x.max(**y) > 1e-3).map(|(x, y)| (db(*y) - db(*x)).abs().min(30.0));
    let env = a.env_db.iter().zip(&b.env_db).filter(|(x, y)| x.max(**y) > -60.0).map(|(x, y)| (y.max(-60.0) - x.max(-60.0)).abs());
    bands.chain(env).fold(0.0, f64::max)
}

#[test]
#[ignore]
fn print_macro_spans() {
    for (drum, keys) in FAMILIES {
        for preset in presets_of(drum) {
            let mut row = format!("{:18}", format!("{drum} {preset}"));
            for key in *keys {
                let (a, b) = (at(drum, preset, key, "0"), at(drum, preset, key, "1"));
                let (n, d) = span(key, &a, &b);
                row.push_str(&format!(" | {key:6} {n:6.2} d{d:4.1}"));
            }
            println!("SPAN {row}");
        }
    }
}

/// Every macro of every preset is something you can push and pull on:
/// swept from 0 to 1 it moves the sound by at least 6 dB somewhere — a band
/// or a point of the envelope — `length` at least doubles how long the drum
/// takes to fall 40 dB, and `tone` does not go darker as it goes up. A macro
/// that does nothing (as `Kick 808 { tone }` once did) fails here instead of
/// shipping.
#[test]
fn every_macro_moves_its_drum() {
    let mut weak = vec![];
    for (drum, keys) in FAMILIES {
        for preset in presets_of(drum) {
            for key in *keys {
                let (a, b) = (at(drum, preset, key, "0"), at(drum, preset, key, "1"));
                let (named, most) = span(key, &a, &b);
                let ok = most >= 6.0
                    && match *key {
                        "length" => named >= 2.0,
                        "tone" => named > -0.05,
                        _ => true,
                    };
                if !ok {
                    weak.push(format!("{drum} {preset} {key}: {named:.2} named, {most:.1} dB at most"));
                }
            }
        }
    }
    assert!(weak.is_empty(), "macros that barely move their drum:\n{}", weak.join("\n"));
}

// ─── Macros that move ──────────────────────────────────────────────────

/// Each hit of a piece rendered in memory, profiled on its own: `n` hits a
/// `step` of seconds apart.
fn hits(src_body: &str, header_l: &str, n: usize, step: f64) -> Vec<DrumProfile> {
    let (l, r, sr) = render_piece(src_body, header_l);
    (0..n)
        .map(|i| {
            let a = (i as f64 * step * sr) as usize;
            let b = (((i + 1) as f64 * step) * sr) as usize;
            profile(&l[a..b], &r[a..b], sr)
        })
        .collect()
}

/// A piece rendered in memory under a `f: 60` header: left, right, and the
/// sample rate.
fn render_piece(src_body: &str, header_l: &str) -> (Vec<f64>, Vec<f64>, f64) {
    let _one = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    Settings::init(48_000.0, 1024);
    let src = format!("{{ f: 60, l: {header_l}, g: 1, p: 0 }}\n\n{src_body}\n");
    let sw = match InputType::Language(&src).make(RenderType::StereoWaveform, None).expect(src_body) {
        RenderReturn::StereoWaveform(sw) => sw,
        _ => unreachable!(),
    };
    (sw.l_buffer, sw.r_buffer, Settings::global().sample_rate)
}

/// The level each of `n` notes a `step` of seconds apart has reached by
/// its end (the last tenth), in dB against the first. A voice glides its
/// gain across a note from the note before, so the end is where it has
/// arrived.
fn levels(src_body: &str, header_l: &str, n: usize, step: f64) -> Vec<f64> {
    let (l, _, sr) = render_piece(src_body, header_l);
    let rms: Vec<f64> = (0..n)
        .map(|i| {
            let a = ((i as f64 + 0.88) * step * sr) as usize;
            let b = ((i as f64 + 0.98) * step * sr) as usize;
            (l[a..b].iter().map(|x| x * x).sum::<f64>() / (b - a) as f64).sqrt()
        })
        .collect();
    rms.iter().map(|r| 20.0 * (r / rms[0]).log10()).collect()
}

/// A cell on a macro steps once per hit, like any cell.
#[test]
fn a_cell_on_a_macro_steps_per_hit() {
    let p = hits("main = { Snare pop { tone: [0, 1] } | Lm 1/2 | Repeat 4 }", "1", 4, 0.5);
    let c: Vec<f64> = p.iter().map(|h| h.centroid).collect();
    assert!(c[1] > c[0] * 1.6 && c[3] > c[2] * 1.6, "dark, bright, dark, bright: {c:?}");
    // The same voicing twice; the noise under it is fresh each hit.
    assert!((c[0] - c[2]).abs() < 0.05 * c[0], "the same hit twice: {c:?}");
}

/// A wave on a macro is read at each hit: a slow saw on `tone` makes each
/// hit of a bar brighter than the one before.
#[test]
fn a_wave_on_a_macro_moves_it_hit_by_hit() {
    let body = "rise = Lfo { base: 0, depth: 1, rate: 1/4, shape: Saw }\n\nmain = { Snare pop { tone: 1/2 + rise / 2 } | Lm 1/2 | Repeat 8 }";
    let p = hits(body, "1", 8, 0.5);
    let c: Vec<f64> = p.iter().map(|h| h.centroid).collect();
    let rising = c.windows(2).take(6).filter(|w| w[1] > w[0]).count();
    assert!(rising >= 5, "brighter hit by hit up the saw: {c:?}");
}

/// A draw on a macro rolls per hit.
#[test]
fn a_draw_on_a_macro_rolls_per_hit() {
    let p = hits("main = { HiHat pop { length: Rr(0..1) } | Lm 1/2 | Repeat 6 }", "1", 6, 0.5);
    let t: Vec<f64> = p.iter().map(|h| h.t40_ms).collect();
    let (lo, hi) = t.iter().fold((f64::MAX, 0.0f64), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(hi > lo * 1.5, "six different lengths: {t:?}");
}

/// `Bar.accent` on a macro: the downbeat strongest, then the half bar, the
/// off-steps least.
#[test]
fn a_hat_on_the_accent_is_longest_on_the_one() {
    let p = hits("bar = { Silence 4 }\n\nmain = { HiHat pop { length: 1/4 + 3/5 * Bar.accent } | Repeat 4 | FitLength bar }", "1", 4, 1.0);
    let t: Vec<f64> = p.iter().map(|h| h.t40_ms).collect();
    assert!(t[0] > t[2] && t[2] > t[1] && t[2] > t[3], "one > three > two, four: {t:?}");
}

/// `Bar.accent` on the gain: velocity following the meter, on any voice.
/// Over four steps the accent is 1, 3/5, 4/5, 3/5, so `1/4 + 3/4 × accent`
/// is 1, 7/10, 17/20, 7/10 — the one, then the three, then the two and the
/// four alike (the glide into each note leaves it a little short of the
/// number itself).
#[test]
fn a_voice_on_the_accent_is_loudest_on_the_one() {
    let db = levels("bar = { Silence 4 }\n\nmain = { Sine | Gm 1/4 + 3/4 * Bar.accent | Repeat 4 | FitLength bar }", "1", 4, 1.0);
    assert!(db[0] > db[2] + 0.5 && db[2] > db[1] + 0.8 && (db[1] - db[3]).abs() < 0.3, "one > three > two = four: {db:?}");
}

/// `Bar.build`: rising across the repeat around the pattern.
#[test]
fn a_snare_on_the_build_brightens_to_its_end() {
    let p = hits("main = { Snare pop { tone: 1/10 + 4/5 * Bar.build } | Lm 1/2 | Repeat 6 }", "1", 6, 0.5);
    let c: Vec<f64> = p.iter().map(|h| h.centroid).collect();
    assert!(c.windows(2).all(|w| w[1] > w[0]), "brighter every hit: {c:?}");
}

/// A draw either side of a knob: a new value every hit.
#[test]
fn a_hat_on_a_draw_is_never_the_same_twice() {
    let p = hits("main = { HiHat pop { length: 1/2 + 2/5 * Rr(-1..1) } | Lm 1/2 | Repeat 6 }", "1", 6, 0.5);
    let t: Vec<f64> = p.iter().map(|h| h.t40_ms).collect();
    let (lo, hi) = t.iter().fold((f64::MAX, 0.0f64), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(hi > lo * 1.5, "{t:?}");
}
