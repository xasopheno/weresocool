use super::dsp::*;
use super::{clap::*, cowbell::*, crash::*, hihat::*, kick::*, ride::*, rimshot::*, shaker::*, snare::*, tom::*};
use std::f64::consts::PI;

/// Per-voice drum filter state. One block holds every filter any drum needs;
/// unused slots are free (a few floats). Reset and re-coefficented at the
/// start of each drum note in `Voice::generate_waveform`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumState {
    /// The last output of an `FmOsc { feedback }` carrier.
    pub fm_prev: f64,
    // Kick — TPT SVF so we can modulate the lowpass cutoff with the pitch
    // envelope. As the kick body decays, the lowpass drops in cutoff.
    pub kick_body: TptSvf,
    // KARPLUS-STRONG WAVEGUIDE — physical-model body for the kick. Replaces
    // the additive sine fundamental with a self-oscillating delay loop that
    // settles from chaos into tone, exactly the way a vibrating membrane
    // does. Excited at note start; the loop carries the body decay.
    pub kick_ks: KarplusStrong,
    // Bandpass for the kick click — excited by a brief impulse + noise burst
    // at note start. The filter's impulse response IS the click, so it has
    // natural chaotic ring instead of a smooth synthesized envelope.
    pub kick_click_bp: Biquad,
    // SHELL RESONATOR — narrow bandpass at ~110 Hz excited at note start.
    pub kick_shell_bp: Biquad,
    // Per-drum compression envelope follower (parallel comp on the final mix).
    pub kick_comp_env: f64,
    // SNARE WIRES — four bandpasses tuned to the actual resonance peaks
    // of stretched metallic wire material. Real wires aren't a smooth
    // bandpass; they have specific spectral fingerprints. Tapering Q/gain
    // matches measured snare-wire spectra.
    pub snare_wires: Biquad,
    pub snare_wires_2: Biquad,
    pub snare_wires_3: Biquad,
    pub snare_wires_4: Biquad,
    // Broadband wire BED — highpassed bright noise under the four resonant
    // bands. The bands alone are narrow peaks with nothing between them,
    // which reads as hollow metallic whistle; real wires are a DENSE
    // broadband rattle with resonant coloring on top.
    pub snare_wire_hp: Biquad,
    // Shell lowpass — modulated cutoff so the snare darkens as it decays.
    pub snare_shell_lp: TptSvf,
    // Snare KS waveguide — physical-model body for the snare. Adds the same
    // organic-membrane character we have on the kick. Excited at note start,
    // delay length matches the snare fundamental (top_f1).
    pub snare_ks: KarplusStrong,
    // Beater bandpass — drives the initial stick impact. Excited by a brief
    // noise burst at note start; filter ring gives a tonal "thwack."
    pub snare_beater_bp: Biquad,
    // Wire bed lowpass — the rattle rolls off above the wires' own register.
    pub snare_wire_lp: Biquad,
    // MID-BAND CRACK TAP — extracts 2-5 kHz of the snare tone for
    // aggressive waveshaping. This is where real snares get their "bite":
    // the membrane wrinkles at high amplitude and produces chaotic harmonic
    // distortion specifically in this band. Saturating only this slice and
    // mixing it back leaves the body clean while adding the characteristic
    // mid-band aggression.
    pub snare_crack_bp: Biquad,
    // Snare compression envelope.
    pub snare_comp_env: f64,
    // HiHat bandpasses on noise; TPT highpass on modes.
    pub hihat_bp_low: Biquad,
    pub hihat_bp_high: Biquad,
    pub hihat_hp: TptSvf,
    // Clap bandpasses on the burst-train noise.
    pub clap_bp1: Biquad,
    pub clap_bp2: Biquad,
    // Rimshot resonators — high-Q bandpasses rung by an impulse.
    pub rim_bp1: Biquad,
    pub rim_bp2: Biquad,
    // TOM — same architecture as the kick (waveguide + swept body lowpass +
    // shell ring + filter-excited click), retuned for a musical pitch bend
    // and a long open decay. Its own waveguide rather than the kick's: a
    // still-ringing kick tail can coexist with a tom note on one voice, and
    // sharing the delay line would splice one drum's energy into the other.
    pub tom_body: TptSvf,
    pub tom_ks: KarplusStrong,
    pub tom_click_bp: Biquad,
    pub tom_shell_bp: Biquad,
    pub tom_comp_env: f64,
    // RIDE — the plate bank's wash bands, a highpass, and the stick-ping
    // resonator. Separate from the crash's set for the same tail-overlap
    // reason as the tom.
    pub ride_bp_low: Biquad,
    pub ride_bp_high: Biquad,
    pub ride_hp: TptSvf,
    pub ride_ping_bp: Biquad,
    pub ride_coupling_z: f64,
    // CRASH — wash bands, highpass, plus the whole-cymbal lowpass whose
    // cutoff falls through the decay (the tail darkening).
    pub crash_bp_low: Biquad,
    pub crash_bp_high: Biquad,
    pub crash_hp: TptSvf,
    pub crash_lp: TptSvf,
    pub crash_coupling_z: f64,
    // SHAKER — two particle bands, the shell resonance under them, and the
    // pair of high-Q jingle rings that turn the family into a tambourine.
    pub shaker_bp_low: Biquad,
    pub shaker_bp_high: Biquad,
    pub shaker_shell_bp: Biquad,
    pub shaker_jingle_1: Biquad,
    pub shaker_jingle_2: Biquad,
    // COWBELL — the hollow "cup" bandpass and the mallet click resonator.
    pub cowbell_bp: Biquad,
    pub cowbell_click_bp: Biquad,
    // Modal coupling feedback for the hi-hat.
    pub coupling_z: f64,
    // Per-note seed for phase randomization. Increments at each reset(),
    // mixed into each mode's starting phase so no two hits are byte-identical.
    pub note_counter: u32,
    // Voice index (0 = L, 1 = R). Set once at Voice init and mixed into all
    // seeds. This is what gives the kit a STEREO IMAGE.
    pub voice_index: u32,
    // HAAS DELAY — per-voice sample offset added to noise reads. Right
    // channel's noise lags the left by 3 samples (~62 µs at 48 kHz); the
    // brain reads inter-channel time differences in this range as spatial
    // direction, not as echo. Combined with the per-voice noise seeds, this
    // gives the cymbal & wire content a strong spatial spread.
    pub noise_delay_samples: u32,
    // PERSISTENT NOTE CLOCK — samples since the current drum note's onset.
    // Drum envelopes are functions of time-since-note-on; ops are not. When
    // a drum rings into a following silence op (Seq [bd, Fm 0, ...]), the
    // op-relative sample index restarts at 0, which used to replay the
    // entire attack inside the "silence." This clock only resets on a true
    // note-on, so the tail decays continuously through silence ops.
    pub note_sample: usize,
    // PER-NOTE RESOLVED PARAMS — preset + user params flattened to f64 once
    // per note (None = not yet resolved this note; cleared by `reset()`).
    // Separate per-drum fields because an old drum's tail can coexist with
    // a new note of a different drum type on one DrumState. Also a perf
    // win: the params used to be re-read (with Rational64→f64 conversion)
    // every sample.
    pub resolved_kick: Option<ResolvedKick>,
    pub resolved_snare: Option<ResolvedSnare>,
    pub resolved_hihat: Option<ResolvedHiHat>,
    pub resolved_clap: Option<ResolvedClap>,
    pub resolved_rimshot: Option<ResolvedRimshot>,
    pub resolved_tom: Option<ResolvedTom>,
    pub resolved_ride: Option<ResolvedRide>,
    pub resolved_crash: Option<ResolvedCrash>,
    pub resolved_shaker: Option<ResolvedShaker>,
    pub resolved_cowbell: Option<ResolvedCowbell>,
    // SOFT CHOKE — when a note-on cuts a still-ringing drum, the old
    // output used to vanish in ONE sample (a 0.08-amplitude step at a
    // kick boundary = an audible broadband pop). Real drum machines
    // retrigger through analog envelopes and never step. At reset() the
    // last rendered output is carried into `choke_z`, which the voice
    // adds to the new note while decaying it over ~3 ms — the cut becomes
    // a fast fade under the new transient.
    pub choke_z: f64,
    pub last_out: f64,
    // PER-NOTE MODE CACHE — the plate-mode loop (hi-hat, ride, crash) reads
    // 22 modes every sample. Everything about a mode except its envelope
    // level is fixed for the whole note: the frequency multiplier, the phase
    // jitter, the amplitude tilt. Recomputing them per sample cost 22 `exp`
    // and 44 hash calls per sample per voice, which made a six-voice hat
    // pattern roughly four times the cost of an eight-voice kick pattern.
    //
    // `mode_kind` tags which family owns the cache (0 = empty, 1 = hi-hat,
    // 2 = ride, 3 = crash); a different family reseeds it. Only one family
    // sounds per voice at a time — drum→drum crossfade is suppressed in
    // `Voice::update`, so two drum voices never share one DrumState mid-note.
    pub mode_kind: u8,
    /// `ratio · mode_freq_scale · freq_jitter` — multiply by the (moving)
    /// base frequency to get the mode's frequency.
    pub mode_k: [f64; 22],
    /// Per-mode phase jitter, radians.
    pub mode_j: [f64; 22],
    /// `exp(-t · decay_rate · decay_mult)` at `mode_env_sample`.
    pub mode_env: [f64; 22],
    /// Per-sample decay multiplier: `exp(-decay_rate · decay_mult / sr)`.
    pub mode_env_coef: [f64; 22],
    /// Note-relative sample index `mode_env` currently holds. `usize::MAX`
    /// means "not seeded." Advancing by one sample multiplies; any other
    /// step (a seek, a crossfade re-read of the same sample) recomputes or
    /// reuses exactly, so the cache never desynchronizes from `t`.
    pub mode_env_sample: usize,
    /// The note's per-mode amplitudes, kept so the mode loop can be trimmed
    /// as modes fall silent.
    pub mode_amp: [f64; 22],
    /// How many leading modes are still audible. The mode table is ordered
    /// by decay rate, so the top modes die first (mode 21 sheds energy 9.2×
    /// faster than the fundamental) and the loop shrinks as the hit rings
    /// out. Only ever decreases within a note.
    pub mode_active: usize,
    // PER-NOTE ENVELOPE CACHE — every drum voice is a stack of exponential
    // decays, `exp(-t · rate)`, whose rates are fixed once the note's params
    // resolve. Evaluating them with `exp` per sample cost the snare eleven
    // transcendental calls a sample; stepped multiplicatively they cost one
    // multiply each. Same ownership tag and same exact-resync rules as the
    // mode cache above.
    pub env_kind: u8,
    pub env_val: [f64; DRUM_ENV_COUNT],
    pub env_coef: [f64; DRUM_ENV_COUNT],
    pub env_sample: usize,
    /// Per-note phase and frequency jitter for the snare's four head modes,
    /// and its compressor coefficients — all constant for the note.
    pub snare_jit: [f64; 4],
    pub snare_fjit: [f64; 4],
    pub snare_comp_atk: f64,
    pub snare_comp_rel: f64,
    /// The produced drums' state (`crate::produced`): their filters and
    /// per-note parameters, separate from the physical models'.
    pub prod: crate::produced::ProdState,
    /// Seconds this note takes to arrive, from its `attack` (see
    /// `presets::onset`); 0 arrives at once. Applied by the voice.
    pub onset: f64,
    /// Where this note's moving macros are (`modulation::macro_offsets`),
    /// by `drum_presets::MACROS` index; added to the written macros.
    pub macro_mod: [f64; 8],
}

/// Envelope slots per drum voice. The snare uses the most (nine).
pub(super) const DRUM_ENV_COUNT: usize = 10;
/// Owners of the `DrumState` envelope cache. 0 means "empty".
/// Envelope level under which a drum voice is treated as finished. −120 dB
/// relative to the note's own peak.
pub(super) const DRUM_SILENCE: f64 = 1e-6;
pub(super) const ENV_KIND_SNARE: u8 = 1;
pub(super) const ENV_KIND_HIHAT: u8 = 2;

/// A mode is dropped once its remaining amplitude falls below this. At a
/// -180 dBFS contribution it is 60 dB under the noise floor of 24-bit audio
/// and some 200 dB under the drum's own peak.
pub(super) const MODE_SILENCE: f64 = 1e-9;

impl DrumState {
    pub fn reset(&mut self) {
        self.fm_prev = 0.0;
        self.kick_body.reset_state();
        self.kick_ks.reset_state();
        self.kick_click_bp.reset_state();
        self.kick_shell_bp.reset_state();
        self.kick_comp_env = 0.0;
        self.snare_wires.reset_state();
        self.snare_wires_2.reset_state();
        self.snare_wires_3.reset_state();
        self.snare_wires_4.reset_state();
        self.snare_wire_hp.reset_state();
        self.snare_shell_lp.reset_state();
        self.snare_ks.reset_state();
        self.snare_beater_bp.reset_state();
        self.snare_wire_lp.reset_state();
        self.snare_crack_bp.reset_state();
        self.snare_comp_env = 0.0;
        self.hihat_bp_low.reset_state();
        self.hihat_bp_high.reset_state();
        self.hihat_hp.reset_state();
        self.clap_bp1.reset_state();
        self.clap_bp2.reset_state();
        self.rim_bp1.reset_state();
        self.rim_bp2.reset_state();
        self.tom_body.reset_state();
        self.tom_ks.reset_state();
        self.tom_click_bp.reset_state();
        self.tom_shell_bp.reset_state();
        self.tom_comp_env = 0.0;
        self.ride_bp_low.reset_state();
        self.ride_bp_high.reset_state();
        self.ride_hp.reset_state();
        self.ride_ping_bp.reset_state();
        self.ride_coupling_z = 0.0;
        self.crash_bp_low.reset_state();
        self.crash_bp_high.reset_state();
        self.crash_hp.reset_state();
        self.crash_lp.reset_state();
        self.crash_coupling_z = 0.0;
        self.shaker_bp_low.reset_state();
        self.shaker_bp_high.reset_state();
        self.shaker_shell_bp.reset_state();
        self.shaker_jingle_1.reset_state();
        self.shaker_jingle_2.reset_state();
        self.cowbell_bp.reset_state();
        self.cowbell_click_bp.reset_state();
        self.coupling_z = 0.0;
        self.note_counter = self.note_counter.wrapping_add(1);
        self.note_sample = 0;
        self.resolved_kick = None;
        self.resolved_snare = None;
        self.resolved_hihat = None;
        self.resolved_clap = None;
        self.resolved_rimshot = None;
        self.resolved_tom = None;
        self.resolved_ride = None;
        self.resolved_crash = None;
        self.resolved_shaker = None;
        self.resolved_cowbell = None;
        // Seed the choke tail with the final output of the note being cut
        // (last_out already folds in any previous, still-decaying choke).
        self.choke_z = self.last_out;
        self.last_out = 0.0;
        self.mode_kind = 0;
        self.mode_env_sample = usize::MAX;
        self.env_kind = 0;
        self.env_sample = usize::MAX;
        self.prod.reset();
        self.onset = 0.0;
        self.macro_mod = [0.0; 8];
    }

    /// Bring the exponential-envelope cache in sync with sample `idx` of this
    /// note. `rates` are the per-note decay rates, in `exp(-t · rate)` form.
    /// Advancing one sample is one multiply per envelope; a re-read of the
    /// same sample, or any jump, resolves exactly — same contract as
    /// `sync_modes`.
    #[inline]
    pub fn sync_envs(&mut self, kind: u8, rates: &[f64], sample_rate: f64, idx: usize) {
        debug_assert!(rates.len() <= DRUM_ENV_COUNT);
        if self.env_kind == kind && self.env_sample != usize::MAX {
            if idx == self.env_sample {
                return;
            }
            if idx == self.env_sample + 1 {
                for i in 0..rates.len() {
                    self.env_val[i] *= self.env_coef[i];
                }
                self.env_sample = idx;
                return;
            }
        }

        let t = idx as f64 / sample_rate;
        for (i, rate) in rates.iter().enumerate() {
            self.env_val[i] = (-t * rate).exp();
            self.env_coef[i] = (-rate / sample_rate).exp();
        }
        self.env_kind = kind;
        self.env_sample = idx;
    }

    /// Bring the plate-mode cache in sync with sample `idx` of this note.
    ///
    /// Seeds it if a different family (or a new note) owns it, advances the
    /// envelopes by one multiply on the common case of a forward sample, and
    /// recomputes them exactly on any other jump. Re-reading the same sample
    /// — which happens when a crossfade renders the old and new oscillator
    /// against one shared DrumState — leaves the envelopes untouched, so the
    /// second read sees the same values as the first.
    #[inline]
    pub fn sync_modes(
        &mut self,
        kind: u8,
        id_base: u64,
        mode_freq_scale: f64,
        decay_rate: f64,
        sample_rate: f64,
        idx: usize,
        amps: &[f64; HIHAT_MODE_COUNT],
    ) {
        if self.mode_kind == kind && self.mode_env_sample != usize::MAX {
            if idx == self.mode_env_sample {
                return;
            }
            if idx == self.mode_env_sample + 1 {
                for i in 0..self.mode_active {
                    self.mode_env[i] *= self.mode_env_coef[i];
                }
                self.mode_env_sample = idx;
                self.trim_modes();
                return;
            }
        }

        let t = idx as f64 / sample_rate;
        for (i, (ratio, _, decay_mult)) in crate::presets::HIHAT_MODES.iter().copied().enumerate() {
            let id = id_base ^ (i as u64).wrapping_mul(0x9E37);
            self.mode_k[i] = ratio * mode_freq_scale * self.freq_jitter(id);
            self.mode_j[i] = self.phase_jitter(id);
            let d = decay_rate * decay_mult;
            self.mode_env[i] = (-t * d).exp();
            self.mode_env_coef[i] = (-d / sample_rate).exp();
            self.mode_amp[i] = amps[i];
        }
        self.mode_kind = kind;
        self.mode_env_sample = idx;
        self.mode_active = HIHAT_MODE_COUNT;
        self.trim_modes();
    }

    /// Drop trailing modes that have decayed below audibility.
    #[inline]
    fn trim_modes(&mut self) {
        while self.mode_active > 0
            && self.mode_env[self.mode_active - 1] * self.mode_amp[self.mode_active - 1].abs()
                < MODE_SILENCE
        {
            self.mode_active -= 1;
        }
    }

    /// Generate a small phase offset (in radians) deterministic per-note,
    /// per-filter-id, and per-voice (L/R). The voice_index contribution is
    /// what gives the kit stereo width — left and right voices return
    /// different jitters for the same id+note. Range ≈ [-π/15, +π/15].
    #[inline]
    pub fn phase_jitter(&self, id: u64) -> f64 {
        let mut x = (self.note_counter as u64).wrapping_mul(0x9E3779B97F4A7C15);
        x = x.wrapping_add(id);
        x = x.wrapping_add((self.voice_index as u64).wrapping_mul(0xBF58476D1CE4E5B9));
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^= x >> 33;
        let normalized = ((x as i64) as f64) / (i64::MAX as f64);  // [-1, 1]
        normalized * (PI / 15.0)
    }

    /// Per-voice tiny frequency multiplier — sub-percent. Same f_base × this
    /// multiplier on L and R produces a slow beating that the ear reads as
    /// "wide stereo" without any perceptible detuning. Range ≈ ±0.3%.
    #[inline]
    pub fn freq_jitter(&self, id: u64) -> f64 {
        let mut x = (self.note_counter as u64).wrapping_mul(0xDA942042E4DD58B5);
        x = x.wrapping_add(id);
        x = x.wrapping_add((self.voice_index as u64).wrapping_mul(0xC2B2AE3D27D4EB4F));
        x ^= x >> 30;
        x = x.wrapping_mul(0xbf58476d1ce4e5b9);
        x ^= x >> 27;
        let normalized = ((x as i64) as f64) / (i64::MAX as f64);  // [-1, 1]
        1.0 + normalized * 0.003
    }

    /// Return a u64 seed unique per-note, per-id, per-voice. Different L/R
    /// seeds = different noise content per channel = natural stereo width
    /// on noise sources (wires, hat air, kick click chatter).
    #[inline]
    pub fn noise_seed(&self, id: u64) -> u64 {
        let mut x = (self.note_counter as u64).wrapping_mul(0x9E3779B97F4A7C15);
        x ^= id;
        x ^= (self.voice_index as u64).wrapping_mul(0x94D049BB133111EB);
        x ^= x >> 33;
        x.wrapping_mul(0xff51afd7ed558ccd)
    }

    /// Sample-shifted index for Haas-style stereo decorrelation. Right
    /// channel's noise lags the left by `noise_delay_samples` samples;
    /// since `fast_noise` is deterministic on index, this is a free delay
    /// line that produces inter-channel time difference without ringing.
    #[inline]
    pub fn haas_index(&self, sample_index: usize) -> usize {
        sample_index.saturating_sub(self.noise_delay_samples as usize)
    }
}
