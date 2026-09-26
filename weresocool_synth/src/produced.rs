//! PRODUCED DRUMS — the one-shots on a modern pop, hip-hop or club record,
//! built the way a producer builds them rather than the way a drum is built.
//!
//! The rest of the drum engine models an instrument: a membrane, wires, a
//! shell, an analog circuit, all ringing out exponentially. A record's drums
//! are not that. They were measured (`weresocool_analyze::drum_profile`, on
//! the produced kits in Logic's library — Trap Door, Atlanta, Platinum Cuts,
//! Trap Heat, Snapback, Boom Bap, Silverlake, Video Star), and they differ
//! from a struck drum in the same few ways every time:
//!
//!   * A kick HOLDS and then is cut. Within 3 dB of its peak out to 50 ms,
//!     40 dB down by 125-250 ms. A drum rings; a produced kick is gated.
//!   * It is CLIPPED. Peak over RMS is 2.5-6.5 dB (a sine is 3); up to a
//!     quarter of its samples sit at the ceiling. The clipping is where the
//!     80-160 Hz "knock" comes from — the third harmonic of a 50 Hz body —
//!     and it is what makes a kick loud on a phone.
//!   * The click is a flavour, not a layer: under 2% of a kick's energy is
//!     above 640 Hz.
//!   * A snare is a FAT tone and a bright spray, not a hiss: 10-50% of its
//!     energy is 160-640 Hz, the rest 1.25-10 kHz, almost none below 160.
//!     It sits in the middle, with a little width (side 5-20 dB under mid).
//!   * A clap is 1.25-2.5 kHz and short: 40 dB down by 60-240 ms.
//!   * A closed hat is all above 5 kHz and gone in 40-120 ms.
//!
//! So each voice here is a small signal chain — oscillator, envelope, clip,
//! filter — and the presets are where on those axes a pop record, a hip-hop
//! record and a club record sit. `pop`, `hiphop` and `club` exist for the
//! kick, snare, clap, hats and rim; `Kick sub` is the long tuned 808 bass.
//! The drum macros keep their meanings: `length` is how long the hold and
//! release are, `body` is how hard the kick is clipped, `tone` is where the
//! brightness sits, `attack` is how much click.

use crate::presets::{macro_value, p, reach};
use crate::sample::{Biquad, DrumState};
use crate::voice::SampleInfo;
use std::f64::consts::TAU;
use weresocool_ast::{ClapParams, HiHatParams, KickParams, RimshotParams, SnareParams};

/// The produced preset names, per family. The parser's lists in
/// `weresocool_ast::drum_presets` must contain these.
pub const KICK: &[&str] = &["pop", "hiphop", "club", "sub"];
pub const SNARE: &[&str] = &["pop", "hiphop", "club"];
pub const CLAP: &[&str] = &["pop", "hiphop", "club"];
pub const HIHAT: &[&str] = &["pop", "hiphop", "club"];
pub const RIMSHOT: &[&str] = &["pop", "hiphop", "club"];

/// The header frequency every kit is written against; a produced drum's
/// register is set relative to it, like the rest of the engine's.
const REF: f64 = 60.0;

/// The voice gain of a centred `Gm 1` hit: each ear carries half.
const UNITY_VOICE_GAIN: f64 = 0.5;

// Output level before each preset's trim, so the families land near their
// `wsc` voicing's loudness and switching presets does not blow up a mix.
const KICK_OUT: f64 = 0.55;
const SNARE_OUT: f64 = 0.55;
const CLAP_OUT: f64 = 0.55;
const HAT_OUT: f64 = 0.5;
const RIM_OUT: f64 = 0.55;

// ─── shared DSP ──────────────────────────────────────────────────────────

#[inline]
fn noise(index: usize, seed: u64) -> f64 {
    let x = (index as u64 ^ 0x9E37_79B9_7F4A_7C15).wrapping_mul(seed | 1);
    let x = x ^ (x >> 33);
    let x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    let x = x ^ (x >> 33);
    ((x as i64) as f64) / (i64::MAX as f64)
}

/// A clipper with a knee between `tanh` and a brick wall:
/// `x / (1 + x⁴)^¼`. Transparent under about 0.5, flat at ±1 above 2, so a
/// driven sine goes square-shouldered the way a mastering clipper leaves it
/// rather than rounding off like tape.
#[inline]
fn clip(x: f64) -> f64 {
    let x2 = x * x;
    x / (1.0 + x2 * x2).sqrt().sqrt()
}

/// Held at 1 for `hold` seconds, then an exponential with time constant
/// `rel`. The corner is in the slope, not the level, so it does not click.
#[inline]
fn hold_release(t: f64, hold: f64, rel: f64) -> f64 {
    if t < hold { 1.0 } else { (-(t - hold) / rel).exp() }
}

/// Velocity to aggression: the same smoothstep the rest of the kit uses.
#[inline]
fn aggression(v: f64) -> f64 {
    let n = v.clamp(0.0, 1.0);
    n * n * (3.0 - 2.0 * n)
}

/// A band-limited square at phase `ph` (cycles, any real) and `dt` cycles
/// per sample: the naive square with a BLEP at each edge.
#[inline]
fn square(ph: f64, dt: f64) -> f64 {
    let t = ph.rem_euclid(1.0);
    let naive = if t < 0.5 { 1.0 } else { -1.0 };
    naive + blep(t, dt) - blep((t + 0.5).rem_euclid(1.0), dt)
}

#[inline]
fn blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// The note's frequency, or the reference when there is none (a silence op
/// carrying a tail reads 0).
#[inline]
fn note_hz(info: &SampleInfo) -> f64 {
    if info.frequency > 20.0 { info.frequency } else { REF }
}

// ─── state ───────────────────────────────────────────────────────────────

/// Everything a produced voice keeps between samples. Lives in `DrumState`,
/// cleared on each note-on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProdState {
    /// 0 = not resolved this note. Otherwise which family resolved it, so a
    /// different family's note on the same voice resolves afresh.
    family: u8,
    k: Option<KickNote>,
    s: Option<SnareNote>,
    c: Option<ClapNote>,
    h: Option<HatNote>,
    r: Option<RimNote>,
    f: [Biquad; 6],
}

impl ProdState {
    pub fn reset(&mut self) {
        self.family = 0;
        self.k = None;
        self.s = None;
        self.c = None;
        self.h = None;
        self.r = None;
        for f in &mut self.f {
            f.reset_state();
        }
    }
}

fn seed_mono(state: &DrumState, id: u64) -> u64 {
    // Voice-independent: L and R draw the same noise, so it sits in the middle.
    (state.note_counter as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93) ^ id
}

// ═════════════════════════════════════════════════════════════════════════
// KICK
// ═════════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
struct KickPreset {
    attack: f64,
    body: f64,
    tone: f64,
    length: f64,
    /// Register as a multiple of the note: 0.9 at a 60 Hz header is 54 Hz.
    base: f64,
    /// Pitch glide: starts `range` × the settled pitch, time constant `tau`;
    /// plus a fast `zap` over the first few ms that is most of the attack.
    range: f64,
    tau: f64,
    zap: f64,
    zap_tau: f64,
    /// `value = k.0 + k.1 × macro`.
    hold_k: (f64, f64),  // on length
    rel_k: (f64, f64),   // on length
    drive_k: (f64, f64), // on body
    lp_k: (f64, f64),    // on tone, Hz
    click_k: (f64, f64), // on attack
    click_hz_k: (f64, f64), // on tone
    /// A DC bias into the clipper: even harmonics, which a phone speaker
    /// turns into a fundamental it cannot play.
    asym: f64,
    /// The last stage: a clipper after the lowpass, as on a master bus. It
    /// is what squares the kick off into a block; 1 leaves it round.
    post: f64,
    trim: f64,
}

const KICK_POP: KickPreset = KickPreset {
    attack: 0.5, body: 0.5, tone: 0.5, length: 0.5,
    base: 0.9, range: 3.2, tau: 0.022, zap: 3.0, zap_tau: 0.0025,
    hold_k: (0.035, 0.07), rel_k: (0.015, 0.03), drive_k: (1.6, 2.4),
    lp_k: (500.0, 3000.0), click_k: (0.05, 0.3), click_hz_k: (2500.0, 3000.0),
    asym: 0.1, post: 1.4, trim: 0.349,
};
const KICK_HIPHOP: KickPreset = KickPreset {
    base: 0.8, range: 3.5, tau: 0.025, zap: 2.5, zap_tau: 0.003,
    hold_k: (0.04, 0.06), rel_k: (0.015, 0.03), drive_k: (4.0, 4.0),
    lp_k: (300.0, 2000.0), click_k: (0.03, 0.2), click_hz_k: (1800.0, 2400.0),
    asym: 0.15, post: 2.6, trim: 0.275, ..KICK_POP
};
const KICK_CLUB: KickPreset = KickPreset {
    base: 0.85, range: 4.0, tau: 0.016, zap: 3.5, zap_tau: 0.002,
    hold_k: (0.03, 0.06), rel_k: (0.02, 0.04), drive_k: (1.4, 1.6),
    lp_k: (800.0, 4000.0), click_k: (0.1, 0.4), click_hz_k: (3000.0, 3000.0),
    asym: 0.05, post: 1.2, trim: 0.387, ..KICK_POP
};
const KICK_SUB: KickPreset = KickPreset {
    base: 0.75, range: 1.8, tau: 0.035, zap: 2.5, zap_tau: 0.002,
    hold_k: (0.25, 1.0), rel_k: (0.1, 0.4), drive_k: (1.4, 1.4),
    lp_k: (400.0, 1600.0), click_k: (0.02, 0.15), click_hz_k: (1500.0, 1500.0),
    asym: 0.3, post: 1.8, trim: 0.207, ..KICK_POP
};

fn kick_preset(name: &str) -> Option<&'static KickPreset> {
    match name {
        "pop" => Some(&KICK_POP),
        "hiphop" => Some(&KICK_HIPHOP),
        "club" => Some(&KICK_CLUB),
        "sub" => Some(&KICK_SUB),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct KickNote {
    f: f64,
    range: f64,
    tau: f64,
    zap: f64,
    zap_tau: f64,
    hold: f64,
    rel: f64,
    drive: f64,
    asym: f64,
    norm: f64,
    post: f64,
    post_norm: f64,
    click: f64,
    click_hz: f64,
    gain: f64,
    seed: u64,
}

/// A produced kick, or `None` if the preset is not one of ours.
pub fn kick(params: Option<&KickParams>, info: &SampleInfo, state: &mut DrumState) -> Option<f64> {
    if state.prod.family == 101 {
        return None;
    }
    if state.prod.family != 1 || state.prod.k.is_none() {
        let Some(pre) = params.and_then(|p| p.preset.as_deref()).and_then(kick_preset) else {
            // Not one of ours: say so once, so the physical drum does not
            // pay for this lookup on every sample of the note.
            state.prod.family = 101;
            return None;
        };
        let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
        let args = params.map(|x| &x.waves);
        let attack = macro_value(&state.macro_mod, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
        let body = macro_value(&state.macro_mod, args, live, "body", params.and_then(|x| x.body), pre.body);
        let tone = macro_value(&state.macro_mod, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
        let length = macro_value(&state.macro_mod, args, live, "length", params.and_then(|x| x.length), pre.length);
        let tune = p(params.and_then(|x| x.tune), 1.0);
        let agg = aggression(info.gain);
        let drive = p(params.and_then(|x| x.saturation), reach(body, pre.body, pre.drive_k.0 + pre.body * pre.drive_k.1, (0.8, 14.0), true)) * (0.6 + 0.5 * agg);
        let sr = info.sample_rate;
        let lp = reach(tone, pre.tone, pre.lp_k.0 + pre.tone * pre.lp_k.1, (150.0, 12000.0), true);
        state.prod.f[0].lowpass(sr, lp, 0.707);
        state.prod.f[1].highpass(sr, 22.0, 0.707);
        state.prod.f[2].highpass(sr, 1500.0, 0.707);
        state.prod.k = Some(KickNote {
            f: note_hz(info) * tune * pre.base,
            range: p(params.and_then(|x| x.pitch_range), pre.range),
            tau: p(params.and_then(|x| x.pitch_decay), pre.tau),
            // `attack` is also how hard the first milliseconds fall in pitch.
            zap: {
                let k = reach(attack, pre.attack, 1.0, (0.2, 2.5), true);
                if k == 1.0 { pre.zap } else { 1.0 + (pre.zap - 1.0) * k }
            },
            zap_tau: pre.zap_tau,
            hold: reach(length, pre.length, pre.hold_k.0 + pre.length * pre.hold_k.1, (0.01, 0.8), true),
            rel: p(params.and_then(|x| x.amp_decay), reach(length, pre.length, pre.rel_k.0 + pre.length * pre.rel_k.1, (0.008, 0.6), true)),
            drive,
            // `tone` also sets how much even harmonic the clipper makes:
            // the part of a sub a phone can play.
            asym: pre.asym * reach(tone, pre.tone, 1.0, (0.1, 4.0), true),
            norm: 1.0 / clip(drive),
            post: pre.post,
            post_norm: 1.0 / clip(pre.post),
            click: p(params.and_then(|x| x.click_amount), reach(attack, pre.attack, pre.click_k.0 + pre.attack * pre.click_k.1, (0.0, 1.5), false)) * (0.4 + 0.6 * agg),
            click_hz: p(params.and_then(|x| x.click_freq), reach(tone, pre.tone, pre.click_hz_k.0 + pre.tone * pre.click_hz_k.1, (800.0, 9000.0), true)),
            gain: KICK_OUT * pre.trim,
            seed: seed_mono(state, 0x4B1C_4B1C),
        });
        state.onset = crate::presets::onset(attack, pre.attack);
        state.prod.family = 1;
    }
    let k = state.prod.k.unwrap();
    let t = info.sample_index as f64 / info.sample_rate;

    // The glide, integrated: phase is the area under the frequency curve.
    let glide = (k.range - 1.0) * k.tau * (1.0 - (-t / k.tau).exp())
        + (k.zap - 1.0) * k.zap_tau * (1.0 - (-t / k.zap_tau).exp());
    let body = (TAU * k.f * (t + glide)).sin();
    let env = hold_release(t, k.hold, k.rel);

    // Clip the body with the bias riding the envelope, then take the bias's
    // own DC back out, so the even harmonics come and go with the note.
    // Velocity goes in before the clippers as well as after, half each: a soft hit drives the chain less, so it comes out rounder,
    // not just quieter — the way hitting a clipper softer does — and an
    // accent drives it harder. It is measured against `Gm 1`, whose voice
    // gain is one half (the two ears split it).
    let v_in = (info.gain / UNITY_VOICE_GAIN).clamp(1e-3, 2.0).sqrt();
    let x = body * env * k.drive * v_in;
    let b = k.asym * env;
    let clipped = (clip(x + b) - clip(b)) * k.norm;
    let body = state.prod.f[0].process(clipped);

    // The click: a few milliseconds of highpassed noise and a tone, mono.
    let click = v_in * if t < 0.012 {
        let n = state.prod.f[2].process(noise(info.sample_index, k.seed));
        (n * (-t / 0.0012).exp() + 0.7 * (TAU * k.click_hz * t).sin() * (-t / 0.002).exp()) * k.click
    } else {
        0.0
    };
    // DC out BEFORE the last clip: a highpass after it tilts the squared-off
    // body and overshoots at every edge, which undoes the clipping.
    let dc_free = state.prod.f[1].process(body + click);
    let out = clip(dc_free * k.post) * k.post_norm;
    Some(out * (info.gain / v_in) * k.gain)
}

// ═════════════════════════════════════════════════════════════════════════
// SNARE
// ═════════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
struct SnarePreset {
    attack: f64,
    wires: f64,
    tone: f64,
    length: f64,
    /// The body's first mode at a 60 Hz header, and how far the note moves it.
    base_hz: f64,
    track: f64,
    modes: [(f64, f64); 3],
    drop: f64,
    drop_tau: f64,
    body_hold_k: (f64, f64), // on length
    body_tau_k: (f64, f64),  // on length
    body_level: f64,
    wire_hp_k: (f64, f64), // on tone, Hz
    wire_lp: f64,
    wire_hold: f64,
    wire_tau_k: (f64, f64),   // on wires
    wire_level_k: (f64, f64), // on wires
    crack_hz: f64,
    crack_k: (f64, f64), // on attack
    /// Fraction of the noise that differs between the ears.
    width: f64,
    drive: f64,
    trim: f64,
}

const SNARE_POP: SnarePreset = SnarePreset {
    attack: 0.5, wires: 0.5, tone: 0.5, length: 0.5,
    base_hz: 200.0, track: 0.5,
    modes: [(1.0, 1.0), (1.58, 0.45), (2.13, 0.2)],
    drop: 0.4, drop_tau: 0.008,
    body_hold_k: (0.005, 0.02), body_tau_k: (0.02, 0.04), body_level: 1.0,
    wire_hp_k: (1200.0, 1200.0), wire_lp: 7000.0, wire_hold: 0.008,
    wire_tau_k: (0.025, 0.04), wire_level_k: (0.6, 0.8),
    crack_hz: 2200.0, crack_k: (0.2, 0.6),
    width: 0.35, drive: 1.8, trim: 0.469,
};
const SNARE_HIPHOP: SnarePreset = SnarePreset {
    base_hz: 180.0, body_level: 1.3, wire_lp: 6000.0, wire_tau_k: (0.025, 0.04), drive: 2.2, trim: 0.433, ..SNARE_POP
};
const SNARE_CLUB: SnarePreset = SnarePreset {
    base_hz: 220.0, wire_hp_k: (1800.0, 1400.0), wire_lp: 9000.0, wire_tau_k: (0.025, 0.035), width: 0.5, drive: 1.6, trim: 0.492, ..SNARE_POP
};

fn snare_preset(name: &str) -> Option<&'static SnarePreset> {
    match name {
        "pop" => Some(&SNARE_POP),
        "hiphop" => Some(&SNARE_HIPHOP),
        "club" => Some(&SNARE_CLUB),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct SnareNote {
    f: f64,
    modes: [(f64, f64); 3],
    drop: f64,
    drop_tau: f64,
    body_hold: f64,
    body_tau: f64,
    body_level: f64,
    wire_hold: f64,
    wire_tau: f64,
    wire_level: f64,
    crack: f64,
    width: f64,
    drive: f64,
    norm: f64,
    gain: f64,
    seed_mono: u64,
    seed_side: u64,
}

pub fn snare(params: Option<&SnareParams>, info: &SampleInfo, state: &mut DrumState) -> Option<f64> {
    if state.prod.family == 102 {
        return None;
    }
    if state.prod.family != 2 || state.prod.s.is_none() {
        let Some(pre) = params.and_then(|p| p.preset.as_deref()).and_then(snare_preset) else {
            // Not one of ours: say so once, so the physical drum does not
            // pay for this lookup on every sample of the note.
            state.prod.family = 102;
            return None;
        };
        let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
        let args = params.map(|x| &x.waves);
        let attack = macro_value(&state.macro_mod, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
        let wires = macro_value(&state.macro_mod, args, live, "wires", params.and_then(|x| x.wires), pre.wires);
        let tone = macro_value(&state.macro_mod, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
        let length = macro_value(&state.macro_mod, args, live, "length", params.and_then(|x| x.length), pre.length);
        let tune = p(params.and_then(|x| x.tune), 1.0);
        let agg = aggression(info.gain);
        let sr = info.sample_rate;
        let hp_rest = pre.wire_hp_k.0 + pre.tone * pre.wire_hp_k.1;
        let hp = reach(tone, pre.tone, hp_rest, (400.0, 6000.0), true);
        // The wires' top follows their bottom, so `tone` moves the whole spray.
        let tone_scale = hp / hp_rest;
        state.prod.f[0].highpass(sr, hp, 0.707);
        state.prod.f[1].lowpass(sr, (pre.wire_lp * tone_scale).min(0.45 * sr), 0.707);
        state.prod.f[2].bandpass(sr, pre.crack_hz, 1.2);
        state.prod.f[3].highpass(sr, 60.0, 0.707);
        let drive = pre.drive * (0.7 + 0.4 * agg);
        state.prod.s = Some(SnareNote {
            f: pre.base_hz * tune * (note_hz(info) / REF).powf(pre.track),
            modes: pre.modes,
            drop: pre.drop,
            drop_tau: pre.drop_tau,
            body_hold: reach(length, pre.length, pre.body_hold_k.0 + pre.length * pre.body_hold_k.1, (0.001, 0.08), true),
            body_tau: reach(length, pre.length, pre.body_tau_k.0 + pre.length * pre.body_tau_k.1, (0.005, 0.3), true),
            body_level: pre.body_level,
            wire_hold: pre.wire_hold,
            // `length` rings the wires out too, not just the body.
            wire_tau: reach(wires, pre.wires, pre.wire_tau_k.0 + pre.wires * pre.wire_tau_k.1, (0.008, 0.5), true)
                * reach(length, pre.length, 1.0, (0.3, 3.0), true),
            wire_level: reach(wires, pre.wires, pre.wire_level_k.0 + pre.wires * pre.wire_level_k.1, (0.0, 2.5), false),
            crack: reach(attack, pre.attack, pre.crack_k.0 + pre.attack * pre.crack_k.1, (0.0, 2.0), false) * (0.5 + 0.5 * agg),
            width: pre.width,
            drive,
            norm: 1.0 / clip(drive),
            gain: SNARE_OUT * pre.trim,
            seed_mono: seed_mono(state, 0x5A4E),
            seed_side: state.noise_seed(0x5A4E_51DE),
        });
        state.onset = crate::presets::onset(attack, pre.attack);
        state.prod.family = 2;
    }
    let s = state.prod.s.unwrap();
    let i = info.sample_index;
    let t = i as f64 / info.sample_rate;

    // Body: three modes riding one pitch drop, integrated like the kick's.
    let glide = t + s.drop * s.drop_tau * (1.0 - (-t / s.drop_tau).exp());
    let mut body = 0.0;
    for (ratio, amp) in s.modes {
        body += amp * (TAU * s.f * ratio * glide).sin();
    }
    body *= hold_release(t, s.body_hold, s.body_tau) * s.body_level;

    // Noise: mostly the same in both ears, a little that differs.
    let n = (1.0 - s.width) * noise(i, s.seed_mono) + s.width * noise(i, s.seed_side);
    let onset = (t / 0.0003).min(1.0);
    let hp = state.prod.f[0].process(n);
    let wires = state.prod.f[1].process(hp)
        * hold_release(t, s.wire_hold, s.wire_tau) * s.wire_level * onset;
    let crack = state.prod.f[2].process(n) * (-t / 0.006).exp() * s.crack * 3.0 * onset;

    let mix = (body * 0.22 + wires * 1.6 + crack) * s.drive;
    let out = state.prod.f[3].process(clip(mix) * s.norm);
    Some(out * info.gain * s.gain)
}

// ═════════════════════════════════════════════════════════════════════════
// CLAP
// ═════════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
struct ClapPreset {
    attack: f64,
    spread: f64,
    tone: f64,
    length: f64,
    /// Burst onsets in seconds before `spread` stretches them.
    bursts: [f64; 4],
    burst_tau: f64,
    tail_tau_k: (f64, f64), // on length
    bp_k: (f64, f64),       // on tone, Hz
    bp_q: f64,
    bp2_hz: f64,
    bp2_level: f64,
    hp: f64,
    width: f64,
    drive: f64,
    trim: f64,
}

const CLAP_POP: ClapPreset = ClapPreset {
    attack: 0.5, spread: 0.5, tone: 0.5, length: 0.5,
    bursts: [0.0, 0.0085, 0.017, 0.026], burst_tau: 0.0022,
    tail_tau_k: (0.02, 0.05), bp_k: (900.0, 900.0), bp_q: 1.6,
    bp2_hz: 2600.0, bp2_level: 0.25, hp: 650.0, width: 0.45, drive: 1.5, trim: 0.56,
};
const CLAP_HIPHOP: ClapPreset = ClapPreset {
    bursts: [0.0, 0.010, 0.020, 0.031], tail_tau_k: (0.015, 0.04), bp_k: (700.0, 800.0), drive: 1.8, trim: 0.622, ..CLAP_POP
};
const CLAP_CLUB: ClapPreset = ClapPreset {
    tail_tau_k: (0.025, 0.05), bp_k: (1000.0, 1000.0), width: 0.5, trim: 0.68, ..CLAP_POP
};

fn clap_preset(name: &str) -> Option<&'static ClapPreset> {
    match name {
        "pop" => Some(&CLAP_POP),
        "hiphop" => Some(&CLAP_HIPHOP),
        "club" => Some(&CLAP_CLUB),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct ClapNote {
    at: [f64; 4],
    amp: [f64; 4],
    burst_tau: f64,
    tail_tau: f64,
    bp2_level: f64,
    width: f64,
    drive: f64,
    norm: f64,
    gain: f64,
    seed_mono: u64,
    seed_side: u64,
}

pub fn clap(params: Option<&ClapParams>, info: &SampleInfo, state: &mut DrumState) -> Option<f64> {
    if state.prod.family == 103 {
        return None;
    }
    if state.prod.family != 3 || state.prod.c.is_none() {
        let Some(pre) = params.and_then(|p| p.preset.as_deref()).and_then(clap_preset) else {
            // Not one of ours: say so once, so the physical drum does not
            // pay for this lookup on every sample of the note.
            state.prod.family = 103;
            return None;
        };
        let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
        let args = params.map(|x| &x.waves);
        let attack = macro_value(&state.macro_mod, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
        let spread = macro_value(&state.macro_mod, args, live, "spread", params.and_then(|x| x.spread), pre.spread);
        let tone = macro_value(&state.macro_mod, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
        let length = macro_value(&state.macro_mod, args, live, "length", params.and_then(|x| x.length), pre.length);
        let tune = p(params.and_then(|x| x.tune), 1.0);
        let agg = aggression(info.gain);
        let sr = info.sample_rate;
        let bp = reach(tone, pre.tone, pre.bp_k.0 + pre.tone * pre.bp_k.1, (400.0, 4000.0), true) * tune;
        state.prod.f[0].bandpass(sr, bp, pre.bp_q);
        state.prod.f[1].bandpass(sr, pre.bp2_hz * tune, 1.5);
        state.prod.f[2].highpass(sr, pre.hp, 0.707);
        // Each hit's hands land a little differently: the burst times move
        // by up to 1.5 ms, the same in both ears, so no two claps match.
        let stretch = reach(spread, pre.spread, 0.7 + 0.6 * pre.spread, (0.2, 3.0), true);
        let mut at = [0.0; 4];
        for (j, b) in pre.bursts.iter().enumerate() {
            let jit = if j == 0 { 0.0 } else { 0.0015 * noise(j, seed_mono(state, 0xC1A9)) };
            at[j] = (b * stretch + jit).max(0.0);
        }
        let first = reach(attack, pre.attack, 0.55 + 0.45 * pre.attack, (0.1, 2.0), false);
        let drive = pre.drive * (0.7 + 0.4 * agg);
        state.prod.c = Some(ClapNote {
            at,
            amp: [first, 0.8, 0.7, 1.0],
            // `attack` also sharpens every burst, not just the first.
            burst_tau: pre.burst_tau * reach(attack, pre.attack, 1.0, (4.0, 0.3), true),
            tail_tau: reach(length, pre.length, pre.tail_tau_k.0 + pre.length * pre.tail_tau_k.1, (0.005, 0.6), true),
            bp2_level: pre.bp2_level,
            width: pre.width,
            drive,
            norm: 1.0 / clip(drive),
            gain: CLAP_OUT * pre.trim,
            seed_mono: seed_mono(state, 0xC1A9_0001),
            seed_side: state.noise_seed(0xC1A9_51DE),
        });
        state.onset = crate::presets::onset(attack, pre.attack);
        state.prod.family = 3;
    }
    let c = state.prod.c.unwrap();
    let i = info.sample_index;
    let t = i as f64 / info.sample_rate;

    let mut env = 0.0;
    for j in 0..4 {
        let dt = t - c.at[j];
        if dt >= 0.0 {
            let tau = if j == 3 { c.tail_tau } else { c.burst_tau };
            env += c.amp[j] * (dt / 0.0002).min(1.0) * (-dt / tau).exp();
        }
    }
    let n = (1.0 - c.width) * noise(i, c.seed_mono) + c.width * noise(i, c.seed_side);
    let hp = state.prod.f[2].process(n);
    let colored = state.prod.f[0].process(hp) + c.bp2_level * state.prod.f[1].process(hp);
    let out = clip(colored * env * c.drive * 2.5) * c.norm;
    Some(out * info.gain * c.gain)
}

// ═════════════════════════════════════════════════════════════════════════
// HI-HAT
// ═════════════════════════════════════════════════════════════════════════

/// The six square oscillators of the 808's cymbal circuit, in Hz. Summed and
/// filtered high, their upper harmonics collide into the metal.
const METAL: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

#[derive(Copy, Clone, Debug, PartialEq)]
struct HatPreset {
    attack: f64,
    metal: f64,
    length: f64,
    bp1: f64,
    bp2: f64,
    hp: f64,
    air_hp: f64,
    /// The top of the hat: a record's hats live under 16 kHz.
    lp: f64,
    metal_k: (f64, f64), // on metal: the squares' share against the air
    closed_hold: f64,
    closed_tau_k: (f64, f64), // on length
    open_hold: f64,
    open_tau_k: (f64, f64), // on length
    click_k: (f64, f64),    // on attack
    width: f64,
    trim: f64,
}

const HAT_POP: HatPreset = HatPreset {
    attack: 0.5, metal: 0.5, length: 0.5,
    bp1: 7200.0, bp2: 10500.0, hp: 6500.0, air_hp: 7000.0, lp: 13000.0,
    metal_k: (0.3, 0.6), closed_hold: 0.004, closed_tau_k: (0.006, 0.02),
    open_hold: 0.03, open_tau_k: (0.05, 0.12), click_k: (0.1, 0.5), width: 0.5, trim: 2.172,
};
const HAT_HIPHOP: HatPreset = HatPreset {
    bp1: 6000.0, bp2: 9000.0, hp: 5000.0, air_hp: 6000.0, lp: 11000.0, closed_tau_k: (0.008, 0.022), open_tau_k: (0.06, 0.14), trim: 2.042, ..HAT_POP
};
const HAT_CLUB: HatPreset = HatPreset {
    bp1: 8000.0, bp2: 12000.0, hp: 7500.0, air_hp: 8000.0, lp: 15000.0, closed_tau_k: (0.005, 0.015), trim: 2.246, ..HAT_POP
};

fn hat_preset(name: &str) -> Option<&'static HatPreset> {
    match name {
        "pop" => Some(&HAT_POP),
        "hiphop" => Some(&HAT_HIPHOP),
        "club" => Some(&HAT_CLUB),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct HatNote {
    f: [f64; 6],
    metal: f64,
    hold: f64,
    tau: f64,
    click: f64,
    width: f64,
    gain: f64,
    seed_mono: u64,
    seed_side: u64,
}

pub fn hihat(open: bool, params: Option<&HiHatParams>, info: &SampleInfo, state: &mut DrumState) -> Option<f64> {
    if state.prod.family == 104 {
        return None;
    }
    if state.prod.family != 4 || state.prod.h.is_none() {
        let Some(pre) = params.and_then(|p| p.preset.as_deref()).and_then(hat_preset) else {
            // Not one of ours: say so once, so the physical drum does not
            // pay for this lookup on every sample of the note.
            state.prod.family = 104;
            return None;
        };
        let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
        let args = params.map(|x| &x.waves);
        let attack = macro_value(&state.macro_mod, args, live, "attack", params.and_then(|x| x.attack), pre.attack);
        let metal = macro_value(&state.macro_mod, args, live, "metal", params.and_then(|x| x.metal), pre.metal);
        let length = macro_value(&state.macro_mod, args, live, "length", params.and_then(|x| x.length), pre.length);
        let tune = p(params.and_then(|x| x.tune), 1.0) * (note_hz(info) / REF).powf(0.25);
        let agg = aggression(info.gain);
        let sr = info.sample_rate;
        state.prod.f[0].bandpass(sr, pre.bp1 * tune, 1.4);
        state.prod.f[1].bandpass(sr, pre.bp2 * tune, 1.4);
        state.prod.f[2].highpass(sr, pre.hp * tune, 0.707);
        state.prod.f[3].highpass(sr, pre.hp * tune, 0.707);
        state.prod.f[4].highpass(sr, pre.air_hp * tune, 0.707);
        state.prod.f[5].lowpass(sr, (pre.lp * tune).min(0.45 * sr), 0.707);
        // The two ears' oscillators a few tenths of a percent apart: the
        // metal shimmers across the stereo field instead of sitting still.
        let mut f = [0.0; 6];
        for (j, hz) in METAL.iter().enumerate() {
            f[j] = hz * tune * state.freq_jitter(0x4A7 + j as u64);
        }
        let (hold, tau) = if open {
            (pre.open_hold, reach(length, pre.length, pre.open_tau_k.0 + pre.length * pre.open_tau_k.1, (0.02, 1.2), true))
        } else {
            (pre.closed_hold, reach(length, pre.length, pre.closed_tau_k.0 + pre.length * pre.closed_tau_k.1, (0.002, 0.1), true))
        };
        state.prod.h = Some(HatNote {
            f,
            metal: reach(metal, pre.metal, pre.metal_k.0 + pre.metal * pre.metal_k.1, (0.0, 1.0), false),
            hold,
            tau,
            click: reach(attack, pre.attack, pre.click_k.0 + pre.attack * pre.click_k.1, (0.0, 1.5), false) * (0.5 + 0.5 * agg),
            width: pre.width,
            gain: HAT_OUT * pre.trim,
            seed_mono: seed_mono(state, 0x4A7_0001),
            seed_side: state.noise_seed(0x4A7_51DE),
        });
        state.onset = crate::presets::onset(attack, pre.attack);
        state.prod.family = 4;
    }
    let h = state.prod.h.unwrap();
    let i = info.sample_index;
    let sr = info.sample_rate;
    let t = i as f64 / sr;

    let mut sq = 0.0;
    for hz in h.f {
        sq += square(hz * t, hz / sr);
    }
    let bands = state.prod.f[0].process(sq) + state.prod.f[1].process(sq);
    let metal = state.prod.f[2].process(bands) * 0.25;
    let n = (1.0 - h.width) * noise(i, h.seed_mono) + h.width * noise(i, h.seed_side);
    let high = state.prod.f[4].process(n);
    let air = state.prod.f[3].process(high);
    let onset = (t / 0.0002).min(1.0);
    let env = hold_release(t, h.hold, h.tau) * onset;
    let click = air * (-t / 0.0015).exp() * h.click * 2.0;
    let top = state.prod.f[5].process((h.metal * metal + (1.0 - h.metal) * air) * env * 2.0 + click);
    let out = clip(top);
    Some(out * info.gain * h.gain)
}

// ═════════════════════════════════════════════════════════════════════════
// RIMSHOT
// ═════════════════════════════════════════════════════════════════════════

#[derive(Copy, Clone, Debug, PartialEq)]
struct RimPreset {
    tone: f64,
    length: f64,
    base_hz: f64,
    modes: [(f64, f64); 3],
    tau_k: (f64, f64), // on length
    click_hz: f64,
    click: f64,
    drive: f64,
    trim: f64,
}

const RIM_POP: RimPreset = RimPreset {
    tone: 0.5, length: 0.5, base_hz: 830.0,
    modes: [(1.0, 1.0), (1.94, 0.7), (3.1, 0.45)],
    tau_k: (0.008, 0.016), click_hz: 2500.0, click: 1.6, drive: 1.6, trim: 0.438,
};
const RIM_HIPHOP: RimPreset = RimPreset { base_hz: 700.0, tau_k: (0.01, 0.02), trim: 0.41, ..RIM_POP };
const RIM_CLUB: RimPreset = RimPreset { base_hz: 950.0, tau_k: (0.008, 0.008), click: 0.8, trim: 0.523, ..RIM_POP };

fn rim_preset(name: &str) -> Option<&'static RimPreset> {
    match name {
        "pop" => Some(&RIM_POP),
        "hiphop" => Some(&RIM_HIPHOP),
        "club" => Some(&RIM_CLUB),
        _ => None,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct RimNote {
    f: f64,
    modes: [(f64, f64); 3],
    tau: f64,
    click: f64,
    drive: f64,
    norm: f64,
    gain: f64,
    seed: u64,
}

pub fn rimshot(params: Option<&RimshotParams>, info: &SampleInfo, state: &mut DrumState) -> Option<f64> {
    if state.prod.family == 105 {
        return None;
    }
    if state.prod.family != 5 || state.prod.r.is_none() {
        let Some(pre) = params.and_then(|p| p.preset.as_deref()).and_then(rim_preset) else {
            // Not one of ours: say so once, so the physical drum does not
            // pay for this lookup on every sample of the note.
            state.prod.family = 105;
            return None;
        };
        let live: &[(String, u32)] = params.map(|x| x.live.as_slice()).unwrap_or(&[]);
        let args = params.map(|x| &x.waves);
        let tone = macro_value(&state.macro_mod, args, live, "tone", params.and_then(|x| x.tone), pre.tone);
        let length = macro_value(&state.macro_mod, args, live, "length", params.and_then(|x| x.length), pre.length);
        let tune = p(params.and_then(|x| x.tune), 1.0);
        let agg = aggression(info.gain);
        state.prod.f[0].bandpass(info.sample_rate, pre.click_hz, 1.0);
        let drive = pre.drive * (0.7 + 0.4 * agg);
        state.prod.r = Some(RimNote {
            f: pre.base_hz * tune * reach(tone, pre.tone, 0.85 + 0.3 * pre.tone, (0.4, 2.5), true) * (note_hz(info) / REF).powf(0.5),
            modes: pre.modes,
            tau: reach(length, pre.length, pre.tau_k.0 + pre.length * pre.tau_k.1, (0.002, 0.15), true),
            click: pre.click * (0.5 + 0.5 * agg),
            drive,
            norm: 1.0 / clip(drive),
            gain: RIM_OUT * pre.trim,
            seed: seed_mono(state, 0x2143),
        });
        state.prod.family = 5;
    }
    let r = state.prod.r.unwrap();
    let i = info.sample_index;
    let t = i as f64 / info.sample_rate;
    let mut tone = 0.0;
    for (k, (ratio, amp)) in r.modes.iter().enumerate() {
        // Higher modes die faster, as they do on wood and metal.
        tone += amp * (TAU * r.f * ratio * t).sin() * (-t * (1.0 + k as f64) / r.tau).exp();
    }
    let onset = (t / 0.0002).min(1.0);
    let click = state.prod.f[0].process(noise(i, r.seed)) * (-t / 0.0025).exp() * r.click * 4.0;
    let out = clip((tone + click) * onset * r.drive) * r.norm;
    Some(out * info.gain * r.gain)
}
