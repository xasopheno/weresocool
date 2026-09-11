use crate::renderable::{Offset, RenderOp, Renderable};
use crate::{Oscillator, StereoWaveform};
use weresocool_synth::FxDef;

/// One run of a voice's rendered audio that shares a bus-effect chain,
/// positioned `offset` samples into the block it was rendered for. The
/// mixer routes it with `BusTree::add(&chain, offset, &audio)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub chain: Vec<FxDef>,
    pub offset: usize,
    pub audio: StereoWaveform,
}

fn same_chain(a: &[FxDef], b: &[FxDef]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.id == y.id)
}

/// Render a batch of ops like `Vec<RenderOp>::render`, but keep the output
/// split wherever the effect chain changes. Voices with a single chain (the
/// common case) come back as one segment.
pub fn render_segments(
    ops: &mut [RenderOp],
    oscillator: &mut Oscillator,
    offset: Option<&Offset>,
) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut at = 0usize;
    for op in ops.iter_mut() {
        if op.samples == 0 {
            continue;
        }
        let wave = op.render(oscillator, offset);
        let n = wave.l_buffer.len();
        match segments.last_mut() {
            Some(last)
                if same_chain(&last.chain, &op.effects)
                    && last.offset + last.audio.l_buffer.len() == at =>
            {
                last.audio.append(wave)
            }
            _ => segments.push(Segment {
                chain: op.effects.clone(),
                offset: at,
                audio: wave,
            }),
        }
        at += n;
    }
    segments
}

/// Does any voice route through a bus effect? When false the mixer takes
/// the plain-sum path, byte-for-byte what it did before effects existed.
pub fn voices_have_effects(voices: &[RenderVoice]) -> bool {
    voices.iter().any(|v| v.has_effects)
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderVoice {
    pub sample_index: usize,
    pub op_index: usize,
    pub ops: Vec<RenderOp>,
    pub oscillator: Oscillator,
    /// Runtime output gain multiplier applied to this voice's rendered audio
    /// (viz ops are untouched). `1.0` = unity. Lets a host scale one voice
    /// live — e.g. a DAW mixer fader — without re-rendering the composition.
    /// Not part of the parsed material, so it survives a `seek` but resets to
    /// unity on a fresh render (the host re-applies it).
    pub gain_mul: f64,
    /// Cached `ops.iter().any(|op| !op.effects.is_empty())`, so the mixer
    /// can pick its path per block without walking every op.
    pub has_effects: bool,
}

fn ops_have_effects(ops: &[RenderOp]) -> bool {
    ops.iter().any(|op| !op.effects.is_empty())
}

impl Default for RenderVoice {
    fn default() -> Self {
        Self {
            sample_index: 0,
            op_index: 0,
            ops: vec![],
            oscillator: Oscillator::init(),
            gain_mul: 1.0,
            has_effects: false,
        }
    }
}

impl RenderVoice {
    pub fn init(ops: &[RenderOp]) -> Self {
        Self {
            sample_index: 0,
            op_index: 0,
            has_effects: ops_have_effects(ops),
            ops: ops.to_owned(),
            oscillator: Oscillator::init(),
            gain_mul: 1.0,
        }
    }

    /// Move this voice's cursor to the absolute sample position
    /// `target_sample` from the start of the voice's op list, resetting
    /// oscillator state to silence any history-dependent artifacts.
    ///
    /// Used by `AudioEngine::seek_to_sample` for scrub. The oscillator
    /// reset will produce an audible click — the AudioEngine layer
    /// masks it with a short master gain ramp so we don't have to do it
    /// here.
    ///
    /// If `target_sample` lies past the end of this voice's timeline,
    /// the cursor parks at the end (the voice will produce no further
    /// samples, which is the correct steady state).
    pub fn seek(&mut self, target_sample: usize) {
        // Reset oscillator state. `Oscillator::init` is what `RenderVoice`
        // itself uses on construction; reusing it keeps the "fresh
        // voice" semantics identical.
        self.oscillator = Oscillator::init();

        let mut cumulative: usize = 0;
        for i in 0..self.ops.len() {
            let op_end = cumulative + self.ops[i].samples;
            if target_sample < op_end {
                self.op_index = i;
                self.sample_index = target_sample - cumulative;
                if self.sample_index > 0 {
                    // Mid-op landing: `Oscillator::update` only latches op
                    // state (freq/gain/osc/envelope) at an op's first
                    // sample, which this cursor will never present — latch
                    // now or the voice renders silence until the next op
                    // boundary.
                    self.oscillator.latch_for_seek(&self.ops[i]);
                }
                return;
            }
            cumulative = op_end;
        }
        // Past the end of the timeline: park at the last op, fully consumed.
        // `get_batch` returns `None` from here, which the engine treats as
        // "voice finished" — the right behaviour for "scrub past the end."
        self.op_index = self.ops.len();
        self.sample_index = 0;
    }

    /// Recursive function to prepare a batch of RenderOps for rendering
    /// Initially pass in None as result
    pub fn get_batch(
        &mut self,
        samples_left_in_batch: usize,
        result: Option<Vec<RenderOp>>,
        loop_play: bool,
    ) -> Option<Vec<RenderOp>> {
        let mut result = result.unwrap_or_default();

        if loop_play && self.op_index >= self.ops.len() {
            self.op_index = 0;
        }

        if self.op_index >= self.ops.len() {
            return if result.is_empty() {
                None
            } else {
                Some(result)
            };
        }

        let current_op = &self.ops[self.op_index];

        if (current_op.samples - self.sample_index) > samples_left_in_batch {
            result.push(RenderOp {
                samples: samples_left_in_batch,
                index: self.sample_index,
                names: current_op.names.clone(),
                filters: current_op.filters.clone(),
                distortions: current_op.distortions.clone(),
                effects: current_op.effects.clone(),
                osc_type: current_op.osc_type.clone(),
                follows: current_op.follows.clone(),
                ext: current_op.ext.clone(),
                ..*current_op
            });
            self.sample_index += samples_left_in_batch;
        } else {
            let n_samples = current_op.samples - self.sample_index;
            result.push(RenderOp {
                samples: n_samples,
                index: self.sample_index,
                names: current_op.names.clone(),
                filters: current_op.filters.clone(),
                distortions: current_op.distortions.clone(),
                effects: current_op.effects.clone(),
                osc_type: current_op.osc_type.clone(),
                follows: current_op.follows.clone(),
                ext: current_op.ext.clone(),
                ..*current_op
            });

            self.op_index += 1;

            self.sample_index = 0;

            return self.get_batch(samples_left_in_batch - n_samples, Some(result), loop_play);
        }

        Some(result)
    }

    pub fn render_batch(
        &mut self,
        n_samples: usize,
        offset: Option<&Offset>,
    ) -> Option<StereoWaveform> {
        let batch = self.get_batch(n_samples, None, false);

        batch.map(|mut b| b.render(&mut self.oscillator, offset))
    }

    /// `render_batch`, split per effect chain, with this voice's `gain_mul`
    /// applied. `None` when the voice has run out of ops.
    pub fn render_batch_segments(
        &mut self,
        n_samples: usize,
        offset: Option<&Offset>,
    ) -> Option<Vec<Segment>> {
        let mut batch = self.get_batch(n_samples, None, false)?;
        let mut segments = render_segments(&mut batch, &mut self.oscillator, offset);
        if self.gain_mul != 1.0 {
            let g = self.gain_mul;
            for seg in segments.iter_mut() {
                for s in seg.audio.l_buffer.iter_mut() {
                    *s *= g;
                }
                for s in seg.audio.r_buffer.iter_mut() {
                    *s *= g;
                }
            }
        }
        Some(segments)
    }
}

pub fn renderables_to_render_voices(renderables: Vec<Vec<RenderOp>>) -> Vec<RenderVoice> {
    // `into_iter` so each voice's `Vec<RenderOp>` moves into the resulting
    // `RenderVoice` instead of being cloned. The previous `.iter()` + `RenderVoice::init`
    // path deep-cloned every `RenderOp` (~178 MB on drum_sounds.socool).
    renderables
        .into_iter()
        .map(|ops| RenderVoice {
            sample_index: 0,
            op_index: 0,
            has_effects: ops_have_effects(&ops),
            ops,
            oscillator: Oscillator::init(),
            gain_mul: 1.0,
        })
        .collect()
}
