//! What the table held, a little while back: the knobs and the mic as
//! they were `lag` samples ago, so a point written `Lag t` can hear the
//! world `t` behind.
//!
//! One writer, the engine, records every tracked slot once per control
//! step before a block is rendered; readers on any thread index back from
//! the newest step. Only slots a piece reads behind are tracked (rings are
//! allocated when the piece is prepared), and a step is one control grid,
//! so a ring of `HISTORY_STEPS` holds `HISTORY_STEPS × CONTROL_GRID`
//! samples: about five and a half seconds at 48 kHz.

use crate::params::{ParamTable, MAX_CONTROLS};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

/// The control grid, in samples: how often a slow wave is read.
pub const CONTROL_GRID: u64 = 32;
/// Control steps a ring holds.
pub const HISTORY_STEPS: usize = 8192;
const SLOTS: usize = MAX_CONTROLS + 3;

static HISTORY: History = History::new();

pub struct History {
    rings: [OnceLock<Box<[AtomicU64]>>; SLOTS],
    tracked: [AtomicBool; SLOTS],
    /// Steps recorded so far; the newest is at `head % HISTORY_STEPS`.
    head: AtomicU64,
    /// The piece grid of the newest step.
    last_grid: AtomicU64,
}

impl History {
    const fn new() -> Self {
        Self {
            rings: [const { OnceLock::new() }; SLOTS],
            tracked: [const { AtomicBool::new(false) }; SLOTS],
            head: AtomicU64::new(0),
            last_grid: AtomicU64::new(0),
        }
    }

    pub fn global() -> &'static History {
        &HISTORY
    }

    /// The piece grid of the newest recorded step.
    pub fn last_grid(&self) -> u64 {
        self.last_grid.load(Ordering::Relaxed)
    }

    /// Forget everything: what an offline render does first, so a print
    /// never hears what an earlier render in this process left behind.
    pub fn reset(&self) {
        self.head.store(0, Ordering::Release);
        self.last_grid.store(0, Ordering::Relaxed);
    }

    /// The longest `Lag` a piece may ask for, in samples.
    pub fn reach() -> u64 {
        HISTORY_STEPS as u64 * CONTROL_GRID
    }

    /// Keep this slot's past. Allocates on the first call; not for the
    /// audio thread.
    pub fn track(&self, slot: u32) {
        let Some(ring) = self.rings.get(slot as usize) else { return };
        ring.get_or_init(|| (0..HISTORY_STEPS).map(|_| AtomicU64::new(0.0f64.to_bits())).collect());
        self.tracked[slot as usize].store(true, Ordering::Release);
    }

    /// Before a block at `piece_at` of `n` samples is rendered: every
    /// tracked slot's value, once per control step of the block.
    pub fn record(&self, piece_at: u64, n: usize) {
        let steps = (n as u64).div_ceil(CONTROL_GRID);
        if steps == 0 {
            return;
        }
        let table = ParamTable::global();
        let head = self.head.load(Ordering::Relaxed);
        for slot in 0..SLOTS {
            if !self.tracked[slot].load(Ordering::Acquire) {
                continue;
            }
            let Some(ring) = self.rings[slot].get() else { continue };
            let v = table.get(slot as u32).to_bits();
            for s in 1..=steps {
                ring[((head + s) % HISTORY_STEPS as u64) as usize].store(v, Ordering::Relaxed);
            }
        }
        self.last_grid.store((piece_at + n as u64 - 1) / CONTROL_GRID, Ordering::Relaxed);
        self.head.store(head + steps, Ordering::Release);
    }

    /// The slot as it was `lag` samples before the piece sample `piece_at`
    /// of the block being rendered. What the table holds now if the slot is
    /// not tracked or nothing was recorded yet; the oldest step kept if
    /// nothing that old was — the world before the piece began is the world
    /// as it began, never the present.
    #[inline]
    pub fn read(&self, slot: u32, piece_at: u64, lag: u64) -> f64 {
        let table = ParamTable::global();
        let Some(ring) = self.rings.get(slot as usize).and_then(|r| r.get()) else {
            return table.get(slot);
        };
        let head = self.head.load(Ordering::Acquire);
        if head == 0 {
            return table.get(slot);
        }
        let last = self.last_grid.load(Ordering::Relaxed);
        let back = (last.saturating_sub(piece_at / CONTROL_GRID) + lag / CONTROL_GRID).min(head - 1).min(HISTORY_STEPS as u64 - 1);
        f64::from_bits(ring[((head - back) % HISTORY_STEPS as u64) as usize].load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::TEST_SLOT_BASE;

    #[test]
    fn a_tracked_slot_reads_back_what_it_held() {
        let h = History::global();
        let t = ParamTable::global();
        let slot = TEST_SLOT_BASE + 40;
        h.track(slot);
        // Ten blocks of 64 samples, the slot counting up one per block.
        let start = h.head.load(Ordering::Relaxed);
        for b in 0..10u64 {
            t.set(slot, b as f64);
            h.record(b * 64, 64);
        }
        assert_eq!(h.head.load(Ordering::Relaxed), start + 20);
        // Now is 9; 64 samples back is 8; 3 blocks back is 6.
        let now = 9 * 64 + 10;
        assert_eq!(h.read(slot, now, 0), 9.0);
        assert_eq!(h.read(slot, now, 64), 8.0);
        assert_eq!(h.read(slot, now, 3 * 64), 6.0);
        // Older than anything recorded: the oldest step kept.
        assert_eq!(h.read(slot, now, 10_000 * 64), 0.0);
        // An untracked slot is always now.
        t.set(slot + 1, 5.0);
        assert_eq!(h.read(slot + 1, now, 64), 5.0);
    }
}
