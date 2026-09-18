//! A filter inside the voice, with its parameters as polynomials in time.

use crate::effects::FilterMode;
use crate::modulation::Poly;
use serde::{Deserialize, Serialize};
use weresocool_filter::{bandpass_coefs, highpass_coefs, lowpass_coefs, BiquadFilter};

/// `Lowpass { cutoff: …, q: … }` once it reaches the voice: cutoff in Hz and
/// `q`, each a constant plus its waves. A constant filter is built once at
/// the op; a modulated one is retuned on the 32-sample control grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceFilterDef {
    pub mode: FilterMode,
    pub cutoff: Poly,
    pub q: Poly,
}

impl VoiceFilterDef {
    pub fn is_modulated(&self) -> bool {
        !self.cutoff.is_constant() || !self.q.is_constant()
    }

    /// The biquad coefficients at one instant.
    pub fn coefs(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> ([f64; 3], [f64; 3]) {
        let fc = self.cutoff.at(piece_at, note_at, sample_rate).clamp(1.0, sample_rate * 0.45);
        let q = self.q.at(piece_at, note_at, sample_rate).max(0.05);
        match self.mode {
            FilterMode::Lowpass => lowpass_coefs(fc, q),
            FilterMode::Highpass => highpass_coefs(fc, q),
            FilterMode::Bandpass => bandpass_coefs(fc, q),
        }
    }

    pub fn to_filter(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> BiquadFilter {
        let (a, b) = self.coefs(piece_at, note_at, sample_rate);
        BiquadFilter::new(String::new(), a, b)
    }
}
