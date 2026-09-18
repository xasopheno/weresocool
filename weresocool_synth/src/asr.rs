use crate::{gain::gain_at_index, voice::Voice};
use weresocool_ast::ASR;

impl Voice {
    pub fn calculate_op_gain(
        &mut self,
        next_out: bool,
        silence_now: bool,
        silence_next: bool,
        index: usize,
        total_length: usize,
    ) -> f64 {
        // Drums have internal envelopes that already shape the attack — an
        // outer attack ramp on top buries the transient. On a note-on we pass
        // past_gain = current_gain so `gain_at_index` in the attack branch
        // becomes a no-op (start == target). But NOT when fading into silence
        // (current gain ≈ 0): there the attack branch IS the fade-out ramp
        // from the previous note's gain, and zeroing past_gain would cut the
        // drum's ring-out dead instead of fading it.
        let is_drum = self.osc_type.is_drum();
        let past_gain = if is_drum && !silence_now {
            self.current.gain
        } else {
            self.past.gain
        };
        envelope_at(
            past_gain,
            self.current.gain,
            next_out || self.asr == ASR::Long,
            silence_now,
            silence_next,
            index,
            self.attack,
            self.decay,
            total_length,
        )
    }
}

/// The envelope at one sample, as a pure function — evaluated per sample by
/// the voice, so the shape is the same at every block size. It used to be
/// evaluated once per block, at the block's end, and drawn straight from the
/// last block's value: exact at block ends, and between them a line, so a
/// 62 ms attack rendered offline in 256 ms blocks took 256 ms.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn envelope_at(
    past_gain: f64,
    current_gain: f64,
    long: bool,
    silence_now: bool,
    silence_next: bool,
    index: usize,
    attack_length: usize,
    decay_length: usize,
    total_length: usize,
) -> f64 {
    if long {
        calculate_long_gain(past_gain, current_gain, silence_now, index, attack_length, decay_length, total_length)
    } else {
        calculate_short_gain(past_gain, current_gain, silence_next, index, attack_length, decay_length, total_length)
    }
}

/// Calculate gain when decay happens during current op
pub fn calculate_short_gain(
    past_gain: f64,
    current_gain: f64,
    silence_next: bool,
    index: usize,
    mut attack_length: usize,
    mut decay_length: usize,
    total_length: usize,
) -> f64 {
    let short = is_short(total_length, attack_length, decay_length);
    if short {
        attack_length = total_length / 2;
        decay_length = total_length / 2;
    };

    if index < attack_length {
        gain_at_index(past_gain, current_gain, index, attack_length)
    } else if index > total_length - decay_length && silence_next {
        // From full at the start of the decay window to nothing at the note's
        // last sample. This ran backwards — `total_length - index` — so a
        // "decay" rose from nothing to full over its window and every `AD`
        // note of this kind ended at its loudest.
        gain_at_index(current_gain, 0.0, index - (total_length - decay_length), decay_length)
    } else {
        current_gain
    }
}
/// Calculate gain when decay happens during next op
pub fn calculate_long_gain(
    past_gain: f64,
    current_gain: f64,
    silence_now: bool,
    index: usize,
    mut attack_length: usize,
    mut decay_length: usize,
    total_length: usize,
) -> f64 {
    let short = is_short(total_length, attack_length, decay_length);
    if short {
        attack_length = total_length;
        decay_length = total_length;
    };
    if index < attack_length {
        gain_at_index(past_gain, current_gain, index, attack_length)
    } else if index < decay_length && silence_now {
        gain_at_index(current_gain, 0.0, index, decay_length)
    } else {
        current_gain
    }
}

pub const fn is_short(total_length: usize, attack_length: usize, decay_length: usize) -> bool {
    total_length <= attack_length + decay_length
}
