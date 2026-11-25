use super::RenderOp;
use weresocool_ast::{OscType, ASR};
use weresocool_shared::Settings;
use weresocool_synth::{DistortionDef, FxKind, ModDef, ModTarget, PlacementDef, VoiceBodyDef, VoiceFilterDef};

// Implement SynthOp trait from weresocool_synth
impl weresocool_synth::SynthOp for RenderOp {
    #[inline(always)]
    fn frequency(&self) -> f64 {
        self.f
    }

    #[inline(always)]
    fn gain_left(&self) -> f64 {
        self.g.0
    }

    #[inline(always)]
    fn gain_right(&self) -> f64 {
        self.g.1
    }

    #[inline(always)]
    fn pan(&self) -> f64 {
        self.p
    }

    #[inline(always)]
    fn duration_samples(&self) -> usize {
        self.samples
    }

    #[inline(always)]
    fn oscillator_type(&self) -> &OscType {
        &self.osc_type
    }

    #[inline(always)]
    fn filters(&self) -> &[VoiceFilterDef] {
        &self.filters
    }

    #[inline(always)]
    fn bodies(&self) -> &[VoiceBodyDef] {
        &self.bodies
    }

    #[inline(always)]
    fn lag(&self) -> usize {
        self.lag
    }

    #[inline(always)]
    fn envelope_attack(&self) -> f64 {
        self.attack
    }

    #[inline(always)]
    fn envelope_decay(&self) -> f64 {
        self.decay
    }

    #[inline(always)]
    fn asr_type(&self) -> ASR {
        self.asr
    }

    #[inline(always)]
    fn portamento(&self) -> usize {
        self.portamento
    }

    #[inline(always)]
    fn reverb(&self) -> Option<f64> {
        self.reverb
    }

    #[inline(always)]
    fn initial_phase(&self) -> Option<f64> {
        self.initial_phase
    }

    #[inline(always)]
    fn sample_index(&self) -> usize {
        self.index
    }

    fn note_sample_index(&self) -> u64 {
        self.index as u64 + self.note_clock_offset
    }

    fn feeds_room_first(&self) -> bool {
        self.effects.first().is_some_and(|f| matches!(f.kind, FxKind::Room(_)))
    }

    fn room_send_gain(&self) -> f64 {
        self.room_send.as_ref().map_or(0.0, |s| s.gain)
    }

    fn term_base(&self) -> Option<(f64, f64)> {
        if self.gain_scalar == 0.0
            && self.modulations.iter().any(|m| m.target == ModTarget::Gain && !m.is_knob_delta())
        {
            Some(self.unit_g)
        } else {
            None
        }
    }

    #[inline(always)]
    fn total_samples(&self) -> usize {
        self.total_samples
    }

    #[inline(always)]
    fn next_left_silent(&self) -> bool {
        self.next_l_silent
    }

    #[inline(always)]
    fn next_right_silent(&self) -> bool {
        self.next_r_silent
    }

    #[inline(always)]
    fn next_out(&self) -> bool {
        self.next_out
    }

    #[inline(always)]
    fn modulations(&self) -> &[ModDef] {
        &self.modulations
    }

    #[inline(always)]
    fn placement(&self) -> Option<&PlacementDef> {
        self.placement.as_ref()
    }

    #[inline(always)]
    fn binaural(&self) -> bool {
        self.binaural
    }

    /// Absolute position of this op's first sample. `t` is the note's start in
    /// seconds and `index` how far into it this batch begins.
    #[inline(always)]
    fn modulation_start(&self) -> u64 {
        (self.t * Settings::global().sample_rate) as u64 + self.index as u64
    }

    #[inline(always)]
    fn distortions(&self) -> &[DistortionDef] {
        &self.distortions
    }
}
