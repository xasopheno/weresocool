use super::{Resonator, Comb, Crush, Delay, Drive, Effect, FxDef, FxKind, Granular, Limit, LoopFx, NoteEvent, PluginFx, SampleFx, ReverbFx, Ring, Svf};
use crate::StereoWaveform;
use std::collections::HashMap;

/// The routing tree for bus effects. See the module docs for the rule.
///
/// Usage per block: [`begin_block`](Self::begin_block), any number of
/// [`add`](Self::add) calls (one per op segment of every voice), then
/// [`finish_block`](Self::finish_block) which runs every effect and returns
/// the master mix. Instances persist across blocks. A node whose output has
/// been silent for [`QUIET_SECONDS`] while nothing feeds it is dropped.
#[derive(Debug)]
pub struct BusTree {
    sample_rate: f64,
    nodes: HashMap<Vec<u64>, Node>,
    master: StereoWaveform,
    block_len: usize,
}

#[derive(Debug)]
struct Node {
    fx: FxState,
    input: StereoWaveform,
    fed_this_block: bool,
    /// The note clock at this block's first sample, for a stage on the
    /// note clock; advanced by the block, reset at every mark.
    note_clock: u64,
    /// Where notes start inside this block: `(offset, note clock there)`.
    marks: Vec<(usize, u64)>,
    /// The notes that start in this block, for a stage that plays them:
    /// `(offset, note)`.
    notes: Vec<(usize, NoteEvent)>,
    /// Consecutive samples of (near-)silent output while unfed.
    quiet_samples: usize,
}

#[derive(Debug)]
pub(crate) enum FxState {
    Delay(Delay),
    Reverb(ReverbFx),
    Filter(Svf),
    Drive(Drive),
    Ring(Ring),
    Comb(Comb),
    Crush(Crush),
    Grain(Box<Granular>),
    Limit(Limit),
    Resonator(Resonator),
    Loop(Box<LoopFx>),
    Plugin(Box<PluginFx>),
    Sample(Box<SampleFx>),
}

impl FxState {
    pub(crate) fn new(kind: &FxKind, sample_rate: f64) -> Self {
        match kind {
            FxKind::Delay(d) => FxState::Delay(Delay::new(d.clone(), sample_rate)),
            FxKind::Reverb(r) => FxState::Reverb(ReverbFx::new(r.clone(), sample_rate)),
            FxKind::Filter(f) => FxState::Filter(Svf::new(f.clone(), sample_rate)),
            FxKind::Drive(d) => FxState::Drive(Drive::new(d.clone(), sample_rate)),
            FxKind::Ring(r) => FxState::Ring(Ring::new(r.clone(), sample_rate)),
            FxKind::Comb(c) => FxState::Comb(Comb::new(c.clone(), sample_rate)),
            FxKind::Crush(c) => FxState::Crush(Crush::new(c.clone(), sample_rate)),
            FxKind::Grain(g) => FxState::Grain(Box::new(Granular::new(g.clone(), sample_rate))),
            FxKind::Limit(x) => FxState::Limit(Limit::new(x.clone(), sample_rate)),
            FxKind::Resonator(b) => FxState::Resonator(Resonator::new(b.clone(), sample_rate)),
            FxKind::Loop(d) => FxState::Loop(Box::new(LoopFx::new(d.clone(), sample_rate))),
            FxKind::Room(r) => FxState::Reverb(ReverbFx::new(wet(r), sample_rate)),
            FxKind::Plugin(p) => FxState::Plugin(Box::new(PluginFx::new(p.clone(), sample_rate))),
            FxKind::Sample(s) => FxState::Sample(Box::new(SampleFx::new(s.clone(), sample_rate))),
        }
    }

    pub(crate) fn effect(&mut self) -> &mut dyn Effect {
        match self {
            FxState::Delay(d) => d,
            FxState::Reverb(r) => r,
            FxState::Filter(f) => f,
            FxState::Drive(d) => d,
            FxState::Ring(r) => r,
            FxState::Comb(c) => c,
            FxState::Crush(c) => c,
            FxState::Grain(g) => g.as_mut(),
            FxState::Limit(x) => x,
            FxState::Resonator(b) => b,
            FxState::Loop(x) => x.as_mut(),
            FxState::Plugin(p) => p.as_mut(),
            FxState::Sample(s) => s.as_mut(),
        }
    }
}

/// A room is fully wet: the dry already reached master by the ordinary path,
/// and adding it again would only raise the level and undo the cue.
fn wet(def: &crate::effects::ReverbDef) -> crate::effects::ReverbDef {
    let mut w = def.clone();
    w.mix = crate::effects::Signal::constant(1.0);
    w
}

/// The kind a node is told about each block. A `Room` is a reverb tank, so it
/// is told the reverb's parameters, wet.
fn live_kind(kind: &FxKind) -> FxKind {
    match kind {
        FxKind::Room(r) => FxKind::Reverb(wet(r)),
        k => k.clone(),
    }
}

/// A node is dropped after this much silent, unfed output.
pub const QUIET_SECONDS: f64 = 2.0;
/// Output below this peak counts as silence for tail tracking (-100 dBFS —
/// a plate keeps ringing far below audibility, and every second of that is a
/// second of near-empty audio at the end of a print).
const SILENCE: f64 = 1e-5;

impl BusTree {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            nodes: HashMap::new(),
            master: StereoWaveform::new_empty(),
            block_len: 0,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// True while some effect still has a tail worth rendering — the caller
    /// keeps feeding empty blocks after the last voice ends until this
    /// clears.
    pub fn is_ringing(&self) -> bool {
        !self.nodes.is_empty()
    }

    pub fn begin_block(&mut self, len: usize) {
        self.block_len = len;
        self.master = StereoWaveform::new(len);
        for node in self.nodes.values_mut() {
            node.input = StereoWaveform::new(len);
            node.fed_this_block = false;
            node.marks.clear();
            node.notes.clear();
        }
    }

    /// Route `wave` (one op's worth of one voice, starting `offset` samples
    /// into the block) through `chain`. An empty chain goes straight to
    /// master. Every suffix of the chain gets a node, so the signal always
    /// has somewhere to flow.
    ///
    /// `send` is the per-sample gain that undoes the voice's distance law —
    /// `r`, from the spatializer — or empty for a voice that was never placed.
    /// It is read in exactly one case: when the head of the chain is a
    /// [`FxKind::Room`], whose input is the signal with distance taken back
    /// out, because a room's reverberant field does not fall with source
    /// distance. Every other stage hears the placed signal as it is. That one
    /// multiply is the whole difference between `Room` and `Reverb`.
    ///
    /// `voice` is which voice this is; a chain with a stage on the note
    /// clock gets an instance per voice, since each voice's notes are its
    /// own. `marks` says where notes start inside `wave`: `(offset within
    /// wave, note clock there)`, so such a stage restarts with the note.
    ///
    /// `notes` is the same starts as notes to be played, for a `Plugin`
    /// stage anywhere on the chain.
    pub fn add(&mut self, chain: &[FxDef], offset: usize, wave: &StereoWaveform, voice: usize, marks: &[(usize, u64)], notes: &[NoteEvent]) {
        if chain.is_empty() {
            sum_into(&mut self.master, offset, wave);
            return;
        }
        let len = self.block_len;
        let sr = self.sample_rate;
        let per_voice = chain.iter().any(|f| f.per_note);
        // Every id in a per-voice chain is mixed with the voice, so every
        // suffix is that voice's own and the parent rule still holds.
        let mix = if per_voice { (voice as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) } else { 0 };
        for i in (0..chain.len()).rev() {
            let key: Vec<u64> = chain[i..].iter().map(|f| f.id.wrapping_add(mix)).collect();
            let node = self.nodes.entry(key).or_insert_with(|| Node {
                fx: FxState::new(&chain[i].kind, sr),
                input: StereoWaveform::new(len),
                fed_this_block: false,
                note_clock: 0,
                marks: Vec::new(),
                notes: Vec::new(),
                quiet_samples: 0,
            });
            if matches!(chain[i].kind, FxKind::Plugin(_) | FxKind::Sample(_)) {
                node.notes.extend(notes.iter().filter(|n| offset + n.offset < len).map(|n| (offset + n.offset, *n)));
                node.fed_this_block |= !notes.is_empty();
            }
            if per_voice {
                for (at, note) in marks {
                    let at = offset + at;
                    if at < len && !node.marks.iter().any(|(a, _)| *a == at) {
                        node.marks.push((at, *note));
                    }
                }
            }
            if i == 0 {
                node.fx.effect().set_kind(&live_kind(&chain[0].kind));
                node.fed_this_block = true;
                sum_into(&mut node.input, offset, wave);
            }
        }
    }

    /// Run every effect, longest chain first, each node's output feeding
    /// the node for the rest of its chain (or master). Returns master.
    pub fn finish_block(&mut self, start_sample: u64) -> StereoWaveform {
        let mut keys: Vec<Vec<u64>> = self.nodes.keys().cloned().collect();
        // Longest chains first so a node's input is complete before it
        // runs; ties in a fixed order so the sum is deterministic.
        keys.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

        let quiet_limit = (QUIET_SECONDS * self.sample_rate) as usize;

        for key in keys {
            let mut node = self.nodes.remove(&key).expect("key came from the map");
            let mut out = std::mem::replace(&mut node.input, StereoWaveform::new_empty());
            let fed = node.fed_this_block || !is_silent(&out);
            // The block in slices, one per note that starts in it: the
            // note clock runs on from the last block until a mark, and
            // restarts there.
            let n = out.l_buffer.len();
            let mut marks = std::mem::take(&mut node.marks);
            marks.sort_by_key(|(at, _)| *at);
            if !node.notes.is_empty() {
                node.fx.effect().notes(start_sample, &node.notes);
            }
            let mut at = 0usize;
            let mut note = node.note_clock;
            for (m_at, m_note) in marks {
                if m_at > at {
                    node.fx.effect().process(&mut out.l_buffer[at..m_at], &mut out.r_buffer[at..m_at], start_sample + at as u64, note);
                }
                note = m_note;
                at = m_at;
            }
            if n > at {
                node.fx.effect().process(&mut out.l_buffer[at..n], &mut out.r_buffer[at..n], start_sample + at as u64, note);
            }
            node.note_clock = note + (n - at) as u64;

            if fed || !is_silent(&out) {
                node.quiet_samples = 0;
            } else {
                node.quiet_samples += out.l_buffer.len();
            }

            let parent = &key[1..];
            if parent.is_empty() {
                sum_into(&mut self.master, 0, &out);
            } else if let Some(p) = self.nodes.get_mut(parent) {
                p.fed_this_block |= fed;
                sum_into(&mut p.input, 0, &out);
            } else {
                // `add` creates every suffix, so the parent only goes
                // missing if it was garbage-collected while this child
                // still rang. Keep the audio: send it to master.
                sum_into(&mut self.master, 0, &out);
            }

            if node.quiet_samples < quiet_limit {
                self.nodes.insert(key, node);
            }
        }
        std::mem::replace(&mut self.master, StereoWaveform::new_empty())
    }
}

fn is_silent(w: &StereoWaveform) -> bool {
    w.l_buffer
        .iter()
        .chain(&w.r_buffer)
        .all(|x| x.abs() < SILENCE)
}

fn sum_into(dst: &mut StereoWaveform, offset: usize, src: &StereoWaveform) {
    let n = src
        .l_buffer
        .len()
        .min(dst.l_buffer.len().saturating_sub(offset));
    for i in 0..n {
        dst.l_buffer[offset + i] += src.l_buffer[i];
        dst.r_buffer[offset + i] += src.r_buffer[i];
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DelayDef, Signal};
    use super::*;

    fn delay(id: u64, time: f64) -> FxDef {
        FxDef {
            id,
            per_note: false,
            kind: FxKind::Delay(DelayDef {
                time: Signal::constant(time),
                feedback: Signal::constant(0.0),
                mix: Signal::constant(1.0),
                damp: Signal::constant(0.0),
                cross: Signal::constant(0.0),
                drive: Signal::constant(0.0),
                shape: Default::default(),
            }),
        }
    }

    fn impulse(n: usize) -> StereoWaveform {
        let mut w = StereoWaveform::new(n);
        w.l_buffer[0] = 1.0;
        w.r_buffer[0] = 1.0;
        w
    }

    fn room(id: u64) -> FxDef {
        FxDef {
            id,
            per_note: false,
            kind: FxKind::Room(crate::effects::ReverbDef::plain(Signal::constant(0.5), Signal::constant(0.5), Signal::constant(0.0))),
        }
    }

    /// A `Room` head is fed like any other stage: what reaches it is what the
    /// voice sent, which for a room send is the pre-head source times the
    /// send gain, already computed by the voice.
    #[test]
    fn a_room_head_is_fed_what_it_is_given() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[room(9)], 0, &impulse(8), 0, &[], &[]);
        let fed = t.nodes.get(&vec![9]).unwrap().input.l_buffer[0];
        assert_eq!(fed, 1.0);

        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[delay(9, 2.0)], 0, &impulse(8), 0, &[], &[]);
        let fed = t.nodes.get(&vec![9]).unwrap().input.l_buffer[0];
        assert_eq!(fed, 1.0);
    }

    /// A room is fully wet whatever `mix` was written: the dry already went to
    /// master by the other arm of the `Overlay`.
    #[test]
    fn a_room_is_always_fully_wet() {
        match live_kind(&room(1).kind) {
            FxKind::Reverb(d) => assert_eq!(d.mix.base, 1.0),
            k => panic!("a room is told it is a wet reverb, not {k:?}"),
        }
    }

    /// Two chains that end in the same room share it, by the rule every stage
    /// follows: same downstream chain, same instance.
    #[test]
    fn two_chains_ending_in_the_same_room_share_it() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[delay(1, 2.0), room(9)], 0, &impulse(8), 0, &[], &[]);
        t.add(&[room(9)], 0, &impulse(8), 0, &[], &[]);
        assert_eq!(t.nodes.len(), 2, "the delay node and ONE room node");
        assert!(t.nodes.contains_key(&vec![9]));
    }

    #[test]
    fn empty_chain_is_a_plain_sum() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[], 0, &impulse(8), 0, &[], &[]);
        t.add(&[], 2, &impulse(4), 0, &[], &[]);
        let out = t.finish_block(0);
        assert_eq!(out.l_buffer[0], 1.0);
        assert_eq!(out.l_buffer[2], 1.0);
        assert!(!t.is_ringing());
    }

    #[test]
    fn chain_of_two_delays_adds_their_times() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32), 0, &[], &[]);
        let out = t.finish_block(0);
        assert!(
            (out.l_buffer[7] - 1.0).abs() < 1e-9,
            "{:?}",
            &out.l_buffer[..10]
        );
        assert_eq!(t.nodes.len(), 2);
    }

    #[test]
    fn shared_downstream_effect_is_one_instance() {
        // a | Delay#1 | Delay#2   and   b | Delay#2
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32), 0, &[], &[]);
        t.add(&[delay(2, 4.0)], 0, &impulse(32), 0, &[], &[]);
        let out = t.finish_block(0);
        assert!((out.l_buffer[4] - 1.0).abs() < 1e-9, "b's echo");
        assert!((out.l_buffer[7] - 1.0).abs() < 1e-9, "a's echo");
        assert_eq!(t.nodes.len(), 2, "delay 2 is shared");
    }

    #[test]
    fn segments_offset_inside_the_block_land_in_time() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 5.0)], 10, &impulse(8), 0, &[], &[]);
        let out = t.finish_block(0);
        assert!(
            (out.l_buffer[15] - 1.0).abs() < 1e-9,
            "{:?}",
            &out.l_buffer[..20]
        );
    }

    #[test]
    fn tails_persist_across_blocks() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(4);
        t.add(&[delay(1, 6.0)], 0, &impulse(4), 0, &[], &[]);
        let a = t.finish_block(0);
        assert!(a.l_buffer.iter().all(|x| x.abs() < 1e-12));
        assert!(t.is_ringing());
        t.begin_block(4);
        let b = t.finish_block(4);
        assert!((b.l_buffer[2] - 1.0).abs() < 1e-9, "{:?}", b.l_buffer);
    }

    #[test]
    fn quiet_unfed_nodes_are_dropped() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(4);
        t.add(&[delay(1, 2.0)], 0, &impulse(4), 0, &[], &[]);
        t.finish_block(0);
        assert_eq!(t.nodes.len(), 1);
        let block = 4800;
        let blocks = (QUIET_SECONDS * 48_000.0) as usize / block + 2;
        for b in 0..blocks {
            t.begin_block(block);
            t.finish_block(4 + (b * block) as u64);
        }
        assert!(!t.is_ringing());
    }

    /// A stage on the note clock restarts with every note the voice
    /// plays, mid-block, and two voices playing it get an instance each.
    #[test]
    fn a_note_clock_key_restarts_at_every_mark_and_is_per_voice() {
        use super::super::DriveDef;
        use crate::modulation::{Clock, TermDef, Wave, WaveShape};
        let sr = 48_000.0;
        let n = 4800;
        // `out` falls 1 → 0 over a tenth of a second of the note
        let env = Wave { rate_hz: 10.0, phase: 0.0, shape: WaveShape::Env(vec![1.0, 0.0]), clock: Clock::Note, ctl: None };
        let d = FxDef {
            id: 5,
            per_note: true,
            kind: FxKind::Drive(DriveDef {
                gain: Signal::constant(1.0),
                out: Signal { base: 0.0, terms: vec![TermDef { depth: 1.0, waves: vec![env] }], bound: 1.0 },
                shape: super::super::DriveShape::Tanh,
            }),
        };
        let mut t = BusTree::new(sr);
        t.begin_block(n);
        let mut w = StereoWaveform::new(n);
        for i in 0..n {
            w.l_buffer[i] = 0.5;
            w.r_buffer[i] = 0.5;
        }
        // two notes in the block: the second starts halfway, its clock at 0
        t.add(&[d.clone()], 0, &w, 0, &[(0, 0), (2400, 0)], &[]);
        t.add(&[d.clone()], 0, &StereoWaveform::new(n), 1, &[(0, 0)], &[]);
        assert_eq!(t.nodes.len(), 2, "an instance per voice");
        let out = t.finish_block(0);
        let unit = 0.5f64.tanh();
        let at = |i: usize| out.l_buffer[i] / unit;
        assert!((at(2300) - 0.52).abs() < 0.06, "falling through the first note: {}", at(2300));
        assert!(at(3000) > 0.75, "the second note restarted the envelope: {}", at(3000));
        assert!(at(4700) < 0.6, "and it falls again: {}", at(4700));
    }
}
