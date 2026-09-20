use std::f64::consts::TAU;
use crate::{
    gain::gain_at_index,
    sample::{DrumState, Waveform},
    loudness::loudness_normalization,
    Offset, SynthOp,
};

use weresocool_ast::{OscType, ASR};
use weresocool_filter::*;
use weresocool_shared::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub index: usize,
    pub past: VoiceState,
    pub current: VoiceState,
    pub offset_past: VoiceState,
    pub offset_current: VoiceState,
    /// Where a note's glide starts: the frequency heard at the end of the
    /// op before it, latched at this op's first sample. The glide runs on
    /// the op clock from here to the note's own (modulated) frequency, so
    /// it is the same at any block size and a term is never counted twice.
    pub glide_from: f64,
    pub phase: f64,
    pub old_phase: f64,
    /// Unwrapped cycles, alongside `phase`, reset with it.
    pub cycles: f64,
    pub old_cycles: f64,
    pub osc_type: OscType,
    pub old_osc_type: Option<OscType>,
    /// A parsed `Fn` or a table of floats for the current oscillator, built
    /// when the oscillator changes.
    pub wave_cache: Option<(OscType, WaveKind)>,
    pub old_wave_cache: Option<(OscType, WaveKind)>,
    pub attack: usize,
    pub decay: usize,
    pub asr: ASR,
    pub filters: Option<Vec<BiquadFilter>>,
    pub old_filters: Option<Vec<BiquadFilter>>,
    /// What `filters` was built from — compared to the next op's to decide
    /// on a crossfade, and read on the control grid to retune the ones
    /// with waves on them.
    pub filter_defs: Vec<crate::VoiceFilterDef>,
    pub filters_modulated: bool,
    /// The bodies this voice's notes strike, with their tails. See
    /// `crate::voice_body`. `None` until an op carries a `Body`; kept after,
    /// so the tails ring through the rests and notes that follow.
    pub body: Option<crate::VoiceBody>,
    /// The live trigger: whether its knob was up at the last sample, and the
    /// absolute sample of the last rise. While a rise is in force the note
    /// clock counts from it instead of from the op.
    pub trigger_up: bool,
    pub trigger_at: Option<u64>,
    pub filter_crossfade_index: usize,
    pub osc_crossfade_index: usize,
    pub smoothed_gain: f64,  // Exponentially smoothed gain for click-free transitions
    /// The envelope's value at the end of the last block rendered, in the
    /// units of `current.gain`. This is where the voice actually IS when an
    /// op ends — an `AD` note has decayed to nothing by its last sample —
    /// and it is where the next op's ramp has to start. Starting from the
    /// written gain instead put a re-attack, one block wide, at the head of
    /// every rest after every `AD` note: inaudible at a big offline block,
    /// a click at a live one. Measured.
    pub envelope_at_end: f64,
    /// `envelope_at_end` carried across an op change, in RENDERED units
    /// (after loudness normalisation), so the next op starts its ramp at the
    /// level the ear last heard even when its own loudness differs. Divided
    /// by the new op's loudness on its first block to become `past.gain`.
    pub past_rendered: f64,
    /// One entry per modulation term of the current op — see
    /// `modulation::apply_cached`.
    pub mod_cache: Vec<crate::modulation::ModCache>,
    pub drum_state: DrumState,  // Per-voice biquad filter states for drum synth
    /// The ear. Built on first use, because a `Voice` is created before the
    /// sample rate is known and a placement is rare enough not to pay for
    /// itself in every voice that never moves.
    pub spatializer: Option<crate::spatial::Spatializer>,
}

#[derive(Clone, Debug, PartialEq, Copy)]
pub struct SampleInfo {
    pub frequency: f64,
    pub gain: f64,
    /// `FmOsc { }`'s modulation index at this sample: the written constant
    /// plus its terms.
    pub fm_index: f64,
    /// Unwrapped cycles since the note began, for waveforms that need more
    /// than a wrapped phase (`Fn`, `Table`, `FmOsc { }`).
    pub cycles: f64,
    /// Current sample index within the note (0 to total_samples-1)
    pub sample_index: usize,
    /// Total number of samples in this note
    pub total_samples: usize,
    /// Cached sample rate to avoid per-sample Settings lookup
    pub sample_rate: f64,
}

#[derive(Clone, Debug, PartialEq)]
/// Stores state which allow for a 1-step look back at the previously rendered values.
pub struct VoiceState {
    pub frequency: f64,
    pub gain: f64,
    pub osc_type: OscType,
}

impl VoiceState {
    pub const fn init() -> Self {
        Self {
            frequency: 0.0,
            gain: 0.0,
            osc_type: OscType::None,
        }
    }

    /// Check if the previous voice state was silent
    pub fn silent(&self) -> bool {
        self.frequency < Settings::global().min_freq || self.gain == 0.0
    }
}

/// `Portamento 1`, the default: a point's `portamento` times 1024 samples.
const DEFAULT_PORTAMENTO: usize = 1024;

impl Voice {
    pub fn init(index: usize) -> Self {
        Self {
            index,
            past: VoiceState::init(),
            current: VoiceState::init(),
            offset_past: VoiceState::init(),
            offset_current: VoiceState::init(),
            glide_from: 0.0,
            phase: 0.0,
            old_phase: 0.0,
            cycles: 0.0,
            old_cycles: 0.0,
            wave_cache: None,
            old_wave_cache: None,
            osc_type: OscType::None,
            old_osc_type: None,
            attack: Settings::global().sample_rate as usize,
            decay: Settings::global().sample_rate as usize,
            asr: ASR::Long,
            filters: None,
            old_filters: None,
            filter_defs: Vec::new(),
            filters_modulated: false,
            body: None,
            trigger_up: false,
            trigger_at: None,
            filter_crossfade_index: 0,
            osc_crossfade_index: 0,
            smoothed_gain: 0.0,
            envelope_at_end: 0.0,
            past_rendered: 0.0,
            mod_cache: Vec::new(),
            drum_state: {
                let mut s = DrumState::default();
                s.voice_index = index as u32;
                // Haas delay: left channel (voice 0) at zero, right (voice 1)
                // lags by 3 samples (~62 µs at 48 kHz) on all noise reads.
                // Brain reads this as "wide source," not as echo.
                s.noise_delay_samples = (index as u32) * 3;
                s
            },
            spatializer: None,
        }
    }

    pub fn copy_state_from(&mut self, other: &Voice) {
        *self = other.clone();
    }

    /// Renders a single SynthOp given an Offset
    /// This is where all of the rendering logic for a single synth_op happens
    pub fn generate_waveform<Op: SynthOp>(&mut self, op: &Op, offset: &Offset) -> Vec<f64> {
        self.generate_waveform_into(op, offset, None)
    }

    /// As `generate_waveform`, and additionally fill `send` with this op's
    /// room send: the pre-head signal times the send gain, per sample, when
    /// the op has one (`room_send_gain`). Each ear fills its own.
    pub fn generate_waveform_into<Op: SynthOp>(
        &mut self,
        op: &Op,
        offset: &Offset,
        mut send: Option<&mut Vec<f64>>,
    ) -> Vec<f64> {
        let mut buffer: Vec<f64> = vec![0.0; op.duration_samples()];
        // Everything this note reads — the mic, the knobs, the piece's
        // waves — is read this far back while it renders.
        let _lag = crate::modulation::LagGuard::set(op.lag() as u64);
        if let Some(s) = send.as_deref_mut() {
            s.clear();
            s.resize(op.duration_samples(), 0.0);
        }

        // `op_is_drum`: this op explicitly carries a drum oscillator (a real
        // hit, or at least a drum-typed op). `is_drum`: the oscillator that
        // will actually render — `self.osc_type` after `update()` resolves
        // carry-over, so a kick ringing into a silence op still counts.
        let op_is_drum = op.oscillator_type().is_drum();
        let is_drum = self.osc_type.is_drum();
        let base_fm_index = match &self.osc_type {
            OscType::Fm2 { index, .. } => weresocool_shared::helpers::r_to_f64(*index),
            _ => 0.0,
        };
        let silence_now = self.silence_now();

        // Drum oscillators handle their own perceived loudness — the sine
        // equal-loudness curve makes a 4 kHz hihat lose 9 dB before it even
        // hits the synth, which fights against any Fm-based pitch movement.
        // Keyed on the *rendered* osc so a drum tail carried into a silence
        // op doesn't suddenly pick up the equal-loudness gain tilt.
        let loudness = if is_drum {
            1.0
        } else {
            loudness_normalization(self.offset_current.frequency)
        };
        // The last op's ending level was carried over in rendered units; put
        // it in this op's envelope units so the ramp starts where the ear is.
        if op.sample_index() == 0 && loudness > 0.0 {
            self.past.gain = self.past_rendered / loudness;
        }
        // A `Gm Lfo { base: 0, … }` op has no envelope of its own: the wave is
        // the gain, at the unit gain, from the first sample.
        let term_only = op.term_base().is_some();
        let silence_next = self.silence_next(op);
        let next_out = op.next_out();
        let total_samples = op.total_samples();
        // The envelope, per sample. Everything it reads is fixed for the op.
        let env_past = if is_drum && !silence_now { self.current.gain } else { self.past.gain };
        let (env_current, env_long, env_attack, env_decay) =
            (self.current.gain, next_out || self.asr == ASR::Long, self.attack, self.decay);
        let env_at = move |i: usize| {
            crate::asr::envelope_at(env_past, env_current, env_long, silence_now, silence_next, i, env_attack, env_decay, total_samples)
        };
        let envelope = if term_only {
            self.current.gain
        } else {
            env_at(op.sample_index() + op.duration_samples())
        };
        self.envelope_at_end = envelope * loudness;
        let op_gain = envelope * loudness;

        // .model

        let gain_factor = op_gain * offset.gain;

        let sound_to_silence = self.sound_to_silence();
        let silence_to_sound = self.silence_to_sound();
        // A strike or a bow is its own attack: the note's attack ramp
        // would sit on top of a pulse a few milliseconds long and take
        // most of it.
        let is_exciter = matches!(self.osc_type, OscType::Strike { .. } | OscType::Bow { .. });

        // Exponential smoothing coefficient for click-free gain transitions
        // ~500 samples (~11ms at 44.1kHz) to reach 63% of target
        const GAIN_SMOOTHING_COEF: f64 = 0.002;

        // Cache sample_rate once per op to avoid per-sample Settings lookup
        let sample_rate = Settings::global().sample_rate;

        // Reset drum state only on a true NOTE-ON: the op explicitly carries
        // a drum oscillator AND has audible gain. Silence ops (Fm 0,
        // Silence) keep a drum osc alive via carry-over, but resetting there
        // would retrigger the attack inside the silence — the tail must keep
        // ringing on the persistent note clock instead. The drum sample code
        // re-coefficients the filters on the note's first sample, so this
        // just zeros the history and advances the note counter.
        if op_is_drum && op.sample_index() == 0 && !silence_now {
            self.drum_state.reset();
        }

        // Hoist loop-invariant op + voice state out of the per-sample loop.
        // All of these are constant within a single buffer render: op
        // metadata doesn't change, and the Option<...> variants on filter/
        // osc state are mutated in `update*` methods, not inside this loop.
        let portamento_length = op.portamento();
        let duration_samples = op.duration_samples();
        let last_sample_index = duration_samples.saturating_sub(1);
        let total_samples_for_info = op.total_samples();
        let op_sample_index = op.sample_index();
        let note_base = op.note_sample_index();
        let f_past = self.offset_past.frequency;
        // `f_target` is only mutated on the loop's final iteration via the
        // index == last_sample_index branch — we replicate that update
        // after the loop so the per-sample read is just a local.
        let f_target = self.offset_current.frequency;
        let distortions_slice: &[crate::DistortionDef] = op.distortions();
        let has_distortions = !distortions_slice.is_empty();
        let has_filters = self.filters.is_some();
        let has_old_filters = self.old_filters.is_some();
        let op_has_body = !op.bodies().is_empty();
        let has_body = self.body.is_some();
        // The live trigger. A new op is a new note: it forgets a rise from
        // the op before it.
        let trigger_slot = op.trigger();
        if trigger_slot.is_none() || op_sample_index == 0 {
            self.trigger_at = None;
        }
        // The body follows a pitch that moves under the note — a live
        // `Fm Mic.f`, a written vibrato — at the control grid.
        let f_moves = op.modulations().iter().any(|m| m.target == crate::modulation::ModTarget::Frequency);
        let has_old_osc = self.old_osc_type.is_some();
        let filter_branch_active = has_filters || has_old_filters;

        // DRUM NOTE CLOCK — drum envelopes are functions of time since
        // note-on, not time since op start. A real drum op renders on the
        // op's own clock (identical to the note clock by construction); a
        // tail carried into a silence op — or an old drum osc crossfading
        // out under a new tone — continues from wherever the note left off
        // instead of restarting at 0 and replaying the attack.
        let old_is_drum = self.old_osc_type.as_ref().is_some_and(|o| o.is_drum());
        let any_drum = is_drum || old_is_drum;
        // Soft-choke decay: ~3 ms to 1/e at any sample rate.
        let choke_coef = (-1.0 / (0.003 * sample_rate)).exp();
        let drum_base = if op_is_drum {
            op_sample_index
        } else {
            self.drum_state.note_sample
        };
        let sample_index_base = if any_drum { drum_base } else { op_sample_index };
        let mods = op.modulations();
        let mod_start = op.modulation_start();
        if self.mod_cache.len() != mods.len() {
            self.mod_cache = vec![crate::modulation::ModCache::EMPTY; mods.len()];
        }
        let room_gain = op.room_send_gain();
        // A room's send arm is not heard by an ear — see `feeds_room_first`.
        let placement = if op.binaural() && !op.feeds_room_first() {
            op.placement().cloned()
        } else {
            None
        };
        let mut last_gain_at_end = 0.0_f64;
        let mut last_freq_at_end = f_target;

        // Analyzer-measured initial phase to anchor at a voice birth, or None.
        //
        // We only seed at a TRUE birth — when the voice has actually decayed to
        // silence. `silence_to_sound` is derived from the op's gain *parameters*,
        // but the voice's rendered gain (`offset_past.gain`, where the gain ramp
        // starts) can still carry a residual when a preceding gap was too short
        // to ramp to zero. Anchoring the phase while that residual is audible
        // steps the live waveform — a click. Gating on the prior gain being
        // negligible vs this op's target keeps the seed at real births (the
        // phase benefit) and skips voice-reuse boundaries (no click).
        //
        // The seed is applied AT index 0 below, not before the loop: the gain
        // ramps from 0, so `calculate_current_phase` resets phase to 0 on the
        // first (silent) sample and would wipe a pre-loop seed. Setting it as
        // the index-0 phase anchors the trajectory so index 1+ carry the
        // measured phase as the gain ramps up.
        let seed_phase = if silence_to_sound
            && self.offset_past.gain.abs() <= 0.05 * gain_factor.abs()
        {
            op.initial_phase()
        } else {
            None
        };

        for (index, sample) in buffer.iter_mut().enumerate() {
            // Inlined `calculate_frequency` so the per-sample call doesn't
            // re-read `self.sound_to_silence()` / `self.silence_to_sound()`
            // each iteration (those bools are loop-invariant).
            // The trigger's rise: the note starts again here — the exciter,
            // every envelope on the note clock, the drum, the body's bank.
            let mut restrike = false;
            if let Some(slot) = trigger_slot {
                let up = crate::modulation::read_slot(slot, mod_start + index as u64, op.lag() as u64) >= 0.5;
                if up && !self.trigger_up {
                    self.trigger_at = Some(mod_start + index as u64);
                    restrike = true;
                    if is_drum {
                        self.drum_state.reset();
                    }
                }
                self.trigger_up = up;
            }
            let (note_i, env_i) = match self.trigger_at {
                Some(t) => {
                    let n = (mod_start + index as u64).saturating_sub(t);
                    (n, n as usize)
                }
                None => (note_base + index as u64, op_sample_index + index),
            };
            let frequency = if sound_to_silence { f_past } else { f_target };
            // The glide, on the op clock, applied to the modulated frequency
            // below: from where the last note ended to where this one is.
            let glide = if !sound_to_silence && !silence_to_sound && op_sample_index + index < portamento_length {
                Some((op_sample_index + index) as f64 / portamento_length as f64)
            } else {
                None
            };

            // Exponential smoothing prevents pops on gain changes, but its
            // ~10 ms time constant flattens drum transients — without this
            // branch the first 25 ms of a kick is barely audible. For drums
            // we let *rising* gain pass through instantly (transient survives)
            // but still smooth *falling* gain so the tail doesn't click when
            // a note ends. Sustained tones smooth in both directions.
            // The envelope: the ramp toward this block's target. Modulation
            // rides on top of it per sample and is NOT folded back into it —
            // the block's end value latched below is this ramp, so the next
            // block starts from the envelope, not from the envelope times the
            // LFO. Latching the modulated value compounded the LFO at every
            // block boundary: a window at its peak came out 1.6× too high
            // with one LFO and 12× with two. Measured.
            let ramp_gain = if is_drum {
                if gain_factor >= self.smoothed_gain {
                    self.smoothed_gain = gain_factor;
                } else {
                    self.smoothed_gain += GAIN_SMOOTHING_COEF
                        * (gain_factor - self.smoothed_gain);
                }
                self.smoothed_gain
            } else if term_only {
                gain_factor
            } else if is_exciter {
                env_at(env_i.max(env_attack)) * loudness * offset.gain
            } else {
                // Sustained tones: the envelope itself, at this sample.
                env_at(env_i) * loudness * offset.gain
            };

            // Per-voice modulation, read off the piece clock so two voices
            // carrying the same `Mod` agree and `phase` is what separates them.
            let (frequency, gain, fm_index) = if mods.is_empty() {
                (frequency, ramp_gain, base_fm_index)
            } else {
                let (mut f, mut g, mut i) = (frequency, ramp_gain, base_fm_index);
                crate::modulation::apply_cached(
                    mods,
                    &mut self.mod_cache,
                    self.index,
                    mod_start + index as u64,
                    note_i,
                    sample_rate,
                    if term_only { 0.0 } else { 1.0 },
                    &mut f,
                    &mut g,
                    &mut i,
                );
                (f, g, i)
            };
            let frequency = match glide {
                Some(w) => self.glide_from + w * (frequency - self.glide_from),
                None => frequency,
            };

            // Cycles advance with the frequency and reset with the phase.
            if !is_drum {
                self.cycles = if gain == 0.0 { 0.0 } else { self.cycles + frequency / sample_rate };
            }
            let info = SampleInfo {
                frequency,
                gain,
                fm_index,
                cycles: self.cycles,
                sample_index: if self.trigger_at.is_some() { env_i } else { sample_index_base + index },
                total_samples: total_samples_for_info,
                sample_rate,
            };

            // Drum oscillators derive everything from the note clock
            // (`info.sample_index`) and never read `phase` — computing it for
            // them costs a `fmod` and an `OscType` comparison per sample per
            // voice, which is real money once a piece carries a kit per line.
            if !is_drum {
                self.phase = match seed_phase {
                    // Anchor the measured phase at the birth's first sample,
                    // bypassing the gain==0 reset; index 1+ advance normally.
                    Some(phi) if index == 0 => phi,
                    _ => Voice::calculate_current_phase(&info, &self.osc_type, self.phase),
                };
            }

            // An exciter is the note's start; on the rest after it, the
            // gain still ramping down, it would strike again.
            let mut new_sample = if sound_to_silence && matches!(self.osc_type, OscType::Strike { .. } | OscType::Bow { .. }) {
                0.0
            } else {
                wave_sample(&self.osc_type, &mut self.wave_cache, info, self.phase, &mut self.drum_state)
            };

            if has_old_osc {
                if let Some(old_osc_type) = &self.old_osc_type {
                    if !old_osc_type.is_drum() {
                        // Advance the OUTGOING voice from its OWN phase. This
                        // read `self.phase` — the INCOMING voice's — so the
                        // fading-out tone was re-seeded from the new
                        // oscillator every sample. Harmless while both are
                        // tonal and their phases track each other; ruinous
                        // into a drum, because a drum does not advance
                        // `self.phase` at all. The outgoing tone was then
                        // evaluated at one frozen phase for the whole
                        // crossfade — a constant, i.e. DC, ~0.2 full scale
                        // for ~85 ms at 48 kHz on every tone-to-drum
                        // transition. `pop_check`'s 0.20 threshold sits just
                        // above it, so nothing caught it.
                        self.old_phase =
                            Voice::calculate_current_phase(&info, old_osc_type, self.old_phase);
                        self.old_cycles = if info.gain == 0.0 { 0.0 } else { self.old_cycles + info.frequency / sample_rate };
                    }
                    let old_info = SampleInfo { cycles: self.old_cycles, ..info };
                    // An exciter fading out has nothing to fade: rendering
                    // it here would strike again at the new op's start.
                    let old_sample = if matches!(old_osc_type, OscType::Strike { .. } | OscType::Bow { .. }) {
                        0.0
                    } else {
                        wave_sample(old_osc_type, &mut self.old_wave_cache, old_info, self.old_phase, &mut self.drum_state)
                    };
                    new_sample = if sound_to_silence {
                        old_sample
                    } else {
                        Voice::process_crossfade(
                            &mut self.osc_crossfade_index,
                            &mut self.old_osc_type,
                            new_sample,
                            old_sample,
                        )
                    };
                }
            }

            // SOFT CHOKE — fold in the ~3 ms decaying tail of whatever this
            // note-on cut (seeded by DrumState::reset()), and track the
            // final drum output so the NEXT note-on can do the same. Turns
            // the one-sample choke step (an audible pop on kick-after-kick
            // and snare rolls) into a fast fade under the new transient.
            if is_drum {
                new_sample += self.drum_state.choke_z;
                self.drum_state.choke_z *= choke_coef;
                self.drum_state.last_out = new_sample;
            }

            if index == last_sample_index {
                last_freq_at_end = frequency;
                last_gain_at_end = ramp_gain;
            }

            // Apply distortion effects (after oscillator, before filters)
            // Distortion is stateless - no Voice state needed
            if has_distortions {
                new_sample = crate::distortion::process_distortions(new_sample, distortions_slice);
            }

            // A filter with waves on it is retuned on the control grid.
            if self.filters_modulated && (mod_start + index as u64) % crate::modulation::CONTROL_GRID == 0 {
                if let Some(fs) = self.filters.as_mut() {
                    for (f, d) in fs.iter_mut().zip(&self.filter_defs) {
                        if d.is_modulated() {
                            let (a, b) = d.coefs(mod_start + index as u64, note_i, sample_rate);
                            f.set_coefs(a, b);
                        }
                    }
                }
            }
            if sound_to_silence && has_old_filters {
                new_sample = Voice::process_filter(&mut self.old_filters, new_sample);
            } else if filter_branch_active {
                let new_filtered_sample = Voice::process_filter(&mut self.filters, new_sample);

                if has_old_filters {
                    let old_filtered_sample = Voice::process_filter(&mut self.old_filters, new_sample);

                    new_sample = Voice::process_crossfade(
                        &mut self.filter_crossfade_index,
                        &mut self.old_filters,
                        new_filtered_sample,
                        old_filtered_sample,
                    );
                } else {
                    new_sample = new_filtered_sample
                }
            }

            // THE BODY. After the filters, before the room: the note
            // strikes it and it rings at the note.
            if has_body {
                if let Some(b) = self.body.as_mut() {
                    // The bank follows a glide the composer wrote; the
                    // default portamento is a click guard on the oscillator
                    // and the struck bank must not chirp through it.
                    let body_hz = if f_moves || (portamento_length > DEFAULT_PORTAMENTO && !sound_to_silence) {
                        frequency
                    } else {
                        f_target
                    };
                    if restrike {
                        b.release();
                        b.note_on(body_hz, mod_start + index as u64, 0);
                    }
                    new_sample = b.tick(new_sample, body_hz, mod_start + index as u64, note_i, op_has_body);
                }
            }

            // PLACE IT. Last, on the finished sample, because everything
            // above is what the source does and this is what the room and
            // the head do to it on the way to this ear. `self.index` IS the
            // ear: voice 0 is left, voice 1 is right, and the two run the
            // same position to opposite conclusions.
            // THE ROOM SEND, before the head: the source as it is, times the
            // send gain. A room is fed by the source, not by an ear.
            if room_gain != 0.0 {
                if let Some(s) = send.as_deref_mut() {
                    s[index] = new_sample * room_gain;
                }
            }
            if let Some(ref def) = placement {
                let sp = self
                    .spatializer
                    .get_or_insert_with(|| crate::spatial::Spatializer::new(sample_rate));
                new_sample = sp.process(
                    def,
                    self.index,
                    mod_start + index as u64,
                    note_i,
                    new_sample,
                );
            }

            *sample += new_sample;
        }

        // Apply the final-iteration update that originally happened inside
        // the per-sample `if index == op.duration_samples() - 1` branch.
        // Only set if the buffer had at least one sample iterated (i.e.
        // `last_sample_index < duration_samples`), matching the original
        // semantics where the branch could only fire when the loop ran.
        if duration_samples > 0 && buffer.len() > last_sample_index {
            self.offset_current.frequency = last_freq_at_end;
            self.offset_current.gain = last_gain_at_end;
        }

        // Advance the persistent drum note clock past this buffer so a tail
        // carried into the next op (or the next batch of this op) continues
        // from the right point in the note's envelope.
        if any_drum {
            self.drum_state.note_sample = drum_base + duration_samples;
        }

        buffer
    }

    pub fn update<Op: SynthOp>(&mut self, op: &Op, offset: &Offset) {
        if op.sample_index() == 0 && op.next_out() {
            self.reset();
            return;
        }

        if op.sample_index() == 0 {
            self.update_current_and_past(op);
            self.update_osc_type(op);
            self.update_attack_decay_asr(op);

            if self.should_update_filters(op) {
                self.update_filters(op);
            }
            self.update_body(op);
        };

        self.update_offset_gain_and_frequency(offset);
    }

    /// At an op's first sample: adopt its bodies if they changed, and strike
    /// them at the op's frequency. An op without a body leaves the tails
    /// ringing; nothing new is struck.
    fn update_body<Op: SynthOp>(&mut self, op: &Op) {
        let defs = op.bodies();
        if defs.is_empty() {
            return;
        }
        let sr = Settings::global().sample_rate;
        match self.body.as_mut() {
            None => self.body = Some(crate::VoiceBody::new(defs, sr)),
            Some(b) => {
                if b.defs().as_slice() != defs {
                    b.set_defs(defs);
                }
            }
        }
        let hz = op.frequency();
        if let Some(b) = self.body.as_mut() {
            b.note_on(hz, op.modulation_start(), op.note_sample_index());
        }
    }

    fn should_update_filters<Op: SynthOp>(&self, op: &Op) -> bool {
        self.filters.is_none() || self.filter_defs.as_slice() != op.filters()
    }

    fn reset(&mut self) {
        self.filters = None;
        self.old_filters = None;
        // The body's tails ring on across a wrap or a seek; only the struck
        // banks are released, so the next note strikes fresh ones.
        if let Some(b) = self.body.as_mut() {
            b.release();
        }
        self.old_osc_type = None;
        self.current.gain = 0.0;
        self.current.frequency = 0.0;
        self.smoothed_gain = 0.0;
        self.envelope_at_end = 0.0;
        self.past_rendered = 0.0;
        self.mod_cache.clear();
    }

    /// Re-latch this voice's per-op state (freq/gain/osc/envelope/filters)
    /// from `op` after a mid-op seek. `update()` only latches at an op's
    /// FIRST sample; a seek that lands inside an op never presents sample 0,
    /// so a freshly-reset voice would render silence until the next op
    /// boundary (inaudible on short notes, fatal on long held ones). The
    /// voice was just re-init'd, so past state is zero and the gain ramps in
    /// from silence — the engine's post-seek master ramp masks the join.
    pub fn latch_for_seek<Op: SynthOp>(&mut self, op: &Op) {
        self.update_current_and_past(op);
        self.update_osc_type(op);
        self.update_attack_decay_asr(op);
        if self.should_update_filters(op) {
            self.update_filters(op);
        }
        self.update_body(op);
    }

    fn update_current_and_past<Op: SynthOp>(&mut self, op: &Op) {
        // The frequency the last op ended on, modulation and all.
        self.glide_from = self.offset_current.frequency;
        self.past.frequency = self.current.frequency;
        self.current.frequency = op.frequency();
        self.past.osc_type = self.current.osc_type.clone();

        // The next ramp starts from the gain the voice actually rendered, not
        // the gain the last op wrote — see `envelope_at_end`. The tilt
        // `past_gain_from_op` applies between oscillator families is a ratio
        // of the written gain, so it is applied to the rendered one the same.
        // A new op may carry different terms under the same indices.
        self.mod_cache.clear();
        let written = self.past_gain_from_op(op);
        let tilt = if self.current.gain != 0.0 { written / self.current.gain } else { 1.0 };
        self.past_rendered = self.envelope_at_end * tilt;
        // Provisional, in the old op's units; the first block of the new op
        // rescales it by its own loudness — see `generate_waveform_into`.
        self.past.gain = self.past_rendered;
        self.current.gain = self.current_gain_from_op(op);
    }

    fn update_osc_type<Op: SynthOp>(&mut self, op: &Op) {
        // Resolve what this op will actually render: the op's own oscillator
        // if it has one, otherwise the previous oscillator carried forward
        // (e.g. a tone or drum tail ringing into a silence op).
        // An exciter is over by the time a rest comes: carried into the
        // rest it would strike again at the rest's first sample, under
        // the gain still ramping down — a second hit on every rest of a
        // pattern. The body's tails ring on regardless; they are not
        // the oscillator's.
        let carry = self.past.osc_type.is_some()
            && op.oscillator_type().is_none()
            && !matches!(self.past.osc_type, OscType::Strike { .. } | OscType::Bow { .. });
        let resolved = if carry {
            self.past.osc_type.clone()
        } else {
            op.oscillator_type().clone()
        };

        // Crossfade only on a genuine change of the *rendered* oscillator.
        // Comparing against `resolved` (not the op's raw osc) means an osc
        // carried into silence no longer "crossfades" with itself — for
        // drums that self-crossfade ran every stateful filter and the KS
        // delay line twice per sample on shared state. Drum→drum changes
        // also skip the crossfade: both sides would share one DrumState
        // (state corruption), and the new hit's reset + transient masks
        // the swap anyway — real drum machines choke the previous hit.
        let drum_to_drum = self.osc_type.is_drum() && resolved.is_drum();
        if resolved != self.osc_type && self.osc_type.is_some() && !drum_to_drum {
            self.old_osc_type = Some(self.osc_type.clone());
            self.osc_crossfade_index = 0;
        }

        self.osc_type = resolved;
        self.current.osc_type = op.oscillator_type().clone();
    }

    // } else {
    // };

    // }

    fn update_attack_decay_asr<Op: SynthOp>(&mut self, op: &Op) {
        self.attack = op.envelope_attack().trunc() as usize;
        self.decay = op.envelope_decay().trunc() as usize;
        self.asr = op.asr_type();
    }

    fn update_filters<Op: SynthOp>(&mut self, op: &Op) {
        if self.filters.is_some() {
            std::mem::swap(&mut self.old_filters, &mut self.filters);
            self.filter_crossfade_index = 0;
            self.filters = None;
        }

        let sr = Settings::global().sample_rate;
        let (at, note_at) = (op.modulation_start(), op.note_sample_index());
        self.filters = Some(op.filters().iter().map(|f| f.to_filter(at, note_at, sr)).collect());
        self.filter_defs = op.filters().to_vec();
        self.filters_modulated = self.filter_defs.iter().any(|f| f.is_modulated());
    }

    fn update_offset_gain_and_frequency(&mut self, offset: &Offset) {
        self.offset_past.gain = self.offset_current.gain;
        self.offset_past.frequency = self.offset_current.frequency;

        self.offset_current.frequency = if self.sound_to_silence() {
            self.past.frequency * offset.freq
        } else {
            self.current.frequency * offset.freq
        };
    }

    fn process_crossfade(
        crossfade_index: &mut usize,
        old_obj: &mut Option<impl Clone>,
        new_sample: f64,
        old_sample: f64,
    ) -> f64 {
        let crossfade_period = Settings::global().crossfade_period as f64;
        let crossfade_ratio = if *crossfade_index as f64 <= crossfade_period {
            *crossfade_index as f64 / crossfade_period
        } else {
            1.0
        };

        // Fast Equal Power Crossfade
        let fade_out = (1.0 - crossfade_ratio).sqrt();
        let fade_in = crossfade_ratio.sqrt();

        let processed_sample = fade_in * new_sample + fade_out * old_sample;

        if *crossfade_index as f64 >= crossfade_period {
            *old_obj = None;
        }

        *crossfade_index += 1;
        processed_sample
    }

    fn process_filter(filters: &mut Option<Vec<BiquadFilter>>, sample: f64) -> f64 {
        match filters.as_mut() {
            Some(filters) => filters.iter_mut().fold(sample, |acc, filter| filter.process(acc)),
            None => sample, // Return unfiltered sample if no filters configured
        }
    }
}

/// A `Fn` waveform parsed, or a `Table` as floats: what the voice reads a
/// sample from without re-parsing.
#[derive(Debug, Clone, PartialEq)]
pub enum WaveKind {
    Fn(weresocool_ast::fn_expr::FnExpr),
    Table(Vec<f64>),
}

/// One sample of `osc`. `Fn` and `Table` are read here from the cache, on
/// the unwrapped cycle count; everything else is the oscillator's own
/// `generate_sample`.
fn wave_sample(osc: &OscType, cache: &mut Option<(OscType, WaveKind)>, info: SampleInfo, phase: f64, state: &mut crate::sample::DrumState) -> f64 {
    use crate::sample::Waveform;
    match osc {
        OscType::Fn { .. } | OscType::Table { .. } => {
            if cache.as_ref().map(|(k, _)| k != osc).unwrap_or(true) {
                let kind = match osc {
                    OscType::Fn { src } => WaveKind::Fn(weresocool_ast::fn_expr::parse(src).map(|e| e).unwrap_or(weresocool_ast::fn_expr::FnExpr::Num(0.0))),
                    OscType::Table { points } => WaveKind::Table(points.iter().map(|p| weresocool_shared::helpers::r_to_f64(*p)).collect()),
                    _ => unreachable!(),
                };
                *cache = Some((osc.clone(), kind));
            }
            let x = info.cycles.rem_euclid(1.0);
            let v = match &cache.as_ref().unwrap().1 {
                WaveKind::Fn(f) => f.eval(x, info.sample_index as f64 / info.sample_rate, info.cycles),
                WaveKind::Table(p) => {
                    let n = p.len();
                    if n == 0 {
                        0.0
                    } else {
                        let pos = x * n as f64;
                        let i = (pos.floor() as usize).min(n - 1);
                        let frac = pos - i as f64;
                        let (a, b) = (p[i], p[(i + 1) % n]);
                        a + (b - a) * frac
                    }
                }
            };
            v * info.gain
        }
        OscType::Strike { hard } => strike_sample(weresocool_shared::helpers::r_to_f64(*hard), info),
        OscType::Bow { pressure, velocity } => bow_sample(weresocool_shared::helpers::r_to_f64(*pressure), weresocool_shared::helpers::r_to_f64(*velocity), info),
        _ => osc.generate_sample(info, phase, state),
    }
}

/// White noise as a pure function of the note's sample, so a block
/// boundary cannot change it.
#[inline(always)]
fn note_noise(sample_index: usize) -> f64 {
    let mut x = (sample_index as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// A mallet: one raised-cosine pulse at the note's start, 1 ms wide when
/// `hard` is 1 and 30 ms when it is 0, and the harder the more of it is
/// noise — a click, against a thump. It is hot — [`STRIKE_LEVEL`] — so
/// that at `Gm 1` a strike through a `Body` peaks a few decibels under
/// full scale, near where a bowed note sits; the body's modes pass the
/// pulse at unity and ring on under it.
#[inline(always)]
fn strike_sample(hard: f64, info: SampleInfo) -> f64 {
    let hard = hard.clamp(0.0, 1.0);
    // A mallet's contact: a millisecond for a hard one, ten for a soft.
    let width = 0.001 + 0.009 * (1.0 - hard);
    let t = info.sample_index as f64 / info.sample_rate;
    if t >= width {
        return 0.0;
    }
    let window = 0.5 - 0.5 * (TAU * t / width).cos();
    let body = (1.0 - hard) + hard * note_noise(info.sample_index);
    window * body * STRIKE_LEVEL * info.gain
}

/// A strike's level into the voice, before the header's gain.
pub const STRIKE_LEVEL: f64 = 8.0;

/// A bow: the stick-slip saw at the note's pitch, `pressure` adding the
/// grit of the hair (noise shaped by the slip), `velocity` the level and
/// how fast it speaks — a light bow takes half a second to sound.
#[inline(always)]
fn bow_sample(pressure: f64, velocity: f64, info: SampleInfo) -> f64 {
    let pressure = pressure.clamp(0.0, 1.0);
    let velocity = velocity.clamp(0.0, 1.0);
    let t = info.sample_index as f64 / info.sample_rate;
    let attack = 0.02 + 0.5 * (1.0 - velocity);
    let env = (t / attack).min(1.0);
    let x = info.cycles.rem_euclid(1.0);
    let slip = 2.0 * x - 1.0;
    let grit = note_noise(info.sample_index) * (1.0 - x) * (1.0 - x);
    let y = slip * (1.0 - 0.7 * pressure) + grit * pressure * 1.5;
    y * env * (0.4 + 0.6 * velocity) * info.gain
}

#[cfg(test)]
mod wave_tests {
    use super::*;
    use num_rational::Rational64;

    fn at(sample_index: usize, cycles: f64) -> SampleInfo {
        SampleInfo { frequency: 100.0, gain: 1.0, fm_index: 0.0, cycles, sample_index, total_samples: 48_000, sample_rate: 48_000.0 }
    }

    #[test]
    fn a_strike_is_one_pulse_at_the_start_and_a_bow_speaks_slowly() {
        let soft: Vec<f64> = (0..2000).map(|i| strike_sample(0.0, at(i, 0.0))).collect();
        assert!(soft[240] > 0.9 * STRIKE_LEVEL, "a soft strike peaks in the middle of its 10 ms: {}", soft[240]);
        assert!(soft[600].abs() < 1e-12, "and is silent after");
        assert!(soft.iter().all(|v| *v >= 0.0), "a thump, no noise");
        let hard: Vec<f64> = (0..200).map(|i| strike_sample(1.0, at(i, 0.0))).collect();
        assert!(hard[60].abs() < 1e-12, "a hard strike is over in a millisecond");
        assert!(hard[..48].iter().any(|v| *v < 0.0), "and is noise");
        let quiet = bow_sample(0.5, 0.0, at(100, 0.3)).abs();
        let loud = bow_sample(0.5, 0.0, at(48_000, 0.3)).abs();
        assert!(quiet < 0.2 * loud, "a light bow takes its time to speak: {quiet} then {loud}");
        let full = bow_sample(0.5, 1.0, at(48_000, 0.3)).abs();
        assert!(full > loud, "velocity is level");
    }

    fn info(cycles: f64, fm_index: f64) -> SampleInfo {
        SampleInfo { frequency: 100.0, gain: 1.0, fm_index, cycles, sample_index: 0, total_samples: 1, sample_rate: 48_000.0 }
    }

    #[test]
    fn a_fn_sine_is_the_sine() {
        let osc = OscType::Fn { src: "sin(tau * x)".into() };
        let mut cache = None;
        let mut state = crate::sample::DrumState::default();
        for k in 0..200 {
            let c = k as f64 / 37.0;
            let got = wave_sample(&osc, &mut cache, info(c, 0.0), 0.0, &mut state);
            let want = (std::f64::consts::TAU * c.rem_euclid(1.0)).sin();
            assert!((got - want).abs() < 1e-9, "{c}: {got} vs {want}");
        }
        assert!(cache.is_some(), "parsed once and kept");
    }

    #[test]
    fn a_table_interpolates_and_wraps() {
        let r = |n: i64| Rational64::new(n, 1);
        let osc = OscType::Table { points: vec![r(0), r(1), r(0), r(-1)] };
        let mut cache = None;
        let mut state = crate::sample::DrumState::default();
        let at = |c: f64, cache: &mut _, state: &mut _| wave_sample(&osc, cache, info(c, 0.0), 0.0, state);
        assert_eq!(at(0.0, &mut cache, &mut state), 0.0);
        assert_eq!(at(0.25, &mut cache, &mut state), 1.0);
        assert!((at(0.125, &mut cache, &mut state) - 0.5).abs() < 1e-12, "halfway up");
        assert!((at(0.875, &mut cache, &mut state) - -0.5).abs() < 1e-12, "the last point glides back to the first");
        assert_eq!(at(3.25, &mut cache, &mut state), 1.0, "wraps");
    }

    #[test]
    fn fm_with_no_index_is_a_sine_and_feedback_stays_bounded() {
        use crate::sample::Waveform;
        let osc = OscType::Fm2 { ratio: Rational64::new(2, 1), index: Rational64::new(0, 1), feedback: Rational64::new(0, 1) };
        let mut state = crate::sample::DrumState::default();
        for k in 0..100 {
            let c = k as f64 / 13.0;
            let got = osc.generate_sample(info(c, 0.0), 0.0, &mut state);
            assert!((got - (std::f64::consts::TAU * c).sin()).abs() < 1e-9);
        }
        let hot = OscType::Fm2 { ratio: Rational64::new(3, 2), index: Rational64::new(0, 1), feedback: Rational64::new(1, 1) };
        let mut peak: f64 = 0.0;
        let mut differs = false;
        for k in 0..4800 {
            let c = k as f64 / 48.0;
            let y = hot.generate_sample(info(c, 6.0), 0.0, &mut state);
            peak = peak.max(y.abs());
            if (y - (std::f64::consts::TAU * c).sin()).abs() > 0.1 {
                differs = true;
            }
        }
        assert!(peak <= 1.0 + 1e-12, "a sine stays a sine: {peak}");
        assert!(differs, "index and feedback change the wave");
    }
}
