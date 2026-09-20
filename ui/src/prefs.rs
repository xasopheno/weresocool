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
    #[serde(default)]
    pub loop_region: Option<(usize, usize)>,
    #[serde(default)]
    pub loop_enabled: bool,
    #[serde(default = "one")]
    pub volume: f32,
    #[serde(default)]
    pub scenes: Vec<crate::Scene>,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self { window: None, collapsed: Vec::new(), loop_region: None, loop_enabled: false, volume: 1.0, scenes: Vec::new() }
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
