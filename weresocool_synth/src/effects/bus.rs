use super::{Resonator, Comb, Crush, Delay, Drive, Effect, Feedback, FxDef, FxKind, Granular, Limit, LoopFx, ReverbFx, Ring, Svf};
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
    /// The named lines: what every `Send "name"` wrote, for `Recv` and
    /// `Feedback { from }` to read a block late.
    lines: HashMap<String, Line>,
}

/// A named line on the bus. Sends sum into `pending` during a block; at
/// the block's end it is committed to the ring, so a reader in the next
/// block finds it. The ring is indexed back from the block's start, and
/// counts its own samples, so a looping player's clock cannot reach it.
#[derive(Debug)]
pub struct Line {
    buf: [Vec<f64>; 2],
    /// Index of the current block's first sample.
    head: usize,
    pending: StereoWaveform,
}

/// How far back a line can be read, in seconds.
pub const LINE_SECONDS: f64 = 2.0;

impl Line {
    fn new(sample_rate: f64, len: usize) -> Self {
        let cap = (LINE_SECONDS * sample_rate) as usize + 4 * len + 8;
        Line { buf: [vec![0.0; cap], vec![0.0; cap]], head: 0, pending: StereoWaveform::new(len) }
    }

    fn begin(&mut self, len: usize) {
        let need = 4 * len + 8;
        let cap = self.buf[0].len();
        if cap < need + (self.buf[0].len() - cap) {
            // unreachable: cap is at least LINE_SECONDS of samples
        }
        if need > cap {
            for ch in 0..2 {
                let old = &self.buf[ch];
                let mut v = Vec::with_capacity(need);
                for i in 0..cap {
                    v.push(old[(self.head + i) % cap]);
                }
                v.resize(need, 0.0);
                self.buf[ch] = v;
            }
            self.head = cap % need;
        }
        self.pending = StereoWaveform::new(len);
    }

    fn commit(&mut self) {
        let cap = self.buf[0].len();
        for i in 0..self.pending.l_buffer.len() {
            let idx = (self.head + i) % cap;
            self.buf[0][idx] = self.pending.l_buffer[i];
            self.buf[1][idx] = self.pending.r_buffer[i];
        }
        self.head = (self.head + self.pending.l_buffer.len()) % cap;
    }

    /// How many samples back a reader may reach during a block of `len`.
    pub fn reach(&self, len: usize) -> usize {
        self.buf[0].len().saturating_sub(len + 4)
    }

    /// The line `back` samples before this block's first sample, linear
    /// between the two around a fraction. Older is further back.
    #[inline(always)]
    pub fn at(&self, ch: usize, back: f64) -> f64 {
        if back < 1.0 {
            return 0.0;
        }
        let cap = self.buf[ch].len();
        let b0 = back.floor();
        let frac = back - b0;
        let b0 = (b0 as usize).min(cap - 2);
        let i0 = (self.head + cap - b0) % cap;
        let i1 = (self.head + cap - b0 - 1) % cap;
        self.buf[ch][i0] + (self.buf[ch][i1] - self.buf[ch][i0]) * frac
    }

    /// The previous block — the samples a `Recv` hears now.
    fn read_last_into(&self, out: &mut StereoWaveform) {
        let len = out.l_buffer.len();
        let cap = self.buf[0].len();
        for i in 0..len {
            let idx = (self.head + cap - len + i) % cap;
            out.l_buffer[i] += self.buf[0][idx];
            out.r_buffer[i] += self.buf[1][idx];
        }
    }
}


#[derive(Debug)]
struct Node {
    fx: FxState,
    input: StereoWaveform,
    fed_this_block: bool,
    /// A voice enters the bus here: this node's chain is the whole chain
    /// some op wrote, so a `Feedback` at its end returns to it.
    is_head: bool,
    /// The note clock at this block's first sample, for a stage on the
    /// note clock; advanced by the block, reset at every mark.
    note_clock: u64,
    /// Where notes start inside this block: `(offset, note clock there)`.
    marks: Vec<(usize, u64)>,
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
    Feedback(Feedback),
    Loop(Box<LoopFx>),
    /// Passes through; the tree copies its output onto the line.
    Send(String, Pass),
    /// Passes through; the tree puts the line into its input.
    Recv(String, Pass),
}

/// A stage that does nothing to the audio: the tree does the work around it.
#[derive(Debug, Default)]
pub struct Pass;

impl Effect for Pass {
    fn set_kind(&mut self, _: &FxKind) {}
    fn process(&mut self, _: &mut [f64], _: &mut [f64], _: u64, _: u64) {}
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
            FxKind::Feedback(f) => FxState::Feedback(Feedback::new(f.clone(), sample_rate)),
            FxKind::Loop(d) => FxState::Loop(Box::new(LoopFx::new(d.clone(), sample_rate))),
            FxKind::Send(n) => FxState::Send(n.clone(), Pass),
            FxKind::Recv(n) => FxState::Recv(n.clone(), Pass),
            FxKind::Room(r) => FxState::Reverb(ReverbFx::new(wet(r), sample_rate)),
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
            FxState::Feedback(f) => f,
            FxState::Loop(x) => x.as_mut(),
            FxState::Send(_, p) | FxState::Recv(_, p) => p,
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
            lines: HashMap::new(),
        }
    }

    /// The named line `name`, made on first use.
    fn line(&mut self, name: &str) -> &mut Line {
        let sr = self.sample_rate;
        let len = self.block_len;
        self.lines.entry(name.to_string()).or_insert_with(|| Line::new(sr, len))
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
        for line in self.lines.values_mut() {
            line.begin(len);
        }
        for node in self.nodes.values_mut() {
            node.input = StereoWaveform::new(len);
            node.fed_this_block = false;
            node.marks.clear();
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
    pub fn add(&mut self, chain: &[FxDef], offset: usize, wave: &StereoWaveform, voice: usize, marks: &[(usize, u64)]) {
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
                is_head: false,
                note_clock: 0,
                marks: Vec::new(),
                quiet_samples: 0,
            });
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
                node.is_head = true;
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
            // A `Recv` at the head: the named line, as of the last block.
            if let FxState::Recv(name, _) = &node.fx {
                let name = name.clone();
                if let Some(line) = self.lines.get(&name) {
                    line.read_last_into(&mut out);
                } else {
                    self.line(&name);
                }
            }
            // A loop closes here: the `Feedback` at the end of this chain
            // returns what reached it, `time` ago, to the chain's start —
            // or a named line, when it says `from`.
            if node.is_head {
                let last = &key[key.len() - 1..];
                let mut own: Option<&mut Feedback> = None;
                if key.len() == 1 {
                    if let FxState::Feedback(fb) = &mut node.fx {
                        own = Some(fb);
                    }
                }
                let fb: Option<&mut Feedback> = match own {
                    Some(fb) => Some(fb),
                    None if key.len() > 1 => match self.nodes.get_mut(last) {
                        Some(Node { fx: FxState::Feedback(fb), .. }) => Some(fb),
                        _ => None,
                    },
                    None => None,
                };
                if let Some(fb) = fb {
                    let note = node.note_clock;
                    match fb.from().map(|n| n.to_string()) {
                        Some(name) => {
                            let sr = self.sample_rate;
                            let len = self.block_len;
                            let line = self.lines.entry(name).or_insert_with(|| Line::new(sr, len));
                            fb.read_from(&mut out.l_buffer, &mut out.r_buffer, start_sample, note, line);
                        }
                        None => fb.read_into(&mut out.l_buffer, &mut out.r_buffer, start_sample, note),
                    }
                }
            }
            let fed = node.fed_this_block || !is_silent(&out);
            // The block in slices, one per note that starts in it: the
            // note clock runs on from the last block until a mark, and
            // restarts there.
            let n = out.l_buffer.len();
            let mut marks = std::mem::take(&mut node.marks);
            marks.sort_by_key(|(at, _)| *at);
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

            // A `Send`: what left it goes onto the line, for the next block.
            if let FxState::Send(name, _) = &node.fx {
                let name = name.clone();
                let line = self.line(&name);
                sum_into(&mut line.pending, 0, &out);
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
        for line in self.lines.values_mut() {
            line.commit();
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

    fn feedback(id: u64, gain: f64, time: f64) -> FxDef {
        FxDef {
            id,
            per_note: false,
            kind: FxKind::Feedback(super::super::FeedbackDef {
                gain: Signal::constant(gain),
                time: Signal::constant(time),
                damp: Signal::constant(0.0),
                drive: Signal::constant(0.0),
                shape: Default::default(),
                from: None,
            }),
        }
    }

    fn send(id: u64, name: &str) -> FxDef {
        FxDef { id, per_note: false, kind: FxKind::Send(name.to_string()) }
    }

    fn recv(id: u64, name: &str) -> FxDef {
        FxDef { id, per_note: false, kind: FxKind::Recv(name.to_string()) }
    }

    /// `a | Send "x"` and `Recv "x" | Delay`: the receiver hears the send
    /// one block late, and its own chain follows.
    #[test]
    fn a_recv_hears_a_send_one_block_late() {
        let mut t = BusTree::new(48_000.0);
        let block = 16;
        let mut out = Vec::new();
        for b in 0..4u64 {
            t.begin_block(block);
            if b == 0 {
                t.add(&[send(1, "x")], 0, &impulse(block), 0, &[]);
            }
            // the receiving voice is silent; its chain starts at the Recv
            t.add(&[recv(2, "x"), delay(3, 2.0)], 0, &StereoWaveform::new(block), 0, &[]);
            out.extend_from_slice(&t.finish_block(b * block as u64).l_buffer);
        }
        assert!((out[0] - 1.0).abs() < 1e-9, "the send passes through: {:?}", &out[..4]);
        assert!((out[16 + 2] - 1.0).abs() < 1e-9, "received a block late, through its delay: {:?}", &out[16..22]);
        assert!(out[2].abs() < 1e-12 && out[16].abs() < 1e-12);
    }

    /// `Feedback { from: "x" }` returns the named line to its own chain.
    #[test]
    fn a_feedback_from_a_line_returns_it_to_its_own_head() {
        let mut t = BusTree::new(48_000.0);
        let block = 16;
        let mut out = Vec::new();
        let fb = FxDef {
            id: 9,
            per_note: false,
            kind: FxKind::Feedback(super::super::FeedbackDef {
                gain: Signal::constant(0.5),
                time: Signal::constant(20.0),
                damp: Signal::constant(0.0),
                drive: Signal::constant(0.0),
                shape: Default::default(),
                from: Some("x".to_string()),
            }),
        };
        for b in 0..4u64 {
            t.begin_block(block);
            if b == 0 {
                t.add(&[send(1, "x")], 0, &impulse(block), 0, &[]);
            }
            t.add(&[delay(4, 3.0), fb.clone()], 0, &StereoWaveform::new(block), 0, &[]);
            out.extend_from_slice(&t.finish_block(b * block as u64).l_buffer);
        }
        // the impulse at 0 on the line, back 20 later into the delay of 3: at 23, gain 1/2
        assert!((out[23] - 0.5).abs() < 1e-9, "{:?}", &out[16..32]);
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
        t.add(&[room(9)], 0, &impulse(8), 0, &[]);
        let fed = t.nodes.get(&vec![9]).unwrap().input.l_buffer[0];
        assert_eq!(fed, 1.0);

        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[delay(9, 2.0)], 0, &impulse(8), 0, &[]);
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
        t.add(&[delay(1, 2.0), room(9)], 0, &impulse(8), 0, &[]);
        t.add(&[room(9)], 0, &impulse(8), 0, &[]);
        assert_eq!(t.nodes.len(), 2, "the delay node and ONE room node");
        assert!(t.nodes.contains_key(&vec![9]));
    }

    #[test]
    fn empty_chain_is_a_plain_sum() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[], 0, &impulse(8), 0, &[]);
        t.add(&[], 2, &impulse(4), 0, &[]);
        let out = t.finish_block(0);
        assert_eq!(out.l_buffer[0], 1.0);
        assert_eq!(out.l_buffer[2], 1.0);
        assert!(!t.is_ringing());
    }

    #[test]
    fn chain_of_two_delays_adds_their_times() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32), 0, &[]);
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
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32), 0, &[]);
        t.add(&[delay(2, 4.0)], 0, &impulse(32), 0, &[]);
        let out = t.finish_block(0);
        assert!((out.l_buffer[4] - 1.0).abs() < 1e-9, "b's echo");
        assert!((out.l_buffer[7] - 1.0).abs() < 1e-9, "a's echo");
        assert_eq!(t.nodes.len(), 2, "delay 2 is shared");
    }

    #[test]
    fn segments_offset_inside_the_block_land_in_time() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 5.0)], 10, &impulse(8), 0, &[]);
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
        t.add(&[delay(1, 6.0)], 0, &impulse(4), 0, &[]);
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
        t.add(&[delay(1, 2.0)], 0, &impulse(4), 0, &[]);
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

    /// `x | Delay | Feedback`: the delay's output returns to the delay's
    /// input after the loop time, so the second echo is the sum of the two
    /// paths, and a voice that enters at the `Feedback` alone gets a bare
    /// loop.
    #[test]
    fn a_feedback_at_the_end_of_a_chain_returns_to_its_head() {
        let mut t = BusTree::new(48_000.0);
        let block = 16;
        let mut out = Vec::new();
        for b in 0..8u64 {
            t.begin_block(block);
            if b == 0 {
                t.add(&[delay(1, 4.0), feedback(2, 0.5, 20.0)], 0, &impulse(block), 0, &[]);
            }
            out.extend_from_slice(&t.finish_block(b * block as u64).l_buffer);
        }
        assert!((out[4] - 1.0).abs() < 1e-9, "the echo: {:?}", &out[..8]);
        assert!((out[28] - 0.5).abs() < 1e-9, "returned at 20 + 4 through the delay again, gain 1/2: {:?}", &out[24..32]);
        assert!((out[52] - 0.25).abs() < 1e-9, "and again: {:?}", &out[48..56]);
        assert!(out[20].abs() < 1e-12, "the return enters the delay, not the master");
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
        t.add(&[d.clone()], 0, &w, 0, &[(0, 0), (2400, 0)]);
        t.add(&[d.clone()], 0, &StereoWaveform::new(n), 1, &[(0, 0)]);
        assert_eq!(t.nodes.len(), 2, "an instance per voice");
        let out = t.finish_block(0);
        let unit = 0.5f64.tanh();
        let at = |i: usize| out.l_buffer[i] / unit;
        assert!((at(2300) - 0.52).abs() < 0.06, "falling through the first note: {}", at(2300));
        assert!(at(3000) > 0.75, "the second note restarted the envelope: {}", at(3000));
        assert!(at(4700) < 0.6, "and it falls again: {}", at(4700));
    }
}
