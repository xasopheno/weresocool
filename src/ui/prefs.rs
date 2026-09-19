//! Load and save `<piece>.ui.json`, debounced.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use weresocool_ui::UiPrefs;

pub struct PrefsStore {
    path: PathBuf,
    pub prefs: UiPrefs,
    dirty: bool,
    last_write: Instant,
}

impl PrefsStore {
    pub fn load(piece: &Path) -> Self {
        let path = UiPrefs::path_for(piece);
        let prefs = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self { path, prefs, dirty: false, last_write: Instant::now() }
    }

    pub fn update(&mut self, f: impl FnOnce(&mut UiPrefs)) {
        let before = self.prefs.clone();
        f(&mut self.prefs);
        if self.prefs != before {
            self.dirty = true;
        }
    }

    /// Write if something changed and a second has passed since the last write.
    pub fn flush_if_due(&mut self) {
        if self.dirty && self.last_write.elapsed() > Duration::from_secs(1) {
            self.flush();
        }
    }

    pub fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.prefs) {
            let _ = std::fs::write(&self.path, json);
        }
        self.dirty = false;
        self.last_write = Instant::now();
    }
}
