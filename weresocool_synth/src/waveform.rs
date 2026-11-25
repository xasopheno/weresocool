use crate::drums::dsp::{fast_noise, TAU};
use crate::drums::state::DrumState;
use crate::voice::{SampleInfo, Voice};
use weresocool_ast::OscType;
use weresocool_shared::r_to_f64;

/// The polynomial BLEP: what to add around a step of two so the step is
/// band-limited rather than a click's worth of aliasing. `t` is the phase
/// since the step, 0..1, and `dt` is a cycle's worth of one sample.
///
/// Two samples either side of the edge are corrected with the integral of
/// a triangle, which is the cheapest thing that removes most of the fold-
/// back. It is a pure function of the phase, so a render is identical
/// offline, live and at any block size, like everything else here.
#[inline(always)]
fn poly_blep(t: f64, dt: f64) -> f64 {
    if !(dt > 0.0) || dt >= 0.5 {
        return 0.0;
    }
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

impl Voice {
    #[inline]
    pub fn calculate_current_phase(info: &SampleInfo, _osc_type: &OscType, prev_phase: f64) -> f64 {
        if info.gain == 0.0 {
            0.0
        } else {
            (TAU / info.sample_rate).mul_add(info.frequency, prev_phase) % TAU
        }
    }
}
pub trait Waveform {
    /// `state` is per-voice drum filter state. Non-drum oscillators ignore it.
    fn generate_sample(&self, info: SampleInfo, phase: f64, state: &mut DrumState) -> f64;
}

impl Waveform for OscType {
    #[inline]
    fn generate_sample(&self, info: SampleInfo, phase: f64, state: &mut DrumState) -> f64 {
        match self {
            OscType::None => phase.sin() * info.gain,
            OscType::Sine { pow } => {
                let value = match pow {
                    Some(p) => {
                        let power = r_to_f64(*p);
                        f64::powf(phase, power).sin() / power
                    }
                    None => phase.sin(),
                };
                value * info.gain
            }
            OscType::Fm { defs } => {
                let carrier_freq = info.frequency;
                let rate_factor = TAU / info.sample_rate;

                let modulator_samples = defs
                    .iter()
                    .map(|def| {
                        let modulation_index = r_to_f64(def.depth);
                        let modulator_frequency_multiple = r_to_f64(def.fm);
                        let modulator_freq = carrier_freq * modulator_frequency_multiple;
                        let modulator_phase = (rate_factor.mul_add(modulator_freq, phase)) % TAU;

                        modulator_phase.sin() * modulation_index
                    })
                    .sum::<f64>();

                let carrier_phase =
                    (rate_factor.mul_add(carrier_freq, phase + modulator_samples)) % TAU;

                carrier_phase.sin() * info.gain
            }
            OscType::Triangle { pow } => {
                let value = match pow {
                    Some(p) => {
                        let power = r_to_f64(*p);
                        (f64::powf(phase, power).sin().abs() * 2.0 - 1.0) / power
                    }
                    None => phase.sin().abs() * 2.0 - 1.0,
                };
                value * info.gain
            }
            OscType::Square { width } => {
                // The edges are where `sin(phase)` crosses `width`: down at
                // `asin(w)`, up half a turn later. Both get a BLEP, so the
                // pulse is what it says it is instead of a cycle's worth of
                // broadband error folded back under Nyquist.
                // The written width plus whatever rides it, so a pulse can
                // sweep: `Square Lfo { base: 0, rate: 1/4, depth: 4/5 }`.
                let _ = width;
                let w = info.width.clamp(-0.999, 0.999);
                let naive = if phase.sin() > w { -1. } else { 1. };
                let t = phase / TAU;
                let dt = info.frequency / info.sample_rate;
                let a = w.asin() / TAU;
                let down = (t - a).rem_euclid(1.0);
                let up = (t - (0.5 - a)).rem_euclid(1.0);
                (naive + poly_blep(up, dt) - poly_blep(down, dt)) * info.gain
            }
            // `phase` is in [0, TAU): a ramp from -1 to 1 with no DC. (This
            // used to read `phase / TAU - 0.5_f64.floor()`, and `.floor()`
            // binds to the literal, so it subtracted zero: a saw from 0 to 2
            // with a DC offset of the whole gain, and a thump at every note
            // boundary.)
            OscType::Saw => {
                // A saw drops by two at every wrap, and a step between two
                // samples is broadband: without the BLEP a fifth of the
                // energy at 185 Hz lands off the harmonic series, and more
                // the higher it plays.
                let t = phase / TAU;
                (2.0 * t - 1.0 - poly_blep(t, info.frequency / info.sample_rate)) * info.gain
            }
            // Air, not a pitch. This used to be a sine whose phase took a
            // random nudge each sample, which is a warble centred on the
            // note — its spectrum followed `Fm`, so every breath, hiss and
            // cymbal in the library was a narrow band near the fundamental
            // rather than the broadband it was written as.
            OscType::Noise => fast_noise(info.sample_index, 0x5EED_1A9E_D00D_F00D) * info.gain,
            // Two operators and feedback, on the unwrapped cycle count so a
            // non-integer ratio never jumps at the carrier's wrap.
            OscType::Fm2 { ratio, feedback, .. } => {
                let k = info.cycles;
                let m = (TAU * k * r_to_f64(*ratio)).sin();
                let y = (TAU * k + info.fm_index * m + r_to_f64(*feedback) * state.fm_prev).sin();
                state.fm_prev = y;
                y * info.gain
            }
            // Rendered by the voice from a parsed, cached shape; this is the
            // fallback if one ever reaches here.
            OscType::Fn { .. } | OscType::Table { .. } | OscType::Strike { .. } | OscType::Bow { .. } => phase.sin() * info.gain,
            // The bus puts the named line here.

            OscType::Kick { params } => crate::drums::render_kick(params, info, state),
            OscType::Snare { params } => crate::drums::render_snare(params, info, state),
            OscType::HiHat { open, params } => crate::drums::render_hihat(open, params, info, state),
            OscType::Clap { params } => crate::drums::render_clap(params, info, state),
            OscType::Rimshot { params } => crate::drums::render_rimshot(params, info, state),
            OscType::Tom { params } => crate::drums::render_tom(params, info, state),
            OscType::Ride { params } => crate::drums::render_ride(params, info, state),
            OscType::Crash { params } => crate::drums::render_crash(params, info, state),
            OscType::Shaker { params } => crate::drums::render_shaker(params, info, state),
            OscType::Cowbell { params } => crate::drums::render_cowbell(params, info, state),
        }
    }
}

#[cfg(test)]
mod saw_tests {
    use super::*;

    #[test]
    fn saw_is_centred_and_spans_minus_one_to_one() {
        let info = SampleInfo { width: 1.0, frequency: 100.0, gain: 1.0, sample_index: 0, total_samples: 1, sample_rate: 48_000.0, fm_index: 0.0, cycles: 0.0 };
        let mut state = DrumState::default();
        let n = 4800; // ten cycles
        let mut sum = 0.0;
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        for i in 0..n {
            let phase = (TAU * 100.0 * i as f64 / 48_000.0) % TAU;
            let s = OscType::Saw.generate_sample(info, phase, &mut state);
            sum += s;
            lo = lo.min(s);
            hi = hi.max(s);
        }
        assert!((sum / n as f64).abs() < 0.01, "mean {}", sum / n as f64);
        assert!(lo < -0.99 && hi > 0.99, "range {lo}..{hi}");
    }
}
