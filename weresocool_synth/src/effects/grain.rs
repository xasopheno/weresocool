use super::sample::{copy_for, recording, Audio, SampleDef};
use super::{Effect, FxKind, NoteEvent, Signal, Slew};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrainDef {
    /// Grain length: in steps for written grains (a recording's, or a
    /// pattern's), so a grain two steps long overlaps the next by half
    /// whatever the tempo; in samples for the plain stage.
    pub size: Signal,
    /// Steps of the pattern per second: grains, when none is written.
    pub density: Signal,
    /// Playback rate: 1 as recorded, 2 an octave up, -1 backwards.
    pub pitch: Signal,
    /// How far from where it would a grain may start, in samples, each
    /// picking a random point in that range: further on in a recording's
    /// stretch, further back in what passes through.
    pub spray: Signal,
    /// Above 1/2 the buffer stops recording and the grains keep playing
    /// what is there.
    pub freeze: Signal,
    pub mix: Signal,
    /// The stretch of the recording the grains are cut from, in samples:
    /// `to` of 0 is its end. A cloud starts at `from` and comes round to
    /// it again at `to`.
    #[serde(default)]
    pub from: Signal,
    #[serde(default)]
    pub to: f64,
    /// How fast the cloud moves on through the recording: 1 its own speed.
    #[serde(default)]
    pub scan: Signal,
    /// How far from the middle a grain may be panned, 0 to 1.
    #[serde(default)]
    pub spread: Signal,
    /// How far a grain may be detuned either way, in octaves.
    #[serde(default)]
    pub jitter: Signal,
    /// The chance a grain plays backwards, 0 to 1.
    #[serde(default)]
    pub reverse: Signal,
    /// How late a grain may start, as a share of its step, 0 to 1: at 0
    /// the grains are evenly spaced, and that spacing is heard.
    #[serde(default)]
    pub loose: Signal,
    /// Where in a grain it is loudest, 0 to 1: 1/2 swells and fades
    /// evenly, near 0 is struck.
    #[serde(default = "even")]
    pub attack: Signal,
    /// Above 0 the pattern comes round this many times in each cycle of
    /// the note, in place of `density`: the note's pitch is how often the
    /// grains come, and the grains themselves are not retuned by it.
    #[serde(default)]
    pub sync: Signal,
    /// The recording the grains are cut from, as a path that can be opened.
    /// With one, the stage is the notes' sound; with none, it granulates
    /// what passes through it.
    #[serde(default)]
    pub file: Option<String>,
    /// The frequency of a note whose grains play at the recording's own
    /// pitch: the piece's `f`, or the pitch of the recording itself when
    /// that is known, so a note sounds at its own frequency.
    #[serde(default)]
    pub root_hz: f64,
    /// A note's pitch is made ahead of time with the formants kept, and
    /// the grains are cut from that.
    #[serde(default)]
    pub formant: bool,
    /// The grains as written: a line of steps for each voice of the
    /// pattern, each played round and round. Empty is one line of one
    /// plain grain.
    #[serde(default)]
    pub lines: Vec<Vec<Step>>,
}

fn even() -> Signal {
    Signal::constant(0.5)
}

/// One written grain, or a rest.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// How long until the next step, in steps: `1 / density` seconds each.
    pub len: f64,
    /// The grain's tuning on top of the note's: below 0 it plays
    /// backwards, and at 0 the step is a rest.
    pub ratio: f64,
    pub gain: f64,
    /// Its side, -1 to 1.
    pub pan: f64,
    /// How much further on it reads: a share of the stretch, or of the
    /// buffer.
    #[serde(default)]
    pub at: f64,
}

impl Step {
    const PLAIN: Step = Step { len: 1.0, ratio: 1.0, gain: 1.0, pan: 0.0, at: 0.0 };

    fn is_a_rest(&self) -> bool {
        self.ratio == 0.0 || self.gain <= 0.0
    }
}

/// A step is never shorter than this, so a line always moves on.
const SHORTEST_STEP: f64 = 1.0 / 64.0;

/// How long a line is, in steps, and how many of its steps sound.
fn measure(line: &[Step]) -> (f64, f64) {
    (line.iter().map(|s| s.len.max(SHORTEST_STEP)).sum(), line.iter().filter(|s| !s.is_a_rest()).count() as f64)
}

impl GrainDef {
    /// Grains written out, of a recording or of what passes through: their
    /// `size` counts steps.
    fn written(&self) -> bool {
        self.file.is_some() || !self.lines.is_empty()
    }

    /// How much of the time a grain one step long would be sounding: 1
    /// with no pattern, more for several lines, less for rests.
    fn sounding(&self) -> f64 {
        if self.lines.is_empty() {
            return 1.0;
        }
        self.lines
            .iter()
            .map(|line| {
                let long = measure(line).0;
                let sounding: f64 = line.iter().filter(|s| !s.is_a_rest()).map(|s| s.len.max(SHORTEST_STEP)).sum();
                if long > 0.0 { sounding / long } else { 0.0 }
            })
            .sum()
    }

    /// How many grains start for each step `density` counts: 1 with no
    /// pattern, more for a pattern of several lines, fewer for one of
    /// long steps and rests.
    fn grains_per_step(&self) -> f64 {
        if self.lines.is_empty() {
            return 1.0;
        }
        self.lines.iter().map(|line| measure(line)).map(|(long, sounding)| if long > 0.0 { sounding / long } else { 0.0 }).sum()
    }
}

/// Seconds of audio the buffer holds.
pub const BUFFER_SECONDS: f64 = 4.0;
/// Most grains sounding at once, of what passes through and of a recording.
const MAX_GRAINS: usize = 64;
const MAX_GRAINS_OF_A_RECORDING: usize = 512;

#[derive(Debug, Clone)]
struct Grain {
    /// Where the grain reads from: an absolute buffer position (in samples
    /// written), or a sample of the recording.
    start: f64,
    rate: f64,
    len: usize,
    /// Samples played; below zero it has not started yet.
    age: isize,
    /// How much of a sample before its first one it started.
    early: f64,
    /// Its level on each side.
    left: f64,
    right: f64,
    /// Where in it the window peaks, 0 to 1.
    attack: f64,
    /// A copy of the recording it reads in place of the recording, with
    /// where the copy starts.
    from: Option<(Arc<Audio>, f64)>,
}

impl PartialEq for Grain {
    fn eq(&self, other: &Self) -> bool {
        (self.start, self.rate, self.len, self.age, self.left, self.right) == (other.start, other.rate, other.len, other.age, other.left, other.right)
    }
}

/// How loud a grain is `t` of the way through, peaking at `attack`.
#[inline(always)]
fn window(t: f64, attack: f64) -> f64 {
    if t < attack {
        0.5 - 0.5 * (PI * t / attack).cos()
    } else {
        0.5 + 0.5 * (PI * (t - attack) / (1.0 - attack)).cos()
    }
}

/// One note's cloud of grains of the recording.
#[derive(Debug, Clone)]
struct Cloud {
    /// Where the note starts and ends, on the piece clock, and the start
    /// of the block it was heard in.
    start: u64,
    end: u64,
    heard_at: u64,
    /// The note's frequency, and that over the root: how it tunes grains.
    freq: f64,
    pitch: f64,
    gain: f64,
    /// Where each line of the pattern is.
    lines: Vec<Line>,
    spawned: u64,
    /// The stretch of the recording at this note's pitch with its
    /// formants kept, and where in the recording it starts.
    shifted: Option<(Arc<Audio>, f64)>,
}

impl PartialEq for Cloud {
    fn eq(&self, other: &Self) -> bool {
        (self.start, self.end, self.pitch, self.gain, self.spawned, &self.lines) == (other.start, other.end, other.pitch, other.gain, other.spawned, &other.lines)
    }
}

/// Where a cloud is in one line of the pattern.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Line {
    /// The step sounding, and how far through it, in steps.
    step: usize,
    through: f64,
    started: bool,
}

impl Line {
    /// Move on by `by` steps. The step that starts in this sample, if one
    /// does, and how much of a sample ago it started: grains that come
    /// hundreds of times a second are a pitch, and a pitch is only as
    /// true as its spacing.
    #[inline(always)]
    fn advance(&mut self, steps: &[Step], by: f64) -> Option<(Step, f64)> {
        let mut starts = !self.started;
        self.through += if starts { 0.0 } else { by };
        self.started = true;
        let mut moved = 0;
        while self.through >= steps[self.step % steps.len()].len.max(SHORTEST_STEP) && moved < 64 {
            self.through -= steps[self.step % steps.len()].len.max(SHORTEST_STEP);
            self.step = (self.step + 1) % steps.len();
            starts = true;
            moved += 1;
        }
        starts.then(|| (steps[self.step % steps.len()], if by > 0.0 { (self.through / by).min(1.0) } else { 0.0 }))
    }
}

/// A granular stage. On its own it records what passes through and plays
/// it back as a cloud of short windowed grains: stuttered, pitched up or
/// down, backwards, smeared across the last few seconds, or frozen. Given a
/// recording it is a sound: every note is a cloud of grains cut from the
/// recording, tuned by the note. Either way a written pattern says which
/// grains, in what order and rhythm. Every random choice is a hash of the
/// grain's index, so a piece renders the same cloud every time.
#[derive(Clone)]
pub struct Granular {
    def: GrainDef,
    sample_rate: f64,
    buf: [Vec<f64>; 2],
    /// Total samples ever written; the write index is this mod capacity.
    written: u64,
    grains: Vec<Grain>,
    /// Where each line of the pattern is, for what passes through.
    own: Vec<Line>,
    spawned: u64,
    size: Slew,
    density: Slew,
    pitch: Slew,
    spray: Slew,
    mix: Slew,
    /// The recording, when the stage is a sound, and the notes sounding.
    recording: Option<Arc<Audio>>,
    clouds: Vec<Cloud>,
    /// Where the next block should start; anywhere else is a seek.
    expect: Option<u64>,
    /// The start of the last block that brought notes.
    heard_notes_at: Option<u64>,
}

impl std::fmt::Debug for Granular {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Granular").field("def", &self.def).field("grains", &self.grains.len()).field("clouds", &self.clouds.len()).finish()
    }
}

impl PartialEq for Granular {
    fn eq(&self, other: &Self) -> bool {
        self.def == other.def && self.grains == other.grains && self.clouds == other.clouds && self.written == other.written
    }
}

#[inline(always)]
fn hash_unit(mut x: u64) -> f64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// A second, third and fourth choice for grain `k`, each its own.
#[inline(always)]
fn hash_more(k: u64, which: u64) -> f64 {
    hash_unit(k ^ which.wrapping_mul(0xD6E8_FEB8_6659_FD93))
}

/// What is chosen at random for one grain, from its index.
struct Chosen {
    /// The grain's rate: the pitch, detuned, and backwards or not.
    rate: f64,
    left: f64,
    right: f64,
}

fn chosen(k: u64, pitch: f64, jitter: f64, reverse: f64, spread: f64, pan: f64) -> Chosen {
    let mut rate = pitch;
    if jitter != 0.0 {
        rate *= (jitter * (2.0 * hash_more(k, 1) - 1.0)).exp2();
    }
    if reverse > 0.0 && hash_more(k, 2) < reverse {
        rate = -rate;
    }
    let (left, right) = if spread > 0.0 || pan != 0.0 {
        let side = (pan + spread.clamp(0.0, 1.0) * (2.0 * hash_more(k, 3) - 1.0)).clamp(-1.0, 1.0);
        let angle = (side + 1.0) * PI / 4.0;
        (angle.cos() * std::f64::consts::SQRT_2, angle.sin() * std::f64::consts::SQRT_2)
    } else {
        (1.0, 1.0)
    };
    Chosen { rate, left, right }
}

/// How many samples late grain `k` starts: up to `loose` of its step.
#[inline(always)]
fn late(k: u64, loose: f64, step_samples: f64) -> isize {
    if loose <= 0.0 {
        return 0;
    }
    (hash_more(k, 4) * loose.min(1.0) * step_samples) as isize
}

/// Four samples about `i`, read along a curve, `t` of the way from the
/// second to the third.
#[inline(always)]
fn along(a: f64, b: f64, c: f64, d: f64, t: f64) -> f64 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// The recording at `pos`, which runs round from its end to its start.
#[inline(always)]
fn read_recording(channel: &[f32], pos: f64) -> f64 {
    let n = channel.len() as isize;
    let i = pos.floor();
    let t = pos - i;
    let i = i as isize;
    let s = |k: isize| channel[(i + k).rem_euclid(n) as usize] as f64;
    along(s(-1), s(0), s(1), s(2), t)
}

/// A copy at `pos`, silent past its ends.
#[inline(always)]
fn read_copy(channel: &[f32], pos: f64) -> f64 {
    let n = channel.len() as isize;
    let i = pos.floor();
    let t = pos - i;
    let i = i as isize;
    if i < 1 || i + 2 >= n {
        return 0.0;
    }
    let s = |k: isize| channel[(i + k) as usize] as f64;
    along(s(-1), s(0), s(1), s(2), t)
}

fn load(def: &GrainDef, sample_rate: f64) -> Option<Arc<Audio>> {
    let file = def.file.as_ref()?;
    match recording(file, sample_rate) {
        Ok(audio) => Some(audio),
        Err(why) => {
            eprintln!("Grain: `{file}`: {why}");
            None
        }
    }
}

/// The longest stretch of a recording that is re-pitched for one note.
const LONGEST_SHIFTED_SECONDS: f64 = 30.0;

/// The stretch of the recording the grains are cut from, at `pitch` with
/// its formants kept, and where in the recording it starts. It is the same
/// stretch whenever it is asked for, so it is made once.
fn shifted(def: &GrainDef, audio: &Audio, pitch: f64, rate: f64) -> Option<(Arc<Audio>, f64)> {
    if !def.formant || (pitch - 1.0).abs() < 1e-4 || pitch <= 0.0 {
        return None;
    }
    let file = def.file.as_ref()?;
    let frames = audio.l.len() as f64;
    let from = (def.from.base - def.from.bound).clamp(0.0, frames);
    let to = if def.to > from { def.to.min(frames) } else { frames };
    // A grain that starts at the end of the stretch reads on past it.
    let to = (to + rate).min(frames);
    if to - from < 256.0 {
        return None;
    }
    if to - from > LONGEST_SHIFTED_SECONDS * rate {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| eprintln!("Grain: `formant: 1` re-pitches the stretch from `from` to `to`, at most {LONGEST_SHIFTED_SECONDS} seconds; this one is {:.0}. Its grains are tuned as tape is.", (to - from) / rate));
        return None;
    }
    let (from, to) = ((from / rate * 1000.0).floor() / 1000.0, (to / rate * 1000.0).ceil() / 1000.0);
    let part = SampleDef { file: file.clone(), from, to: Some(to), part: (0.0, 1.0), fine: false, formant: true, hit: false, root_hz: 0.0 };
    let copy = copy_for(&part, ((to - from) * rate).round() as usize, pitch, rate)?;
    Some((copy, from * rate))
}

/// How a note at `freq` tunes its grains.
fn pitch_of(def: &GrainDef, freq: f64) -> f64 {
    if def.root_hz > 0.0 { freq / def.root_hz } else { 1.0 }
}

/// Read, ahead of time, the recording a `Grain` cuts its grains from, and
/// make the copy a note at `freq` will ask for, so the note does not wait
/// for either.
pub fn prepare(def: &GrainDef, freq: f64, sample_rate: f64) {
    if let Some(audio) = load(def, sample_rate) {
        let _ = shifted(def, &audio, pitch_of(def, freq), sample_rate);
    }
}

/// The pitch of the recording `at` seconds into it, in Hz: the period that
/// best repeats in the fifth of a second from there. An error
/// when nothing repeats well enough to call it a note.
pub fn pitch_at(file: &str, at: f64, sample_rate: f64) -> Result<f64, String> {
    let audio = recording(file, sample_rate)?;
    let n = audio.l.len();
    let span = ((0.2 * sample_rate) as usize).min(n);
    let (shortest, longest) = ((sample_rate / 1000.0) as usize, (sample_rate / 40.0) as usize);
    if span < longest * 2 {
        return Err("it is too short to hear a pitch in".into());
    }
    let from = ((at.max(0.0) * sample_rate) as usize).min(n - span);
    let mono: Vec<f64> = (from..from + span).map(|i| 0.5 * (audio.l[i] + audio.r[i]) as f64).collect();
    let body = span - longest;
    let alike = |lag: usize| -> f64 {
        let (mut both, mut here, mut there) = (0.0, 0.0, 0.0);
        for i in 0..body {
            both += mono[i] * mono[i + lag];
            here += mono[i] * mono[i];
            there += mono[i + lag] * mono[i + lag];
        }
        if here > 0.0 && there > 0.0 { both / (here * there).sqrt() } else { 0.0 }
    };
    let scores: Vec<f64> = (shortest..=longest).map(alike).collect();
    let best = scores.iter().cloned().fold(0.0, f64::max);
    if best < 0.7 {
        return Err(format!("no steady note there ({:.0}% alike from one cycle to the next; a note is 70% or more)", best * 100.0));
    }
    // The shortest period that repeats nearly as well as the best: a note
    // repeats at twice its period too, and that is not its pitch.
    let mut at = scores.iter().position(|s| *s >= 0.92 * best).unwrap_or(0);
    while at + 1 < scores.len() && scores[at + 1] > scores[at] {
        at += 1;
    }
    let fine = if at > 0 && at + 1 < scores.len() {
        let (a, b, c) = (scores[at - 1], scores[at], scores[at + 1]);
        let bend = a - 2.0 * b + c;
        if bend < 0.0 { 0.5 * (a - c) / bend } else { 0.0 }
    } else {
        0.0
    };
    Ok(sample_rate / ((shortest + at) as f64 + fine))
}

impl Granular {
    pub fn new(def: GrainDef, sample_rate: f64) -> Self {
        let recording = load(&def, sample_rate);
        let cap = if def.file.is_some() { 0 } else { (BUFFER_SECONDS * sample_rate) as usize };
        // What passes through waits a step before its first grain, as it
        // always has; a note's cloud starts with one.
        let own = vec![Line { started: true, ..Line::default() }; def.lines.len().max(1)];
        Self {
            def,
            sample_rate,
            buf: [vec![0.0; cap], vec![0.0; cap]],
            written: 0,
            grains: Vec::with_capacity(MAX_GRAINS),
            own,
            spawned: 0,
            size: Slew::new(sample_rate),
            density: Slew::new(sample_rate),
            pitch: Slew::new(sample_rate),
            spray: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
            recording,
            clouds: Vec::new(),
            expect: None,
            heard_notes_at: None,
        }
    }

    #[inline(always)]
    fn read(&self, ch: usize, pos: f64) -> f64 {
        let cap = self.buf[ch].len();
        // only the last `cap` samples exist
        let oldest = self.written as f64 - cap as f64;
        if pos < oldest.max(0.0) || pos >= self.written as f64 - 1.0 {
            return 0.0;
        }
        let p0 = pos.floor();
        let frac = pos - p0;
        let i0 = (p0 as u64 % cap as u64) as usize;
        let i1 = (i0 + 1) % cap;
        self.buf[ch][i0] + (self.buf[ch][i1] - self.buf[ch][i0]) * frac
    }

    /// The piece clock is somewhere other than where the last block left
    /// it: the piece was started again, reloaded, looped or moved. The
    /// clouds sounding belong to notes that are no longer playing, and a
    /// stage nothing feeds any more would otherwise play them to their end
    /// over the piece as it now is. Grains already sounding ring out.
    ///
    /// One cloud is kept. A loop comes round in the middle of a block, and
    /// the first note of the next pass was heard in that block at a time
    /// past the piece's end: it is that note, now at the piece's start.
    fn forget_if_the_clock_jumped(&mut self, start_sample: u64) {
        if let Some(expected) = self.expect.filter(|e| *e != start_sample) {
            let came_round = expected.saturating_sub(start_sample);
            let last_block = self.heard_notes_at;
            self.clouds.retain_mut(|c| {
                let of_the_next_pass = start_sample < expected && Some(c.heard_at) == last_block && c.start >= came_round;
                if of_the_next_pass {
                    c.start -= came_round;
                    c.end -= came_round;
                }
                of_the_next_pass
            });
        }
        self.expect = Some(start_sample);
    }

    /// The notes' clouds of grains of the recording, in place of what came in.
    fn process_recording(&mut self, audio: &Audio, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        self.forget_if_the_clock_jumped(start_sample);
        self.expect = Some(start_sample + l.len() as u64);
        let sr = self.sample_rate;
        let frames = audio.l.len() as f64;
        let sounding = self.def.sounding();
        let plain = [Step::PLAIN];
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let def = &self.def;
            let steps_long = self.size.next(def.size.at(s, n, sr).clamp(1.0 / 64.0, 256.0));
            let density = self.density.next(def.density.at(s, n, sr).max(0.0));
            let pitch = self.pitch.next(def.pitch.at(s, n, sr));
            let spray = self.spray.next(def.spray.at(s, n, sr).max(0.0));
            let scan = def.scan.at(s, n, sr);
            let from = def.from.at(s, n, sr).clamp(0.0, frames - 1.0);
            let stretch = (if def.to > from { def.to.min(frames) } else { frames } - from).max(1.0);
            let (spread, jitter, reverse) = (def.spread.at(s, n, sr), def.jitter.at(s, n, sr), def.reverse.at(s, n, sr));
            let (loose, sync) = (def.loose.at(s, n, sr), def.sync.at(s, n, sr));
            let attack = def.attack.at(s, n, sr).clamp(0.005, 0.995);

            for cloud in self.clouds.iter_mut() {
                if s < cloud.start || s >= cloud.end {
                    continue;
                }
                let lines = cloud.lines.len();
                for which in 0..lines {
                    let steps: &[Step] = def.lines.get(which).map_or(&plain, |l| l.as_slice());
                    if steps.is_empty() {
                        continue;
                    }
                    // With `sync` a line comes round that many times in a
                    // cycle of the note; without, `density` steps a second.
                    let steps_a_second = if sync > 0.0 { sync * cloud.freq * measure(steps).0 } else { density };
                    let Some((step, early)) = cloud.lines[which].advance(steps, steps_a_second / sr) else { continue };
                    let k = cloud.start.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ cloud.spawned;
                    cloud.spawned += 1;
                    if step.is_a_rest() || self.grains.len() >= MAX_GRAINS_OF_A_RECORDING {
                        continue;
                    }
                    // A note's pitch is in how often its grains come when
                    // they are in step with it, and in the copy they are
                    // cut from when that was re-pitched for it.
                    let copy = if sync > 0.0 { None } else { cloud.shifted.clone() };
                    let tuned = if sync > 0.0 || copy.is_some() { 1.0 } else { cloud.pitch };
                    let c = chosen(k, pitch * tuned * step.ratio, jitter, reverse, spread, step.pan);
                    // A grain is as long as its step, `size` times over, and
                    // reads the stretch from where the cloud has got to,
                    // coming round to its start at its end.
                    let step_samples = step.len.max(SHORTEST_STEP) / steps_a_second.max(1e-9) * sr;
                    let size = (steps_long * step_samples).clamp(16.0, 4.0 * sr);
                    let at = from + (step.at * stretch + scan * (s - cloud.start) as f64 + spray * hash_unit(k)).rem_euclid(stretch);
                    // A backward grain reads the same stretch from its far end.
                    let start = if c.rate >= 0.0 { at } else { at + size * -c.rate };
                    let start = copy.as_ref().map_or(start, |(_, origin)| start - origin);
                    let gain = cloud.gain * step.gain / (steps_long * sounding).max(1.0).sqrt();
                    let age = -late(k, loose, step_samples);
                    self.grains.push(Grain { start, rate: c.rate, len: size as usize, age, early, left: c.left * gain, right: c.right * gain, attack, from: copy });
                }
            }

            let mut gl = 0.0;
            let mut gr = 0.0;
            for g in self.grains.iter_mut() {
                if g.age >= 0 {
                    let played = g.age as f64 + g.early;
                    let w = window((played / g.len as f64).min(1.0), g.attack);
                    let at = g.start + played * g.rate;
                    match &g.from {
                        Some((copy, _)) => {
                            gl += w * g.left * read_copy(&copy.l, at);
                            gr += w * g.right * read_copy(&copy.r, at);
                        }
                        None => {
                            gl += w * g.left * read_recording(&audio.l, at);
                            gr += w * g.right * read_recording(&audio.r, at);
                        }
                    }
                }
                g.age += 1;
            }
            self.grains.retain(|g| g.age < g.len as isize);
            l[i] = gl;
            r[i] = gr;
        }
        let end = start_sample + l.len() as u64;
        self.clouds.retain(|c| c.end > end);
    }
}

impl Effect for Granular {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Grain(def) = kind {
            if def.file != self.def.file {
                self.recording = load(def, self.sample_rate);
            }
            if *def != self.def {
                self.def = def.clone();
                self.own.resize(self.def.lines.len().max(1), Line { started: true, ..Line::default() });
            }
        }
    }

    fn notes(&mut self, start_sample: u64, events: &[(usize, NoteEvent)]) {
        if self.def.file.is_none() {
            return;
        }
        self.forget_if_the_clock_jumped(start_sample);
        self.heard_notes_at = Some(start_sample);
        for (at, note) in events {
            let start = start_sample + *at as u64;
            let pitch = pitch_of(&self.def, note.freq);
            let lines = vec![Line::default(); self.def.lines.len().max(1)];
            let shifted = self.recording.as_ref().and_then(|audio| shifted(&self.def, audio, pitch, self.sample_rate));
            self.clouds.push(Cloud { start, end: start + note.len as u64, heard_at: start_sample, freq: note.freq, pitch, gain: note.gain, lines, spawned: 0, shifted });
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        if self.def.file.is_some() {
            match self.recording.clone() {
                Some(audio) => self.process_recording(&audio, l, r, start_sample, note_start),
                None => {
                    l.fill(0.0);
                    r.fill(0.0);
                }
            }
            return;
        }
        let sr = self.sample_rate;
        let def = &self.def;
        let cap = self.buf[0].len();
        let per_step = def.grains_per_step();
        let (written, sounding) = (def.written(), def.sounding());
        let plain = [Step::PLAIN];
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let size = if written {
                self.size.next(def.size.at(s, n, sr).clamp(1.0 / 64.0, 256.0))
            } else {
                self.size.next(def.size.at(s, n, sr).clamp(64.0, (cap / 2) as f64))
            };
            let density = self.density.next(def.density.at(s, n, sr).max(0.0));
            let pitch = self.pitch.next(def.pitch.at(s, n, sr));
            let spray = self.spray.next(def.spray.at(s, n, sr).clamp(0.0, (cap / 2) as f64));
            let mix = self.mix.next(def.mix.at(s, n, sr).clamp(0.0, 1.0));
            let frozen = def.freeze.at(s, n, sr) > 0.5;
            let (spread, jitter, reverse) = (def.spread.at(s, n, sr), def.jitter.at(s, n, sr), def.reverse.at(s, n, sr));
            let loose = def.loose.at(s, n, sr);
            let attack = def.attack.at(s, n, sr).clamp(0.005, 0.995);

            if !frozen {
                let w = (self.written % cap as u64) as usize;
                self.buf[0][w] = l[i];
                self.buf[1][w] = r[i];
                self.written += 1;
            }

            // spawn
            for which in 0..self.own.len() {
                let steps: &[Step] = def.lines.get(which).map_or(&plain, |l| l.as_slice());
                if steps.is_empty() {
                    continue;
                }
                let Some((step, _)) = self.own[which].advance(steps, density / sr) else { continue };
                let k = self.spawned;
                self.spawned += 1;
                if step.is_a_rest() || self.grains.len() >= MAX_GRAINS {
                    continue;
                }
                // Written grains are as long as their step, `size` times over.
                let step_samples = step.len.max(SHORTEST_STEP) / density.max(1e-9) * sr;
                let size = if written { (size * step_samples).clamp(64.0, (cap / 2) as f64) } else { size };
                let len = size as usize;
                let head = self.written as f64;
                let offset = (spray * hash_unit(k) + step.at.abs() * cap as f64).min((cap / 2) as f64);
                let c = chosen(k, pitch * step.ratio, jitter, reverse, spread, step.pan);
                // A forward grain covers `size × rate` samples of the buffer
                // and must end no later than the head; a backward one starts
                // just behind the head and walks into the past.
                let start = if c.rate >= 0.0 {
                    head - offset - size * c.rate.max(1.0)
                } else {
                    head - offset - 1.0
                };
                let age = -late(k, loose, step_samples);
                self.grains.push(Grain { start, rate: c.rate, len, age, early: 0.0, left: c.left * step.gain, right: c.right * step.gain, attack, from: None });
            }

            // sum grains
            let mut gl = 0.0;
            let mut gr = 0.0;
            for g in self.grains.iter() {
                if g.age < 0 {
                    continue;
                }
                let w = window(g.age as f64 / g.len as f64, g.attack);
                let pos = g.start + g.age as f64 * g.rate;
                gl += w * g.left * self.read(0, pos);
                gr += w * g.right * self.read(1, pos);
            }
            for g in self.grains.iter_mut() {
                g.age += 1;
            }
            self.grains.retain(|g| g.age < g.len as isize);

            // constant-power-ish normalisation for the overlap
            let overlap = if written { size * sounding } else { density * per_step * size / sr };
            let norm = 1.0 / overlap.max(1.0).sqrt();
            l[i] = l[i] * (1.0 - mix) + gl * norm * mix;
            r[i] = r[i] * (1.0 - mix) + gr * norm * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(size: f64, density: f64, pitch: f64) -> GrainDef {
        GrainDef {
            size: Signal::constant(size),
            density: Signal::constant(density),
            pitch: Signal::constant(pitch),
            spray: Signal::constant(0.0),
            freeze: Signal::constant(0.0),
            mix: Signal::constant(1.0),
            from: Signal::constant(0.0),
            to: 0.0,
            scan: Signal::constant(1.0),
            spread: Signal::constant(0.0),
            jitter: Signal::constant(0.0),
            reverse: Signal::constant(0.0),
            loose: Signal::constant(0.0),
            attack: Signal::constant(0.5),
            sync: Signal::constant(0.0),
            file: None,
            root_hz: 0.0,
            formant: false,
            lines: Vec::new(),
        }
    }

    #[test]
    fn started_again_the_notes_of_the_last_play_are_not_played_over_the_new() {
        let once = |again: bool| {
            let mut g = of_a_tone(if again { "again" } else { "once" }, 200.0, 2.0, def(1.0, 20.0, 1.0));
            if again {
                g.notes(0, &[(0, note(100.0, 96_000))]);
                let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
                g.process(&mut l, &mut r, 0, 0);
            }
            g.notes(0, &[(0, note(150.0, 24_000))]);
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            g.process(&mut l, &mut r, 0, 0);
            l
        };
        assert_eq!(once(true)[4800..], once(false)[4800..], "once the last grains have rung out, the second play is the first play");
        let mut unfed = of_a_tone("unfed", 200.0, 2.0, def(1.0, 20.0, 1.0));
        unfed.notes(0, &[(0, note(100.0, 96_000))]);
        let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
        unfed.process(&mut l, &mut r, 0, 0);
        unfed.process(&mut l, &mut r, 0, 0);
        assert!(l[4800..].iter().all(|x| *x == 0.0), "a stage no note reaches after the piece starts again is silent");
    }

    /// A loop comes round inside a block: the next pass's first note is
    /// heard at a time past the piece's end, and the block after starts
    /// near zero.
    #[test]
    fn the_first_note_of_a_loop_is_played_when_the_loop_comes_round_inside_a_block() {
        let (piece, block) = (48_000u64, 1024usize);
        let mut g = of_a_tone("loop", 200.0, 2.0, def(1.0, 20.0, 1.0));
        g.notes(0, &[(0, note(100.0, 48_000))]);
        let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
        let mut at = 0u64;
        while at + (block as u64) <= piece {
            g.process(&mut l, &mut r, at, at);
            at += block as u64;
        }
        let left = (piece - at) as usize;
        g.notes(at, &[(left, note(100.0, 48_000))]);
        g.process(&mut l, &mut r, at, at);
        let mut heard = 0.0f64;
        let mut at = (block - left) as u64;
        for _ in 0..20 {
            g.process(&mut l, &mut r, at, at);
            heard = l.iter().fold(heard, |m, x| m.max(x.abs()));
            at += block as u64;
        }
        assert!(heard > 0.1, "the note at the start of the second pass sounds: peak {heard}");
    }

    #[test]
    fn a_written_pattern_is_the_grains_in_its_order_and_its_rhythm() {
        let step = |len: f64, ratio: f64, pan: f64| Step { len, ratio, gain: 1.0, pan, at: 0.0 };
        let lines = vec![vec![step(1.0, 1.0, -1.0), step(2.0, 0.0, 0.0), step(1.0, 2.0, 1.0)]];
        let mut g = of_a_tone("pattern", 200.0, 2.0, GrainDef { lines, ..def(0.5, 10.0, 1.0) });
        g.notes(0, &[(0, note(100.0, 48_000))]);
        let (mut l, mut r) = (vec![0.0; 19_200], vec![0.0; 19_200]);
        g.process(&mut l, &mut r, 0, 0);
        let loud = |x: &[f64]| x.iter().any(|v| v.abs() > 0.1);
        assert!(loud(&l[..2400]) && !loud(&r[..2400]), "the first grain is on the left");
        assert!(!loud(&l[2400..14_400]) && !loud(&r[2400..14_400]), "then a rest two grains long");
        assert!(loud(&r[14_400..16_800]) && !loud(&l[14_400..16_800]), "then a grain on the right");
        let low = zero_crossings(&l[..2400]) as f64;
        let high = zero_crossings(&r[14_400..16_800]) as f64;
        assert!((high / low - 2.0).abs() < 0.2, "an octave above the first: {low} then {high}");
    }

    /// A stage whose recording is `seconds` of a tone at `hz`, written to a
    /// file of its own.
    fn of_a_tone(name: &str, hz: f64, seconds: f64, def: GrainDef) -> Granular {
        let sr = 48_000u32;
        let path = std::env::temp_dir().join(format!("weresocool_grain_{name}_{}.wav", std::process::id()));
        let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut out = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..(seconds * sr as f64) as usize {
            out.write_sample((2.0 * PI * hz * i as f64 / sr as f64).sin() as f32).unwrap();
        }
        out.finalize().unwrap();
        let stage = Granular::new(GrainDef { file: Some(path.to_string_lossy().into_owned()), root_hz: 100.0, ..def }, sr as f64);
        let _ = std::fs::remove_file(&path);
        stage
    }

    fn note(freq: f64, len: usize) -> NoteEvent {
        NoteEvent { offset: 0, len, freq, gain: 1.0, key: None, bend: 0.0 }
    }

    #[test]
    fn a_note_is_a_cloud_of_the_recording_tuned_by_the_note() {
        let sr = 48_000.0;
        let mut g = of_a_tone("tuned", 200.0, 2.0, def(4.0, 20.0, 1.0));
        g.notes(0, &[(0, note(150.0, 48_000))]);
        let (mut l, mut r) = (vec![1.0; 48_000], vec![1.0; 48_000]);
        g.process(&mut l, &mut r, 0, 0);
        let body = &l[12_000..36_000];
        let zc = zero_crossings(body) as f64 / (body.len() as f64 / sr);
        assert!(zc > 500.0 && zc < 700.0, "a 200 Hz recording under a note a fifth up is 300 Hz: crossings/s {zc}");
    }

    #[test]
    fn with_no_note_a_recording_is_silent_and_what_came_in_is_not_heard() {
        let mut g = of_a_tone("silent", 200.0, 1.0, def(2.0, 20.0, 1.0));
        let (mut l, mut r) = (vec![1.0; 4800], vec![1.0; 4800]);
        g.process(&mut l, &mut r, 0, 0);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }

    #[test]
    fn a_cloud_stops_making_grains_when_its_note_ends() {
        let mut g = of_a_tone("ends", 200.0, 2.0, def(4.0, 40.0, 1.0));
        g.notes(0, &[(0, note(100.0, 24_000))]);
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        g.process(&mut l, &mut r, 0, 0);
        assert!(l[..24_000].iter().any(|x| x.abs() > 0.1));
        assert!(l[30_000..].iter().all(|x| *x == 0.0), "the last grain is over a grain's length after the note");
    }

    #[test]
    fn the_same_piece_is_the_same_cloud_whatever_the_block_size() {
        let chosen = GrainDef { spray: Signal::constant(9600.0), spread: Signal::constant(1.0), jitter: Signal::constant(0.5), reverse: Signal::constant(0.5), ..def(3.0, 60.0, 1.0) };
        let render = |name: &str, block: usize| {
            let mut g = of_a_tone(name, 200.0, 2.0, chosen.clone());
            g.notes(0, &[(0, note(100.0, 24_000))]);
            let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
            for at in (0..24_000).step_by(block) {
                g.process(&mut l[at..at + block], &mut r[at..at + block], at as u64, at as u64);
            }
            (l, r)
        };
        let (whole, blocks) = (render("whole", 24_000), render("blocks", 480));
        assert_eq!(whole, blocks);
        assert!(whole.0 != whole.1, "spread puts the grains on different sides");
    }

    fn sine(n: usize, hz: f64) -> Vec<f64> {
        (0..n).map(|i| (2.0 * PI * hz * i as f64 / 48_000.0).sin()).collect()
    }

    fn zero_crossings(x: &[f64]) -> usize {
        x.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count()
    }

    #[test]
    fn pitch_two_plays_an_octave_up() {
        let sr = 48_000.0;
        let n = 96_000;
        // long grains, dense enough to always have one sounding
        let mut g = Granular::new(def(9600.0, 20.0, 2.0), sr);
        let mut l = sine(n, 100.0);
        let mut r = l.clone();
        g.process(&mut l, &mut r, 0, 0);
        let tail = &l[48_000..];
        let zc = zero_crossings(tail) as f64 / (tail.len() as f64 / sr);
        // 200 Hz has ~400 crossings per second; allow window smearing
        assert!(zc > 300.0 && zc < 500.0, "crossings/s {zc}");
    }

    #[test]
    fn a_fast_grain_does_not_run_past_the_head() {
        // at pitch 2 a grain reads twice its length of buffer; if it started
        // only one length back it would read silence for its second half
        let sr = 48_000.0;
        let n = 96_000;
        let mut g = Granular::new(def(4800.0, 20.0, 2.0), sr);
        let mut l = sine(n, 100.0);
        let mut r = l.clone();
        let e_in: f64 = l[48_000..].iter().map(|x| x * x).sum();
        g.process(&mut l, &mut r, 0, 0);
        let e_out: f64 = l[48_000..].iter().map(|x| x * x).sum();
        assert!(e_out > 0.5 * e_in, "in {e_in} out {e_out}");
    }

    #[test]
    fn frozen_buffer_keeps_playing_after_input_stops() {
        let sr = 48_000.0;
        let mut d = def(4800.0, 20.0, 1.0);
        let mut g = Granular::new(d.clone(), sr);
        let mut l = sine(48_000, 220.0);
        let mut r = l.clone();
        g.process(&mut l, &mut r, 0, 0);
        d.freeze = Signal::constant(1.0);
        g.set_kind(&FxKind::Grain(d));
        let mut l2 = vec![0.0; 48_000];
        let mut r2 = vec![0.0; 48_000];
        g.process(&mut l2, &mut r2, 48_000, 48_000);
        let energy: f64 = l2[24_000..].iter().map(|x| x * x).sum();
        assert!(energy > 1.0, "still sounding while frozen: {energy}");
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let sr = 48_000.0;
        let mut d = def(2400.0, 30.0, -1.0);
        d.spray = Signal::constant(9600.0);
        let n = 24_000;
        let input: Vec<f64> = (0..n).map(|i| ((i * 7919) % 101) as f64 / 50.0 - 1.0).collect();
        let render = |block: usize| {
            let mut g = Granular::new(d.clone(), sr);
            let mut l = input.clone();
            let mut r = input.clone();
            let mut at = 0;
            while at < n {
                let end = (at + block).min(n);
                g.process(&mut l[at..end], &mut r[at..end], at as u64, at as u64);
                at = end;
            }
            l
        };
        let a = render(128);
        let b = render(n);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
