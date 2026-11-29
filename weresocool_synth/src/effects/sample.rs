//! A recording as a note's sound: `Sample("take.wav")`.
//!
//! The stage plays one copy of the recording per note routed into it, in
//! place of the note's own sound. A note's length is how long the copy
//! lasts and its frequency is how far it is shifted, each without the
//! other: the recording is stretched and shifted once, ahead of time, for
//! the length and pitch a note asks for, and kept for the next note that
//! asks the same. A note at the recording's own length and pitch plays the
//! file's samples untouched.
//!
//! A `.wav` at the engine's rate is read directly. Anything else (another
//! rate, `.aiff`, `.flac`, `.mp3`) is read by `ffmpeg`, which must then be
//! installed.

use super::{Effect, FxKind, NoteEvent};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// The stage as the bus sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SampleDef {
    /// The file, as a path that can be opened.
    pub file: String,
    /// The part played, in seconds; `to` of `None` is the end.
    pub from: f64,
    pub to: Option<f64>,
    /// The share of that part this note plays, 0 to 1: a note cut out of a
    /// longer one plays its own share.
    pub part: (f64, f64),
    /// Stretch with Rubber Band's finer engine when it is installed.
    #[serde(default)]
    pub fine: bool,
    /// Keep the formants where they were when the pitch is shifted.
    #[serde(default)]
    pub formant: bool,
    /// A sound struck by the note: played at its own speed, tuned as tape
    /// is, and left to ring whatever the note's length.
    #[serde(default)]
    pub hit: bool,
    /// The recording as a sound: played from where the part starts for as
    /// long as the note lasts, at the speed the note's pitch asks for.
    #[serde(default)]
    pub tape: bool,
    /// Seconds of the note already played by pieces cut from it before
    /// this one: a `tape` piece reads on from there.
    #[serde(default)]
    pub gone: f64,
    /// The frequency a note has when the recording plays at its own pitch:
    /// the piece's `f`.
    pub root_hz: f64,
}

/// A recording, or a stretched copy of one, at the engine's rate.
pub struct Audio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl std::fmt::Debug for Audio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Audio({} samples)", self.l.len())
    }
}

/// A cut edge is faded over this many samples so it does not click.
const EDGE: usize = 96;

/// A recording as read, with when its file was written: a file written
/// again (a part frozen again, a take exported again) is read again.
struct Read {
    written: u64,
    audio: Arc<Audio>,
}

fn recordings() -> &'static Mutex<HashMap<(String, u64), Read>> {
    static ALL: OnceLock<Mutex<HashMap<(String, u64), Read>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// When a file was last written and how long it is, as one number.
fn written(path: &std::path::Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else { return 0 };
    let when = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
    when ^ meta.len().rotate_left(40)
}

type CopyKey = (String, u64, u64, u64, usize, u64, u64, (bool, bool, bool), u64);

/// Stretched copies are kept up to this many samples in all (two channels
/// of `f32`: about half a gigabyte); past it the ones longest unused go. A
/// copy still sounding is held by its note and is not lost.
const COPIES_KEPT: usize = 64_000_000;

#[derive(Default)]
struct Copies {
    made: HashMap<CopyKey, (u64, Arc<Audio>)>,
    samples: usize,
    uses: u64,
}

impl Copies {
    fn get(&mut self, key: &CopyKey) -> Option<Arc<Audio>> {
        self.uses += 1;
        let uses = self.uses;
        self.made.get_mut(key).map(|(used, audio)| {
            *used = uses;
            audio.clone()
        })
    }

    fn keep(&mut self, key: CopyKey, audio: Arc<Audio>, limit: usize) {
        self.uses += 1;
        self.samples += audio.l.len() * 2;
        self.made.insert(key, (self.uses, audio));
        while self.samples > limit && self.made.len() > 1 {
            let Some(oldest) = self.made.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| k.clone()) else { break };
            if let Some((_, gone)) = self.made.remove(&oldest) {
                self.samples -= gone.l.len() * 2;
            }
        }
    }
}

fn copies() -> &'static Mutex<Copies> {
    static ALL: OnceLock<Mutex<Copies>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

fn read_wav(path: &std::path::Path, rate: f64) -> Option<Audio> {
    let mut reader = hound::WavReader::open(path).ok()?;
    let spec = reader.spec();
    if spec.sample_rate as f64 != rate || spec.channels == 0 {
        return None;
    }
    let flat: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().ok()?,
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample.max(1) - 1)) as f32;
            reader.samples::<i32>().map(|s| s.map(|v| v as f32 / full)).collect::<Result<_, _>>().ok()?
        }
    };
    let channels = spec.channels as usize;
    let l = flat.iter().step_by(channels).copied().collect();
    let r = if channels > 1 { flat.iter().skip(1).step_by(channels).copied().collect() } else { flat.iter().step_by(channels).copied().collect() };
    Some(Audio { l, r })
}

fn read_with_ffmpeg(path: &std::path::Path, rate: f64) -> Result<Audio, String> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "2", "-ar", &format!("{}", rate as u32), "-f", "f32le", "-"])
        .output()
        .map_err(|e| format!("it is not a .wav at {} Hz, and ffmpeg, which reads anything else, could not be run ({e})", rate as u32))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!("ffmpeg cannot read it: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let mut l = Vec::with_capacity(out.stdout.len() / 8);
    let mut r = Vec::with_capacity(out.stdout.len() / 8);
    for frame in out.stdout.chunks_exact(8) {
        l.push(f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]));
        r.push(f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]));
    }
    Ok(Audio { l, r })
}

/// The whole recording at `rate`, read once.
pub fn recording(file: &str, rate: f64) -> Result<Arc<Audio>, String> {
    let key = (file.to_string(), rate.to_bits());
    let path = std::path::Path::new(file);
    if !path.is_file() {
        return Err(format!("no file `{file}`"));
    }
    let written = written(path);
    if let Some(have) = recordings().lock().unwrap().get(&key).filter(|have| have.written == written) {
        return Ok(have.audio.clone());
    }
    let audio = match read_wav(path, rate) {
        Some(audio) => audio,
        None => read_with_ffmpeg(path, rate)?,
    };
    if audio.l.is_empty() {
        return Err("it has no sound in it".into());
    }
    let audio = Arc::new(audio);
    recordings().lock().unwrap().insert(key, Read { written, audio: audio.clone() });
    Ok(audio)
}

/// Where a file named in a piece is: beside the piece.
pub fn path_of(file: &str) -> String {
    let path = std::path::Path::new(file);
    if path.is_relative() {
        if let Some(dir) = super::plugin::state_dir() {
            return dir.join(path).to_string_lossy().into_owned();
        }
    }
    file.to_string()
}

/// How long the recording a piece names is, in seconds.
pub fn seconds(file: &str) -> Result<f64, String> {
    let rate = weresocool_shared::Settings::global().sample_rate;
    Ok(recording(&path_of(file), rate)?.l.len() as f64 / rate)
}

/// The language asks the synth how long a recording is, and a host asks
/// it what one looks like.
pub fn lengths_from_files() {
    weresocool_ast::effects::set_sample_seconds(seconds);
    super::overview::overviews_from_files();
}

fn fade_edges(audio: &mut Audio) {
    let n = audio.l.len();
    let edge = EDGE.min(n / 2);
    for i in 0..edge {
        let g = i as f32 / edge as f32;
        audio.l[i] *= g;
        audio.r[i] *= g;
        audio.l[n - 1 - i] *= g;
        audio.r[n - 1 - i] *= g;
    }
}

/// A note this close to the recording's own length, in seconds, plays it
/// as it is: a note's length is a ratio of the piece's `l`, and lands that
/// near, not on, the length of a file.
const AS_LONG_AS_THE_FILE: f64 = 0.0015;

/// How a copy is made: which engine, and what it keeps.
#[derive(Clone, Copy, Default)]
struct How {
    fine: bool,
    formant: bool,
}

/// `part` made `frames` long and shifted by `pitch`, each without the other.
fn stretch(part: &Audio, frames: usize, pitch: f64, rate: f64, how: How) -> Audio {
    let have = part.l.len();
    if (pitch - 1.0).abs() < 1e-9 && (frames as f64 - have as f64).abs() <= AS_LONG_AS_THE_FILE * rate {
        let mut same = Audio { l: part.l.clone(), r: part.r.clone() };
        same.l.resize(frames, 0.0);
        same.r.resize(frames, 0.0);
        return same;
    }
    if how.fine {
        match rubber_band(part, frames, pitch, rate, how.formant) {
            Ok(copy) => return copy,
            Err(why) => {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| eprintln!("Sample: `fine: 1` wants Rubber Band, and {why}; using the built-in stretch"));
            }
        }
    }
    by_the_engine(part, frames, pitch, rate, how).unwrap_or_else(|| plain_stretch(part, frames, pitch))
}

/// Signalsmith Stretch, where it is built: everywhere but the browser.
#[cfg(not(target_arch = "wasm32"))]
fn by_the_engine(part: &Audio, frames: usize, pitch: f64, rate: f64, how: How) -> Option<Audio> {
    let have = part.l.len();
    let mut input = Vec::with_capacity(have * 2);
    for i in 0..have {
        input.push(part.l[i]);
        input.push(part.r[i]);
    }
    let mut output = vec![0.0f32; frames * 2];
    let mut engine = signalsmith_stretch::Stretch::preset_default(2, rate as u32);
    engine.set_transpose_factor(pitch as f32, None);
    if how.formant {
        engine.set_formant_factor(1.0, true);
    }
    engine.exact(&input, &mut output).then(|| Audio { l: output.iter().step_by(2).copied().collect(), r: output.iter().skip(1).step_by(2).copied().collect() })
}

#[cfg(target_arch = "wasm32")]
fn by_the_engine(_part: &Audio, _frames: usize, _pitch: f64, _rate: f64, _how: How) -> Option<Audio> {
    None
}

/// How long a grain of the plain stretch is, and how far either side of
/// where it should start it may be moved to line up with the last one.
const GRAIN: usize = 2048;
const REACH: usize = 384;

/// A stretch and shift with nothing but this file: the browser's, and the
/// engine's stand-in when a part is too short for it. The length is made
/// by laying overlapping grains of the part down at a new spacing, each
/// slid to where it best continues the one before; the pitch by making it
/// `pitch` times too long first and then playing that at tape speed.
/// Plainer than the engine: it can flutter on a held note and soften an
/// attack.
fn plain_stretch(part: &Audio, frames: usize, pitch: f64) -> Audio {
    let pitch = if pitch > 0.0 { pitch } else { 1.0 };
    let long = ((frames as f64 * pitch).round() as usize).max(1);
    let spaced = respaced(part, long);
    let mut out = if (pitch - 1.0).abs() < 1e-9 { spaced } else { at_tape_speed(&spaced, pitch) };
    out.l.resize(frames, 0.0);
    out.r.resize(frames, 0.0);
    out
}

/// `part` made `frames` long at its own pitch, grain by grain.
fn respaced(part: &Audio, frames: usize) -> Audio {
    let have = part.l.len();
    if have < GRAIN * 2 || frames < GRAIN * 2 {
        return resampled(part, frames);
    }
    let hop = GRAIN / 2;
    let window: Vec<f32> = (0..GRAIN).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / GRAIN as f64).cos()) as f32).collect();
    let mono: Vec<f32> = part.l.iter().zip(&part.r).map(|(a, b)| 0.5 * (a + b)).collect();
    let mut out = Audio { l: vec![0.0; frames + GRAIN], r: vec![0.0; frames + GRAIN] };
    let mut laid = vec![0.0f32; frames + GRAIN];
    let step = have as f64 / frames as f64;
    let mut last_from: Option<usize> = None;
    let mut to = 0;
    while to < frames {
        let wanted = ((to as f64 * step) as usize).min(have - GRAIN);
        let from = match last_from {
            None => wanted,
            Some(last) => {
                let carries_on = (last + hop).min(have - GRAIN);
                let (low, high) = (wanted.saturating_sub(REACH), (wanted + REACH).min(have - GRAIN));
                let mut best = (f32::MIN, wanted);
                let mut at = low;
                while at <= high {
                    let alike: f32 = (0..hop).step_by(4).map(|i| mono[at + i] * mono[carries_on + i]).sum();
                    if alike > best.0 {
                        best = (alike, at);
                    }
                    at += 8;
                }
                best.1
            }
        };
        for i in 0..GRAIN {
            out.l[to + i] += part.l[from + i] * window[i];
            out.r[to + i] += part.r[from + i] * window[i];
            laid[to + i] += window[i];
        }
        last_from = Some(from);
        to += hop;
    }
    for i in 0..frames {
        let weight = laid[i].max(1e-3);
        out.l[i] /= weight;
        out.r[i] /= weight;
    }
    out.l.truncate(frames);
    out.r.truncate(frames);
    out
}

/// The same, by Rubber Band's finer engine: its command-line program,
/// given the part as a file and asked for the length in seconds.
fn rubber_band(part: &Audio, frames: usize, pitch: f64, rate: f64, formant: bool) -> Result<Audio, String> {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir();
    let given = folder.join(format!("weresocool_rb_{}_{run}_in.wav", std::process::id()));
    let made = folder.join(format!("weresocool_rb_{}_{run}_out.wav", std::process::id()));
    let spec = hound::WavSpec { channels: 2, sample_rate: rate as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let write = || -> Result<(), hound::Error> {
        let mut out = hound::WavWriter::create(&given, spec)?;
        for i in 0..part.l.len() {
            out.write_sample(part.l[i])?;
            out.write_sample(part.r[i])?;
        }
        out.finalize()
    };
    write().map_err(|e| format!("the part could not be written for it ({e})"))?;
    let mut command = std::process::Command::new("rubberband");
    command.args(["-q", "--fine", "--ignore-clipping", "-D", &format!("{:.6}", frames as f64 / rate), "-f", &format!("{pitch:.6}")]);
    if formant {
        command.arg("--formant");
    }
    let ran = command.arg(&given).arg(&made).output();
    let _ = std::fs::remove_file(&given);
    let ran = ran.map_err(|e| format!("its program `rubberband` could not be run ({e})"))?;
    let copy = if ran.status.success() { read_wav(&made, rate) } else { None };
    let _ = std::fs::remove_file(&made);
    let mut copy = copy.ok_or_else(|| format!("it failed: {}", String::from_utf8_lossy(&ran.stderr).trim()))?;
    copy.l.resize(frames, 0.0);
    copy.r.resize(frames, 0.0);
    Ok(copy)
}

/// `part` played `speed` times as fast, as tape is: that much higher and
/// that much shorter. Read between samples along a curve through four.
fn at_tape_speed(part: &Audio, speed: f64) -> Audio {
    let have = part.l.len();
    let frames = ((have as f64 / speed).round() as usize).max(1);
    let read = |channel: &[f32], at: f64| {
        let i = at.floor() as isize;
        let t = (at - i as f64) as f32;
        let s = |k: isize| channel[(i + k).clamp(0, have as isize - 1) as usize];
        let (a, b, c, d) = (s(-1), s(0), s(1), s(2));
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    };
    Audio { l: (0..frames).map(|i| read(&part.l, i as f64 * speed)).collect(), r: (0..frames).map(|i| read(&part.r, i as f64 * speed)).collect() }
}

/// A part too short for the stretcher: read at another speed, as tape is.
fn resampled(part: &Audio, frames: usize) -> Audio {
    let have = part.l.len();
    let read = |channel: &[f32], at: f64| {
        let i = (at.floor() as usize).min(have - 1);
        let j = (i + 1).min(have - 1);
        let t = (at - i as f64) as f32;
        channel[i] * (1.0 - t) + channel[j] * t
    };
    let step = have as f64 / frames.max(1) as f64;
    Audio { l: (0..frames).map(|i| read(&part.l, i as f64 * step)).collect(), r: (0..frames).map(|i| read(&part.r, i as f64 * step)).collect() }
}

/// The copy of `def`'s part that is `frames` long at `pitch`, made once.
///
/// A `tape` copy has `around` more samples at each end: what the recording
/// holds before the note and after it, for the note to come in from and
/// go out into.
pub(super) fn copy_for(def: &SampleDef, frames: usize, pitch: f64, rate: f64, around: usize) -> Option<Arc<Audio>> {
    let pitch = (pitch * 4096.0).round() / 4096.0;
    let frames = if def.hit { 0 } else { frames };
    let around = if def.tape { around } else { 0 };
    let key: CopyKey = (def.file.clone(), rate.to_bits(), def.from.to_bits() ^ def.part.0.to_bits().rotate_left(17), def.to.map_or(u64::MAX, f64::to_bits) ^ def.part.1.to_bits().rotate_left(29), frames, pitch.to_bits(), written(std::path::Path::new(&def.file)), (def.fine, def.formant, def.hit), if def.tape { (def.gone.to_bits() | 1) ^ (around as u64).rotate_left(41) } else { 0 });
    if let Some(have) = copies().lock().unwrap().get(&key) {
        return Some(have);
    }
    let whole = match recording(&def.file, rate) {
        Ok(whole) => whole,
        Err(why) => {
            eprintln!("Sample: `{}`: {why}", def.file);
            return None;
        }
    };
    let total = whole.l.len();
    let part_from = ((def.from * rate).round() as usize).min(total);
    let part_to = def.to.map_or(total, |t| ((t * rate).round() as usize).min(total));
    let span = part_to.saturating_sub(part_from) as f64;
    let from = part_from + (span * def.part.0.clamp(0.0, 1.0)).round() as usize;
    let to = part_from + (span * def.part.1.clamp(0.0, 1.0)).round() as usize;
    if to <= from || (frames == 0 && !def.hit) {
        return None;
    }
    let cut = from > 0 || to < total || def.tape;
    let how = How { fine: def.fine, formant: def.formant };
    let mut copy = if def.tape {
        // As much of the recording as the note has time for at this
        // speed, from where the part starts and on past where it ends,
        // but never outside the `from` and `to` written on the Sample:
        // those are where the recording starts and ends for this piece,
        // and it is faded there as any cut edge is.
        let speed = if pitch > 0.0 { pitch } else { 1.0 };
        let from = (from + (def.gone * rate * speed).round() as usize).min(total.saturating_sub(1)) as isize;
        let before = (around as f64 * speed).round() as isize;
        let (first, last) = (from - before, from + ((frames + around) as f64 * speed).ceil() as isize + 2);
        let (lowest, highest) = (part_from as isize, part_to as isize);
        let near = |edge: isize, cut: bool| if cut { (edge as f32 / EDGE as f32).min(1.0) } else { 1.0 };
        let there = |channel: &[f32]| {
            (first..last)
                .map(|i| if i < lowest || i >= highest { 0.0 } else { channel[i as usize] * near(i - lowest, part_from > 0) * near(highest - 1 - i, part_to < total) })
                .collect::<Vec<f32>>()
        };
        let part = Audio { l: there(&whole.l), r: there(&whole.r) };
        let mut played = if (speed - 1.0).abs() < 1e-9 { part } else { at_tape_speed(&part, speed) };
        played.l.resize(frames + 2 * around, 0.0);
        played.r.resize(frames + 2 * around, 0.0);
        played
    } else if def.hit {
        let part = Audio { l: whole.l[from..to].to_vec(), r: whole.r[from..to].to_vec() };
        if (pitch - 1.0).abs() < 1e-9 || pitch <= 0.0 { part } else { at_tape_speed(&part, pitch) }
    } else if cut {
        stretch(&Audio { l: whole.l[from..to].to_vec(), r: whole.r[from..to].to_vec() }, frames, pitch, rate, how)
    } else {
        stretch(&whole, frames, pitch, rate, how)
    };
    if cut && around == 0 {
        fade_edges(&mut copy);
    }
    let copy = Arc::new(copy);
    copies().lock().unwrap().keep(key, copy.clone(), COPIES_KEPT);
    Some(copy)
}

/// Make, ahead of time, the copy a note of `frames` at `freq` will ask
/// for, so the note does not wait for it when it sounds.
pub fn prepare(def: &SampleDef, frames: usize, freq: f64, rate: f64, attack: f64) {
    let pitch = if def.root_hz > 0.0 { freq / def.root_hz } else { 1.0 };
    let _ = copy_for(def, frames, pitch, rate, around(attack, rate));
}

/// How much of the recording a `tape` note keeps on each side of itself:
/// as long as a note can take to come in, and no more than two seconds.
fn around(attack: f64, rate: f64) -> usize {
    attack.clamp(EDGE as f64, 2.0 * rate).round() as usize
}

struct Playing {
    /// Where the copy's first sample is, on the piece clock, and the start
    /// of the block its note was heard in.
    start: u64,
    heard_at: u64,
    /// Its level on each side: the note's gain, panned.
    left: f32,
    right: f32,
    /// Played from its end to its start (`Reverse`).
    backwards: bool,
    audio: Arc<Audio>,
    /// How long the note is, and how much of the recording the copy holds
    /// on each side of it.
    len: usize,
    around: usize,
    /// The samples it comes in over.
    comes_in: f64,
    /// The samples at its end it dies away over, when a silence follows.
    dies_away: f64,
    /// When it starts to go out and the samples it goes out over, reading
    /// on past its end: under the note its voice plays next for as long
    /// as that one takes to come in, or at once.
    goes_out: (u64, f64),
}

impl Playing {
    fn over_at(&self) -> u64 {
        self.goes_out.0 + self.goes_out.1.ceil() as u64
    }

    /// Its level at `at`, of the level it was written at.
    fn level(&self, at: u64) -> f32 {
        let played = (at - self.start) as f64;
        let eased = |x: f64| 0.5 - 0.5 * (std::f64::consts::PI * x.clamp(0.0, 1.0)).cos();
        let mut level = if played < self.comes_in { eased(played / self.comes_in) } else { 1.0 };
        if self.dies_away > 0.0 && played > self.len as f64 - self.dies_away {
            level *= eased((self.len as f64 - played) / self.dies_away);
        }
        if at >= self.goes_out.0 {
            level *= eased(1.0 - (at - self.goes_out.0) as f64 / self.goes_out.1);
        }
        level as f32
    }
}

pub struct SampleFx {
    def: SampleDef,
    sample_rate: f64,
    playing: Vec<Playing>,
    /// Where the next block should start; anywhere else is a seek.
    expect: Option<u64>,
    /// The start of the last block that brought notes.
    heard_notes_at: Option<u64>,
}

impl std::fmt::Debug for SampleFx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SampleFx").field("def", &self.def).field("playing", &self.playing.len()).finish()
    }
}

impl SampleFx {
    pub fn new(def: SampleDef, sample_rate: f64) -> Self {
        SampleFx { def, sample_rate, playing: Vec::new(), expect: None, heard_notes_at: None }
    }

    /// The piece clock is somewhere other than where the last block left
    /// it: the piece was started again, reloaded, looped or moved. What is
    /// playing belongs to notes that are no longer playing.
    ///
    /// One kind is kept. A loop comes round in the middle of a block, and
    /// the first note of the next pass was heard in that block at a time
    /// past the piece's end: it is that note, now at the piece's start.
    fn forget_if_the_clock_jumped(&mut self, start_sample: u64) {
        if let Some(expected) = self.expect.filter(|e| *e != start_sample) {
            let came_round = expected.saturating_sub(start_sample);
            let last_block = self.heard_notes_at;
            self.playing.retain_mut(|p| {
                let of_the_next_pass = start_sample < expected && Some(p.heard_at) == last_block && p.start >= came_round;
                if of_the_next_pass {
                    p.start -= came_round;
                }
                of_the_next_pass
            });
        }
        self.expect = Some(start_sample);
    }
}

impl Effect for SampleFx {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Sample(def) = kind {
            if *def != self.def {
                self.def = def.clone();
            }
        }
    }

    fn notes(&mut self, start_sample: u64, events: &[(usize, NoteEvent)]) {
        self.forget_if_the_clock_jumped(start_sample);
        self.heard_notes_at = Some(start_sample);
        for (at, note) in events {
            let pitch = if self.def.root_hz > 0.0 { note.freq / self.def.root_hz } else { 1.0 };
            let attack = note.follow.as_ref().map_or(0.0, |f| f.attack);
            let around = if self.def.tape { around(attack, self.sample_rate) } else { 0 };
            if let Some(audio) = copy_for(&self.def, note.len, pitch, self.sample_rate, around) {
                // The note's side, by the law a voice is panned by, and
                // whether it is played backwards.
                let pan = note.follow.as_ref().map_or(0.0, |f| f.pan).clamp(-1.0, 1.0);
                let (left, right) = if pan == 0.0 {
                    (1.0, 1.0)
                } else {
                    let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
                    (angle.cos() * std::f64::consts::SQRT_2, angle.sin() * std::f64::consts::SQRT_2)
                };
                let backwards = note.follow.as_ref().is_some_and(|f| f.backwards);
                let start = start_sample + *at as u64;
                let len = audio.l.len() - 2 * around;
                let mut playing = Playing { start, heard_at: start_sample, left: (note.gain * left) as f32, right: (note.gain * right) as f32, backwards, audio, len, around, comes_in: 0.0, dies_away: 0.0, goes_out: (start + len as u64, 0.0) };
                if self.def.tape {
                    // Where two notes meet, one goes out under the other
                    // coming in, for as long as a note takes to come in:
                    // its attack, or half the shorter of the two. Before
                    // a silence it dies away inside itself, as any note.
                    let follow = note.follow.as_deref();
                    let (attack, decay, (before, after)) = follow.map_or((0.0, 0.0, (0, 0)), |f| (f.attack, f.decay, f.beside));
                    let meets = |other: usize| {
                        let shorter = if other > 0 { len.min(other) } else { len };
                        attack.min(shorter as f64 / 2.0).clamp(EDGE as f64, around as f64)
                    };
                    // A note that is all of what `from` and `to` chose has
                    // nothing before or after it to cross with: it is
                    // played as it was cut.
                    let all_that_was_chosen = self.def.part == (0.0, 1.0) && (self.def.from > 0.0 || self.def.to.is_some());
                    playing.comes_in = meets(before);
                    if all_that_was_chosen {
                        playing.comes_in = EDGE as f64;
                        playing.goes_out.1 = EDGE as f64;
                    } else if follow.is_some_and(|f| f.silence_next) || after == 0 {
                        playing.dies_away = decay.min(len as f64 - playing.comes_in).max(EDGE as f64);
                        playing.goes_out.1 = EDGE as f64;
                    } else {
                        playing.goes_out.1 = meets(after);
                    }
                }
                self.playing.push(playing);
            }
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, _note_start: u64) {
        self.forget_if_the_clock_jumped(start_sample);
        self.expect = Some(start_sample + l.len() as u64);
        l.fill(0.0);
        r.fill(0.0);
        let end = start_sample + l.len() as u64;
        for p in &self.playing {
            let first = p.start.max(start_sample);
            let last = p.over_at().min(end);
            for at in first..last {
                let out = (at - start_sample) as usize;
                let played = (at - p.start) as usize;
                let src = if p.backwards { p.around + p.len - 1 - played.min(p.around + p.len - 1) } else { (p.around + played).min(p.audio.l.len() - 1) };
                let level = if p.around > 0 { p.level(at) } else { 1.0 };
                l[out] += (p.audio.l[src] * p.left * level) as f64;
                r[out] += (p.audio.r[src] * p.right * level) as f64;
            }
        }
        self.playing.retain(|p| p.over_at() > end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, hz: f64, rate: f64) -> Audio {
        let l: Vec<f32> = (0..frames).map(|i| (i as f64 * hz * std::f64::consts::TAU / rate).sin() as f32 * 0.5).collect();
        Audio { r: l.clone(), l }
    }

    /// Zero crossings per second, halved: the pitch of a plain tone.
    fn pitch_of(audio: &Audio, rate: f64) -> f64 {
        let body = &audio.l[audio.l.len() / 4..audio.l.len() * 3 / 4];
        let crossings = body.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f64 * rate / body.len() as f64
    }

    #[test]
    fn its_own_length_and_pitch_is_the_file_untouched() {
        let part = tone(48_000, 220.0, 48_000.0);
        let same = stretch(&part, 48_000, 1.0, 48_000.0, How::default());
        assert_eq!(same.l, part.l);
    }

    #[test]
    fn twice_as_long_is_the_same_pitch_and_twice_the_pitch_is_the_same_length() {
        let rate = 48_000.0;
        let part = tone(48_000, 220.0, rate);
        let long = stretch(&part, 96_000, 1.0, rate, How::default());
        assert_eq!(long.l.len(), 96_000);
        assert!((pitch_of(&long, rate) - 220.0).abs() < 3.0, "pitch {}", pitch_of(&long, rate));
        let high = stretch(&part, 48_000, 2.0, rate, How::default());
        assert_eq!(high.l.len(), 48_000);
        assert!((pitch_of(&high, rate) - 440.0).abs() < 6.0, "pitch {}", pitch_of(&high, rate));
    }

    #[test]
    fn the_copies_longest_unused_go_first_when_there_are_too_many() {
        let key = |n: usize| -> CopyKey { ("a.wav".into(), 0, 0, 0, n, 0, 0, (false, false, false), 0) };
        let copy = || Arc::new(Audio { l: vec![0.0; 100], r: vec![0.0; 100] });
        let mut copies = Copies::default();
        copies.keep(key(1), copy(), 500);
        copies.keep(key(2), copy(), 500);
        assert!(copies.get(&key(1)).is_some(), "the first is used again");
        copies.keep(key(3), copy(), 500);
        assert!(copies.get(&key(2)).is_none(), "the second, longest unused, went");
        assert!(copies.get(&key(1)).is_some() && copies.get(&key(3)).is_some());
        assert_eq!(copies.samples, 400);
    }

    #[test]
    fn a_recording_written_again_is_read_again() {
        let path = std::env::temp_dir().join("weresocool_sample_written_again.wav");
        let write = |value: i16, frames: usize| {
            let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let mut out = hound::WavWriter::create(&path, spec).unwrap();
            for _ in 0..frames {
                out.write_sample(value).unwrap();
            }
            out.finalize().unwrap();
        };
        write(1000, 480);
        let file = path.to_string_lossy().into_owned();
        assert_eq!(recording(&file, 48_000.0).unwrap().l.len(), 480);
        write(2000, 960);
        let again = recording(&file, 48_000.0).unwrap();
        assert_eq!(again.l.len(), 960);
        assert!(again.l[0] > 0.05);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_tape_note_comes_in_over_its_attack_and_goes_out_under_the_next() {
        let path = std::env::temp_dir().join("weresocool_sample_tape_joins.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut out = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..48_000 {
            out.write_sample(16_384_i16).unwrap();
        }
        out.finalize().unwrap();
        let def = SampleDef { file: path.to_string_lossy().into_owned(), from: 0.0, to: None, part: (0.25, 0.5), fine: false, formant: false, hit: false, tape: true, gone: 0.0, root_hz: 100.0 };
        let mut fx = SampleFx::new(def, 48_000.0);
        let follow = |silence_next: bool| Some(Arc::new(crate::effects::plugin::Follow { moves: vec![], attack: 2400.0, decay: 2400.0, silence_next, beside: if silence_next { (9600, 0) } else { (0, 9600) }, glide: 0, voice: 0, pan: 0.0, backwards: false }));
        let note = |silence_next: bool| NoteEvent { offset: 0, len: 9600, freq: 100.0, gain: 1.0, key: None, bend: 0.0, follow: follow(silence_next) };
        fx.notes(0, &[(0, note(false)), (9600, note(true))]);
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        fx.process(&mut l, &mut r, 0, 0);
        let _ = std::fs::remove_file(&path);
        assert!(l[0].abs() < 1e-6 && (l[1200] - 0.25).abs() < 0.01, "it comes in over its attack: {} {}", l[0], l[1200]);
        assert!(l[2400..19_200 - 2400].iter().all(|x| (x - 0.5).abs() < 0.01), "one going out under the next coming in is as loud as either");
        assert!((l[19_200 - 1200] - 0.25).abs() < 0.01 && l[19_200..].iter().all(|x| x.abs() < 1e-6), "it dies away inside itself when a silence follows");
    }

    /// `from` and `to` are where the recording starts and ends for the
    /// piece: tape played faster runs out there, and nothing past it is
    /// heard under the next note.
    #[test]
    fn tape_is_never_read_outside_the_from_and_to_written() {
        let path = std::env::temp_dir().join("weresocool_sample_tape_bounds.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut out = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..48_000 {
            out.write_sample(16_384_i16).unwrap();
        }
        out.finalize().unwrap();
        let def = SampleDef { file: path.to_string_lossy().into_owned(), from: 0.25, to: Some(0.5), part: (0.0, 1.0), fine: false, formant: false, hit: false, tape: true, gone: 0.0, root_hz: 100.0 };
        let mut fx = SampleFx::new(def, 48_000.0);
        let follow = Some(Arc::new(crate::effects::plugin::Follow { moves: vec![], attack: 2400.0, decay: 2400.0, silence_next: false, beside: (12_000, 12_000), glide: 0, voice: 0, pan: 0.0, backwards: false }));
        let note = |freq: f64| NoteEvent { offset: 0, len: 12_000, freq, gain: 1.0, key: None, bend: 0.0, follow: follow.clone() };
        fx.notes(0, &[(0, note(100.0)), (12_000, note(200.0))]);
        let (mut l, mut r) = (vec![0.0; 36_000], vec![0.0; 36_000]);
        fx.process(&mut l, &mut r, 0, 0);
        let _ = std::fs::remove_file(&path);
        assert!(l[200..11_800].iter().all(|x| (x - 0.5).abs() < 0.01), "all of what was chosen, at once and to its end");
        assert!(l[12_200..17_800].iter().all(|x| (x - 0.5).abs() < 0.01), "twice as fast, the first half of the note is all of it");
        assert!(l[18_200..].iter().all(|x| x.abs() < 1e-6), "and then there is no more: {:?}", &l[18_200..18_210]);
    }

    #[test]
    fn a_note_a_hair_off_the_files_length_plays_the_file_as_it_is() {
        let part = tone(48_000, 220.0, 48_000.0);
        let near = stretch(&part, 48_030, 1.0, 48_000.0, How::default());
        assert_eq!(near.l.len(), 48_030);
        assert_eq!(near.l[..48_000], part.l[..]);
    }

    #[test]
    fn formants_kept_is_still_the_pitch_and_length_asked_for() {
        let rate = 48_000.0;
        let part = tone(48_000, 220.0, rate);
        let high = stretch(&part, 48_000, 1.5, rate, How { fine: false, formant: true });
        assert_eq!(high.l.len(), 48_000);
        assert!((pitch_of(&high, rate) - 330.0).abs() < 5.0, "pitch {}", pitch_of(&high, rate));
    }

    #[test]
    fn without_rubber_band_the_finer_engine_falls_back_and_with_it_lands_right() {
        let rate = 48_000.0;
        let part = tone(48_000, 220.0, rate);
        let long = stretch(&part, 72_000, 1.0, rate, How { fine: true, formant: false });
        assert_eq!(long.l.len(), 72_000);
        assert!((pitch_of(&long, rate) - 220.0).abs() < 3.0, "pitch {}", pitch_of(&long, rate));
    }

    #[test]
    fn tape_twice_as_fast_is_an_octave_up_and_half_as_long() {
        let rate = 48_000.0;
        let fast = at_tape_speed(&tone(48_000, 220.0, rate), 2.0);
        assert_eq!(fast.l.len(), 24_000);
        assert!((pitch_of(&fast, rate) - 440.0).abs() < 6.0, "pitch {}", pitch_of(&fast, rate));
    }

    #[test]
    fn the_plain_stretch_lands_on_the_length_and_pitch_asked_for() {
        let rate = 48_000.0;
        let part = tone(48_000, 220.0, rate);
        let long = plain_stretch(&part, 96_000, 1.0);
        assert_eq!(long.l.len(), 96_000);
        assert!((pitch_of(&long, rate) - 220.0).abs() < 4.0, "pitch {}", pitch_of(&long, rate));
        let high = plain_stretch(&part, 48_000, 1.5);
        assert_eq!(high.l.len(), 48_000);
        assert!((pitch_of(&high, rate) - 330.0).abs() < 6.0, "pitch {}", pitch_of(&high, rate));
        let body = &long.l[24_000..72_000];
        let peak = body.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.5).abs() < 0.08, "its level is kept: peak {peak}");
    }
}
