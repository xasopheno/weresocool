//! How far behind the world the note being rendered on this thread hears
//! — set by the voice for the length of its render and zero everywhere
//! else, so a bus stage, and anything not inside a note, reads now. What
//! reads a slot goes through here so a `Lag` reaches every leaf: a knob
//! wave, the mic, a `Fn`'s `@slot`.

use crate::history::{History, CONTROL_GRID};
use crate::params::ParamTable;
use std::cell::Cell;

thread_local! {
    static LAG: Cell<u64> = const { Cell::new(0) };
}

/// The lag of the note being rendered on this thread, in samples.
#[inline(always)]
pub fn lag_now() -> u64 {
    LAG.with(|l| l.get())
}

/// A slot as the note hears it: now, or `lag` samples before the piece
/// sample `piece_at`, through the history the engine keeps.
#[inline(always)]
pub fn read_slot(slot: u32, piece_at: u64, lag: u64) -> f64 {
    if lag == 0 {
        ParamTable::global().get(slot)
    } else {
        History::global().read(slot, piece_at, lag)
    }
}

/// A slot as the note hears it, for a reader that knows no piece time: the
/// newest step is now.
#[inline(always)]
pub fn read_slot_recent(slot: u32) -> f64 {
    let lag = lag_now();
    if lag == 0 {
        ParamTable::global().get(slot)
    } else {
        let h = History::global();
        h.read(slot, h.last_grid() * CONTROL_GRID, lag)
    }
}

/// Sets this thread's lag for a render and puts the old one back after.
pub struct LagGuard(u64);

impl LagGuard {
    pub fn set(lag: u64) -> Self {
        LagGuard(LAG.with(|l| l.replace(lag)))
    }
}

impl Drop for LagGuard {
    fn drop(&mut self) {
        LAG.with(|l| l.set(self.0));
    }
}
