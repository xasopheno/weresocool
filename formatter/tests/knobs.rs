//! A knob prints as `^r`, with its options, and the print is stable.

use weresocool_formatter::{format_source, FormatConfig};

#[test]
fn knobs_format_idempotently() {
    let src = "{ f: 220, l: 1, g: 1, p: 0 }\n\nspeed = ^2 { max: 4 }\n\nbright = 8 + 30 * speed\n\npad = { Saw | Gm ^2 { max: 4, name: \"pad\" } | Fm speed | Lowpass { cutoff: Lfo { base: bright, rate: ^1/4 { style: Knob }, depth: 6 }, q: ^2 } | Delay Ctl { time: 3/16, mix: 1/3 } }\n\nmain = { pad }\n";
    let once = format_source(src, &FormatConfig::default()).unwrap();
    let twice = format_source(&once, &FormatConfig::default()).unwrap();
    assert_eq!(once, twice, "{once}");
    assert!(once.contains("^2"), "{once}");
    assert!(once.contains("speed = ^2 { max: 4 }"), "value defs survive: {once}");
    assert!(once.contains("bright = 8 + 30 * speed"), "{once}");
    let s = once.find("speed =").unwrap();
    let b = once.find("bright =").unwrap();
    let p = once.find("pad =").unwrap();
    assert!(s < b && b < p, "in source order");
}

#[test]
fn cells_and_draws_format_idempotently() {
    let src = "{ f: 220, l: 1, g: 1, p: 0, rand_seed: ^19 { max: 99 } }\n\nc = [1, 3/2, 2]\n\nk = Rc(1, 2)\n\nscale = [1, 9/8, 5/4]\n\nline = { Saw | Fm scale | Lm [1, 1/2, 1/2] | Gm 1 + 2 * c | Fm Rr(-1..1) | Repeat 6 }\n\nmain = { line | Accum 3 [Fm [9/8, 10/9]] }\n";
    let once = format_source(src, &FormatConfig::default()).unwrap();
    let twice = format_source(&once, &FormatConfig::default()).unwrap();
    assert_eq!(once, twice, "{once}");
    for keep in ["rand_seed: ^19 { max: 99 }", "c = [1, 3/2, 2]", "k = Rc(1, 2)", "Lm [1, 1/2, 1/2]", "Rr(-1..1)", "Accum 3"] {
        assert!(once.contains(keep), "{keep} survives: {once}");
    }
}

/// A drum macro written as a knob plus a moving term prints as written.
#[test]
fn moving_drum_macros_format_idempotently() {
    let src = "{ f: 60, l: 1, g: 1, p: 0 }\n\nstrong = [1, 1/3, 2/3, 1/3]\n\nhat = { HiHat pop { length: ^1/2 + 1/3 * strong, metal: ^1/2 + 1/4 * Rr(-1..1) } | Gm strong }\n\nmain = { hat | Repeat 4 }\n";
    let once = format_source(src, &FormatConfig::default()).unwrap();
    let twice = format_source(&once, &FormatConfig::default()).unwrap();
    assert_eq!(once, twice, "{once}");
    for keep in ["length: ^1/2 + 1/3 * strong", "metal: ^1/2 + 1/4 * Rr(-1..1)", "Gm strong"] {
        assert!(once.contains(keep), "{keep} survives: {once}");
    }
    // A draw's ends can be knobs, and print as such.
    let src = "{ f: 60, l: 1, g: 1, p: 0 }\n\nhat = { HiHat pop { length: ^1/2 + ^1/3 * Rr(^-1..^1/2) } | Gm Rr(^1/2..1) }\n\nmain = { hat | Repeat 4 }\n";
    let once = format_source(src, &FormatConfig::default()).unwrap();
    let twice = format_source(&once, &FormatConfig::default()).unwrap();
    assert_eq!(once, twice, "{once}");
    for keep in ["Rr(^-1..^1/2)", "Gm Rr(^1/2..1)"] {
        assert!(once.contains(keep), "{keep} survives: {once}");
    }
}
