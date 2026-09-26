//! Where a drum's moving macros landed, hit by hit: the audio side reports
//! each value as a hit resolves it, a host reads the last couple of seconds
//! of them to draw on the knob. The audio side never waits: if the UI holds
//! the lock that instant, the report is dropped.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Reports kept at most: a few seconds of a busy kit.
const KEEP: usize = 1024;

pub struct HitTrail {
    hits: Mutex<VecDeque<(u32, f64, Instant)>>,
}

static TRAIL: OnceLock<HitTrail> = OnceLock::new();

impl HitTrail {
    pub fn global() -> &'static HitTrail {
        TRAIL.get_or_init(|| HitTrail { hits: Mutex::new(VecDeque::with_capacity(KEEP)) })
    }

    /// A hit resolved the knob in `slot` to `value`. Never blocks.
    pub fn report(&self, slot: u32, value: f64) {
        if let Ok(mut h) = self.hits.try_lock() {
            if h.len() == KEEP {
                h.pop_front();
            }
            h.push_back((slot, value, Instant::now()));
        }
    }

    /// The knob in `slot`'s hits within `within`, newest last, as
    /// `(value, seconds ago)`.
    pub fn recent(&self, slot: u32, within: Duration) -> Vec<(f64, f32)> {
        let now = Instant::now();
        let Ok(h) = self.hits.lock() else { return Vec::new() };
        h.iter()
            .filter(|(s, _, at)| *s == slot && now.duration_since(*at) <= within)
            .map(|(_, v, at)| (*v, now.duration_since(*at).as_secs_f32()))
            .collect()
    }
}
