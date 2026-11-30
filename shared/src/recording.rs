//! What a host draws of a recording a piece names: its outline, and the
//! stretches where it holds one pitch, which are the ones worth cutting
//! grains from. The synth, which reads audio files, gives this to a host;
//! nothing here opens a file.

use std::sync::{Arc, RwLock};

/// A stretch of a recording that holds one pitch, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Steady {
    pub from: f64,
    pub to: f64,
    pub hz: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    pub seconds: f64,
    /// The lowest and highest sample in each of a fixed number of equal
    /// slices of the whole recording.
    pub outline: Vec<(f32, f32)>,
    pub steady: Vec<Steady>,
}

impl Recording {
    /// The lowest and highest sample between two times.
    pub fn reach(&self, from: f64, to: f64) -> (f32, f32) {
        if self.outline.is_empty() || !(self.seconds > 0.0) {
            return (0.0, 0.0);
        }
        let slices = self.outline.len();
        let slice_of = |t: f64| ((t / self.seconds * slices as f64).floor().max(0.0) as usize).min(slices - 1);
        let (a, b) = (slice_of(from), slice_of(to.max(from)));
        self.outline[a..=b].iter().fold((0.0f32, 0.0f32), |(low, high), (l, h)| (low.min(*l), high.max(*h)))
    }

    /// The steady stretch at a time, if it is in one.
    pub fn steady_at(&self, t: f64) -> Option<&Steady> {
        self.steady.iter().find(|s| t >= s.from && t <= s.to)
    }
}

/// A recording by the path written in the piece. `None` while it is still
/// being read, and when it cannot be.
pub type RecordingOf = fn(&str) -> Option<Arc<Recording>>;

static RECORDING_OF: RwLock<Option<RecordingOf>> = RwLock::new(None);

pub fn set_recording_of(read: RecordingOf) {
    if let Ok(mut slot) = RECORDING_OF.write() {
        *slot = Some(read);
    }
}

pub fn recording_of(file: &str) -> Option<Arc<Recording>> {
    let read = RECORDING_OF.read().ok().and_then(|slot| *slot)?;
    read(file)
}

/// A recording as it sounds: what a host reads to draw the wave itself.
pub trait Sound: Send + Sync {
    /// The sample at a time in seconds, both sides mixed; 0 outside it.
    fn at(&self, seconds: f64) -> f32;
}

/// The sound of a recording by the path written in the piece.
pub type SoundOf = fn(&str) -> Option<Arc<dyn Sound>>;

static SOUND_OF: RwLock<Option<SoundOf>> = RwLock::new(None);

pub fn set_sound_of(read: SoundOf) {
    if let Ok(mut slot) = SOUND_OF.write() {
        *slot = Some(read);
    }
}

pub fn sound_of(file: &str) -> Option<Arc<dyn Sound>> {
    let read = SOUND_OF.read().ok().and_then(|slot| *slot)?;
    read(file)
}
