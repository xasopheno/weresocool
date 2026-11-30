//! A recording as a host draws it: its outline, and where it holds one
//! pitch. Worked out once for each file, away from the thread that asks.

use super::sample::{path_of, recording, Audio};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use weresocool_shared::{Recording, Steady};

/// How many slices the outline has at least, and how many a second of the
/// recording gets: fine enough to draw a short note of it.
const SLICES: usize = 16_384;
const SLICES_A_SECOND: f64 = 1_000.0;
/// Pitch is followed on a copy at about this rate: enough for a voice or a
/// string, and a tenth of the work.
const FOLLOWED_AT: f64 = 8_000.0;
/// A frame of the followed copy, and how far on the next one starts.
const FRAME: usize = 512;
const HOP: usize = 256;
const LOWEST_HZ: f64 = 55.0;
const HIGHEST_HZ: f64 = 1_000.0;
/// How sure the pitch has to be: YIN's threshold.
const SURE: f64 = 0.15;
/// A frame within this ratio of the stretch so far is the same note.
const SAME_NOTE: f64 = 1.03;
/// A stretch shorter than this is not worth marking.
const SHORTEST: f64 = 0.35;
/// A note goes on through this many frames whose pitch is not sure.
const UNSURE_FRAMES: usize = 4;

fn overviews() -> &'static Mutex<HashMap<String, Option<Arc<Recording>>>> {
    static ALL: OnceLock<Mutex<HashMap<String, Option<Arc<Recording>>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// The recording a piece names, for a host to draw. `None` until it has
/// been read and looked through, and for good when it cannot be read.
pub fn overview(file: &str) -> Option<Arc<Recording>> {
    let path = path_of(file);
    let mut all = overviews().lock().ok()?;
    if let Some(known) = all.get(&path) {
        return known.clone();
    }
    all.insert(path.clone(), None);
    drop(all);
    let look = move || {
        let rate = weresocool_shared::Settings::global().sample_rate;
        let Ok(audio) = recording(&path, rate) else { return };
        let seen = Arc::new(look_through(&audio, rate));
        if let Ok(mut all) = overviews().lock() {
            all.insert(path, Some(seen));
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(look);
    #[cfg(target_arch = "wasm32")]
    look();
    None
}

/// A host asks the synth for the recordings a piece names.
pub fn overviews_from_files() {
    weresocool_shared::set_recording_of(overview);
    weresocool_shared::set_sound_of(sound);
}

struct Read {
    audio: Arc<Audio>,
    rate: f64,
}

impl weresocool_shared::Sound for Read {
    fn at(&self, seconds: f64) -> f32 {
        let i = (seconds * self.rate).round();
        if i < 0.0 || i >= self.audio.l.len() as f64 {
            return 0.0;
        }
        let i = i as usize;
        (self.audio.l[i] + self.audio.r[i]) * 0.5
    }
}

/// The recording itself, as the synth already holds it for playing.
fn sound(file: &str) -> Option<Arc<dyn weresocool_shared::Sound>> {
    let rate = weresocool_shared::Settings::global().sample_rate;
    let audio = recording(&path_of(file), rate).ok()?;
    Some(Arc::new(Read { audio, rate }))
}

pub fn look_through(audio: &Audio, rate: f64) -> Recording {
    let frames = audio.l.len();
    let seconds = frames as f64 / rate;
    let slices = SLICES.max((seconds * SLICES_A_SECOND) as usize).min(frames.max(1));
    let outline = (0..slices)
        .map(|slice| {
            let (a, b) = (slice * frames / slices, ((slice + 1) * frames / slices).max(slice * frames / slices + 1).min(frames));
            (a..b).fold((0.0f32, 0.0f32), |(low, high), i| {
                let x = (audio.l[i] + audio.r[i]) * 0.5;
                (low.min(x), high.max(x))
            })
        })
        .collect();
    Recording { seconds, outline, steady: steady_stretches(audio, rate) }
}

/// The pitch of one frame, by YIN: the first lag at which the frame is
/// nearly itself again. `None` when no lag is sure enough.
fn pitch_of(frame: &[f32], rate: f64) -> Option<f64> {
    let (shortest, longest) = ((rate / HIGHEST_HZ) as usize, (rate / LOWEST_HZ) as usize);
    let window = frame.len().checked_sub(longest)?;
    let mut unlike = vec![0.0f64; longest + 1];
    for lag in 1..=longest {
        unlike[lag] = (0..window).map(|i| (frame[i] - frame[i + lag]) as f64).map(|d| d * d).sum();
    }
    let mut so_far = 0.0;
    let mut scaled = vec![1.0f64; longest + 1];
    for lag in 1..=longest {
        so_far += unlike[lag];
        scaled[lag] = if so_far > 0.0 { unlike[lag] * lag as f64 / so_far } else { 1.0 };
    }
    let mut lag = (shortest.max(2)..longest).find(|lag| scaled[*lag] < SURE)?;
    while lag + 1 < longest && scaled[lag + 1] < scaled[lag] {
        lag += 1;
    }
    let (before, here, after) = (scaled[lag - 1], scaled[lag], scaled[lag + 1]);
    let bend = before - 2.0 * here + after;
    let exact = if bend.abs() > 1e-12 { lag as f64 + 0.5 * (before - after) / bend } else { lag as f64 };
    Some(rate / exact)
}

/// A stretch being followed: its first and last frames, and the sum of the
/// pitches of the frames in it.
struct Run {
    first: usize,
    last: usize,
    count: usize,
    sum: f64,
}

impl Run {
    fn is_the_note(&self, hz: f64) -> bool {
        let mean = self.sum / self.count as f64;
        hz / mean < SAME_NOTE && mean / hz < SAME_NOTE
    }
}

fn steady_stretches(audio: &Audio, rate: f64) -> Vec<Steady> {
    let every = (rate / FOLLOWED_AT).round().max(1.0) as usize;
    let followed_at = rate / every as f64;
    let followed: Vec<f32> = audio
        .l
        .chunks(every)
        .zip(audio.r.chunks(every))
        .map(|(l, r)| (l.iter().sum::<f32>() + r.iter().sum::<f32>()) / (2 * l.len()) as f32)
        .collect();
    let loudest = followed.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let quiet = (loudest * 0.02) as f64;
    let mut found: Vec<Steady> = Vec::new();
    let mut run: Option<Run> = None;
    let seconds_at = |frame: usize| (frame * HOP) as f64 / followed_at;
    let mut close = |run: &mut Option<Run>| {
        if let Some(Run { first, last, count, sum }) = run.take() {
            let (from, to) = (seconds_at(first), seconds_at(last) + FRAME as f64 / followed_at);
            if to - from >= SHORTEST {
                found.push(Steady { from, to, hz: sum / count as f64 });
            }
        }
    };
    let mut at = 0;
    let mut index = 0;
    while at + FRAME <= followed.len() {
        let frame = &followed[at..at + FRAME];
        let level = (frame.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / FRAME as f64).sqrt();
        let pitch = if level > quiet { pitch_of(frame, followed_at) } else { None };
        match (pitch, &mut run) {
            (Some(hz), Some(run)) if run.is_the_note(hz) => {
                run.last = index;
                run.count += 1;
                run.sum += hz;
            }
            (Some(hz), _) => {
                close(&mut run);
                run = Some(Run { first: index, last: index, count: 1, sum: hz });
            }
            (None, Some(held)) if index - held.last <= UNSURE_FRAMES => {}
            (None, _) => close(&mut run),
        }
        at += HOP;
        index += 1;
    }
    close(&mut run);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(into: &mut Vec<f32>, rate: f64, seconds: f64, hz_at: impl Fn(f64) -> f64, level: f32) {
        let mut phase = 0.0f64;
        for i in 0..(seconds * rate) as usize {
            phase += hz_at(i as f64 / (seconds * rate)) / rate;
            into.push((phase * std::f64::consts::TAU).sin() as f32 * level);
        }
    }

    /// Silence, a held note, a slide, another held note: the two held notes
    /// are found, where they are and at their pitches, and nothing else is.
    #[test]
    fn the_held_notes_of_a_recording_are_found() {
        let rate = 48_000.0;
        let mut sound = Vec::new();
        tone(&mut sound, rate, 1.0, |_| 220.0, 0.0);
        tone(&mut sound, rate, 1.5, |_| 220.0, 0.5);
        tone(&mut sound, rate, 1.0, |along| 220.0 * (1.0 + along), 0.5);
        tone(&mut sound, rate, 1.0, |_| 440.0, 0.5);
        tone(&mut sound, rate, 0.5, |_| 440.0, 0.0);
        let seen = look_through(&Audio { l: sound.clone(), r: sound }, rate);
        assert!((seen.seconds - 5.0).abs() < 1e-9);
        let held: Vec<&Steady> = seen.steady.iter().filter(|s| s.to - s.from > 0.8).collect();
        assert_eq!(held.len(), 2, "{:?}", seen.steady);
        assert!((held[0].hz - 220.0).abs() < 2.0 && (held[0].from - 1.0).abs() < 0.1 && (held[0].to - 2.5).abs() < 0.15, "{:?}", held[0]);
        assert!((held[1].hz - 440.0).abs() < 4.0 && (held[1].from - 3.5).abs() < 0.15 && (held[1].to - 4.5).abs() < 0.1, "{:?}", held[1]);
        assert!(seen.steady.iter().all(|s| s.from >= 0.9 && s.to <= 4.6), "nothing is found in silence: {:?}", seen.steady);
        let (low, high) = seen.reach(1.2, 1.4);
        assert!(low < -0.45 && high > 0.45, "the outline of the note is as tall as the note");
        assert_eq!(seen.reach(0.2, 0.4), (0.0, 0.0), "and flat where there is none");
    }
}
