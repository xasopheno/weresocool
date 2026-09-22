//! Render every def of every library drum file with the file's own header
//! and measure it: level, length, fundamental, spectral centroid over time,
//! and how much of the energy sits above 1 kHz. No wav files.
//!
//!   cargo run --release --example drum_report -- [lib/drums/snare.socool ...]

use std::f64::consts::PI;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_shared::Settings;

const SR: f64 = 48_000.0;

fn render(header: &str, file: &str, def: &str, fm: Option<&str>) -> Vec<f64> {
    let src = match fm {
        Some(m) => format!("import {file} as x\n\n{header}\n\nmain = {{ x.{def} | Fm {m} | Lm 4 }}\n"),
        None => format!("import {file} as x\n\n{header}\n\nmain = {{ x.{def} | Lm 4 }}\n"),
    };
    let cwd = std::env::current_dir().unwrap();
    match InputType::Language(&src).make(RenderType::StereoWaveform, Some(cwd)) {
        Ok(RenderReturn::StereoWaveform(sw)) => sw.l_buffer.iter().zip(&sw.r_buffer).map(|(l, r)| (l + r) / 2.0).collect(),
        Ok(_) => unreachable!(),
        Err(e) => {
            eprintln!("{file} {def}: {e:?}");
            Vec::new()
        }
    }
}

/// Magnitude spectrum of a Hann-windowed frame, bins up to `max_hz`.
fn spectrum(x: &[f64], max_hz: f64) -> Vec<f64> {
    let n = x.len();
    let bins = (max_hz / (SR / n as f64)) as usize;
    let w: Vec<f64> = (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()).collect();
    (0..bins)
        .map(|k| {
            let (mut re, mut im) = (0.0, 0.0);
            for i in 0..n {
                let a = 2.0 * PI * k as f64 * i as f64 / n as f64;
                re += x[i] * w[i] * a.cos();
                im -= x[i] * w[i] * a.sin();
            }
            (re * re + im * im).sqrt()
        })
        .collect()
}

fn centroid(spec: &[f64], n: usize) -> f64 {
    let hz = SR / n as f64;
    let (mut num, mut den) = (0.0, 0.0);
    for (k, m) in spec.iter().enumerate() {
        num += k as f64 * hz * m * m;
        den += m * m;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn report(name: &str, x: &[f64]) {
    let Some(onset) = x.iter().position(|v| v.abs() > 1e-3) else {
        println!("{name:28} silent");
        return;
    };
    let x = &x[onset..];
    let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    // 5 ms RMS frames; the hit lasts until the frame is 40 dB under its loudest.
    let frame = 240;
    let frames: Vec<f64> = x.chunks(frame).map(rms).collect();
    let top = frames.iter().cloned().fold(0.0, f64::max);
    let last = frames.iter().rposition(|&r| r > top * 0.01).unwrap_or(0);
    let dur_ms = (last + 1) as f64 * frame as f64 / SR * 1000.0;
    // Fundamental: the strongest bin under 600 Hz in the first 85 ms.
    let n0 = 4096.min(x.len());
    let s0 = spectrum(&x[..n0], 600.0);
    let f0_bin = (1..s0.len()).max_by(|&a, &b| s0[a].total_cmp(&s0[b])).unwrap_or(0);
    let f0 = match std::env::var("WSC_F0").ok().and_then(|v| v.parse::<f64>().ok()) {
        Some(v) => v,
        None => f0_bin as f64 * SR / n0 as f64,
    };

    // Centroid at 5, 30 and 100 ms, 1024-sample frames, to 12 kHz.
    let at = |ms: f64| {
        let i = (ms / 1000.0 * SR) as usize;
        if i + 1024 > x.len() {
            return 0.0;
        }
        centroid(&spectrum(&x[i..i + 1024], 12_000.0), 1024)
    };
    // Energy above 1 kHz against below 500 Hz over the first 200 ms.
    let n1 = 8192.min(x.len());
    let s1 = spectrum(&x[..n1], 12_000.0);
    let hz = SR / n1 as f64;
    let hi: f64 = s1.iter().enumerate().filter(|(k, _)| *k as f64 * hz > 1000.0).map(|(_, m)| m * m).sum();
    let lo: f64 = s1.iter().enumerate().filter(|(k, _)| *k as f64 * hz < 500.0).map(|(_, m)| m * m).sum();
    // The biggest step between neighbouring samples, against what the
    // loudest legitimate partial could do in one sample: over 1 is a
    // discontinuity, a click.
    let jump = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f64, f64::max);
    // How far the centroid travels over the note, in frames of 21 ms,
    // while there is still something to hear. A static timbre barely
    // moves; a filter or an index falling under the note is a wide span.
    let mut lo_c = f64::MAX;
    let mut hi_c = 0.0f64;
    for (i, frame) in x.chunks(1024).enumerate() {
        if frame.len() < 1024 || i > 200 {
            break;
        }
        if rms(frame) < peak * 0.02 {
            continue;
        }
        let c = centroid(&spectrum(frame, 12_000.0), 1024);
        if c > 0.0 {
            lo_c = lo_c.min(c);
            hi_c = hi_c.max(c);
        }
    }
    let span = if lo_c < hi_c { hi_c / lo_c } else { 1.0 };
    // How much of the energy sits where no harmonic of `f0` is: what a
    // naive oscillator folds back over Nyquist, and what an aliased
    // sound is made of.
    // Past the attack, where the envelope would spread the spectrum and
    // read as energy off the harmonics.
    let skip = (0.25 * SR) as usize;
    let steady = if x.len() > skip + 8192 { &x[skip..] } else { x };
    let n2 = 8192.min(steady.len());
    let s2 = spectrum(&steady[..n2], 20_000.0);
    let hz2 = SR / n2 as f64;
    let (mut off, mut tot) = (0.0, 0.0);
    for (k, m) in s2.iter().enumerate().skip(1) {
        let f = k as f64 * hz2;
        let e = m * m;
        tot += e;
        if f0 > 1.0 {
            let n = (f / f0).round().max(1.0);
            // A Hann window spreads a partial over about three bins, so
            // anything nearer than that to a harmonic is that harmonic.
            if (f - n * f0).abs() > (0.04 * f0).max(3.0 * hz2) {
                off += e;
            }
        }
    }
    let alias = 100.0 * off / tot.max(1e-18);
    println!(
        "{name:28} peak {:5.1} dB  len {:4.0} ms  f0 {:5.0} Hz  centroid {:5.0}..{:5.0} Hz  span {:4.1}x  hi/lo {:+5.1} dB  jump {:.3}  off-harmonic {:4.1}%",
        db(peak), dur_ms, f0, lo_c.min(hi_c), hi_c, span, 10.0 * (hi / lo.max(1e-12)).log10(), jump, alias
    );
}

/// RMS in dB every 50 ms, and the hi/lo balance at 10, 50 and 150 ms.
fn envelope(name: &str, x: &[f64]) {
    let Some(onset) = x.iter().position(|v| v.abs() > 1e-3) else { return };
    let x = &x[onset..];
    let frames: Vec<String> = x.chunks(2400).take(16).map(|c| format!("{:4.0}", db(rms(c)))).collect();
    let bal = |ms: f64| {
        let i = (ms / 1000.0 * SR) as usize;
        if i + 2048 > x.len() {
            return 0.0;
        }
        let s = spectrum(&x[i..i + 2048], 12_000.0);
        let hz = SR / 2048.0;
        let hi: f64 = s.iter().enumerate().filter(|(k, _)| *k as f64 * hz > 1000.0).map(|(_, m)| m * m).sum();
        let lo: f64 = s.iter().enumerate().filter(|(k, _)| *k as f64 * hz < 500.0).map(|(_, m)| m * m).sum();
        10.0 * (hi / lo.max(1e-12)).log10()
    };
    println!("{name:28} dB/50ms {}   hi/lo at 10/50/150 ms {:+5.1} {:+5.1} {:+5.1}", frames.join(" "), bal(10.0), bal(50.0), bal(150.0));
}

fn main() {
    Settings::init(SR, 1024);
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--src "Snare 909" ...`: bare voices at f 185, with envelopes.
    if args.first().map(|a| a == "--src").unwrap_or(false) {
        for body in args.drain(1..) {
            let src = format!("{{ f: 185, l: 1/4, g: 1, p: 0 }}\n\nmain = {{ {body} | Lm 4 }}\n");
            let cwd = std::env::current_dir().unwrap();
            let x: Vec<f64> = match InputType::Language(&src).make(RenderType::StereoWaveform, Some(cwd)) {
                Ok(RenderReturn::StereoWaveform(sw)) => sw.l_buffer.iter().zip(&sw.r_buffer).map(|(l, r)| (l + r) / 2.0).collect(),
                other => { eprintln!("{body}: {other:?}"); continue }
            };
            report(&body, &x);
            envelope(&body, &x);
            if let Some(onset) = x.iter().position(|v| v.abs() > 1e-3) {
                let peak_at = x.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map(|(i, _)| i).unwrap_or(0);
                let head: Vec<String> = x[onset..(onset + 6).min(x.len())].iter().map(|v| format!("{v:.3}")).collect();
                println!("{:28} onset {onset} peak at {peak_at} ({:.3}) head {}", "", x[peak_at], head.join(" "));
            }
        }
        return;
    }
    let files: Vec<String> = if args.is_empty() {
        let mut v: Vec<String> = std::fs::read_dir("lib/drums").unwrap().filter_map(|e| e.ok()).map(|e| format!("lib/drums/{}", e.file_name().to_string_lossy())).filter(|p| p.ends_with(".socool")).collect();
        v.sort();
        v
    } else {
        args
    };
    for file in files {
        let src = std::fs::read_to_string(&file).unwrap();
        let header = src.lines().find(|l| l.trim_start().starts_with("{ f")).unwrap_or("{ f: 110, l: 1/4, g: 1, p: 0 }").to_string();
        let defs: Vec<String> = src
            .lines()
            .filter_map(|l| {
                let (name, rest) = l.split_once(" = ")?;
                let name = name.trim();
                if name == "main" || name.contains('(') || !name.chars().all(|c| c.is_ascii_lowercase() || c == '_') || rest.trim().is_empty() {
                    return None;
                }
                Some(name.to_string())
            })
            .collect();
        println!("== {file}  {header}");
        for def in defs {
            let x = render(&header, &file, &def, None);
            if !x.is_empty() {
                report(&def, &x);
            }
        }
    }
}
