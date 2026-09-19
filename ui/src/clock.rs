//! A play-time clock the UI owns, converged onto the audio playhead.
//!
//! The audio playhead advances a block at a time — 21 ms at 1024 samples,
//! a quarter second at the default block — so a playhead line drawn from
//! it stutters. This clock advances by frame time and is pulled toward the
//! audio position: snapped hard for the first ninety frames (the window
//! comes up long after the audio started) and after any jump bigger than
//! a fifth of a second (a seek), eased by 8% a frame otherwise. Lifted
//! from kintaro's `sim_time`, which learned these numbers the hard way.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayClock {
    pub secs: f64,
    synced_frames: u32,
}

const LOCK_ON_FRAMES: u32 = 90;
const SNAP_SECS: f64 = 0.20;
const EASE: f64 = 0.08;

impl PlayClock {
    /// `dt` is the frame time; `audio_secs` the playhead the host read
    /// this frame, if it could.
    pub fn tick(&mut self, dt: f64, audio_secs: Option<f64>, playing: bool) {
        if playing {
            self.secs += dt;
        }
        let Some(a) = audio_secs else { return };
        if a <= 0.0 && self.synced_frames == 0 {
            return;
        }
        self.synced_frames = self.synced_frames.saturating_add(1);
        let drift = a - self.secs;
        if self.synced_frames <= LOCK_ON_FRAMES || drift.abs() > SNAP_SECS {
            self.secs = a;
        } else {
            self.secs += drift * EASE;
        }
    }

    /// The host committed a seek: jump, and lock on again.
    pub fn seek_to(&mut self, secs: f64) {
        self.secs = secs;
        self.synced_frames = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_while_locking_on_and_after_a_jump_and_eases_otherwise() {
        let mut c = PlayClock::default();
        for _ in 0..LOCK_ON_FRAMES {
            c.tick(1.0 / 60.0, Some(5.0), true);
        }
        assert_eq!(c.secs, 5.0, "hard lock while settling");
        c.tick(1.0 / 60.0, Some(5.03), true);
        assert!((c.secs - 5.03).abs() < 0.02 && c.secs != 5.03, "eased: {}", c.secs);
        c.tick(1.0 / 60.0, Some(20.0), true);
        assert_eq!(c.secs, 20.0, "a seek snaps");
        let before = c.secs;
        c.tick(1.0 / 60.0, None, false);
        assert_eq!(c.secs, before, "paused, no audio: still");
        c.seek_to(1.0);
        assert_eq!(c.secs, 1.0);
    }
}
