//! The control surface, drawn.
//!
//! Everything here is a function of `&mut egui::Ui` and plain state: no
//! audio, no files, no manager. A host polls its `RenderManager`, hands the
//! numbers in, draws, and applies the [`UiAction`]s that come back. That
//! shape is deliberate:
//!
//! * bevy_egui is multi-pass — a UI closure may run twice a frame — so a
//!   panel that seeked inside its closure would seek twice. Actions are
//!   collected and applied once.
//! * The lock policy belongs to the host: the eframe app can block on the
//!   manager for a commit; kintaro at a bigger block size must not.
//! * No dependency on the engine, so the same panels compile into kintaro
//!   and into a wasm host.
//!
//! Layout: [`timeline`] (a scrub track with loop handles), [`transport`],
//! [`surface_panels`] (one collapsible group per def, a widget per knob),
//! and [`control_surface`] which arranges them.

pub mod clock;
pub mod grade;
pub mod meters;
pub mod panels;
pub mod prefs;
pub mod stretch;
pub mod theme;
pub mod timeline;
pub mod transport;
pub mod waveform;
pub mod widgets;

pub use clock::PlayClock;
pub use meters::{meter, Level, Levels};
pub use panels::{gain_for_tags, rebind_values, surface_panels, surface_panels_showing, GroupMeta, Showing};
pub use prefs::UiPrefs;
pub use timeline::{timeline, Geometry, ScrubDrag, ScrubState};
pub use transport::{hotkeys, transport, MicStats, Stats};
pub use weresocool_shared::{Control, CtlStyle, Surface};
pub use widgets::{fmt_time, fmt_value, knob, slider};

use std::collections::HashSet;

/// What the panels asked the host to do this frame, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    /// Put this text on the clipboard, for a host whose window does not.
    Copy(String),
    Seek(usize),
    /// `None` turns the loop off.
    SetLoop(Option<(usize, usize)>),
    Play,
    Pause,
    StopToStart,
    Volume(f32),
    /// How far above the room the mic's gate sits; 1 is the default.
    MicSensitivity(f32),
    /// What the mic's level is multiplied by before it reaches `Mic.g`.
    MicLevel(f32),
    Mute { group: String, on: bool },
    Solo { group: String, on: bool },
    /// `index` into `Surface::controls`; the host writes the slot.
    ParamChanged { index: usize, value: f64 },
    /// The pointer let go of a structural control: the host writes its
    /// number into the source, and the reload is the change.
    Released { index: usize },
    Reset(usize),
    Save,
    ToggleCollapsed(String),
    /// Show or hide what moves the knob `id`, and how far.
    ToggleMods(String),
    /// Keep the knob `id` at the top of the panel, or let it go. The panel
    /// has already done it; a host that remembers pins writes them down.
    TogglePinned(String),
    /// A stage's `mix` knob `id` reads zero (`on: false`) or its value again:
    /// the stage is dry while the knob stays where it was. The host writes
    /// the slot.
    Bypass { id: String, on: bool },
}

/// A note about the last reload, for the status line.
#[derive(Clone, Debug, PartialEq)]
pub enum ReloadNote {
    Ok { when: String },
    Error(String),
}

/// Everything the panels draw from. The host owns it and refreshes the
/// live fields each frame.
#[derive(Default)]
pub struct UiState {
    pub scrub: ScrubState,
    pub clock: PlayClock,
    pub surface: Surface,
    /// One per `surface.controls[i]`: the value the UI shows and edits.
    pub values: Vec<f64>,
    pub groups: Vec<GroupMeta>,
    pub stats: Stats,
    /// The meters, by group name and `master`.
    pub levels: Levels,
    pub last_reload: Option<ReloadNote>,
    pub collapsed: HashSet<String>,
    /// Moving knobs with their second tier shown — what moves them, and
    /// how far — by control id. Folded by default.
    pub mods_open: HashSet<String>,
    /// Stages switched off, by the id of their `mix` knob: the table reads
    /// zero there while the knob keeps its value. An effect's "off" is its
    /// `mix: 0`, so nothing is written and nothing reloads.
    pub bypassed: HashSet<String>,
    /// What is typed in the panel's find box: only the knobs whose name or
    /// panel has it are shown, as one list.
    pub find: String,
    /// The knobs kept at the top of the panel, by control id, in the order
    /// they were pinned.
    pub pinned: Vec<String>,
    /// The piece's name, for the title row.
    pub title: String,
    /// A structural knob has been turned and not yet written to the file.
    pub unsaved: bool,
    /// Where each control's widget landed this frame, by control index —
    /// for tests that drive the panel with a pointer.
    pub widget_rects: Vec<(usize, egui::Rect)>,
    /// Where each group header's `⏻` landed this frame, by group name.
    pub switch_rects: Vec<(String, egui::Rect)>,
    /// Where each recording's stretch picker landed this frame, by the
    /// index of the first control it moves.
    pub strip_rects: Vec<(usize, egui::Rect)>,
}

impl UiState {
    /// A control has been turned away from what the source says.
    pub fn is_dirty(&self, index: usize) -> bool {
        match (self.values.get(index), self.surface.controls.get(index)) {
            (Some(v), Some(c)) => *v != c.init,
            _ => false,
        }
    }

    pub fn dirty_count(&self) -> usize {
        (0..self.values.len()).filter(|i| self.is_dirty(*i)).count()
    }

    /// Adopt a (re)loaded surface: values come from `table_values`
    /// (indexed by slot, what the host read from the knob table), and the
    /// per-group metadata is rebuilt.
    pub fn set_surface(&mut self, surface: Surface, table_values: &[f64]) {
        self.values = surface.controls.iter().map(|c| table_values.get(c.slot as usize).copied().unwrap_or(c.init)).collect();
        self.groups = GroupMeta::from_surface(&surface, &self.groups);
        self.surface = surface;
    }
}

/// The whole surface in one window: transport on top, timeline under it,
/// the knobs filling the rest. A host that wants a different arrangement
/// calls the parts.
pub fn control_surface(ctx: &egui::Context, state: &mut UiState, actions: &mut Vec<UiAction>) {
    theme::apply(ctx);
    let frame = theme::bar_frame();
    egui::TopBottomPanel::top("wsc_transport").frame(frame.clone()).show(ctx, |ui| {
        theme::apply_text(ui);
        transport(ui, &state.stats, &state.scrub, &state.title, state.last_reload.as_ref(), state.levels.get(weresocool_shared::MASTER), actions);
    });
    egui::TopBottomPanel::top("wsc_timeline").frame(frame.clone()).show(ctx, |ui| {
        theme::apply_text(ui);
        timeline(ui, &mut state.scrub, actions);
    });
    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        theme::apply_text(ui);
        surface_panels(ui, state, actions);
    });
}
