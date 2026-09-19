//! A filter inside the voice, with its parameters as polynomials in time.

use crate::effects::FilterMode;
use crate::modulation::Poly;
use serde::{Deserialize, Serialize};
use weresocool_filter::{bandpass_coefs, highpass_coefs, highshelf_coefs, lowpass_coefs, lowshelf_coefs, notch_coefs, peak_coefs, BiquadFilter};

/// `Lowpass { cutoff: …, q: … }` once it reaches the voice: cutoff in Hz and
/// `q`, each a constant plus its waves. A constant filter is built once at
/// the op; a modulated one is retuned on the 32-sample control grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceFilterDef {
    pub mode: FilterMode,
    pub cutoff: Poly,
    pub q: Poly,
    /// Amplitude ratio for `Peak` and the shelves.
    #[serde(default = "unit_poly")]
    pub gain: Poly,
}

fn unit_poly() -> Poly {
    Poly { base: 1.0, terms: Vec::new() }
}

impl VoiceFilterDef {
    pub fn is_modulated(&self) -> bool {
        !self.cutoff.is_constant() || !self.q.is_constant() || !self.gain.is_constant()
    }

    /// The biquad coefficients at one instant.
    pub fn coefs(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> ([f64; 3], [f64; 3]) {
        let fc = self.cutoff.at(piece_at, note_at, sample_rate).clamp(1.0, sample_rate * 0.45);
        let q = self.q.at(piece_at, note_at, sample_rate).max(0.05);
        let gain = self.gain.at(piece_at, note_at, sample_rate).max(1e-4);
        match self.mode {
            FilterMode::Lowpass => lowpass_coefs(fc, q),
            FilterMode::Highpass => highpass_coefs(fc, q),
            FilterMode::Bandpass => bandpass_coefs(fc, q),
            FilterMode::Notch => notch_coefs(fc, q),
            FilterMode::Peak => peak_coefs(fc, q, gain),
            FilterMode::Lowshelf => lowshelf_coefs(fc, q, gain),
            FilterMode::Highshelf => highshelf_coefs(fc, q, gain),
            // Bus only; the grammar never puts it on a voice.
            FilterMode::Ladder => lowpass_coefs(fc, q),
        }
    }

    pub fn to_filter(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> BiquadFilter {
        let (a, b) = self.coefs(piece_at, note_at, sample_rate);
        BiquadFilter::new(String::new(), a, b)
    }
}
