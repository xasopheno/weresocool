//! `weresocool ui piece.socool`: the piece, a timeline, and its knobs.
//!
//! A thin host around `weresocool_ui`: it owns the `RenderManager`, the
//! audio stream, the file watcher and the parse worker; every frame it
//! polls the manager, draws the panels, and applies the actions they
//! return. Knob values go straight to the process's `ParamTable` with no
//! lock; only transport actions take the manager's mutex, and at the
//! small blocks this command runs with, that wait is a millisecond.

mod prefs;
mod reload;

use crate::Error;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use weresocool::manager::{prepare_live, RenderManager};
use weresocool::portaudio::{create_portaudio_duplex_stream, create_portaudio_stream};
use weresocool::interpretable::InputType::Filename;
use weresocool_ast::control::write_back;
use weresocool_shared::{ParamTable, Settings};
use eframe::egui;
use weresocool_ui::{control_surface, hotkeys, rebind_values, MicStats, ReloadNote, UiAction, UiState};

use prefs::PrefsStore;
use reload::{ParseJob, ReloadMsg};

/// The device: output only, or the mic in and the piece out of one
/// callback (`--mic`), where the render happens in the callback so a note
/// played is heard a block later.
// Never read: holding one keeps the device open, dropping it closes.
#[allow(dead_code)]
enum Stream {
    Out(weresocool_portaudio::Stream<weresocool_portaudio::NonBlocking, weresocool_portaudio::Output<f32>>),
    Mic(weresocool_portaudio::Stream<weresocool_portaudio::NonBlocking, weresocool_portaudio::Duplex<f32, f32>>),
}

pub fn run(filename: &str, cwd: PathBuf, buffer_size: usize, lookahead: usize, mic: bool) -> Result<(), Error> {
    Settings::init_low_latency(buffer_size.max(64), lookahead.max(1));
    // A surface loops its piece: when the render ends the stream would
    // deactivate and nothing could bring it back but a reload. A loop has
    // no end to pad: the beat of silence an offline render appends for the
    // last note's tail would play as an extra beat every time around.
    let mut looping = Settings::global().clone();
    looping.loop_play = true;
    looping.pad_end = false;
    looping.set();
    let (mut app, options) = build_app(filename, cwd, true, mic)?;
    let title = app.state.title.clone();
    app.apply_initial();
    eframe::run_native(&title, options, Box::new(move |_cc| Ok(Box::new(app)))).map_err(|e| Error::Message(e.to_string()))
}

/// Everything but the window. `with_audio` opens the device; a test runs
/// the same host without one.
fn build_app(filename: &str, cwd: PathBuf, with_audio: bool, mic: bool) -> Result<(App, eframe::NativeOptions), Error> {
    let rm = Arc::new(Mutex::new(RenderManager::init(None, None, false, None)));
    let prepared = prepare_live(Filename(filename), Some(cwd.clone()))?;
    let source_path = cwd.join(filename);
    {
        let mut m = rm.lock().unwrap();
        m.adopt_surface(prepared.surface.clone());
        m.push_render(prepared.voices, false);
    }
    let stream = if with_audio && mic {
        let mut stream = create_portaudio_duplex_stream(rm.clone(), prepared.f_basis)?;
        stream.start()?;
        Some(Stream::Mic(stream))
    } else if with_audio {
        let mut stream = create_portaudio_stream(rm.clone())?;
        stream.start()?;
        Some(Stream::Out(stream))
    } else {
        None
    };

    let file_rx = reload::watch_file(&source_path);
    let (job_tx, done_rx) = reload::parse_worker(filename.to_string(), cwd.clone());
    let prefs = PrefsStore::load(&source_path);

    let settings = Settings::global();
    let mut state = UiState::default();
    state.title = source_path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    state.scrub.sample_rate = settings.sample_rate;
    state.scrub.total_samples = Some(prepared.total_samples);
    state.stats.sample_rate = settings.sample_rate;
    state.stats.latency_ms = if mic {
        // A block in, the tracker's half window (513 samples), a block out.
        (2 * settings.buffer_size + 513) as f32 / settings.sample_rate as f32 * 1000.0
    } else {
        (settings.buffer_size * settings.lookahead_buffers) as f32 / settings.sample_rate as f32 * 1000.0
    };
    if mic {
        let sensitivity = prefs.prefs.mic_sensitivity.unwrap_or(1.0);
        let level_gain = prefs.prefs.mic_level.unwrap_or(1.0);
        weresocool_shared::set_mic_sensitivity(sensitivity as f64);
        weresocool_shared::set_mic_level(level_gain as f64);
        state.stats.mic = Some(MicStats { sensitivity, level_gain, ..Default::default() });
    }
    state.stats.playing = true;
    state.set_surface(prepared.surface, &ParamTable::global().snapshot(256));
    state.collapsed = prefs.prefs.collapsed.iter().cloned().collect::<HashSet<_>>();
    state.mods_open = prefs.prefs.mods_open.iter().cloned().collect::<HashSet<_>>();
    state.pinned = prefs.prefs.pinned.clone();
    state.stats.volume = prefs.prefs.volume;
    if let Some(region) = prefs.prefs.loop_region {
        state.scrub.loop_region = Some(region);
        state.scrub.loop_enabled = prefs.prefs.loop_enabled;
    }

    let window = prefs.prefs.window.unwrap_or([900.0, 640.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(window).with_min_inner_size([480.0, 320.0]).with_title(format!("weresocool — {}", state.title)),
        ..Default::default()
    };
    let mut app = App {
        rm,
        _stream: stream,
        f_basis: prepared.f_basis,
        state,
        actions: Vec::new(),
        file_rx,
        job_tx,
        done_rx,
        reload_gen: 0,
        in_flight: None,
        source_path,
        prefs,
        edited: None,
        pending_save: false,
        last_frame: Instant::now(),
        gains_pending: 0,
        expect_own_save: false,
        last_source: None,
    };
    app.last_source = std::fs::read(&app.source_path).ok();
    Ok((app, options))
}

struct App {
    rm: Arc<Mutex<RenderManager>>,
    _stream: Option<Stream>,
    /// The header's `f`, in Hz: what `Mic.f` is a ratio of.
    f_basis: f64,
    state: UiState,
    actions: Vec<UiAction>,
    file_rx: Receiver<()>,
    job_tx: Sender<ParseJob>,
    done_rx: Receiver<ReloadMsg>,
    reload_gen: u64,
    in_flight: Option<u64>,
    source_path: PathBuf,
    prefs: PrefsStore,
    last_frame: Instant,
    /// Frames left to re-apply mutes: after a restart reload the new
    /// voices become current a block later, at unity.
    gains_pending: u8,
    /// The next reload is the file we just wrote.
    expect_own_save: bool,
    /// The bytes of the piece as last queued for a parse: a save that
    /// changed nothing is not a reload.
    last_source: Option<Vec<u8>>,
    /// The piece with the surface's structural turns in it, before a save.
    /// `None` when the surface and the file agree.
    edited: Option<String>,
    /// A save asked for while a reparse was running.
    pending_save: bool,
}

impl App {
    fn apply_initial(&mut self) {
        let arc = self.rm.clone();
        let mut rm = arc.lock().unwrap();
        rm.update_volume(self.state.stats.volume);
        if self.state.scrub.loop_enabled {
            rm.set_loop_region(self.state.scrub.loop_region);
        }
        self.probe_taggable(&mut rm);
    }

    /// Which groups the engine can fade by `#tag`.
    fn probe_taggable(&mut self, rm: &mut RenderManager) {
        for g in &mut self.state.groups {
            let gain = if g.muted { 0.0 } else { 1.0 };
            g.taggable = rm.set_gain_for_tagged_voices(&g.name, gain) > 0;
        }
    }

    fn reapply_gains(&mut self, rm: &mut RenderManager) {
        // Tagged voices, all at once: a voice under `bell | echo` carries
        // both, and is decided by both.
        let groups = self.state.groups.clone();
        rm.set_gains_by_tags(&|tags| weresocool_ui::gain_for_tags(tags, &groups));
        // A group the engine cannot fade is muted through its `Gm` knob.
        let any_solo = self.state.groups.iter().any(|g| g.soloed);
        let via_gm: Vec<usize> = self.state.groups.iter().filter(|g| !g.taggable && (g.muted || any_solo)).filter_map(|g| g.gm_control).collect();
        for i in via_gm {
            self.write_param(i);
        }
    }

    /// A group with no `#tag` is muted through its `Gm` knob: the table
    /// reads zero while the UI keeps the knob where it was.
    fn silenced_via_gm(&self, index: usize) -> bool {
        let any_solo = self.state.groups.iter().any(|g| g.soloed);
        let Some(c) = self.state.surface.controls.get(index) else { return false };
        self.state
            .groups
            .iter()
            .find(|g| g.name == c.group)
            .is_some_and(|g| !g.taggable && g.gm_control == Some(index) && (g.muted || (any_solo && !g.soloed)))
    }

    fn write_param(&self, index: usize) {
        let Some(c) = self.state.surface.controls.get(index) else { return };
        // A structural knob's number lives in the source, not the table.
        if c.structural {
            return;
        }
        // A switched-off stage's mix reads zero: dry, the knob where it was.
        let v = if self.silenced_via_gm(index) || self.state.bypassed.contains(&c.id) { 0.0 } else { self.state.values[index] };
        ParamTable::global().set(c.slot, v);
    }

    fn queue_reload(&mut self) {
        self.reload_gen += 1;
        self.in_flight = Some(self.reload_gen);
        let _ = self.job_tx.send(ParseJob { generation: self.reload_gen, source: self.edited.clone() });
    }

    fn apply_reload(&mut self, msg: ReloadMsg) {
        if Some(msg.generation) != self.in_flight {
            return;
        }
        self.in_flight = None;
        let own = std::mem::take(&mut self.expect_own_save);
        let pending = std::mem::take(&mut self.pending_save);
        let when = chrono_free_now();
        match msg.result {
            Err(e) => self.state.last_reload = Some(ReloadNote::Error(e)),
            Ok(p) => {
                // The new render replaces the old one whole (swapping voices
                // in place at the playhead kept the old bus tails ringing
                // under new instances — an audible seam), and then the
                // playhead goes back to where it was, as a seek does: an
                // edit, a structural knob, a drum put on a source, all carry
                // on from where you are instead of from the top.
                let was_at = self.state.scrub.current_samples;
                {
                    let arc = self.rm.clone();
                    let mut rm = arc.lock().unwrap();
                    rm.adopt_surface(p.surface.clone());
                    rm.push_render(p.voices, false);
                    // With loop play on, the engine would only take the new
                    // render when the current loop ends. Take it now, with a
                    // crossfade from the old one: playhead to 0, no seam.
                    rm.take_next_render();
                    // The UI's values are the truth for what the composer
                    // turned: carry them by id, then write them to the table.
                    let values = rebind_values(&self.state.surface, &self.state.values, &p.surface);
                    self.state.set_surface(p.surface, &[]);
                    self.state.values = values;
                    for i in 0..self.state.values.len() {
                        self.write_param(i);
                    }
                    eprintln!("[ui] reloaded {}", self.source_path.display());
                    self.state.scrub.total_samples = Some(p.total_samples);
                    if let Some((a, b)) = self.state.scrub.loop_region {
                        if a >= p.total_samples {
                            self.state.scrub.loop_region = None;
                            self.state.scrub.loop_enabled = false;
                        } else {
                            self.state.scrub.loop_region = Some((a, b.min(p.total_samples)));
                        }
                        rm.set_loop_region(if self.state.scrub.loop_enabled { self.state.scrub.loop_region } else { None });
                    }
                    let resume = if was_at < p.total_samples { was_at } else { 0 };
                    if resume > 0 {
                        rm.seek_to_sample(resume);
                    }
                    self.state.clock.seek_to(resume as f64 / self.state.scrub.sample_rate.max(1.0));
                    self.state.scrub.current_samples = resume;
                    self.probe_taggable(&mut rm);
                    self.reapply_gains(&mut rm);
                }
                // The new voices become current a block later, at unity.
                self.gains_pending = 30;
                self.state.last_reload = Some(ReloadNote::Ok { when: if own { format!("{when} (saved)") } else { when } });
                if pending {
                    self.save();
                }
            }
        }
    }

    /// Write the turned knobs into the file: every one, or just `only`.
    /// The piece as it stands: the surface's own edits if it has any,
    /// otherwise what is on disk. Nothing the surface does reaches the
    /// file until the composer saves.
    fn current_source(&self) -> Option<String> {
        match &self.edited {
            Some(t) => Some(t.clone()),
            None => std::fs::read_to_string(&self.source_path).ok(),
        }
    }

    /// The source with the knobs written into it. `only` writes one
    /// control and leaves the rest at their written numbers, which is what
    /// a structural knob needs: a turn on one number must not bake every
    /// live knob into the file behind it.
    fn rewritten(&mut self, only: Option<usize>) -> Option<String> {
        let Some(source) = self.current_source() else {
            self.state.last_reload = Some(ReloadNote::Error("cannot read the piece".into()));
            return None;
        };
        let n = self.state.surface.controls.iter().map(|c| c.slot as usize + 1).max().unwrap_or(0);
        let mut by_slot = vec![0.0; n];
        for (i, c) in self.state.surface.controls.iter().enumerate() {
            by_slot[c.slot as usize] = match only {
                Some(j) if j != i => c.init,
                _ => self.state.values[i],
            };
        }
        match write_back(&source, &self.state.surface, &by_slot) {
            Ok(out) => Some(out),
            Err(e) => {
                self.state.last_reload = Some(ReloadNote::Error(e.msg));
                None
            }
        }
    }

    /// A structural knob was let go. Its number is read at parse, so the
    /// piece has to be parsed again — but from the text in hand, not from
    /// the file. The file is the composer's, and only a save writes it.
    fn turn_structural(&mut self, index: usize) {
        let Some(out) = self.rewritten(Some(index)) else { return };
        self.edited = Some(out);
        self.state.unsaved = true;
        self.queue_reload();
    }

    /// ⌘S: the piece as the surface has it, onto the disk, once. A save
    /// asked for while a reparse is still running waits for it: the
    /// surface's spans belong to the text it was parsed from, and saving
    /// against the older one is what `write_back` refuses.
    fn save(&mut self) {
        if self.in_flight.is_some() {
            self.pending_save = true;
            return;
        }
        let Some(out) = self.rewritten(None) else { return };
        let tmp = self.source_path.with_extension("socool.tmp");
        match std::fs::write(&tmp, &out).and_then(|_| std::fs::rename(&tmp, &self.source_path)) {
            Ok(()) => {
                self.expect_own_save = true;
                self.last_source = Some(out.clone().into_bytes());
                self.edited = None;
                self.state.unsaved = false;
                // The values are the written numbers now; reparse so the
                // surface agrees with the file.
                self.queue_reload();
            }
            Err(e) => self.state.last_reload = Some(ReloadNote::Error(format!("save failed: {e}"))),
        }
    }

    fn apply_actions(&mut self) {
        let actions = std::mem::take(&mut self.actions);
        if actions.is_empty() {
            return;
        }
        let needs_manager = actions.iter().any(|a| !matches!(a, UiAction::ParamChanged { .. } | UiAction::Released { .. } | UiAction::Reset(_) | UiAction::Save | UiAction::Copy(_) | UiAction::ToggleCollapsed(_) | UiAction::ToggleMods(_) | UiAction::TogglePinned(_) | UiAction::Bypass { .. }));
        let arc = self.rm.clone();
        let mut rm = if needs_manager { Some(arc.lock().unwrap()) } else { None };
        for action in actions {
            match action {
                UiAction::ParamChanged { index, .. } | UiAction::Reset(index) => self.write_param(index),
                UiAction::Released { index } => self.turn_structural(index),
                UiAction::Save => self.save(),
                UiAction::Copy(_) => {}
                UiAction::ToggleCollapsed(_) => {
                    let collapsed: Vec<String> = self.state.collapsed.iter().cloned().collect();
                    self.prefs.update(|p| p.collapsed = collapsed);
                }
                UiAction::ToggleMods(_) => {
                    let open: Vec<String> = self.state.mods_open.iter().cloned().collect();
                    self.prefs.update(|p| p.mods_open = open);
                }
                UiAction::TogglePinned(_) => {
                    let pinned = self.state.pinned.clone();
                    self.prefs.update(|p| p.pinned = pinned);
                }
                UiAction::Bypass { id, .. } => {
                    if let Some(i) = self.state.surface.controls.iter().position(|c| c.id == id) {
                        self.write_param(i);
                    }
                }
                UiAction::Seek(t) => {
                    let rm = rm.as_mut().unwrap();
                    rm.seek_to_sample(t);
                    self.state.clock.seek_to(t as f64 / self.state.scrub.sample_rate);
                    self.state.scrub.current_samples = t;
                }
                UiAction::StopToStart => {
                    let rm = rm.as_mut().unwrap();
                    rm.seek_to_sample(0);
                    self.state.clock.seek_to(0.0);
                    self.state.scrub.current_samples = 0;
                }
                UiAction::SetLoop(region) => {
                    let rm = rm.as_mut().unwrap();
                    match region {
                        Some(r) => {
                            self.state.scrub.loop_region = Some(r);
                            self.state.scrub.loop_enabled = true;
                        }
                        None => self.state.scrub.loop_enabled = false,
                    }
                    rm.set_loop_region(region);
                    let (lr, le) = (self.state.scrub.loop_region, self.state.scrub.loop_enabled);
                    self.prefs.update(|p| {
                        p.loop_region = lr;
                        p.loop_enabled = le;
                    });
                }
                UiAction::Play => {
                    rm.as_mut().unwrap().play();
                    self.state.stats.playing = true;
                }
                UiAction::Pause => {
                    rm.as_mut().unwrap().pause();
                    self.state.stats.playing = false;
                }
                UiAction::MicSensitivity(v) => {
                    weresocool_shared::set_mic_sensitivity(v as f64);
                    self.prefs.prefs.mic_sensitivity = Some(v);
                }
                UiAction::MicLevel(v) => {
                    weresocool_shared::set_mic_level(v as f64);
                    self.prefs.prefs.mic_level = Some(v);
                }
                UiAction::Volume(v) => {
                    rm.as_mut().unwrap().update_volume(v);
                    self.state.stats.volume = v;
                    self.prefs.update(|p| p.volume = v);
                }
                UiAction::Mute { .. } | UiAction::Solo { .. } => {
                    let rm = rm.as_mut().unwrap();
                    self.reapply_gains(rm);
                }
            }
        }
    }
}

/// `hh:mm:ss` from the system clock, without a date crate.
fn chrono_free_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let local = secs % 86_400;
    format!("{:02}:{:02}:{:02}", local / 3600, (local / 60) % 60, local % 60)
}

impl App {
    /// One frame: poll, draw, apply. What `eframe::App::update` does.
    fn frame(&mut self, ctx: &egui::Context) {
        let dt = self.last_frame.elapsed().as_secs_f64();
        self.last_frame = Instant::now();

        // File changed → parse off-thread. Parse done → swap. A save that
        // left the bytes as they were is not a change.
        if self.file_rx.try_recv().is_ok() {
            let now = std::fs::read(&self.source_path).ok();
            if now.is_some() && now == self.last_source {
                self.expect_own_save = false;
            } else {
                // The file moved under us. It wins: an editor's version of
                // the piece is the piece, and knob turns that were never
                // saved go with the old text.
                self.last_source = now;
                if self.edited.take().is_some() {
                    self.state.unsaved = false;
                    self.state.last_reload = Some(ReloadNote::Error("the file changed; unsaved knob turns dropped".into()));
                }
                self.queue_reload();
            }
        }
        while let Ok(msg) = self.done_rx.try_recv() {
            self.apply_reload(msg);
        }

        // Poll the engine without waiting on it.
        let mut audio_secs = None;
        let arc = self.rm.clone();
        if let Ok(mut rm) = arc.try_lock() {
            let sp = rm.samples_processed();
            let total = self.state.scrub.total_samples.unwrap_or(0);
            self.state.scrub.current_samples = if total > 0 { sp % total } else { sp };
            audio_secs = Some(self.state.scrub.current_samples as f64 / self.state.scrub.sample_rate);
            self.state.stats.playing = !rm.is_paused();
            if self.gains_pending > 0 {
                self.gains_pending -= 1;
                self.probe_taggable(&mut rm);
                self.reapply_gains(&mut rm);
            }
        }
        let underruns = weresocool::portaudio::portaudio_backend::UNDERRUNS.load(std::sync::atomic::Ordering::Relaxed);
        self.state.stats.set_underruns(underruns);
        self.state.clock.tick(dt, audio_secs, self.state.stats.playing);
        self.state.levels.feed(weresocool_shared::Meters::global().take(), dt as f32);
        if let Some(m) = self.state.stats.mic.as_mut() {
            let t = ParamTable::global();
            m.hz = t.get(weresocool_shared::MIC_F) * self.f_basis;
            m.level = t.get(weresocool_shared::MIC_G) as f32;
            m.on = t.get(weresocool_shared::MIC_ON) >= 0.5;
            m.sensitivity = weresocool_shared::mic_sensitivity() as f32;
            m.level_gain = weresocool_shared::mic_level() as f32;
            m.floor = weresocool::portaudio::portaudio_backend::mic_floor();
        }

        control_surface(ctx, &mut self.state, &mut self.actions);
        hotkeys(ctx, &self.state.stats, &self.state.scrub, &mut self.actions);
        self.apply_actions();

        let size = ctx.input(|i| i.viewport().inner_rect.map(|r| [r.width(), r.height()]));
        if let Some(size) = size {
            self.prefs.update(|p| p.window = Some(size));
        }
        self.prefs.flush_if_due();
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.prefs.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole host, without a window or a device: load `knobs.socool`,
    /// drag a bus-stage slider and a voice slider, and see that the values
    /// hold and reach the table over the frames that follow.
    /// The surface loops, so the piece ends where the music ends: no pad
    /// (offline, a second of silence is appended for the last tail).
    #[test]
    fn a_looping_surface_has_no_extra_beat() {
        use weresocool_parser::parser::{language_to_vec_string, parse_file};
        Settings::init_test();
        let cwd = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let src = std::fs::read_to_string(cwd.join("mouths_synth.socool")).unwrap();
        let parsed = parse_file(language_to_vec_string(&src), None, None, None).unwrap();
        let lr = match parsed.defs.ops.get("main").unwrap() {
            weresocool_ast::Term::Nf(nf) => nf.length_ratio,
            _ => unreachable!(),
        };
        let l = *parsed.init.l.numer() as f64 / *parsed.init.l.denom() as f64;
        let sr = Settings::global().sample_rate;
        let music = (*lr.numer() as f64 / *lr.denom() as f64) * l * sr;
        let pad = sr; // the offline pad is one second, not one beat
        let total = |pad: bool| {
            let mut s = Settings::global().clone();
            s.loop_play = true;
            s.pad_end = pad;
            s.set();
            let (app, _) = build_app("mouths_synth.socool", cwd.clone(), false, false).expect("loads");
            app.state.scrub.total_samples.unwrap() as f64
        };
        let with_pad = total(true);
        let without = total(false);
        assert!((without - music).abs() < 64.0, "no pad: {without} vs the music's {music}");
        assert!((with_pad - music - pad).abs() < 64.0, "the offline pad is one second: {with_pad} vs {music} + {pad}");
        Settings::init_test();
    }

    /// Turning a structural knob changes the piece the surface plays and
    /// leaves the file alone: the edit lives in memory until a save.
    #[test]
    fn a_structural_turn_does_not_touch_the_file_until_saved() {
        Settings::init_test();
        let dir = std::env::temp_dir().join(format!("wsc_ui_save_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let piece = dir.join("t.socool");
        let src = "{ f: 220, l: 1, g: 1, p: 0 }\n\npad = { Saw | Lm ^2 { max: 4 } }\nmain = { pad }\n";
        std::fs::write(&piece, src).unwrap();
        let (mut app, _) = build_app(piece.to_str().unwrap(), dir.clone(), false, false).expect("loads");
        app.apply_initial();
        let index = app.state.surface.controls.iter().position(|c| c.structural).expect("a structural knob");

        app.state.values[index] = 3.0;
        app.turn_structural(index);
        assert!(app.state.unsaved, "the surface knows it is ahead of the file");
        assert!(app.edited.as_deref().is_some_and(|t| t.contains("Lm ^3")), "the edit is in hand: {:?}", app.edited);
        assert_eq!(std::fs::read_to_string(&piece).unwrap(), src, "the file is untouched");

        // The reparse runs off-thread; a save waits for it.
        let ctx = egui::Context::default();
        let mut frame = |app: &mut App| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0))), ..Default::default() };
            let _ = ctx.run(input, |ctx| app.frame(ctx));
        };
        app.save();
        for _ in 0..200 {
            frame(&mut app);
            if !app.state.unsaved {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!app.state.unsaved, "{:?}", app.state.last_reload);
        assert!(app.edited.is_none());
        assert!(std::fs::read_to_string(&piece).unwrap().contains("Lm ^3"), "the save wrote it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dragged_slider_holds_its_value_in_the_host() {
        Settings::init_test();
        let cwd = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let (mut app, _) = build_app("knobs.socool", cwd, false, false).expect("loads");
        app.apply_initial();
        let ctx = egui::Context::default();
        // Tall enough that no group scrolls out of reach.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1600.0));
        let mut frame = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| app.frame(ctx));
        };
        frame(&mut app, vec![]);
        for id in ["pulse.Delay.mix", "bloom", "pad.Lowpass.q"] {
            let index = app.state.surface.controls.iter().position(|c| c.id == id).expect(id);
            let rect = app.state.widget_rects.iter().find(|(i, _)| *i == index).map(|(_, r)| *r).unwrap_or_else(|| panic!("{id} drawn"));
            let before = app.state.values[index];
            let from = egui::pos2(rect.left() + rect.width() * 0.2, rect.center().y);
            let to = egui::pos2(rect.left() + rect.width() * 0.8, rect.center().y);
            let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(&mut app, vec![egui::Event::PointerMoved(from), press(from, true)]);
            frame(&mut app, vec![egui::Event::PointerMoved(to)]);
            frame(&mut app, vec![press(to, false)]);
            let dragged = app.state.values[index];
            let c = &app.state.surface.controls[index];
            // Released at 80% of the track: the value lands near 80% of the range.
            let want = c.min + 0.8 * (c.max - c.min);
            assert!((dragged - want).abs() < 0.08 * (c.max - c.min) && dragged != before, "{id}: drag did not land ({before} → {dragged}, wanted ≈{want}); rect {rect:?}");
            for _ in 0..30 {
                frame(&mut app, vec![]);
            }
            let held = app.state.values[index];
            assert_eq!(held, dragged, "{id}: snapped back");
            let slot = app.state.surface.controls[index].slot;
            assert_eq!(ParamTable::global().get(slot), dragged, "{id}: the table did not get it");
        }
    }
}
