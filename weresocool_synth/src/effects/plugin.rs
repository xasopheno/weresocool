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

/// One note for a plugin, positioned in samples from the start of the audio
/// it rides with.
#[derive(Debug, Clone, Copy, PartialEq)]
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

pub fn set_state_dir(dir: &std::path::Path) {
    if let Ok(mut d) = STATE_DIR.write() {
        *d = Some(dir.to_path_buf());
    }
}

/// The piece's own directory, once a piece has been read.
pub fn state_dir() -> Option<std::path::PathBuf> {
    STATE_DIR.read().ok().and_then(|d| d.clone())
}

/// `"kit"` → `<piece dir>/kit.aupreset`.
pub fn state_path(name: &str) -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(name);
    if p.extension().is_none() {
        p.set_extension("aupreset");
    }
    if p.is_relative() {
        if let Some(dir) = STATE_DIR.read().ok().and_then(|d| d.clone()) {
            p = dir.join(p);
        }
    }
    p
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
mod host {
    //! The Audio Unit side: plain C calls into AudioToolbox, nothing else.
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::os::raw::c_char;
    use std::sync::{Arc, Mutex, OnceLock};

    type OSStatus = i32;
    type Au = *mut c_void;
    type Id = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Desc { ty: u32, sub: u32, manu: u32, flags: u32, mask: u32 }

    #[repr(C)]
    struct Asbd { rate: f64, id: u32, flags: u32, bpp: u32, fpp: u32, bpf: u32, ch: u32, bits: u32, res: u32 }

    #[repr(C)]
    #[derive(Default)]
    struct Smpte { a: i16, b: i16, c: u32, d: u32, e: u32, h: i16, m: i16, s: i16, f: i16 }

    #[repr(C)]
    #[derive(Default)]
    struct Stamp { sample: f64, host: u64, rate: f64, word: u64, smpte: Smpte, flags: u32, res: u32 }

    #[repr(C)]
    struct Buf { ch: u32, bytes: u32, data: *mut c_void }

    #[repr(C)]
    struct BufList { n: u32, bufs: [Buf; 2] }

    #[repr(C)]
    struct Callback { func: extern "C" fn(*mut c_void, *mut u32, *const Stamp, u32, u32, *mut BufList) -> OSStatus, refcon: *mut c_void }

    #[repr(C)]
    struct RawParamInfo {
        name: [c_char; 52],
        unit_name: *const c_void,
        clump: u32,
        cf_name: *const c_void,
        unit: u32,
        min: f32,
        max: f32,
        default: f32,
        flags: u32,
    }

    #[repr(C)]
    struct Connection { source: Au, source_out: u32, dest_in: u32 }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size { w: f64, h: f64 }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect { x: f64, y: f64, w: f64, h: f64 }

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioComponentFindNext(after: *mut c_void, desc: *const Desc) -> *mut c_void;
        fn AudioComponentGetDescription(comp: *mut c_void, desc: *mut Desc) -> OSStatus;
        fn AudioComponentCopyName(comp: *mut c_void, name: *mut *const c_void) -> OSStatus;
        fn AudioComponentInstanceNew(comp: *mut c_void, out: *mut Au) -> OSStatus;
        fn AudioUnitInitialize(au: Au) -> OSStatus;
        fn AudioUnitSetProperty(au: Au, id: u32, scope: u32, el: u32, data: *const c_void, size: u32) -> OSStatus;
        fn AudioUnitGetPropertyInfo(au: Au, id: u32, scope: u32, el: u32, size: *mut u32, writable: *mut u8) -> OSStatus;
        fn AudioUnitGetParameter(au: Au, id: u32, scope: u32, el: u32, value: *mut f32) -> OSStatus;
        fn AudioUnitSetParameter(au: Au, id: u32, scope: u32, el: u32, value: f32, offset: u32) -> OSStatus;
        fn AudioUnitGetProperty(au: Au, id: u32, scope: u32, el: u32, data: *mut c_void, size: *mut u32) -> OSStatus;
        fn AudioUnitRender(au: Au, flags: *mut u32, stamp: *const Stamp, bus: u32, frames: u32, data: *mut BufList) -> OSStatus;
        fn MusicDeviceMIDIEvent(au: Au, status: u32, d1: u32, d2: u32, offset: u32) -> OSStatus;
        fn AudioOutputUnitStart(au: Au) -> OSStatus;
        fn AudioOutputUnitStop(au: Au) -> OSStatus;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, len: isize, enc: u32) -> u8;
        fn CFRelease(o: *const c_void);
        fn CFPropertyListCreateData(alloc: *const c_void, plist: *const c_void, format: isize, opts: usize, err: *mut c_void) -> *const c_void;
        fn CFPropertyListCreateWithData(alloc: *const c_void, data: *const c_void, opts: usize, format: *mut isize, err: *mut c_void) -> *const c_void;
        fn CFDataCreate(alloc: *const c_void, bytes: *const u8, len: isize) -> *const c_void;
        fn CFDataGetLength(d: *const c_void) -> isize;
        fn CFDataGetBytePtr(d: *const c_void) -> *const u8;
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
    }

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
    }

    /// `kAudioUnitParameterFlag_IsWritable` and `_MeterReadOnly`.
    const FLAG_WRITABLE: u32 = 1 << 31;
    const FLAG_METER: u32 = 1 << 15;

    const fn fourcc(s: &[u8; 4]) -> u32 {
        ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
    }

    const INSTRUMENT: u32 = fourcc(b"aumu");
    const MUSIC_EFFECT: u32 = fourcc(b"aumf");
    const EFFECT: u32 = fourcc(b"aufx");
    const SCOPE_GLOBAL: u32 = 0;
    const SCOPE_INPUT: u32 = 1;
    const SCOPE_OUTPUT: u32 = 2;
    const PROP_CLASS_INFO: u32 = 0;
    const PROP_PARAMETER_LIST: u32 = 3;
    const PROP_PARAMETER_INFO: u32 = 4;
    const PROP_MAKE_CONNECTION: u32 = 1;
    const PROP_STREAM_FORMAT: u32 = 8;
    const PROP_MAX_FRAMES: u32 = 14;
    const PROP_RENDER_CALLBACK: u32 = 23;
    const PROP_COCOA_UI: u32 = 31;

    fn cf_string(s: *const c_void) -> String {
        if s.is_null() {
            return String::new();
        }
        let mut buf = [0 as c_char; 512];
        unsafe {
            CFStringGetCString(s, buf.as_mut_ptr(), 512, 0x0800_0100);
            std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }

    fn format(rate: f64) -> Asbd {
        Asbd { rate, id: fourcc(b"lpcm"), flags: 1 | 8 | 32, bpp: 4, fpp: 1, bpf: 4, ch: 2, bits: 32, res: 0 }
    }

    /// Every instrument and effect installed: `(name, is an instrument)`.
    pub fn list() -> Vec<(String, bool)> {
        components().into_iter().map(|(name, ty, _)| (name, ty == INSTRUMENT)).collect()
    }

    fn components() -> Vec<(String, u32, usize)> {
        let mut out = Vec::new();
        let any = Desc::default();
        let mut comp = std::ptr::null_mut();
        loop {
            comp = unsafe { AudioComponentFindNext(comp, &any) };
            if comp.is_null() {
                break;
            }
            let mut d = Desc::default();
            unsafe { AudioComponentGetDescription(comp, &mut d) };
            if ![INSTRUMENT, MUSIC_EFFECT, EFFECT].contains(&d.ty) {
                continue;
            }
            let mut name: *const c_void = std::ptr::null();
            unsafe { AudioComponentCopyName(comp, &mut name) };
            let text = cf_string(name);
            if !name.is_null() {
                unsafe { CFRelease(name) };
            }
            out.push((text, d.ty, comp as usize));
        }
        out
    }

    /// The component whose name is `name`, or else the first that contains
    /// it, any case. A unit's full name is `Maker: Unit`.
    /// The unit a written name means. Case and punctuation do not count
    /// (`prol2` is `FabFilter: Pro-L 2`): the unit of exactly that name, or
    /// else the shortest name that holds it.
    fn find(name: &str) -> Option<(String, u32, usize)> {
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let want = plain(name);
        let all = components();
        let exact = all.iter().find(|(n, _, _)| plain(n) == want || n.split(": ").last().map(plain).as_deref() == Some(want.as_str()));
        let mut holding: Vec<_> = all.iter().filter(|(n, _, _)| !want.is_empty() && plain(n).contains(&want)).collect();
        holding.sort_by_key(|(n, _, _)| n.len());
        if exact.is_none() && holding.len() > 1 {
            let names: Vec<&str> = holding.iter().take(6).map(|(n, _, _)| n.as_str()).collect();
            eprintln!("Plugin: `{name}` could be any of {}; taking `{}`", names.join(", "), names[0]);
        }
        exact.or(holding.first().copied()).cloned()
    }

    /// What an effect is fed: the block the bus handed us, read back by the
    /// unit when it pulls its input.
    struct Feed { l: Vec<f32>, r: Vec<f32>, n: usize }

    extern "C" fn pull(refcon: *mut c_void, _flags: *mut u32, _stamp: *const Stamp, _bus: u32, frames: u32, data: *mut BufList) -> OSStatus {
        let feed = unsafe { &*(refcon as *const Feed) };
        let list = unsafe { &mut *data };
        let n = (frames as usize).min(feed.n);
        for (i, src) in [&feed.l, &feed.r].iter().enumerate() {
            if i < list.n as usize && !list.bufs[i].data.is_null() {
                let dst = unsafe { std::slice::from_raw_parts_mut(list.bufs[i].data as *mut f32, frames as usize) };
                dst[..n].copy_from_slice(&src[..n]);
                dst[n..].fill(0.0);
            }
        }
        0
    }

    /// A unit may answer a render in buffers of its own instead of the ones
    /// it was handed (the list's pointers come back changed): copy those
    /// into `ours`.
    fn adopt_answer(list: &BufList, ours: [&mut [f32]; 2]) {
        for (i, out) in ours.into_iter().enumerate() {
            let theirs = list.bufs[i].data as *const f32;
            if !theirs.is_null() && theirs != out.as_ptr() {
                out.copy_from_slice(unsafe { std::slice::from_raw_parts(theirs, out.len()) });
            }
        }
    }

    /// One loaded unit.
    pub struct Unit {
        au: Au,
        full_name: String,
        instrument: bool,
        feed: Box<Feed>,
        clock: f64,
    }

    unsafe impl Send for Unit {}

    impl Unit {
        fn new(name: &str, rate: f64) -> Result<Unit, String> {
            let (full, ty, comp) = find(name).ok_or_else(|| format!("no Audio Unit named `{name}` is installed"))?;
            let mut au: Au = std::ptr::null_mut();
            let st = unsafe { AudioComponentInstanceNew(comp as *mut c_void, &mut au) };
            if st != 0 || au.is_null() {
                return Err(format!("`{full}` would not open ({st})"));
            }
            let instrument = ty == INSTRUMENT;
            let mut unit = Unit { au, full_name: full.clone(), instrument, feed: Box::new(Feed { l: vec![0.0; super::CHUNK], r: vec![0.0; super::CHUNK], n: 0 }), clock: 0.0 };
            let fmt = format(rate);
            let size = std::mem::size_of::<Asbd>() as u32;
            unsafe {
                AudioUnitSetProperty(au, PROP_STREAM_FORMAT, SCOPE_OUTPUT, 0, &fmt as *const _ as *const c_void, size);
                if !instrument {
                    AudioUnitSetProperty(au, PROP_STREAM_FORMAT, SCOPE_INPUT, 0, &fmt as *const _ as *const c_void, size);
                    let cb = Callback { func: pull, refcon: &mut *unit.feed as *mut Feed as *mut c_void };
                    AudioUnitSetProperty(au, PROP_RENDER_CALLBACK, SCOPE_INPUT, 0, &cb as *const _ as *const c_void, std::mem::size_of::<Callback>() as u32);
                }
                let max = super::CHUNK as u32;
                AudioUnitSetProperty(au, PROP_MAX_FRAMES, SCOPE_GLOBAL, 0, &max as *const _ as *const c_void, 4);
                let st = AudioUnitInitialize(au);
                if st != 0 {
                    return Err(format!("`{full}` would not start ({st})"));
                }
            }
            Ok(unit)
        }

        /// Every parameter the unit has, with its value now.
        pub fn params(&self) -> Vec<super::ParamInfo> {
            let (mut size, mut writable) = (0u32, 0u8);
            unsafe { AudioUnitGetPropertyInfo(self.au, PROP_PARAMETER_LIST, SCOPE_GLOBAL, 0, &mut size, &mut writable) };
            let mut ids = vec![0u32; size as usize / 4];
            unsafe { AudioUnitGetProperty(self.au, PROP_PARAMETER_LIST, SCOPE_GLOBAL, 0, ids.as_mut_ptr() as *mut c_void, &mut size) };
            ids.into_iter()
                .map(|id| {
                    let mut raw: RawParamInfo = unsafe { std::mem::zeroed() };
                    let mut sz = std::mem::size_of::<RawParamInfo>() as u32;
                    let mut value = 0f32;
                    unsafe {
                        AudioUnitGetProperty(self.au, PROP_PARAMETER_INFO, SCOPE_GLOBAL, id, &mut raw as *mut _ as *mut c_void, &mut sz);
                        AudioUnitGetParameter(self.au, id, SCOPE_GLOBAL, 0, &mut value);
                    }
                    let name = cf_string(raw.cf_name);
                    super::ParamInfo { id, key: super::param_key(&name), name, min: raw.min, max: raw.max, default: raw.default, value, writable: raw.flags & FLAG_WRITABLE != 0 && raw.flags & FLAG_METER == 0 }
                })
                .collect()
        }

        pub fn set_param(&mut self, id: u32, value: f32) {
            unsafe { AudioUnitSetParameter(self.au, id, SCOPE_GLOBAL, 0, value, 0) };
        }

        pub fn midi(&mut self, status: u8, d1: u8, d2: u8, offset: u32) {
            unsafe { MusicDeviceMIDIEvent(self.au, status as u32, d1 as u32, d2 as u32, offset) };
        }

        /// Render one block in place: `l`/`r` hold the input (an effect
        /// reads it) and come back holding the unit's output.
        pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            let n = l.len();
            if !self.instrument {
                self.feed.l[..n].copy_from_slice(l);
                self.feed.r[..n].copy_from_slice(r);
                self.feed.n = n;
            }
            let stamp = Stamp { sample: self.clock, flags: 1, ..Default::default() };
            let mut list = BufList { n: 2, bufs: [
                Buf { ch: 1, bytes: (n * 4) as u32, data: l.as_mut_ptr() as *mut c_void },
                Buf { ch: 1, bytes: (n * 4) as u32, data: r.as_mut_ptr() as *mut c_void },
            ] };
            let mut flags = 0u32;
            let st = unsafe { AudioUnitRender(self.au, &mut flags, &stamp, 0, n as u32, &mut list) };
            self.clock += n as f64;
            if st != 0 {
                l.fill(0.0);
                r.fill(0.0);
                return;
            }
            adopt_answer(&list, [l, r]);
        }

        fn load_state(&mut self, path: &std::path::Path) -> Result<(), String> {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            unsafe {
                let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
                let plist = CFPropertyListCreateWithData(std::ptr::null(), data, 0, std::ptr::null_mut(), std::ptr::null_mut());
                CFRelease(data);
                if plist.is_null() {
                    return Err(format!("{} is not a saved Audio Unit state", path.display()));
                }
                let st = AudioUnitSetProperty(self.au, PROP_CLASS_INFO, SCOPE_GLOBAL, 0, &plist as *const _ as *const c_void, 8);
                CFRelease(plist);
                if st != 0 {
                    return Err(format!("the unit refused the state in {} ({st})", path.display()));
                }
            }
            Ok(())
        }

        fn save_state(&self, path: &std::path::Path) -> Result<(), String> {
            save_state_of(self.au, path)
        }
    }

    fn save_state_of(au: Au, path: &std::path::Path) -> Result<(), String> {
        let bytes = state_of(au)?;
        if std::fs::read(path).is_ok_and(|on_disk| on_disk == bytes) {
            return Ok(());
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn state_of(au: Au) -> Result<Vec<u8>, String> {
        {
            unsafe {
                let mut state: *const c_void = std::ptr::null();
                let mut size = 8u32;
                let st = AudioUnitGetProperty(au, PROP_CLASS_INFO, SCOPE_GLOBAL, 0, &mut state as *mut _ as *mut c_void, &mut size);
                if st != 0 || state.is_null() {
                    return Err(format!("the unit gave no state ({st})"));
                }
                let data = CFPropertyListCreateData(std::ptr::null(), state, 200, 0, std::ptr::null_mut());
                CFRelease(state);
                if data.is_null() {
                    return Err("the unit's state would not serialise".into());
                }
                let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize).to_vec();
                CFRelease(data);
                Ok(bytes)
            }
        }
    }

    /// A loaded unit and what the rack needs of it without taking the
    /// unit's lock, which the audio thread holds while it renders.
    struct Slot {
        unit: Arc<Mutex<Unit>>,
        au: usize,
        infos: Vec<super::ParamInfo>,
        /// Each parameter's value when the window opened; empty before.
        rest: Vec<f32>,
        now: Vec<f32>,
        /// Parameters the piece writes: theirs to move, not the window's.
        driven: Vec<u32>,
        /// Indices into `infos`, in the order first moved.
        touched: Vec<usize>,
        /// The window is on screen. A closed window is kept and shown
        /// again: a unit gives its view once (a second ask of a JUCE unit
        /// whose first view still exists comes back empty).
        visible: bool,
        /// Only while this is set is a move in the window listed.
        learning: bool,
        full_name: String,
        state: Option<String>,
        loaded: std::time::Instant,
        window: usize,
    }

    type Key = (String, Option<String>, u64);
    type Registry = Mutex<HashMap<Key, Slot>>;

    fn id_of(key: &Key) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut h);
        h.finish()
    }

    fn registry() -> &'static Registry {
        static R: OnceLock<Registry> = OnceLock::new();
        R.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// A unit's own parameters, with `state` loaded if given.
    pub fn params(name: &str, state: Option<&std::path::Path>) -> Result<Vec<super::ParamInfo>, String> {
        let mut unit = Unit::new(name, 48_000.0)?;
        if let Some(path) = state.filter(|p| p.exists()) {
            unit.load_state(path)?;
        }
        Ok(unit.params())
    }

    /// The unit for `(name, state)` at this sample rate, loaded once.
    pub fn open(name: &str, state: Option<&str>, rate: f64) -> Option<Arc<Mutex<Unit>>> {
        let key = (name.to_string(), state.map(str::to_string), rate.to_bits());
        let mut reg = registry().lock().ok()?;
        if let Some(slot) = reg.get(&key) {
            return Some(slot.unit.clone());
        }
        let made = Unit::new(name, rate).and_then(|mut u| {
            match state.map(std::path::Path::new) {
                Some(path) if path.exists() => u.load_state(path)?,
                Some(path) => eprintln!("Plugin: {} is not there yet; `{name}` is as it comes up, and its window will write the file", path.display()),
                None => {}
            }
            Ok(u)
        });
        match made {
            Ok(u) => {
                let (au, full_name, infos) = (u.au as usize, u.full_name.clone(), u.params());
                let u = Arc::new(Mutex::new(u));
                reg.insert(key, Slot { unit: u.clone(), au, infos, rest: Vec::new(), now: Vec::new(), driven: Vec::new(), touched: Vec::new(), visible: false, learning: false, full_name, state: state.map(str::to_string), loaded: std::time::Instant::now(), window: 0 });
                Some(u)
            }
            Err(e) => {
                eprintln!("Plugin: {e}");
                None
            }
        }
    }

    unsafe fn cls(n: &str) -> Id {
        unsafe { objc_getClass(std::ffi::CString::new(n).unwrap().as_ptr()) }
    }
    unsafe fn sel(n: &str) -> Id {
        unsafe { sel_registerName(std::ffi::CString::new(n).unwrap().as_ptr()) }
    }
    unsafe fn m0(o: Id, s: &str) -> Id {
        unsafe { std::mem::transmute::<_, extern "C" fn(Id, Id) -> Id>(objc_msgSend as unsafe extern "C" fn())(o, sel(s)) }
    }
    unsafe fn m1(o: Id, s: &str, a: Id) -> Id {
        unsafe { std::mem::transmute::<_, extern "C" fn(Id, Id, Id) -> Id>(objc_msgSend as unsafe extern "C" fn())(o, sel(s), a) }
    }

    /// A window on `au`'s own view, shown. Main thread only.
    unsafe fn make_window(au: Au, title: &str) -> Result<Id, String> {
        unsafe {
            let mut info: [Id; 2] = [std::ptr::null_mut(); 2];
            let mut size = 16u32;
            let st = AudioUnitGetProperty(au, PROP_COCOA_UI, SCOPE_GLOBAL, 0, info.as_mut_ptr() as *mut c_void, &mut size);
            if st != 0 {
                return Err(format!("`{title}` has no window of its own ({st})"));
            }
            let bundle = m1(cls("NSBundle"), "bundleWithURL:", info[0]);
            let factory = m0(m0(m1(bundle, "classNamed:", info[1]), "alloc"), "init");
            let view = std::mem::transmute::<_, extern "C" fn(Id, Id, Au, Size) -> Id>(objc_msgSend as unsafe extern "C" fn())(
                factory, sel("uiViewForAudioUnit:withSize:"), au, Size { w: 0.0, h: 0.0 });
            if view.is_null() {
                return Err(format!("`{title}` gave no window"));
            }
            let frame = std::mem::transmute::<_, extern "C" fn(Id, Id) -> Rect>(objc_msgSend as unsafe extern "C" fn())(view, sel("frame"));
            let win = std::mem::transmute::<_, extern "C" fn(Id, Id, Rect, usize, usize, bool) -> Id>(objc_msgSend as unsafe extern "C" fn())(
                m0(cls("NSWindow"), "alloc"), sel("initWithContentRect:styleMask:backing:defer:"),
                Rect { x: 120.0, y: 120.0, w: frame.w, h: frame.h }, 1 | 2 | 4, 2, false);
            std::mem::transmute::<_, extern "C" fn(Id, Id, bool) -> Id>(objc_msgSend as unsafe extern "C" fn())(win, sel("setReleasedWhenClosed:"), false);
            let c_title = std::ffi::CString::new(title).unwrap_or_default();
            let ns_title = std::mem::transmute::<_, extern "C" fn(Id, Id, *const c_char) -> Id>(objc_msgSend as unsafe extern "C" fn())(
                cls("NSString"), sel("stringWithUTF8String:"), c_title.as_ptr());
            m1(win, "setTitle:", ns_title);
            m1(win, "setContentView:", view);
            m1(win, "makeKeyAndOrderFront:", std::ptr::null_mut());
            Ok(win)
        }
    }

    unsafe fn is_visible(win: Id) -> bool {
        unsafe { std::mem::transmute::<_, extern "C" fn(Id, Id) -> bool>(objc_msgSend as unsafe extern "C" fn())(win, sel("isVisible")) }
    }

    /// Every loaded unit, by name.
    pub fn rack() -> Vec<super::RackEntry> {
        let Ok(reg) = registry().lock() else { return Vec::new() };
        let mut out: Vec<_> = reg
            .iter()
            .map(|(key, slot)| super::RackEntry { id: id_of(key), name: slot.full_name.clone(), state: slot.state.clone(), window_open: slot.visible, learning: slot.learning })
            .collect();
        out.sort_by(|a, b| (&a.name, &a.state).cmp(&(&b.name, &b.state)));
        out
    }

    unsafe extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
        fn dispatch_after_f(when: u64, queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
        fn dispatch_time(when: u64, delta: i64) -> u64;
    }

    /// Open the window of the loaded unit `id` (a [`super::RackEntry::id`]),
    /// or bring it forward. Callable from any thread inside a running Cocoa
    /// app: the work is handed to the main thread. What is changed in the
    /// window is heard at once; [`tend_windows`] keeps it.
    pub fn show_window(id: u64) {
        let wait = registry()
            .lock()
            .ok()
            .and_then(|reg| reg.iter().find(|(k, _)| id_of(k) == id).map(|(_, s)| (SETTLE_SECONDS - s.loaded.elapsed().as_secs_f64()).max(0.0)))
            .unwrap_or(0.0);
        let context = Box::into_raw(Box::new(id)) as *mut c_void;
        unsafe {
            let when = dispatch_time(0, (wait * 1e9) as i64);
            dispatch_after_f(when, &_dispatch_main_q as *const c_void, context, show_on_main);
        }
    }

    extern "C" fn show_on_main(context: *mut c_void) {
        let id = *unsafe { Box::from_raw(context as *mut u64) };
        let found = registry().lock().ok().and_then(|reg| {
            reg.iter().find(|(k, _)| id_of(k) == id).map(|(_, s)| (s.au, s.window, match &s.state {
                Some(path) => format!("{} — {}", s.full_name, std::path::Path::new(path).file_stem().and_then(|n| n.to_str()).unwrap_or(path)),
                None => s.full_name.clone(),
            }))
        });
        let Some((au, window, title)) = found else { return };
        if window != 0 {
            unsafe { m1(window as Id, "makeKeyAndOrderFront:", std::ptr::null_mut()) };
            if let Ok(mut reg) = registry().lock() {
                if let Some((_, slot)) = reg.iter_mut().find(|(k, _)| id_of(k) == id) {
                    slot.visible = true;
                }
            }
            return;
        }
        match unsafe { make_window(au as Au, &title) } {
            Ok(win) => {
                if let Ok(mut reg) = registry().lock() {
                    if let Some((_, slot)) = reg.iter_mut().find(|(k, _)| id_of(k) == id) {
                        slot.window = win as usize;
                        slot.visible = true;
                        slot.rest = values_of(slot.au as Au, &slot.infos);
                        slot.now = slot.rest.clone();
                        slot.touched.clear();
                    }
                }
            }
            Err(e) => eprintln!("Plugin: {e}"),
        }
    }

    /// Keep what the open windows have changed: write each unit's state to
    /// its file if it differs, and forget windows that were closed. Call it
    /// every couple of seconds, from any thread.
    pub fn tend_windows() {
        let any = registry().lock().is_ok_and(|reg| reg.values().any(|s| s.visible));
        if any {
            unsafe { dispatch_async_f(&_dispatch_main_q as *const c_void, std::ptr::null_mut(), tend_on_main) };
        }
    }

    extern "C" fn tend_on_main(_context: *mut c_void) {
        let open: Vec<(Key, usize, usize, Option<String>)> = match registry().lock() {
            Ok(reg) => reg.iter().filter(|(_, s)| s.visible).map(|(k, s)| (k.clone(), s.au, s.window, s.state.clone())).collect(),
            Err(_) => return,
        };
        let save = {
            static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            let due = last.is_none_or(|t| t.elapsed().as_secs_f64() >= AUTOSAVE_SECONDS * 0.9);
            if due {
                *last = Some(std::time::Instant::now());
            }
            due
        };
        for (key, au, window, state) in open {
            if let Some(path) = state.as_ref().filter(|_| save) {
                if let Err(e) = save_state_of(au as Au, std::path::Path::new(path)) {
                    eprintln!("Plugin: {e}");
                }
            }
            if let Ok(mut reg) = registry().lock() {
                if let Some(slot) = reg.get_mut(&key) {
                    note_touches(slot);
                }
            }
            if !unsafe { is_visible(window as Id) } {
                if let Some(path) = &state {
                    if let Err(e) = save_state_of(au as Au, std::path::Path::new(path)) {
                        eprintln!("Plugin: {e}");
                    }
                }
                if let Ok(mut reg) = registry().lock() {
                    if let Some(slot) = reg.get_mut(&key) {
                        slot.visible = false;
                    }
                }
            }
        }
    }

    fn values_of(au: Au, infos: &[super::ParamInfo]) -> Vec<f32> {
        infos
            .iter()
            .map(|p| {
                let mut v = 0f32;
                unsafe { AudioUnitGetParameter(au, p.id, SCOPE_GLOBAL, 0, &mut v) };
                v
            })
            .collect()
    }

    /// A parameter counts as moved past this share of its range.
    const TOUCH_SHARE: f32 = 0.005;

    /// More parameters than this moving in one look is not a hand on a
    /// control: a preset was loaded or a kit generated. Those become how
    /// the unit rests and are not listed.
    const A_HAND_MOVES: usize = 4;

    /// Compare the unit with how it was when its window opened. The list
    /// is kept oldest first, and a parameter moved again goes to its end.
    fn note_touches(slot: &mut Slot) {
        if slot.rest.len() != slot.infos.len() || !slot.learning {
            return;
        }
        let before = std::mem::replace(&mut slot.now, values_of(slot.au as Au, &slot.infos));
        let away = |slot: &Slot, i: usize| {
            let p = &slot.infos[i];
            p.writable && !slot.driven.contains(&p.id) && (slot.now[i] - slot.rest[i]).abs() > (p.max - p.min).abs() * TOUCH_SHARE
        };
        let fresh: Vec<usize> = (0..slot.infos.len()).filter(|i| !slot.touched.contains(i) && away(slot, *i)).collect();
        if fresh.len() > A_HAND_MOVES {
            for i in fresh {
                slot.rest[i] = slot.now[i];
            }
        } else {
            slot.touched.extend(fresh);
        }
        let kept: Vec<usize> = slot.touched.iter().copied().filter(|i| away(slot, *i)).collect();
        let (still, again): (Vec<usize>, Vec<usize>) = kept.into_iter().partition(|i| before.get(*i) == Some(&slot.now[*i]));
        slot.touched = still.into_iter().chain(again).collect();
    }

    /// Every parameter moved in an open window and not written in the piece.
    pub fn touched() -> Vec<super::Touch> {
        let Ok(reg) = registry().lock() else { return Vec::new() };
        let mut out = Vec::new();
        for (key, slot) in reg.iter() {
            for &i in &slot.touched {
                let p = &slot.infos[i];
                out.push(super::Touch { unit: id_of(key), key: p.key.clone(), label: p.name.clone(), from: slot.rest[i], to: slot.now[i], min: p.min, max: p.max });
            }
        }
        out
    }

    /// Stop listing `key` of unit `id`: where it is now is where it rests.
    pub fn forget_touch(id: u64, key: &str) {
        let Ok(mut reg) = registry().lock() else { return };
        let Some((_, slot)) = reg.iter_mut().find(|(k, _)| id_of(k) == id) else { return };
        if let Some(at) = slot.touched.iter().position(|i| slot.infos[*i].key == key) {
            let i = slot.touched.remove(at);
            slot.rest[i] = slot.now[i];
        }
    }

    /// Start or stop listening to unit `id`'s window. Starting takes the
    /// unit as it is now for its rest, so only what moves from here on is
    /// listed; stopping leaves the list as it stands.
    pub fn learn(id: u64, on: bool) {
        let Ok(mut reg) = registry().lock() else { return };
        let Some((_, slot)) = reg.iter_mut().find(|(k, _)| id_of(k) == id) else { return };
        slot.learning = on;
        if on {
            slot.rest = values_of(slot.au as Au, &slot.infos);
            slot.now = slot.rest.clone();
            slot.touched.clear();
        }
    }

    /// Stop listing everything: every unit rests where it is now.
    pub fn forget_touches() {
        let Ok(mut reg) = registry().lock() else { return };
        for slot in reg.values_mut() {
            for i in std::mem::take(&mut slot.touched) {
                slot.rest[i] = slot.now[i];
            }
        }
    }

    /// The piece writes these parameters of the unit, so they are not the
    /// window's to report.
    pub fn driven(name: &str, state: Option<&str>, rate: f64, ids: &[u32]) {
        let Ok(mut reg) = registry().lock() else { return };
        if let Some(slot) = reg.get_mut(&(name.to_string(), state.map(str::to_string), rate.to_bits())) {
            for id in ids {
                if !slot.driven.contains(id) {
                    slot.driven.push(*id);
                }
            }
            let (infos, driven) = (&slot.infos, &slot.driven);
            slot.touched.retain(|i| !driven.contains(&infos[*i].id));
        }
    }

    /// The range of the unit's parameter `key`, loading the unit if the
    /// piece has not yet. `state` is as written in the piece.
    pub fn range_of(name: &str, state: Option<&str>, key: &str) -> Option<(f64, f64)> {
        let path = state.map(|s| super::state_path(s).to_string_lossy().into_owned());
        let known = |reg: &HashMap<Key, Slot>| {
            let slot = reg.iter().find(|(k, _)| k.0 == name && k.1 == path).or_else(|| reg.iter().find(|(k, _)| k.0 == name))?.1;
            let own = key.strip_prefix(super::UNIT_PREFIX);
            let p = slot.infos.iter().find(|p| p.key == key).or_else(|| slot.infos.iter().find(|p| Some(p.key.as_str()) == own))?;
            Some(Some((p.min as f64, p.max as f64)))
        };
        let has_unit = |reg: &HashMap<Key, Slot>| reg.keys().any(|k| k.0 == name);
        let loaded = registry().lock().ok().map(|reg| (has_unit(&reg), known(&reg)))?;
        match loaded {
            (true, found) => found.flatten(),
            (false, _) => {
                open(name, path.as_deref(), weresocool_shared::Settings::global().sample_rate)?;
                registry().lock().ok().and_then(|reg| known(&reg)).flatten()
            }
        }
    }

    /// How long a unit is left alone, the run loop turning, before its
    /// window is made. Neutone Terra (beta, Nov 2026) loads its model on a
    /// worker thread when instantiated, and that thread calls WebKit if the
    /// window already exists: `crashDueToApplicationCallingMainThreadOnly
    /// WebKitAPIFromBackgroundThread`, from `TerraBackend::
    /// loadTerraModelsInternal`. Loading takes about half a second.
    const SETTLE_SECONDS: f64 = 3.0;

    /// While the window is open the state is written whenever it has
    /// changed, this often: nothing is lost if the process is stopped.
    const AUTOSAVE_SECONDS: f64 = 2.0;

    /// Open the unit's own window, play it through the default output, and
    /// write its state to `path` as it changes and when the window is closed. Loads `path`
    /// first if it is there. Must be called on the main thread; returns when
    /// the window closes.
    pub fn edit(name: &str, path: &std::path::Path) -> Result<(), String> {
        let rate = 48_000.0;
        let state = path.to_string_lossy().into_owned();
        open(name, Some(&state), rate).ok_or_else(|| format!("`{name}` did not load"))?;
        let key: Key = (name.to_string(), Some(state), rate.to_bits());
        let id = id_of(&key);
        let au = registry().lock().ok().and_then(|reg| reg.get(&key).map(|s| s.au)).ok_or("the unit went away")? as Au;
        let on_screen = || registry().lock().is_ok_and(|reg| reg.get(&key).is_some_and(|s| s.visible));
        unsafe {
            let out_desc = Desc { ty: fourcc(b"auou"), sub: fourcc(b"def "), manu: fourcc(b"appl"), flags: 0, mask: 0 };
            let comp = AudioComponentFindNext(std::ptr::null_mut(), &out_desc);
            let mut out: Au = std::ptr::null_mut();
            AudioComponentInstanceNew(comp, &mut out);
            let fmt = format(rate);
            AudioUnitSetProperty(out, PROP_STREAM_FORMAT, SCOPE_INPUT, 0, &fmt as *const _ as *const c_void, std::mem::size_of::<Asbd>() as u32);
            let conn = Connection { source: au, source_out: 0, dest_in: 0 };
            AudioUnitSetProperty(out, PROP_MAKE_CONNECTION, SCOPE_INPUT, 0, &conn as *const _ as *const c_void, std::mem::size_of::<Connection>() as u32);
            AudioUnitInitialize(out);

            let app = m0(cls("NSApplication"), "sharedApplication");
            std::mem::transmute::<_, extern "C" fn(Id, Id, isize) -> Id>(objc_msgSend as unsafe extern "C" fn())(app, sel("setActivationPolicy:"), 0);
            m0(app, "finishLaunching");
            show_window(id);
            AudioOutputUnitStart(out);
            std::mem::transmute::<_, extern "C" fn(Id, Id, bool) -> Id>(objc_msgSend as unsafe extern "C" fn())(app, sel("activateIgnoringOtherApps:"), true);

            let (mut was_open, mut tended) = (false, std::time::Instant::now());
            loop {
                let until = std::mem::transmute::<_, extern "C" fn(Id, Id, f64) -> Id>(objc_msgSend as unsafe extern "C" fn())(
                    cls("NSDate"), sel("dateWithTimeIntervalSinceNow:"), 0.05);
                let ev = std::mem::transmute::<_, extern "C" fn(Id, Id, u64, Id, *const c_void, bool) -> Id>(objc_msgSend as unsafe extern "C" fn())(
                    app, sel("nextEventMatchingMask:untilDate:inMode:dequeue:"), u64::MAX, until, kCFRunLoopDefaultMode, true);
                if !ev.is_null() {
                    m1(app, "sendEvent:", ev);
                }
                let open_now = on_screen();
                if was_open && !open_now {
                    break;
                }
                was_open |= open_now;
                if tended.elapsed().as_secs_f64() >= AUTOSAVE_SECONDS {
                    tend_windows();
                    tended = std::time::Instant::now();
                }
            }
            AudioOutputUnitStop(out);
        }
        save_state_of(au, path)
    }
}

#[cfg(not(target_os = "macos"))]
mod host {
    //! No host off macOS: a `Plugin` stage is silent there.
    use std::sync::{Arc, Mutex};

    pub struct Unit;

    impl Unit {
        pub fn midi(&mut self, _status: u8, _d1: u8, _d2: u8, _offset: u32) {}
        pub fn params(&self) -> Vec<super::ParamInfo> {
            Vec::new()
        }
        pub fn set_param(&mut self, _id: u32, _value: f32) {}
        pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
            l.fill(0.0);
            r.fill(0.0);
        }
    }

    pub fn open(_name: &str, _state: Option<&str>, _rate: f64) -> Option<Arc<Mutex<Unit>>> {
        None
    }

    pub fn list() -> Vec<(String, bool)> {
        Vec::new()
    }

    pub fn edit(_name: &str, _path: &std::path::Path) -> Result<(), String> {
        Err("plugins are hosted on macOS only".into())
    }

    pub fn params(_name: &str, _state: Option<&std::path::Path>) -> Result<Vec<super::ParamInfo>, String> {
        Err("plugins are hosted on macOS only".into())
    }

    pub fn rack() -> Vec<super::RackEntry> {
        Vec::new()
    }

    pub fn show_window(_id: u64) {}

    pub fn touched() -> Vec<super::Touch> {
        Vec::new()
    }

    pub fn forget_touch(_id: u64, _key: &str) {}

    pub fn forget_touches() {}

    pub fn learn(_id: u64, _on: bool) {}

    pub fn driven(_name: &str, _state: Option<&str>, _rate: f64, _ids: &[u32]) {}

    pub fn range_of(_name: &str, _state: Option<&str>, _key: &str) -> Option<(f64, f64)> {
        None
    }

    pub fn tend_windows() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(freq: f64, key: Option<u8>, bend: f64) -> NoteEvent {
        NoteEvent { offset: 0, len: 100, freq, gain: 1.0, key, bend }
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
