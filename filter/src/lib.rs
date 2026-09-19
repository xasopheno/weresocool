mod test;
use num_rational::Rational64;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::f64::consts::PI;
use std::hash::{Hash, Hasher};
use weresocool_shared::{r_to_f64, Settings};

const TAU: f64 = PI * 2.0;

#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Hash, Ord, Serialize, Deserialize, Copy)]
pub enum BiquadFilterType {
    Lowpass,
    Highpass,
    Bandpass,
    // Notch,
    // Peak,
    // LowShelf,
    // HighShelf,
}

#[derive(Clone, Debug, PartialEq, PartialOrd, Eq, Hash, Ord, Serialize, Deserialize)]
pub struct BiquadFilterDef {
    pub hash: String,
    pub filter_type: BiquadFilterType,
    pub cutoff_frequency: Rational64,
    pub q_factor: Rational64,
}

impl BiquadFilterDef {
    pub fn to_filter(&self) -> BiquadFilter {
        match self.filter_type {
            BiquadFilterType::Lowpass => lowpass_filter(
                self.hash.clone(),
                r_to_f64(self.cutoff_frequency),
                r_to_f64(self.q_factor),
            ),
            BiquadFilterType::Highpass => highpass_filter(
                self.hash.clone(),
                r_to_f64(self.cutoff_frequency),
                r_to_f64(self.q_factor),
            ),
            BiquadFilterType::Bandpass => bandpass_filter(
                self.hash.clone(),
                r_to_f64(self.cutoff_frequency),
                r_to_f64(self.q_factor),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiquadFilter {
    pub hash: String,
    /// Feedforward coefficients for the current and two previous inputs
    feedforward_coefs: [f64; 3],
    /// Feedback coefficients for the two previous outputs
    feedback_coefs: [f64; 3],
    /// The two most recent input values
    input_history: [f64; 2],
    /// The two most recent output values
    output_history: [f64; 2],
}

impl Ord for BiquadFilter {
    fn cmp(&self, other: &Self) -> Ordering {
        self.feedforward_coefs[0]
            .partial_cmp(&other.feedforward_coefs[0])
            .unwrap_or(Ordering::Equal)
    }
}

impl PartialOrd for BiquadFilter {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for BiquadFilter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for coef in &self.feedforward_coefs {
            coef.to_bits().hash(state);
        }
        for coef in &self.feedback_coefs {
            coef.to_bits().hash(state);
        }
        for hist in &self.input_history {
            hist.to_bits().hash(state);
        }
        for hist in &self.output_history {
            hist.to_bits().hash(state);
        }
    }
}

impl Eq for BiquadFilter {}

impl BiquadFilter {
    pub fn new(hash: String, feedforward_coefs: [f64; 3], feedback_coefs: [f64; 3]) -> Self {
        BiquadFilter {
            hash,
            feedforward_coefs,
            feedback_coefs,
            input_history: [0.0; 2],
            output_history: [0.0; 2],
        }
    }

    /// Retune in place: new coefficients, the history kept, so a sweep is a
    /// sweep and not a restart.
    pub fn set_coefs(&mut self, feedforward_coefs: [f64; 3], feedback_coefs: [f64; 3]) {
        self.feedforward_coefs = feedforward_coefs;
        self.feedback_coefs = feedback_coefs;
    }

    pub fn process(&mut self, input_sample: f64) -> f64 {
        let filtered_output = self.feedforward_coefs[0] * input_sample
            + self.feedforward_coefs[1] * self.input_history[0]
            + self.feedforward_coefs[2] * self.input_history[1]
            - self.feedback_coefs[1] * self.output_history[0]
            - self.feedback_coefs[2] * self.output_history[1];

        self.update_history(input_sample, filtered_output);
        filtered_output
    }

    fn update_history(&mut self, input_sample: f64, filtered_output: f64) {
        self.input_history.rotate_right(1);
        self.input_history[0] = input_sample;
        self.output_history.rotate_right(1);
        self.output_history[0] = filtered_output;
    }
}

pub fn lowpass_filter(hash: String, cutoff_frequency: f64, quality_factor: f64) -> BiquadFilter {
    let (feedforward_coefs, feedback_coefs) = lowpass_coefs(cutoff_frequency, quality_factor);
    BiquadFilter::new(hash, feedforward_coefs, feedback_coefs)
}

pub fn highpass_filter(hash: String, cutoff_frequency: f64, quality_factor: f64) -> BiquadFilter {
    let (feedforward_coefs, feedback_coefs) = highpass_coefs(cutoff_frequency, quality_factor);
    BiquadFilter::new(hash, feedforward_coefs, feedback_coefs)
}

pub fn bandpass_filter(hash: String, cutoff_frequency: f64, quality_factor: f64) -> BiquadFilter {
    let (feedforward_coefs, feedback_coefs) = bandpass_coefs(cutoff_frequency, quality_factor);
    BiquadFilter::new(hash, feedforward_coefs, feedback_coefs)
}

/// Largest usable cutoff, as a fraction of the sample rate.
///
/// Above Nyquist the RBJ cookbook stops meaning anything: `sin(w)` goes
/// NEGATIVE, so `alpha` goes negative, so the `(1 - alpha) / (1 + alpha)`
/// feedback term climbs past 1 and both poles leave the unit circle. The
/// filter is then unconditionally unstable and its output reaches infinity in
/// a few thousand samples, which becomes NaN and — because every later stage
/// is arithmetic on that — silently turns the ENTIRE remaining render into
/// NaN. No error, no warning, just a file of nothing.
///
/// A cutoff is easy to write past Nyquist by accident, because `Lowpass`'s
/// cutoff is a RATIO OF `f`, not a frequency: at `f: 165`, `Lowpass 1400`
/// asks for 231 kHz. Clamping here costs one `min` and turns a catastrophe
/// into "the filter is wide open", which is what a cutoff above the audible
/// range should do anyway.
const MAX_CUTOFF_RATIO: f64 = 0.45;

#[inline]
fn normalized_angular(cutoff_frequency: f64, sample_rate: f64) -> f64 {
    let nyquist_limit = sample_rate * MAX_CUTOFF_RATIO;
    let safe = cutoff_frequency.clamp(1.0, nyquist_limit);
    TAU * safe / sample_rate
}

pub fn lowpass_coefs(cutoff_frequency: f64, quality_factor: f64) -> ([f64; 3], [f64; 3]) {
    let normalized_cutoff = normalized_angular(cutoff_frequency, Settings::global().sample_rate);
    let alpha = normalized_cutoff.sin() / (2.0 * quality_factor);
    let normalization_factor = 1.0 + alpha;
    let cos_normalized_cutoff = normalized_cutoff.cos();
    let common_feedforward = (1.0 - cos_normalized_cutoff) / 2.0 / normalization_factor;

    let feedforward_coefs = [
        common_feedforward,
        2.0 * common_feedforward,
        common_feedforward,
    ];
    let feedback_coefs = [
        1.0,
        -2.0 * cos_normalized_cutoff / normalization_factor,
        (1.0 - alpha) / normalization_factor,
    ];

    (feedforward_coefs, feedback_coefs)
}

pub fn highpass_coefs(cutoff_frequency: f64, quality_factor: f64) -> ([f64; 3], [f64; 3]) {
    let normalized_cutoff = normalized_angular(cutoff_frequency, Settings::global().sample_rate);
    let alpha = normalized_cutoff.sin() / (2.0 * quality_factor);
    let normalization_factor = 1.0 + alpha;
    let cos_normalized_cutoff = normalized_cutoff.cos();
    let common_feedforward = (1.0 + cos_normalized_cutoff) / 2.0 / normalization_factor;

    let feedforward_coefs = [
        common_feedforward,
        -2.0 * common_feedforward,
        common_feedforward,
    ];
    let feedback_coefs = [
        1.0,
        -2.0 * cos_normalized_cutoff / normalization_factor,
        (1.0 - alpha) / normalization_factor,
    ];

    (feedforward_coefs, feedback_coefs)
}

pub fn bandpass_coefs(center_frequency: f64, quality_factor: f64) -> ([f64; 3], [f64; 3]) {
    let normalized_center = normalized_angular(center_frequency, Settings::global().sample_rate);
    let alpha = normalized_center.sin() / (2.0 * quality_factor);
    let cos_normalized_center = normalized_center.cos();

    let mut feedforward_coefs = [alpha, 0.0, -alpha];
    let mut feedback_coefs = [1.0 + alpha, -2.0 * cos_normalized_center, 1.0 - alpha];

    let normalization_factor = feedback_coefs[0];
    feedforward_coefs
        .iter_mut()
        .for_each(|x| *x /= normalization_factor);
    feedback_coefs
        .iter_mut()
        .for_each(|x| *x /= normalization_factor);

    (feedforward_coefs, feedback_coefs)
}

#[cfg(test)]
mod nyquist_tests {
    use super::*;

    /// `Lowpass`'s cutoff is a RATIO OF `f`, so `Lowpass 1400` at `f: 165` asks
    /// for 231 kHz. Before the clamp that produced a negative `alpha`, a
    /// feedback term of 1.6, poles outside the unit circle, and an output that
    /// reached 1e308 within a few thousand samples. Everything downstream is
    /// arithmetic on that, so ONE such filter turned an entire render into NaN
    /// — in the case that found this, 3.3 million samples out of 3.5 million.
    fn drive(mut f: BiquadFilter) -> (f64, bool) {
        let mut worst = 0.0_f64;
        let mut finite = true;
        for i in 0..96_000 {
            let x = (i as f64 / 137.0) % 2.0 - 1.0;
            let y = f.process(x);
            if !y.is_finite() {
                finite = false;
                break;
            }
            worst = worst.max(y.abs());
        }
        (worst, finite)
    }

    fn init() {
        weresocool_shared::Settings::init(48_000.0, 1024);
    }

    #[test]
    fn a_cutoff_far_above_nyquist_stays_stable() {
        init();
        for &c in &[231_000.0, 96_000.0, 24_001.0, 1e9] {
            let (peak, finite) = drive(lowpass_filter("t".into(), c, 2.0));
            assert!(finite, "lowpass at {c} Hz went non-finite");
            assert!(peak < 8.0, "lowpass at {c} Hz rang up to {peak}");
            let (peak, finite) = drive(highpass_filter("t".into(), c, 2.0));
            assert!(finite, "highpass at {c} Hz went non-finite");
            assert!(peak < 8.0, "highpass at {c} Hz rang up to {peak}");
            let (peak, finite) = drive(bandpass_filter("t".into(), c, 2.0));
            assert!(finite, "bandpass at {c} Hz went non-finite");
            assert!(peak < 8.0, "bandpass at {c} Hz rang up to {peak}");
        }
    }

    #[test]
    fn a_cutoff_at_or_below_zero_stays_stable() {
        init();
        for &c in &[0.0, -1.0, -50_000.0] {
            let (_, finite) = drive(lowpass_filter("t".into(), c, 2.0));
            assert!(finite, "lowpass at {c} Hz went non-finite");
        }
    }

    /// The clamp must not touch anything in range.
    #[test]
    fn ordinary_cutoffs_are_unchanged() {
        init();
        for &c in &[100.0, 1_000.0, 5_000.0, 15_000.0] {
            let (ff, fb) = lowpass_coefs(c, 2.0);
            let (eff, efb) = {
                let w = TAU * c / 48_000.0;
                let alpha = w.sin() / 4.0;
                let n = 1.0 + alpha;
                let cw = w.cos();
                let cf = (1.0 - cw) / 2.0 / n;
                ([cf, 2.0 * cf, cf], [1.0, -2.0 * cw / n, (1.0 - alpha) / n])
            };
            for i in 0..3 {
                assert!((ff[i] - eff[i]).abs() < 1e-15, "ff at {c}");
                assert!((fb[i] - efb[i]).abs() < 1e-15, "fb at {c}");
            }
        }
    }
}

/// Notch at `center_frequency`, width from `quality_factor`.
pub fn notch_coefs(center_frequency: f64, quality_factor: f64) -> ([f64; 3], [f64; 3]) {
    let w = normalized_angular(center_frequency, Settings::global().sample_rate);
    let alpha = w.sin() / (2.0 * quality_factor.max(0.05));
    let cos = w.cos();
    let a0 = 1.0 + alpha;
    ([1.0 / a0, -2.0 * cos / a0, 1.0 / a0], [1.0, -2.0 * cos / a0, (1.0 - alpha) / a0])
}

/// A bell at `center_frequency`: `gain` is an amplitude ratio (2 is +6 dB,
/// 1/2 is −6 dB), `quality_factor` its width.
pub fn peak_coefs(center_frequency: f64, quality_factor: f64, gain: f64) -> ([f64; 3], [f64; 3]) {
    let w = normalized_angular(center_frequency, Settings::global().sample_rate);
    let a = gain.max(1e-4).sqrt();
    let alpha = w.sin() / (2.0 * quality_factor.max(0.05));
    let cos = w.cos();
    let a0 = 1.0 + alpha / a;
    (
        [(1.0 + alpha * a) / a0, -2.0 * cos / a0, (1.0 - alpha * a) / a0],
        [1.0, -2.0 * cos / a0, (1.0 - alpha / a) / a0],
    )
}

/// A low shelf: everything below `corner_frequency` by `gain` (amplitude ratio).
pub fn lowshelf_coefs(corner_frequency: f64, quality_factor: f64, gain: f64) -> ([f64; 3], [f64; 3]) {
    let w = normalized_angular(corner_frequency, Settings::global().sample_rate);
    let a = gain.max(1e-4).sqrt();
    let alpha = w.sin() / (2.0 * quality_factor.max(0.05));
    let cos = w.cos();
    let s2 = 2.0 * a.sqrt() * alpha;
    let a0 = (a + 1.0) + (a - 1.0) * cos + s2;
    (
        [
            a * ((a + 1.0) - (a - 1.0) * cos + s2) / a0,
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos) / a0,
            a * ((a + 1.0) - (a - 1.0) * cos - s2) / a0,
        ],
        [1.0, -2.0 * ((a - 1.0) + (a + 1.0) * cos) / a0, ((a + 1.0) + (a - 1.0) * cos - s2) / a0],
    )
}

/// A high shelf: everything above `corner_frequency` by `gain` (amplitude ratio).
pub fn highshelf_coefs(corner_frequency: f64, quality_factor: f64, gain: f64) -> ([f64; 3], [f64; 3]) {
    let w = normalized_angular(corner_frequency, Settings::global().sample_rate);
    let a = gain.max(1e-4).sqrt();
    let alpha = w.sin() / (2.0 * quality_factor.max(0.05));
    let cos = w.cos();
    let s2 = 2.0 * a.sqrt() * alpha;
    let a0 = (a + 1.0) - (a - 1.0) * cos + s2;
    (
        [
            a * ((a + 1.0) + (a - 1.0) * cos + s2) / a0,
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos) / a0,
            a * ((a + 1.0) + (a - 1.0) * cos - s2) / a0,
        ],
        [1.0, 2.0 * ((a - 1.0) - (a + 1.0) * cos) / a0, ((a + 1.0) - (a - 1.0) * cos - s2) / a0],
    )
}
