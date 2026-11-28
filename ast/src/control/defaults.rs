//! Where a knob's range starts when the composer wrote none. In each
//! slot's own unit (`docs/effects.md`), and always widened to hold the
//! written init.

use weresocool_shared::{CtlKey, CtlPath, CtlScale};

/// Asks a plugin host for a unit parameter's range: unit name, its state
/// as written, the parameter's key.
pub type UnitRanges = fn(&str, Option<&str>, &str) -> Option<(f64, f64)>;

static UNIT_RANGES: std::sync::OnceLock<UnitRanges> = std::sync::OnceLock::new();

thread_local! {
    static UNIT: std::cell::RefCell<Option<(String, Option<String>)>> = const { std::cell::RefCell::new(None) };
}

/// Give knobs on a `Plugin`'s own parameters the unit's range. Whoever
/// hosts plugins sets this once; without it such a knob is 0..1.
pub fn set_unit_ranges(ranges: UnitRanges) {
    let _ = UNIT_RANGES.set(ranges);
}

/// The `Plugin` whose own parameters are being labelled, or none.
pub fn labelling_unit(unit: Option<(&str, Option<&str>)>) {
    UNIT.with(|u| *u.borrow_mut() = unit.map(|(name, state)| (name.to_string(), state.map(str::to_string))));
}

fn unit_range(key: &str) -> Option<(f64, f64)> {
    let ranges = UNIT_RANGES.get()?;
    UNIT.with(|u| u.borrow().as_ref().and_then(|(name, state)| ranges(name, state.as_deref(), key)))
}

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

/// How a slot's knob travels: `Log` where the ear hears the quantity as a
/// ratio — pitch, frequency, time, gain, rate, Q, drive, a multiplier — so
/// equal travel is an equal ratio; `Linear` where it hears differences —
/// pan, mix, phase, damping, a drum macro (already a position in its
/// drum's space). A `Log` knob whose range reaches below zero is linear:
/// there is no ratio across zero.
pub fn default_scale(path: &CtlPath, min: f64) -> CtlScale {
    if min < 0.0 {
        return CtlScale::Linear;
    }
    let op = path.op.as_str();
    let key = path.key.as_deref().unwrap_or("");
    let log = match path.lfo_key {
        Some(CtlKey::Rate) => true,
        Some(CtlKey::Phase) => false,
        Some(CtlKey::Depth) | Some(CtlKey::Base) | None => ratio_slot(op, key),
    };
    if log { CtlScale::Log } else { CtlScale::Linear }
}

fn ratio_slot(op: &str, key: &str) -> bool {
    const DRUMS: &[&str] = &["Kick", "Snare", "HiHat", "OpenHat", "Clap", "Rimshot", "Tom", "Ride", "Crash", "Shaker", "Cowbell"];
    if DRUMS.contains(&op) {
        // The macros are positions; `tune` and the times and frequencies
        // under them are ratios.
        return key == "tune" || key.ends_with("decay") || key.ends_with("freq") || key.ends_with("range") || key.ends_with("tune");
    }
    matches!(
        (op, key),
        ("Gm" | "Fm" | "Lm" | "Silence" | "Lag" | "Pm" | "Xm" | "Ym" | "Zm" | "Portamento", _)
            | ("FmOsc", "index" | "ratio")
            | (_, "cutoff" | "q" | "drive" | "fm")
            | ("Lowpass" | "Highpass" | "Bandpass" | "Notch" | "Peak" | "Lowshelf" | "Highshelf" | "Filter", "gain")
            | ("Delay", "time")
            | ("Loop", "time" | "gain")
            | ("Resonator" | "Body", "modes" | "decay")
            | ("Reverb", "predelay")
            | ("Drive", "gain" | "out")
            | ("Crush", "rate")
            | ("Grain", "density" | "pitch" | "size" | "spray")
            | ("Limit", "gain" | "release")
    )
}

fn base_range(op: &str, key: &str) -> (f64, f64, &'static str) {
    if op == "Plugin" {
        if let Some((lo, hi)) = unit_range(key) {
            return (lo, hi, "");
        }
    }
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
        ("Grain", "scan") => (-2.0, 2.0, "×"),
        ("Grain", "jitter") => (0.0, 1.0, "oct"),
        ("Grain", "root") => (20.0, 2000.0, "Hz"),
        ("Grain", "from" | "to") => (0.0, 600.0, "s"),
        ("Grain", "sync") => (0.0, 4.0, "per cycle"),
        ("Limit", "gain") => (0.0, 8.0, "×"),
        ("Limit", "release") => (0.0, 1.0, "l"),
        // Every remaining key is a 0..1 ratio: mix, damp, size, cross,
        // depth, freeze, ceiling.
        _ => (0.0, 1.0, ""),
    }
}
