//! `Plugin` — a stage on the bus that is somebody else's instrument or
//! effect: an Audio Unit, hosted in process.
//!
//! An instrument (`aumu`) hears NOTES, not audio: every note of every voice
//! routed into the stage arrives as a [`NoteEvent`], is turned into MIDI, and
//! what the unit plays replaces what the voices sent. An effect (`aufx`,
//! `aumf`) hears the audio like any other stage, and the notes as well.
//!
//! Pitch: a note is the nearest MIDI key plus a pitch bend on its own
//! channel (the MPE arrangement: channels 2..16 in rotation), so a ratio
//! lands where it was written on any unit that honours bend. `key` pins
//! every note to one MIDI key instead, which is what a drum pad wants.
//!
//! State: a unit's whole setting is one property list, the same thing a
//! host saves as an `.aupreset`. `state` names that file beside the piece;
//! [`edit`] opens the unit's own window, plays it through the speakers, and
//! writes the file when the window closes.
//!
//! A piece's setting is its own. `state: "kit"` is where the piece starts
//! from: `kit.aupreset` beside it, which any number of pieces may name.
//! What a piece changes is kept for that piece alone, in
//! `.kintaro/plugins/` beside it, and is what it plays from then on; the file it started
//! from is not written. A name written with its ending
//! (`"kit.aupreset"`) is that one file and no other, read and written.
//!
//! One unit per `(name, state)`: instances live in a registry for the life
//! of the process, so a re-parse or a quiet stretch does not reload a model.

use super::{Effect, FxKind, Signal};
use serde::{Deserialize, Serialize};

/// The stage as the bus sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginDef {
    /// The unit's name, or part of it, any case: `"Neutone Terra"`.
    pub name: String,
    /// The state file, already resolved to a path; `None` is the unit as it
    /// comes up.
    pub state: Option<String>,
    /// Pin every note from this place in the piece to one MIDI key.
    pub key: Option<u8>,
    /// The unit's bend range in semitones; 0 sends no bend.
    pub bend: f64,
    /// The stage's output level, after the unit.
    pub level: Signal,
    /// The unit's own parameters by key (see [`param_key`]), in the unit's
    /// own range.
    #[serde(default)]
    pub params: Vec<(String, Signal)>,
}

/// A parameter's name as a key: lower case, `_` for every run of anything
/// that is not a letter or a digit. `Pad 1 X` is `pad_1_x`.
pub fn param_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_alphanumeric() {
            key.extend(c.to_lowercase());
        } else if !key.ends_with('_') && !key.is_empty() {
            key.push('_');
        }
    }
    key.trim_end_matches('_').to_string()
}

/// One of a unit's own parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub key: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub value: f32,
    /// A host may set it: not a meter, not a readout.
    pub writable: bool,
}

/// How a note moves while it sounds: what a stage that is the note's sound
/// follows, so that the note bends, swells, slides and fades as any other.
#[derive(Debug, Clone, PartialEq)]
pub struct Follow {
    /// The waves on the note's frequency (in Hz, added) and on its gain (a
    /// factor, 1 + the wave).
    pub moves: Vec<crate::modulation::ModDef>,
    /// The samples it comes up over, from the level of the note before,
    /// and the samples it dies away over when a silence follows.
    pub attack: f64,
    pub decay: f64,
    pub silence_next: bool,
    /// How long the notes before and after it are, in samples; 0 for a
    /// silence.
    pub beside: (usize, usize),
    /// The samples it slides in over from the note its voice played last.
    pub glide: usize,
    pub voice: usize,
    /// For a note that plays a recording: its side, and whether it is
    /// played backwards.
    pub pan: f64,
    pub backwards: bool,
}

/// One note for a plugin, positioned in samples from the start of the audio
/// it rides with.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteEvent {
    pub offset: usize,
    /// How long the note is held, in samples.
    pub len: usize,
    pub freq: f64,
    /// Linear gain, 1 = full velocity.
    pub gain: f64,
    /// Pin the note to this MIDI key, whatever its frequency.
    pub key: Option<u8>,
    /// The unit's bend range in semitones; 0 sends no bend.
    pub bend: f64,
    /// How the note moves while it sounds, for a stage that follows it.
    pub follow: Option<std::sync::Arc<Follow>>,
}

impl NoteEvent {
    /// `(key, bend)`: the MIDI key and the 14-bit bend that reach `freq`.
    pub fn midi(&self) -> (u8, u16) {
        if let Some(k) = self.key {
            return (k.min(127), 8192);
        }
        let exact = 69.0 + 12.0 * (self.freq / 440.0).log2();
        let key = exact.round().clamp(0.0, 127.0);
        let bend = if self.bend > 0.0 {
            (8192.0 + (exact - key) / self.bend * 8192.0).round().clamp(0.0, 16383.0) as u16
        } else {
            8192
        };
        (key as u8, bend)
    }

    pub fn velocity(&self) -> u8 {
        (self.gain.clamp(0.0, 1.0).sqrt() * 127.0).round().clamp(1.0, 127.0) as u8
    }
}

/// Where a relative `state` path is looked for: the piece's own directory.
static STATE_DIR: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);

/// The file name of the piece being read, when there is one: what its own
/// settings are kept under.
static STATE_PIECE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The file each piece's own setting started from, by where its own is kept.
static STARTED_FROM: std::sync::Mutex<Vec<(std::path::PathBuf, std::path::PathBuf)>> = std::sync::Mutex::new(Vec::new());

pub fn set_state_dir(dir: &std::path::Path) {
    if let Ok(mut d) = STATE_DIR.write() {
        *d = Some(dir.to_path_buf());
    }
    if let Ok(mut piece) = STATE_PIECE.write() {
        *piece = None;
    }
}

/// States are looked for beside `piece`, and what it changes is its own.
pub fn set_state_piece(piece: &std::path::Path) {
    let dir = piece.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
    set_state_dir(&dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()));
    if let Ok(mut name) = STATE_PIECE.write() {
        *name = piece.file_name().map(|n| n.to_string_lossy().into_owned());
    }
}

/// The file the setting kept at `own` started from, when it is a piece's
/// own: read until the piece has changed something.
pub fn started_from(own: &std::path::Path) -> Option<std::path::PathBuf> {
    STARTED_FROM.lock().ok()?.iter().find(|(kept, _)| kept == own).map(|(_, from)| from.clone())
}

/// The piece's own directory, once a piece has been read.
pub fn state_dir() -> Option<std::path::PathBuf> {
    STATE_DIR.read().ok().and_then(|d| d.clone())
}

/// Where the setting a piece names is kept. In `piece.socool`, `"kit"` is
/// `<piece dir>/.kintaro/plugins/piece.socool/kit.aupreset`, the piece's own,
/// started from `<piece dir>/kit.aupreset` (see [`started_from`]). With no
/// piece being read, or a name written with its ending, it is the file
/// named and nothing else.
pub fn state_path(name: &str) -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(name);
    let named_whole = p.extension().is_some();
    if !named_whole {
        p.set_extension("aupreset");
    }
    let dir = STATE_DIR.read().ok().and_then(|d| d.clone());
    if let (true, Some(dir)) = (p.is_relative(), &dir) {
        p = dir.join(p);
    }
    let piece = STATE_PIECE.read().ok().and_then(|piece| piece.clone());
    let (false, Some(dir), Some(piece), Some(state)) = (named_whole, dir, piece, p.file_name()) else { return p };
    let own = dir.join(".kintaro").join("plugins").join(piece).join(state);
    if let Ok(mut all) = STARTED_FROM.lock() {
        all.retain(|(kept, _)| *kept != own);
        all.push((own.clone(), p));
    }
    own
}

/// Load the unit for `(name, state)` now, off the audio thread, so the first
/// note that reaches it does not wait for a model to be read.
pub fn preload(name: &str, state: Option<&str>, sample_rate: f64) -> bool {
    host::open(name, state, sample_rate).is_some()
}

const CHUNK: usize = 1024;

/// A running plugin stage.
pub struct PluginFx {
    def: PluginDef,
    sample_rate: f64,
    host: Option<std::sync::Arc<std::sync::Mutex<host::Unit>>>,
    /// MIDI still to send: `(piece sample, status, data1, data2)`, in order.
    pending: Vec<(u64, u8, u8, u8)>,
    /// Where the last block ended; a jump means the piece was moved.
    expect: Option<u64>,
    next_channel: u8,
    /// For each written parameter: the unit's id for it, its range, and
    /// the value last sent.
    sent: Vec<Option<(u32, f32, f32, f32)>>,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl std::fmt::Debug for PluginFx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginFx").field("def", &self.def).field("loaded", &self.host.is_some()).finish()
    }
}

impl PluginFx {
    pub fn new(def: PluginDef, sample_rate: f64) -> Self {
        let host = host::open(&def.name, def.state.as_deref(), sample_rate);
        let mut fx = PluginFx { def, sample_rate, host, pending: Vec::new(), expect: None, next_channel: 1, sent: Vec::new(), l: vec![0.0; CHUNK], r: vec![0.0; CHUNK] };
        fx.find_params();
        fx
    }

    /// Match each written key to one of the unit's parameters; a key the
    /// unit does not have is said once and then ignored.
    fn find_params(&mut self) {
        let known = match &self.host {
            Some(h) => h.lock().map(|u| u.params()).unwrap_or_default(),
            None => Vec::new(),
        };
        self.sent = self
            .def
            .params
            .iter()
            .map(|(key, _)| {
                let found = known.iter().find(|p| p.key == *key).or_else(|| key.strip_prefix(UNIT_PREFIX).and_then(|own| known.iter().find(|p| p.key == own)));
                if found.is_none() && self.host.is_some() {
                    eprintln!("Plugin: `{}` has no parameter `{key}` (kintaro plugin \"{}\" lists them)", self.def.name, self.def.name);
                }
                found.map(|p| (p.id, p.min, p.max, f32::NAN))
            })
            .collect();
        let ids: Vec<u32> = self.sent.iter().flatten().map(|s| s.0).collect();
        host::driven(&self.def.name, self.def.state.as_deref(), self.sample_rate, &ids);
    }

    fn send_params(&mut self, unit: &mut host::Unit, at: u64, note_at: u64) {
        for (i, (_, signal)) in self.def.params.iter().enumerate() {
            if let Some((id, min, max, last)) = self.sent[i].as_mut() {
                let v = (signal.at(at, note_at, self.sample_rate) as f32).clamp(*min, *max);
                if v != *last {
                    unit.set_param(*id, v);
                    *last = v;
                }
            }
        }
    }

    fn silence_all(&mut self) {
        self.pending.clear();
        if let Some(h) = &self.host {
            if let Ok(mut u) = h.lock() {
                for ch in 0..16u8 {
                    u.midi(0xB0 | ch, 123, 0, 0);
                    u.midi(0xB0 | ch, 120, 0, 0);
                }
            }
        }
    }
}

impl Effect for PluginFx {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Plugin(def) = kind {
            if def.level != self.def.level {
                self.def.level = def.level.clone();
            }
            if !def.params.is_empty() && def.params != self.def.params {
                let same_keys = def.params.len() == self.def.params.len() && def.params.iter().zip(&self.def.params).all(|(a, b)| a.0 == b.0);
                self.def.params = def.params.clone();
                if !same_keys {
                    self.find_params();
                }
            }
        }
    }

    fn notes(&mut self, start_sample: u64, events: &[(usize, NoteEvent)]) {
        for (at, ev) in events {
            let on = start_sample + *at as u64;
            let (key, bend) = ev.midi();
            let ch = if ev.key.is_some() || ev.bend <= 0.0 {
                0
            } else {
                let c = self.next_channel;
                self.next_channel = if c >= 15 { 1 } else { c + 1 };
                self.pending.push((on, 0xE0 | c, (bend & 0x7f) as u8, (bend >> 7) as u8));
                c
            };
            self.pending.push((on, 0x90 | ch, key, ev.velocity()));
            self.pending.push((on + ev.len.max(1) as u64, 0x80 | ch, key, 0));
        }
        self.pending.sort_by_key(|e| (e.0, e.1 & 0xF0 == 0x90));
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        if self.expect.is_some_and(|e| e != start_sample) {
            self.silence_all();
        }
        self.expect = Some(start_sample + l.len() as u64);
        let Some(host) = self.host.clone() else {
            l.fill(0.0);
            r.fill(0.0);
            return;
        };
        let Ok(mut unit) = host.lock() else { return };
        let mut at = 0usize;
        while at < l.len() {
            let n = (l.len() - at).min(CHUNK);
            let chunk_start = start_sample + at as u64;
            let due = self.pending.iter().take_while(|e| e.0 < chunk_start + n as u64).count();
            for (when, status, d1, d2) in self.pending.drain(..due) {
                unit.midi(status, d1, d2, when.saturating_sub(chunk_start) as u32);
            }
            self.send_params(&mut unit, chunk_start, note_start + at as u64);
            for i in 0..n {
                self.l[i] = l[at + i] as f32;
                self.r[i] = r[at + i] as f32;
            }
            unit.render(&mut self.l[..n], &mut self.r[..n]);
            for i in 0..n {
                let g = self.def.level.at(chunk_start + i as u64, note_start + (at + i) as u64, self.sample_rate);
                l[at + i] = self.l[i] as f64 * g;
                r[at + i] = self.r[i] as f64 * g;
            }
            at += n;
        }
    }
}

pub use host::{edit, forget_touch, forget_touches, learn, list, params, rack, range_of, show_window, tend_windows, touched};

/// A key the stage keeps for itself (`key`, `bend`, `level`, …) reaches the
/// unit's parameter of the same name with this in front: `unit_level`.
pub const UNIT_PREFIX: &str = "unit_";

/// A parameter somebody moved in the unit's own window and the piece does
/// not write: where it was when the window opened, and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Touch {
    /// The unit, as [`RackEntry::id`].
    pub unit: u64,
    pub key: String,
    pub label: String,
    pub from: f32,
    pub to: f32,
    pub min: f32,
    pub max: f32,
}

/// Let a knob on a unit's parameter take the unit's own range when the
/// piece writes none. Call once, before a piece is read.
pub fn knob_ranges_from_units() {
    weresocool_ast::control::set_unit_ranges(range_of);
}

/// One loaded unit, as a rack shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RackEntry {
    /// Names the unit to [`show_window`].
    pub id: u64,
    pub name: String,
    /// Where its setting is kept; `None` and what is changed in its window
    /// lasts only as long as the program.
    pub state: Option<String>,
    pub window_open: bool,
    /// Listening for what is moved in its window (see [`learn`]).
    pub learning: bool,
}

#[cfg(target_os = "macos")]
#[path = "host_macos.rs"]
mod host;

#[cfg(not(target_os = "macos"))]
#[path = "host_stub.rs"]
mod host;

#[cfg(test)]
mod tests {
    use super::*;

    fn note(freq: f64, key: Option<u8>, bend: f64) -> NoteEvent {
        NoteEvent { offset: 0, len: 100, freq, gain: 1.0, key, bend, follow: None }
    }

    #[test]
    fn a_tempered_pitch_is_its_key_with_no_bend() {
        assert_eq!(note(440.0, None, 2.0).midi(), (69, 8192));
        assert_eq!(note(220.0, None, 2.0).midi(), (57, 8192));
    }

    /// 3/2 above A is 2 cents above the tempered E: bent up, a little.
    #[test]
    fn a_ratio_is_the_nearest_key_bent_to_it() {
        let (key, bend) = note(660.0, None, 2.0).midi();
        assert_eq!(key, 76);
        let cents = (bend as f64 - 8192.0) / 8192.0 * 200.0;
        assert!((cents - 1.955).abs() < 0.05, "{cents}");
    }

    #[test]
    fn a_parameter_name_is_a_key() {
        assert_eq!(param_key("Pad 1 X"), "pad_1_x");
        assert_eq!(param_key("FX A Pre-Delay"), "fx_a_pre_delay");
        assert_eq!(param_key("Out Drive (dB)"), "out_drive_db");
    }

    #[test]
    fn a_pinned_key_ignores_the_pitch() {
        assert_eq!(note(1234.5, Some(36), 2.0).midi(), (36, 8192));
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;

    #[test]
    fn a_piece_s_setting_is_its_own_and_starts_from_the_one_it_names() {
        let folder = std::env::temp_dir().join("weresocool_plugin_state_test");
        let _ = std::fs::create_dir_all(&folder);
        let folder = folder.canonicalize().unwrap();
        set_state_piece(&folder.join("song.socool"));
        let own = state_path("kit");
        assert_eq!(own, folder.join(".kintaro/plugins/song.socool/kit.aupreset"));
        assert_eq!(started_from(&own), Some(folder.join("kit.aupreset")));
        assert_eq!(state_path("../drums/kit"), folder.join(".kintaro/plugins/song.socool/kit.aupreset"), "wherever it starts from, it is kept with the piece");
        assert_eq!(started_from(&own), Some(folder.join("../drums/kit.aupreset")));
        assert_eq!(state_path("kit.aupreset"), folder.join("kit.aupreset"), "a file named whole is that file");
        set_state_piece(&folder.join("other.socool"));
        assert_ne!(state_path("kit"), own, "another piece has its own");
        set_state_dir(&folder);
        assert_eq!(state_path("kit"), folder.join("kit.aupreset"), "with no piece, the file named");
    }
}
