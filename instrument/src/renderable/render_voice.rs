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
    /// Which voice this is, for a chain that needs an instance per voice.
    pub voice: usize,
    /// Where the ops in this run start: `(offset within audio, note clock
    /// there)`, so a stage on the note clock restarts with each.
    pub marks: Vec<(usize, u64)>,
    /// The notes that start in this run, for a `Plugin` stage on the chain.
    pub notes: Vec<weresocool_synth::NoteEvent>,
    /// The room send riding this run — its chain (`Room` first) and the
    /// signal for it — when the ops here carry one. Same length as `audio`.
    pub room: Option<(Vec<FxDef>, StereoWaveform)>,
}

fn same_chain(a: &[FxDef], b: &[FxDef]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.id == y.id)
}

/// Crossfade state for a voice whose effect chain changes between ops.
///
/// A voice's sound outlives its op: the gain smoother rings a few ms past
/// a note, a drum rings for hundreds. Routing strictly by the current op's
/// chain would move that ringing from "through the reverb at half dry"
/// to "straight to master" in one sample — a click at every rest after a
/// clap. So at a change the old chain fades out and the new one fades in
/// over [`CHAIN_FADE_SECONDS`]; both paths stay continuous.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChainFade {
    /// Chain of the last op rendered; `None` before the first.
    last: Option<Vec<FxDef>>,
    /// The chain being faded OUT, while `remaining > 0`.
    from: Vec<FxDef>,
    remaining: usize,
    total: usize,
}

pub const CHAIN_FADE_SECONDS: f64 = 0.02;

impl ChainFade {
    fn on_op(&mut self, chain: &[FxDef]) {
        let changed = match &self.last {
            Some(last) => !same_chain(last, chain),
            None => false,
        };
        if changed {
            // Fade out whatever is CURRENTLY sounding on the way to master:
            // the old chain, or — mid-fade — the chain we were fading to.
            self.from = self.last.clone().unwrap_or_default();
            self.total = (CHAIN_FADE_SECONDS * weresocool_shared::Settings::global().sample_rate)
                .round()
                .max(1.0) as usize;
            self.remaining = self.total;
        }
        self.last = Some(chain.to_vec());
    }
}

/// Render a batch of ops like `Vec<RenderOp>::render`, but keep the output
/// split wherever the effect chain changes. Voices with a single chain (the
/// common case) come back as one segment. `fade` carries the chain-change
/// crossfade across ops and batches.
pub fn render_segments(
    ops: &mut [RenderOp],
    oscillator: &mut Oscillator,
    offset: Option<&Offset>,
    fade: &mut ChainFade,
) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut at = 0usize;
    for op in ops.iter_mut() {
        if op.samples == 0 {
            continue;
        }
        let note_at = weresocool_synth::SynthOp::note_sample_index(op);
        let note = plugin_note(op, note_at);
        let rendered = op.render_with_send(oscillator, offset);
        let mut wave = rendered.audio;
        let room = rendered.send.map(|s| (op.room_send.as_ref().expect("a send has a chain").chain.clone(), s));
        let n = wave.l_buffer.len();
        fade.on_op(&op.effects);

        if fade.remaining > 0 {
            // Split the first `k` samples: the old chain gets them fading
            // out, the new chain gets them fading in.
            let k = n.min(fade.remaining);
            let done = fade.total - fade.remaining;
            let mut out = StereoWaveform::new(k);
            for i in 0..k {
                let w_in = (done + i + 1) as f64 / fade.total as f64;
                let w_out = 1.0 - w_in;
                out.l_buffer[i] = wave.l_buffer[i] * w_out;
                out.r_buffer[i] = wave.r_buffer[i] * w_out;
                wave.l_buffer[i] *= w_in;
                wave.r_buffer[i] *= w_in;
            }
            fade.remaining -= k;
            // The room send is the source itself and does not change chain
            // with the dry path, so it rides the faded-in run whole.
            push_segment(&mut segments, &fade.from, at, out, None, note_at, None);
        }

        push_segment(&mut segments, &op.effects, at, wave, room, note_at, note);
        at += n;
    }
    segments
}

/// The note a `Plugin` stage on this op's chain should play: one per
/// sounding note, where it starts.
fn plugin_note(op: &RenderOp, note_at: u64) -> Option<weresocool_synth::NoteEvent> {
    let (key, bend) = op.effects.iter().find_map(|f| match &f.kind {
        weresocool_synth::FxKind::Plugin(p) => Some((p.key, p.bend)),
        weresocool_synth::FxKind::Sample(_) => Some((None, 0.0)),
        weresocool_synth::FxKind::Grain(g) if g.file.is_some() => Some((None, 0.0)),
        _ => None,
    })?;
    if note_at != 0 || op.f <= 0.0 || op.gain_scalar <= 0.0 {
        return None;
    }
    // A cloud of grains follows its note while it sounds: the waves on its
    // frequency and gain, its fade in and out, and its slide from the last.
    let follows = op.effects.iter().any(|f| match &f.kind {
        weresocool_synth::FxKind::Grain(g) => g.file.is_some(),
        weresocool_synth::FxKind::Sample(_) => true,
        _ => false,
    });
    let follow = follows.then(|| {
        std::sync::Arc::new(weresocool_synth::NoteFollow {
            moves: op.modulations.iter().filter(|m| matches!(m.target, weresocool_synth::ModTarget::Frequency | weresocool_synth::ModTarget::Gain)).cloned().collect(),
            attack: op.attack,
            decay: op.decay,
            silence_next: op.next_l_silent,
            beside: op.beside,
            glide: op.portamento,
            voice: op.voice,
            pan: op.p,
            backwards: op.backwards,
        })
    });
    Some(weresocool_synth::NoteEvent {
        offset: 0,
        len: op.total_samples,
        freq: op.f,
        gain: op.gain_scalar,
        key,
        bend,
        follow,
    })
}

fn push_segment(
    segments: &mut Vec<Segment>,
    chain: &[FxDef],
    at: usize,
    wave: StereoWaveform,
    room: Option<(Vec<FxDef>, StereoWaveform)>,
    note_at: u64,
    note: Option<weresocool_synth::NoteEvent>,
) {
    let n = wave.l_buffer.len();
    if n == 0 {
        return;
    }
    let same_room = |a: &Option<(Vec<FxDef>, StereoWaveform)>, b: &Option<(Vec<FxDef>, StereoWaveform)>| match (a, b) {
        (Some((x, _)), Some((y, _))) => same_chain(x, y),
        _ => true,
    };
    match segments
        .iter_mut()
        .rev()
        .find(|s| same_chain(&s.chain, chain) && same_room(&s.room, &room))
    {
        Some(last) if last.offset + last.audio.l_buffer.len() == at => {
            // Appending to a run: the room signal has to stay the same length
            // as the audio, so an op that sends nothing still contributes
            // silence under everything after it.
            let have = last.audio.l_buffer.len();
            match (&mut last.room, room) {
                (Some((_, r)), Some((_, s))) => {
                    r.l_buffer.resize(have, 0.0);
                    r.r_buffer.resize(have, 0.0);
                    r.append(s);
                }
                (Some((_, r)), None) => {
                    r.l_buffer.resize(have + n, 0.0);
                    r.r_buffer.resize(have + n, 0.0);
                }
                (slot @ None, Some((c, s))) => {
                    let mut r = StereoWaveform::new(have);
                    r.append(s);
                    *slot = Some((c, r));
                }
                (None, None) => {}
            }
            last.marks.push((have, note_at));
            last.notes.extend(note.map(|n| weresocool_synth::NoteEvent { offset: have, ..n }));
            last.audio.append(wave);
        }
        _ => segments.push(Segment {
            chain: chain.to_vec(),
            offset: at,
            audio: wave,
            voice: 0,
            marks: vec![(0, note_at)],
            notes: note.into_iter().collect(),
            room,
        }),
    }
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
    /// Crossfade state for effect-chain changes (see `ChainFade`).
    pub chain_fade: ChainFade,
}

/// Does this voice need the bus at all? The mixer has a fast path that sums
/// voices directly and never builds a `BusTree`. A `Room` is a chain effect
/// like any other, so it counts by the same test.
fn ops_have_effects(ops: &[RenderOp]) -> bool {
    ops.iter().any(|op| !op.effects.is_empty() || op.room_send.is_some())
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
            chain_fade: ChainFade::default(),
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
            chain_fade: ChainFade::default(),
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
        self.chain_fade = ChainFade::default();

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
                room_send: current_op.room_send.clone(),
                filters: current_op.filters.clone(),
                bodies: current_op.bodies.clone(),
                groups: current_op.groups.clone(),
                lag: current_op.lag,
                distortions: current_op.distortions.clone(),
                effects: current_op.effects.clone(),
                modulations: current_op.modulations.clone(),
                osc_type: current_op.osc_type.clone(),
                ext: current_op.ext.clone(),
                placement: current_op.placement.clone(),
                ..*current_op
            });
            self.sample_index += samples_left_in_batch;
        } else {
            let n_samples = current_op.samples - self.sample_index;
            result.push(RenderOp {
                samples: n_samples,
                index: self.sample_index,
                names: current_op.names.clone(),
                room_send: current_op.room_send.clone(),
                filters: current_op.filters.clone(),
                bodies: current_op.bodies.clone(),
                groups: current_op.groups.clone(),
                lag: current_op.lag,
                distortions: current_op.distortions.clone(),
                effects: current_op.effects.clone(),
                modulations: current_op.modulations.clone(),
                osc_type: current_op.osc_type.clone(),
                ext: current_op.ext.clone(),
                placement: current_op.placement.clone(),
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
        voice: usize,
    ) -> Option<Vec<Segment>> {
        let mut batch = self.get_batch(n_samples, None, false)?;
        let mut segments = render_segments(&mut batch, &mut self.oscillator, offset, &mut self.chain_fade);
        for seg in segments.iter_mut() {
            seg.voice = voice;
        }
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
            chain_fade: ChainFade::default(),
        })
        .collect()
}

#[cfg(test)]
mod chain_fade_tests {
    use super::*;
    use weresocool_shared::Settings;
    use weresocool_synth::{DelayDef, FxKind, Signal};

    fn fx(id: u64) -> FxDef {
        FxDef {
            id,
            per_note: false,
            kind: FxKind::Delay(DelayDef {
                time: Signal::constant(10.0),
                feedback: Signal::constant(0.0),
                mix: Signal::constant(0.5),
                damp: Signal::constant(0.0),
                cross: Signal::constant(0.0),
                drive: Signal::constant(0.0),
                shape: Default::default(),
            }),
        }
    }

    fn note(chain: Vec<FxDef>, samples: usize) -> RenderOp {
        let sr = Settings::global().sample_rate;
        let mut op = RenderOp::init_fglps(220.0, (1.0, 1.0), samples as f64 / sr, 0.0, samples);
        op.total_samples = samples;
        op.gain_scalar = 1.0;
        op.effects = chain;
        op
    }

    #[test]
    fn a_chain_change_crossfades_instead_of_switching() {
        Settings::init_test();
        let sr = Settings::global().sample_rate;
        let fade_len = (CHAIN_FADE_SECONDS * sr).round() as usize;
        let mut ops = vec![note(vec![fx(1)], 4000), note(vec![], 4000)];
        let mut osc = Oscillator::init();
        let mut fade = ChainFade::default();
        let segs = render_segments(&mut ops, &mut osc, None, &mut fade);

        // segment 0: chain [1] for the first op AND the fade-out tail of
        // the second; segment 1: the dry chain, fading in from sample 4000.
        assert_eq!(segs.len(), 2, "{:?}", segs.iter().map(|s| (s.chain.len(), s.offset, s.audio.l_buffer.len())).collect::<Vec<_>>());
        let through_fx = &segs[0];
        let dry = &segs[1];
        assert_eq!(through_fx.chain.len(), 1);
        assert_eq!(through_fx.offset, 0);
        assert_eq!(through_fx.audio.l_buffer.len(), 4000 + fade_len);
        assert!(dry.chain.is_empty());
        assert_eq!(dry.offset, 4000);
        assert_eq!(dry.audio.l_buffer.len(), 4000);

        // Across the fade the two paths sum to the plain render.
        let mut plain = vec![note(vec![], 4000), note(vec![], 4000)];
        let full = plain.render(&mut Oscillator::init(), None);
        for i in 0..fade_len {
            let a = through_fx.audio.l_buffer[4000 + i] + dry.audio.l_buffer[i];
            assert!((a - full.l_buffer[4000 + i]).abs() < 1e-12, "sample {i}");
        }
        // First faded sample is almost all old chain; last is almost all new.
        let first_old = through_fx.audio.l_buffer[4000].abs();
        let first_new = dry.audio.l_buffer[0].abs();
        assert!(first_new <= first_old + 1e-12 || full.l_buffer[4000].abs() < 1e-9);
        assert_eq!(fade.remaining, 0);
    }

    #[test]
    fn no_fade_on_the_first_op_or_when_the_chain_is_unchanged() {
        Settings::init_test();
        let mut ops = vec![note(vec![fx(1)], 100), note(vec![fx(1)], 100)];
        let segs = render_segments(&mut ops, &mut Oscillator::init(), None, &mut ChainFade::default());
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].audio.l_buffer.len(), 200);
    }
}
