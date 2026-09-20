//! Where a knob's range starts when the composer wrote none. In each
//! slot's own unit (`docs/effects.md`), and always widened to hold the
//! written init.

use weresocool_shared::{CtlKey, CtlPath};

/// `(min, max, unit)` for a path with the given init.
pub fn default_range(path: &CtlPath, init: f64) -> (f64, f64, &'static str) {
    let op = path.op.as_str();
    let key = path.key.as_deref().unwrap_or("");
    let (lo, hi, unit): (f64, f64, &str) = match path.lfo_key {
        Some(CtlKey::Rate) => (0.0, 16.0, "cyc/l"),
        Some(CtlKey::Phase) => (0.0, 1.0, "cyc"),
        Some(CtlKey::Depth) => {
            let (_, _, unit) = base_range(op, key);
            (0.0, 2.0 * init.abs().max(1.0), unit)
        }
        Some(CtlKey::Base) | None => base_range(op, key),
    };
    let drum = matches!(path.op.as_str(), "Kick" | "Snare" | "HiHat" | "OpenHat" | "Clap" | "Rimshot" | "Tom" | "Ride" | "Crash" | "Shaker" | "Cowbell");
    let hi = if matches!(path.op.as_str(), "value" | "const") || (drum && !matches!(key, "attack" | "body" | "tone" | "length" | "wires" | "metal" | "spread" | "density" | "tune")) { hi.max(2.0 * init) } else { hi };
    (lo.min(init), hi.max(init), unit)
}

fn base_range(op: &str, key: &str) -> (f64, f64, &'static str) {
    match (op, key) {
        // A named value knows nothing about its unit; 0..1, widened to the
        // number by the caller.
        ("value", _) => (0.0, 1.0, ""),
        // Structural: the number is rewritten into the source on a turn.
        ("rand_seed", _) => (0.0, 999.0, ""),
        ("Lm" | "Silence" | "Lag", _) => (0.0, 4.0, "l"),
        ("Pm" | "Xm" | "Ym" | "Zm" | "Portamento", _) => (0.0, 4.0, "×"),
        ("const", _) => (0.0, 1.0, ""),
        // A drum's macros are 0..1; its tune a ratio; the rest in their units.
        ("Kick" | "Snare" | "HiHat" | "OpenHat" | "Clap" | "Rimshot" | "Tom" | "Ride" | "Crash" | "Shaker" | "Cowbell", "attack" | "body" | "tone" | "length" | "wires" | "metal" | "spread" | "density") => (0.0, 1.0, ""),
        ("Kick" | "Snare" | "HiHat" | "OpenHat" | "Clap" | "Rimshot" | "Tom" | "Ride" | "Crash" | "Shaker" | "Cowbell", "tune") => (0.25, 4.0, "×"),
        ("Kick" | "Snare" | "HiHat" | "OpenHat" | "Clap" | "Rimshot" | "Tom" | "Ride" | "Crash" | "Shaker" | "Cowbell", _) => (0.0, 1.0, ""),
        ("Gm", _) => (0.0, 4.0, "×"),
        ("FmOsc", "index") => (0.0, 16.0, ""),
        ("Fm", _) => (0.25, 4.0, "× f"),
        ("Fa", _) => (-100.0, 100.0, "Hz"),
        ("Pa", _) => (-1.0, 1.0, ""),
        ("Xa" | "Ya" | "Za", _) => (-2.0, 2.0, ""),
        ("Ry", _) => (-0.5, 0.5, "turns"),
        // A trigger: 0 or 1; the rise past 1/2 is the hit.
        ("Trigger", _) => (0.0, 1.0, ""),
        ("Lowpass" | "Highpass" | "Bandpass" | "Notch" | "Peak" | "Lowshelf" | "Highshelf" | "Filter", "cutoff") => (1.0, 100.0, "× f"),
        ("Lowpass" | "Highpass" | "Bandpass" | "Notch" | "Peak" | "Lowshelf" | "Highshelf", "q") => (0.1, 20.0, ""),
        ("Lowpass" | "Highpass" | "Bandpass" | "Notch" | "Peak" | "Lowshelf" | "Highshelf" | "Filter", "gain") => (0.0, 4.0, "×"),
        ("Filter", "res") => (0.0, 1.0, ""),
        ("Filter" | "Delay" | "Comb" | "Resonator" | "Body", "drive") => (0.0, 8.0, ""),
        ("Delay", "time") => (0.0, 2.0, "l"),
        ("Loop", "time") => (0.0, 1.0, "l"),
        ("Loop", "fm") => (0.125, 8.0, "× f"),
        ("Loop", "gain") => (0.0, 2.0, ""),
        ("Loop", "drive") => (0.0, 8.0, ""),
        ("Resonator", "fm") => (0.125, 8.0, "× f"),
        ("Body", "fm") => (0.125, 8.0, "× note"),
        ("Resonator" | "Body", "modes") => (1.0, 32.0, ""),
        ("Resonator" | "Body", "decay") => (0.0, 8.0, "l"),
        ("Resonator" | "Body", "spread") => (0.5, 3.0, ""),
        ("Reverb", "predelay") => (0.0, 1.0, "l"),
        ("Delay" | "Comb", "feedback") => (0.0, 0.98, ""),
        ("Drive", "gain") => (0.0, 16.0, ""),
        ("Drive", "out") => (0.0, 2.0, ""),
        ("Ring" | "Comb", "fm") => (0.125, 8.0, "× f"),
        ("Crush", "bits") => (1.0, 16.0, "bits"),
        ("Crush", "rate") => (0.0, 64.0, "× f"),
        ("Grain", "density") => (0.0, 64.0, "per l"),
        ("Grain", "pitch") => (0.25, 4.0, "×"),
        ("Grain", "size" | "spray") => (0.0, 1.0, "l"),
        ("Limit", "gain") => (0.0, 8.0, "×"),
        ("Limit", "release") => (0.0, 1.0, "l"),
        // Every remaining key is a 0..1 ratio: mix, damp, size, cross,
        // depth, freeze, ceiling.
        _ => (0.0, 1.0, ""),
    }
}
