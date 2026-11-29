// Synthesis modules provided by weresocool_synth

// Bridge layer - converts WereSoCool AST to synthesis operations
pub mod renderable;

// Re-export types from weresocool_synth
pub use weresocool_synth::{
    Basis, Oscillator, StereoWaveform, Normalize, Voice, SynthOp, Offset,
    oscillator::VisualFrame, ModTarget,
};

// Re-export instrument-specific types (bridge layer)
pub use self::{
    renderable::render_voice::{renderables_to_render_voices, RenderVoice},
    renderable::RenderOp,
};
/// The bus-effects router; re-exported so `core` needs no direct synth dependency.
pub use weresocool_synth::BusTree;
pub use weresocool_synth::{sample_lengths_from_files, plugin_knob_ranges_from_units, set_plugin_state_dir, set_plugin_state_piece};
