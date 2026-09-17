use super::{Comb, Crush, Delay, Drive, Effect, FxDef, FxKind, Granular, Limit, ReverbFx, Ring, Svf};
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
    /// Consecutive samples of (near-)silent output while unfed.
    quiet_samples: usize,
}

#[derive(Debug)]
enum FxState {
    Delay(Delay),
    Reverb(ReverbFx),
    Filter(Svf),
    Drive(Drive),
    Ring(Ring),
    Comb(Comb),
    Crush(Crush),
    Grain(Box<Granular>),
    Limit(Limit),
}

impl FxState {
    fn new(kind: &FxKind, sample_rate: f64) -> Self {
        match kind {
            FxKind::Delay(d) => FxState::Delay(Delay::new(*d, sample_rate)),
            FxKind::Reverb(r) => FxState::Reverb(ReverbFx::new(*r, sample_rate)),
            FxKind::Filter(f) => FxState::Filter(Svf::new(*f, sample_rate)),
            FxKind::Drive(d) => FxState::Drive(Drive::new(*d, sample_rate)),
            FxKind::Ring(r) => FxState::Ring(Ring::new(*r, sample_rate)),
            FxKind::Comb(c) => FxState::Comb(Comb::new(*c, sample_rate)),
            FxKind::Crush(c) => FxState::Crush(Crush::new(*c, sample_rate)),
            FxKind::Grain(g) => FxState::Grain(Box::new(Granular::new(*g, sample_rate))),
            FxKind::Limit(x) => FxState::Limit(Limit::new(*x, sample_rate)),
        }
    }

    fn effect(&mut self) -> &mut dyn Effect {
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
        }
    }
}

/// The shared room's node id.
///
/// The room is an ordinary node with a reserved id at the HEAD of its feeder's
/// chain, so it runs, tails off and is garbage-collected like every other
/// effect, and its output returns through exactly the effects the dry went
/// through on its way to master. That last part is not a detail: with the room
/// keyed on its own, its return reached master having bypassed the piece's own
/// `Limit`, and a piece could clip past its own ceiling just by adding a send.
///
/// Keying it this way also means the room follows the rule the rest of the bus
/// already follows — same downstream chain, same instance — rather than being
/// an exception to it. Voices on one chain, which is the ordinary case, share
/// one tank however many of them there are.
///
/// It differs from a `Reverb` written on a chain in the one way that matters: a
/// chain effect is fed a voice's audio AFTER the distance law, so a far voice's
/// reverb is attenuated by 1/r just as much as its direct sound and the ratio
/// never moves. The room is fed a send that distance has been taken back out
/// of, which is the only way that ratio can become the cue.
pub const ROOM_ID: u64 = u64::MAX;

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
        }
    }

    /// Route `wave` (one op's worth of one voice, starting `offset` samples
    /// into the block) through `chain`. An empty chain goes straight to
    /// master. Every suffix of the chain gets a node, so the signal always
    /// has somewhere to flow.
    pub fn add(&mut self, chain: &[FxDef], offset: usize, wave: &StereoWaveform) {
        if chain.is_empty() {
            sum_into(&mut self.master, offset, wave);
            return;
        }
        let len = self.block_len;
        let sr = self.sample_rate;
        for i in (0..chain.len()).rev() {
            let key: Vec<u64> = chain[i..].iter().map(|f| f.id).collect();
            let node = self.nodes.entry(key).or_insert_with(|| Node {
                fx: FxState::new(&chain[i].kind, sr),
                input: StereoWaveform::new(len),
                fed_this_block: false,
                quiet_samples: 0,
            });
            if i == 0 {
                node.fx.effect().set_kind(&chain[0].kind);
                node.fed_this_block = true;
                sum_into(&mut node.input, offset, wave);
            }
        }
    }

    /// Feed the shared room. `wave` is a voice's placed audio and `send` the
    /// per-sample gain that undoes its distance law, so the room receives a
    /// signal whose level does not fall with distance.
    ///
    /// One node, however many voices: a send bus is the opposite of a
    /// per-writer instance. The per-voice part is a scalar on the way in, and
    /// costs nothing.
    pub fn add_send(
        &mut self,
        chain: &[FxDef],
        offset: usize,
        wave: &StereoWaveform,
        send: &[f64],
        room: &crate::effects::ReverbDef,
    ) {
        if send.is_empty() {
            return;
        }
        let len = self.block_len;
        let sr = self.sample_rate;
        let mut key: Vec<u64> = Vec::with_capacity(chain.len() + 1);
        key.push(ROOM_ID);
        key.extend(chain.iter().map(|f| f.id));
        let node = self.nodes.entry(key).or_insert_with(|| Node {
            fx: FxState::new(&FxKind::Reverb(*room), sr),
            input: StereoWaveform::new(len),
            fed_this_block: false,
            quiet_samples: 0,
        });
        // Fully wet: the dry already reached master by the ordinary path, and
        // adding it again here would only raise the level and undo the cue.
        let mut wet = *room;
        wet.mix = crate::effects::Signal::constant(1.0);
        node.fx.effect().set_kind(&FxKind::Reverb(wet));
        node.fed_this_block = true;
        let n = wave
            .l_buffer
            .len()
            .min(send.len())
            .min(len.saturating_sub(offset));
        for i in 0..n {
            let g = send[i];
            node.input.l_buffer[offset + i] += wave.l_buffer[i] * g;
            node.input.r_buffer[offset + i] += wave.r_buffer[i] * g;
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
            node.fx
                .effect()
                .process(&mut out.l_buffer, &mut out.r_buffer, start_sample);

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
            kind: FxKind::Delay(DelayDef {
                time: Signal::constant(time),
                feedback: Signal::constant(0.0),
                mix: Signal::constant(1.0),
                damp: Signal::constant(0.0),
                cross: Signal::constant(0.0),
            }),
        }
    }

    fn impulse(n: usize) -> StereoWaveform {
        let mut w = StereoWaveform::new(n);
        w.l_buffer[0] = 1.0;
        w.r_buffer[0] = 1.0;
        w
    }

    #[test]
    fn empty_chain_is_a_plain_sum() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(8);
        t.add(&[], 0, &impulse(8));
        t.add(&[], 2, &impulse(4));
        let out = t.finish_block(0);
        assert_eq!(out.l_buffer[0], 1.0);
        assert_eq!(out.l_buffer[2], 1.0);
        assert!(!t.is_ringing());
    }

    #[test]
    fn chain_of_two_delays_adds_their_times() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32));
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
        t.add(&[delay(1, 3.0), delay(2, 4.0)], 0, &impulse(32));
        t.add(&[delay(2, 4.0)], 0, &impulse(32));
        let out = t.finish_block(0);
        assert!((out.l_buffer[4] - 1.0).abs() < 1e-9, "b's echo");
        assert!((out.l_buffer[7] - 1.0).abs() < 1e-9, "a's echo");
        assert_eq!(t.nodes.len(), 2, "delay 2 is shared");
    }

    #[test]
    fn segments_offset_inside_the_block_land_in_time() {
        let mut t = BusTree::new(48_000.0);
        t.begin_block(32);
        t.add(&[delay(1, 5.0)], 10, &impulse(8));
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
        t.add(&[delay(1, 6.0)], 0, &impulse(4));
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
        t.add(&[delay(1, 2.0)], 0, &impulse(4));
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
}
