//! Level meters: what the engine reported, with ballistics, and the bar
//! that draws one.
//!
//! The engine raises a peak per group and for the master a block at a
//! time (`weresocool_shared::Meters`); the host takes them each frame
//! and feeds them here. A meter shows the loudest thing since the last
//! frame and then falls at a fixed rate in dB, with a peak-hold mark that
//! sits for a moment before it drops — the two things a meter needs to be
//! readable at 60 frames a second.

use std::collections::HashMap;

use crate::theme;

/// dB per second a meter falls.
const FALL_DB_PER_SEC: f32 = 36.0;
/// Seconds the peak mark holds.
const HOLD_SECS: f32 = 1.2;
/// The bottom of the scale.
pub const FLOOR_DB: f32 = -60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// Shown level, dB.
    pub db: f32,
    /// The held peak, dB, and how long it has left.
    pub hold_db: f32,
    hold_left: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self { db: FLOOR_DB, hold_db: FLOOR_DB, hold_left: 0.0 }
    }
}

impl Level {
    /// A level shown at `db`, nothing held.
    pub fn at(db: f32) -> Level {
        Level { db, hold_db: FLOOR_DB, hold_left: 0.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub by_name: HashMap<String, Level>,
}

pub fn to_db(peak: f32) -> f32 {
    if peak <= 0.0 {
        FLOOR_DB
    } else {
        (20.0 * peak.log10()).max(FLOOR_DB)
    }
}

impl Levels {
    /// Take in what the engine reported since the last frame, then let
    /// every meter fall by `dt` seconds' worth.
    pub fn feed(&mut self, fresh: HashMap<String, f32>, dt: f32) {
        for (name, peak) in fresh {
            let db = to_db(peak);
            let l = self.by_name.entry(name).or_default();
            if db >= l.db {
                l.db = db;
            }
            if db >= l.hold_db {
                l.hold_db = db;
                l.hold_left = HOLD_SECS;
            }
        }
        let fall = FALL_DB_PER_SEC * dt.max(0.0);
        for l in self.by_name.values_mut() {
            l.db = (l.db - fall).max(FLOOR_DB);
            l.hold_left -= dt;
            if l.hold_left <= 0.0 {
                l.hold_db = (l.hold_db - fall).max(FLOOR_DB);
            }
        }
    }

    pub fn get(&self, name: &str) -> Level {
        self.by_name.get(name).copied().unwrap_or_default()
    }
}

/// A horizontal bar from the floor to 0 dB, the last dB before the top in
/// red, the held peak as a tick. Returns the response so a host can hover it.
pub fn meter(ui: &mut egui::Ui, level: Level, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(2), theme::track());
    let frac = |db: f32| ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
    let x_of = |db: f32| rect.left() + frac(db) * rect.width();
    if level.db > FLOOR_DB {
        let hot = level.db > -1.0;
        let fill = egui::Rect::from_min_max(rect.min, egui::pos2(x_of(level.db), rect.max.y));
        painter.rect_filled(fill, egui::CornerRadius::same(2), if hot { theme::warn() } else { theme::accent() });
    }
    if level.hold_db > FLOOR_DB {
        let x = x_of(level.hold_db);
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(1.5f32, theme::playhead()));
    }
    // the -12 and -6 marks
    for db in [-12.0f32, -6.0] {
        let x = x_of(db);
        painter.line_segment([egui::pos2(x, rect.bottom() - 3.0), egui::pos2(x, rect.bottom())], egui::Stroke::new(1.0f32, theme::dim()));
    }
    resp.on_hover_text(format!("{:.1} dB  peak {:.1} dB", level.db, level.hold_db))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meter_jumps_up_and_falls_at_its_rate_while_the_peak_holds() {
        let mut ls = Levels::default();
        let mut fresh = HashMap::new();
        fresh.insert("a".to_string(), 0.5f32);
        ls.feed(fresh, 0.0);
        let l = ls.get("a");
        assert!((l.db - -6.02).abs() < 0.05, "{}", l.db);
        ls.feed(HashMap::new(), 0.5);
        let l = ls.get("a");
        assert!((l.db - (-6.02 - 18.0)).abs() < 0.1, "fell 18 dB in half a second: {}", l.db);
        assert!((l.hold_db - -6.02).abs() < 0.05, "the peak holds: {}", l.hold_db);
        ls.feed(HashMap::new(), 1.0);
        assert!(ls.get("a").hold_db < -6.1, "and then drops");
        assert_eq!(ls.get("nothing").db, FLOOR_DB);
    }
}
