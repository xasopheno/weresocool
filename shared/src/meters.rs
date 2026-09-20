//! The level meters: a peak per group and one for the master, written by
//! the render thread a block at a time and taken by a surface a frame at
//! a time. The render thread only ever raises a peak; the reader takes
//! the peaks and clears them, so nothing between two frames is missed and
//! the ballistics — how a meter falls — are the reader's.

use std::collections::HashMap;
use std::sync::Mutex;

pub const MASTER: &str = "master";

static METERS: Meters = Meters::new();

pub struct Meters {
    peaks: Mutex<Option<HashMap<String, f32>>>,
}

impl Meters {
    pub const fn new() -> Self {
        Self { peaks: Mutex::new(None) }
    }

    pub fn global() -> &'static Meters {
        &METERS
    }

    /// Raise `name`'s peak to at least `peak`.
    pub fn report(&self, name: &str, peak: f32) {
        if !(peak > 0.0) {
            return;
        }
        let Ok(mut guard) = self.peaks.lock() else { return };
        let map = guard.get_or_insert_with(HashMap::new);
        let slot = map.entry(name.to_string()).or_insert(0.0);
        if peak > *slot {
            *slot = peak;
        }
    }

    /// Raise several at once, under one lock.
    pub fn report_all<'a>(&self, names: impl IntoIterator<Item = &'a str>, peak: f32) {
        if !(peak > 0.0) {
            return;
        }
        let Ok(mut guard) = self.peaks.lock() else { return };
        let map = guard.get_or_insert_with(HashMap::new);
        for name in names {
            let slot = map.entry(name.to_string()).or_insert(0.0);
            if peak > *slot {
                *slot = peak;
            }
        }
    }

    /// Everything reported since the last take, and clear.
    pub fn take(&self) -> HashMap<String, f32> {
        match self.peaks.lock() {
            Ok(mut guard) => guard.take().unwrap_or_default(),
            Err(_) => HashMap::new(),
        }
    }
}

impl Default for Meters {
    fn default() -> Self {
        Self::new()
    }
}

/// The peak of a buffer.
pub fn peak_of(l: &[f64], r: &[f64]) -> f32 {
    l.iter().chain(r).fold(0.0f64, |m, v| m.max(v.abs())) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_returns_the_highest_reported_and_clears() {
        let m = Meters::new();
        m.report("a", 0.2);
        m.report("a", 0.5);
        m.report("a", 0.3);
        m.report_all(["b", "c"], 0.1);
        let got = m.take();
        assert_eq!(got["a"], 0.5);
        assert_eq!(got["b"], 0.1);
        assert!(m.take().is_empty());
    }
}
