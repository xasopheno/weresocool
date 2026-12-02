//! What survives a relaunch: window size, which groups are folded, the
//! loop region, volume. Saved next to the piece as `<piece>.ui.json` —
//! distinct from kintaro's `<piece>.json`, which holds its camera.

use serde::{Deserialize, Serialize};

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub window: Option<[f32; 2]>,
    #[serde(default)]
    pub collapsed: Vec<String>,
    /// The moving knobs whose second tier — what moves them, and how far —
    /// is shown, by control id.
    #[serde(default)]
    pub mods_open: Vec<String>,
    /// The knobs kept at the top of the panel, by control id.
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub loop_region: Option<(usize, usize)>,
    #[serde(default)]
    pub loop_enabled: bool,
    #[serde(default = "one")]
    pub volume: f32,
    /// How far over the room the mic's gate sat last time, so a room you
    /// have already tuned for stays tuned.
    #[serde(default)]
    pub mic_sensitivity: Option<f32>,
    /// What the mic's level read as last time.
    #[serde(default)]
    pub mic_level: Option<f32>,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self { window: None, collapsed: Vec::new(), mods_open: Vec::new(), pinned: Vec::new(), loop_region: None, loop_enabled: false, volume: 1.0, mic_sensitivity: None, mic_level: None }
    }
}

impl UiPrefs {
    /// Where a piece's prefs live.
    pub fn path_for(piece: &std::path::Path) -> std::path::PathBuf {
        let mut s = piece.as_os_str().to_owned();
        s.push(".ui.json");
        std::path::PathBuf::from(s)
    }
}
