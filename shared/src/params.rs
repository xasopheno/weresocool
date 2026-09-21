//! The knob table: one `f64` per control slot, shared by every thread in the
//! process and read on the control grid by whatever a knob is wired to.
//!
//! A control surface (a slider, an OSC message, a MIDI CC) writes here;
//! the voice reads here. Neither side takes a lock: the render thread
//! already holds the manager mutex for a whole block, so a lock in this
//! path would stall every slider move for a block. The table is a plain
//! array of atomics, the same shape as `Settings::global()`, and there is
//! one per process because there is one render per process — the CLI,
//! kintaro and the plugin all agree on that.
//!
//! A slot is a bare `u32` allocated by the parser in source order; the
//! `Surface` says what each one means. Offline renders seed every slot from
//! its written `init` before rendering, so a print is what the source says
//! regardless of what a live session left here.

use std::sync::atomic::{AtomicU64, Ordering};

/// Slots per process. 256 knobs is a large modular; the parser refuses a
/// 257th.
pub const MAX_CONTROLS: usize = 256;

/// Unit tests write slots at or above this so tests running in parallel
/// in one process never read each other's values.
pub const TEST_SLOT_BASE: u32 = 200;

/// The mic's slots, past every knob: the tracker writes what it hears
/// here and `Mic.f`, `Mic.g`, `Mic.on` read it. The pitch as a ratio of
/// the piece's `f`, the level, and the gate.
pub const MIC_F: u32 = MAX_CONTROLS as u32;
pub const MIC_G: u32 = MIC_F + 1;
pub const MIC_ON: u32 = MIC_F + 2;
const MIC_SLOTS: usize = 3;

/// How far above the room the mic's gate sits, and how loud what it
/// hears reads. Both live outside the knob table because they are the
/// device, not the piece: a surface turns them, a print never sees them.
static MIC_SENSITIVITY: AtomicU64 = AtomicU64::new(0);
static MIC_LEVEL: AtomicU64 = AtomicU64::new(0);

/// The gate's margin over the room. 1 is the written default.
pub fn mic_sensitivity() -> f64 {
    match MIC_SENSITIVITY.load(Ordering::Relaxed) {
        0 => 1.0,
        b => f64::from_bits(b),
    }
}

pub fn set_mic_sensitivity(v: f64) {
    MIC_SENSITIVITY.store(v.clamp(0.05, 20.0).to_bits(), Ordering::Relaxed);
}

/// What the tracker's level is multiplied by before it reaches `Mic.g`.
pub fn mic_level() -> f64 {
    match MIC_LEVEL.load(Ordering::Relaxed) {
        0 => 1.0,
        b => f64::from_bits(b),
    }
}

pub fn set_mic_level(v: f64) {
    MIC_LEVEL.store(v.clamp(0.05, 20.0).to_bits(), Ordering::Relaxed);
}

/// How a mic slot is written in a piece.
pub fn mic_slot_name(slot: u32) -> Option<&'static str> {
    match slot {
        MIC_F => Some("Mic.f"),
        MIC_G => Some("Mic.g"),
        MIC_ON => Some("Mic.on"),
        _ => None,
    }
}

static PARAMS: ParamTable = ParamTable::new();

pub struct ParamTable {
    slots: [AtomicU64; MAX_CONTROLS + MIC_SLOTS],
}

impl ParamTable {
    pub const fn new() -> Self {
        Self { slots: [const { AtomicU64::new(0) }; MAX_CONTROLS + MIC_SLOTS] }
    }

    /// The process's table.
    pub fn global() -> &'static ParamTable {
        &PARAMS
    }

    /// The slot's value; 0 for a slot that does not exist.
    #[inline(always)]
    pub fn get(&self, slot: u32) -> f64 {
        match self.slots.get(slot as usize) {
            Some(s) => f64::from_bits(s.load(Ordering::Relaxed)),
            None => 0.0,
        }
    }

    /// Write a slot. Out of range is ignored.
    #[inline]
    pub fn set(&self, slot: u32, value: f64) {
        if let Some(s) = self.slots.get(slot as usize) {
            s.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    /// The first `n` slots, read once.
    pub fn snapshot(&self, n: usize) -> Vec<f64> {
        (0..n.min(MAX_CONTROLS)).map(|i| self.get(i as u32)).collect()
    }
}

impl Default for ParamTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_round_trips_and_a_missing_one_reads_zero() {
        let t = ParamTable::new();
        t.set(TEST_SLOT_BASE, 2.5);
        t.set(TEST_SLOT_BASE + 1, -0.75);
        assert_eq!(t.get(TEST_SLOT_BASE), 2.5);
        assert_eq!(t.get(TEST_SLOT_BASE + 1), -0.75);
        assert_eq!(t.get(MAX_CONTROLS as u32 + 5), 0.0);
        t.set(MAX_CONTROLS as u32 + 5, 1.0);
        assert_eq!(t.snapshot(2), vec![0.0, 0.0]);
    }
}
