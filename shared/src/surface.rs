//! What a piece puts on its control surface, as data. No widgets here: this
//! is the description a host renders, the way a Faust program's `-json` is
//! what its front ends draw from. The parser builds it (`^` on a number
//! declares a knob; `Ctl` before a block knobs every number in it), the render seeds the [`ParamTable`]
//! from it, and a host reads it to lay out groups of controls.

use crate::params::{ParamTable, MAX_CONTROLS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CtlStyle {
    #[default]
    Slider,
    Knob,
    Toggle,
}

/// How a knob's travel maps onto its range: the measure the ear uses for
/// the quantity. `Linear` for things heard as differences — pan, mix,
/// phase, a macro that is already a position. `Log` for things heard as
/// ratios — pitch, frequency, time, gain, rate, Q, drive — so equal travel
/// is an equal ratio: on a cutoff from 1 to 100 the middle of the throw is
/// 10, not 50. A `Log` range that starts at 0 (a gain, a depth) is an
/// exponential taper over 60 dB, the way an audio pot is wound, so the
/// bottom of the throw still reaches zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CtlScale {
    #[default]
    Linear,
    Log,
}

/// The span of a zero-based `Log` taper: 60 dB from the top of the range
/// to the point where the curve bends into zero.
const TAPER_SPAN: f64 = 1000.0;

impl CtlScale {
    /// Where `v` sits on the knob's travel, 0..1.
    pub fn to_travel(self, v: f64, min: f64, max: f64) -> f64 {
        if !(max > min) {
            return 0.0;
        }
        let u = match self {
            CtlScale::Log if min > 0.0 => (v.max(min) / min).ln() / (max / min).ln(),
            CtlScale::Log if min == 0.0 => {
                let k = TAPER_SPAN.ln();
                (1.0 + v.max(0.0) / max * (TAPER_SPAN - 1.0)).ln() / k
            }
            _ => (v - min) / (max - min),
        };
        u.clamp(0.0, 1.0)
    }

    /// The value at travel `u`, 0..1.
    pub fn from_travel(self, u: f64, min: f64, max: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        if !(max > min) {
            return min;
        }
        match self {
            CtlScale::Log if min > 0.0 => min * (max / min).powf(u),
            CtlScale::Log if min == 0.0 => max * ((TAPER_SPAN.ln() * u).exp() - 1.0) / (TAPER_SPAN - 1.0),
            _ => min + u * (max - min),
        }
    }
}

/// Which literal of an `Lfo { … }` block a control moves. `Base` is the
/// value being wobbled — the `ModParam`'s own constant — and is what a bare
/// literal promotes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum CtlKey {
    #[default]
    Base,
    Rate,
    Depth,
    Phase,
}

/// Where in the source a control's value sits: `pad.Gm`, `bell.Lowpass.cutoff`,
/// `shimmer.Fm.rate`, `hall.Delay.time`. `index` is which occurrence of `op`
/// in the def, in pipe order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct CtlPath {
    pub def: String,
    pub op: String,
    pub index: usize,
    /// The named argument for a filter or bus stage (`cutoff`, `time`);
    /// none for a point slot.
    pub key: Option<String>,
    pub lfo_key: Option<CtlKey>,
}

impl CtlPath {
    pub fn to_id(&self) -> String {
        let mut s = format!("{}.{}", self.def, self.op);
        if self.index > 0 {
            s.push_str(&format!("[{}]", self.index));
        }
        if let Some(k) = &self.key {
            s.push('.');
            s.push_str(k);
        }
        match self.lfo_key {
            Some(CtlKey::Rate) => s.push_str(".rate"),
            Some(CtlKey::Depth) => s.push_str(".depth"),
            Some(CtlKey::Phase) => s.push_str(".phase"),
            Some(CtlKey::Base) | None => {}
        }
        s
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub slot: u32,
    /// Stable across reloads: the path for a promoted literal, the written
    /// `name` (or the path) for an explicit `Ctl`.
    pub id: String,
    pub label: String,
    /// The def it lives in — one panel per group.
    pub group: String,
    pub path: CtlPath,
    pub init: f64,
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
    pub style: CtlStyle,
    /// How the travel maps onto the range. `None` until the labeller fills
    /// the slot's own (`control::defaults::default_scale`), unless written.
    #[serde(default)]
    pub scale: Option<CtlScale>,
    /// A hint for the readout: `×`, `× f`, `Hz`, `l`, `turns`, or empty.
    pub unit: String,
    /// Byte range of the literal "Save to source" overwrites, and the text
    /// that was there when the surface was built. None for a control that
    /// came from an imported file.
    pub span: Option<(usize, usize)>,
    pub text: Option<String>,
    /// The literal's distance from the start of its def's `name = {`. The
    /// text the grammar parsed is not the file (imports resolved, visual
    /// blocks stripped), so `span` cannot be trusted against the file;
    /// the def's header can be found there, and this counts from it.
    pub def_offset: Option<usize>,
    /// What stood just before the literal, in its def. The count from the
    /// def's header is off wherever a visual clause was written before the
    /// knob (a `Brush`, a warp's name, a palette: each is read as other
    /// text of another length); these few characters find it again.
    #[serde(default)]
    pub lead: Option<String>,
    pub file: Option<String>,
    /// The number cannot vary in time (`Lm`, `Pm`, `rand_seed`, …), so the
    /// knob does not reach the table: turning it writes the number into the
    /// source, and the reload is the change.
    #[serde(default)]
    pub structural: bool,
    /// Whether `main` reaches the def this knob was written in. False for
    /// an imported def the piece never uses. See `Surface::regroup`.
    #[serde(default = "yes")]
    pub used: bool,
    /// What moves this knob's value from hit to hit, when something does:
    /// the name a drum's macro reads (`kit.wander`), or what kind of thing
    /// (`draw`, `cell`, `wave`). A host draws the hits under the knob.
    #[serde(default)]
    pub moves: Option<String>,
    /// Where the composer put this knob on the panel: `^1 { group: "body" }`.
    /// `group` stays the def the knob lives in, which is what mute, solo and
    /// a mover's own knobs go by; this only says which panel it is drawn in.
    #[serde(default)]
    pub place: Option<String>,
    /// The recording this number is a time in, as the piece names it: the
    /// `from` or `to` of a `Sample`, or where a `Slice` of one starts. A
    /// host draws it on the recording's outline.
    #[serde(default)]
    pub recording: Option<String>,
    /// For the start of a `Slice` of a recording whose end moves with it:
    /// how many seconds the slice lasts. A host draws the stretch from the
    /// knob to there.
    #[serde(default)]
    pub lasts: Option<f64>,
}

impl Control {
    /// A value as the source would have it. A time in a recording is a
    /// decimal, to the millisecond, as it is written by hand; anything else
    /// is a ratio (see [`rational_text`]).
    pub fn written(&self, v: f64) -> String {
        if self.recording.is_none() {
            return rational_text(v, self.step);
        }
        let text = format!("{:.3}", v.max(0.0));
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub controls: Vec<u32>,
}

/// A control is used unless the labeller says otherwise.
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Surface {
    pub controls: Vec<Control>,
    pub groups: Vec<Group>,
}

/// The panel the knobs written on their own are drawn in.
pub const PIECE_PANEL: &str = "piece";

impl Surface {
    pub fn is_empty(&self) -> bool {
        self.controls.is_empty()
    }

    /// Take the next slot for `control` (its `slot` field is overwritten).
    pub fn alloc(&mut self, mut control: Control) -> Result<u32, String> {
        if self.controls.len() >= MAX_CONTROLS {
            return Err(format!("a piece may have at most {MAX_CONTROLS} controls"));
        }
        if !control.id.is_empty() && self.controls.iter().any(|c| c.id == control.id) {
            return Err(format!("two controls are named `{}`", control.id));
        }
        let slot = self.controls.len() as u32;
        control.slot = slot;
        self.controls.push(control);
        Ok(slot)
    }

    pub fn find(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.id == id)
    }

    /// The knobs in a constant position: structural, and named for the op
    /// that holds them (`Lm`, `rand_seed`). `group` is the header's for a
    /// header knob; a def's knob is placed by the labeling pass.
    pub fn mark_structural(&mut self, slots: &[u32], op: &str, key: Option<&str>, group: Option<&str>) {
        self.name_slots(slots, op, key, group);
        for &slot in slots {
            if let Some(c) = self.controls.get_mut(slot as usize) {
                c.structural = true;
            }
        }
    }

    /// Say what a control is for, without saying it rewrites the source.
    /// A number read at play rather than at parse is named this way.
    pub fn name_slots(&mut self, slots: &[u32], op: &str, key: Option<&str>, group: Option<&str>) {
        for &slot in slots {
            let Some(c) = self.controls.get_mut(slot as usize) else { continue };
            c.path.op = op.to_string();
            c.path.key = key.map(str::to_string);
            if let Some(g) = group {
                c.group = g.to_string();
            }
        }
    }

    /// Each slot's range, by slot — what a delay line is sized for.
    pub fn slot_ranges(&self) -> Vec<(f64, f64)> {
        self.controls.iter().map(|c| (c.min, c.max)).collect()
    }

    /// Rebuild `groups` from the controls' `group` fields, in first-seen
    /// order. A control the piece cannot reach is left out: an import
    /// carries a knob for every def in the file, and a piece's surface is
    /// what the piece uses. The control keeps its slot and its init, so
    /// indexing and seeding are untouched — it is only not shown.
    pub fn regroup(&mut self) {
        self.groups.clear();
        for c in self.controls.iter().filter(|c| c.used) {
            let panel = c.place.as_deref().unwrap_or(c.group.as_str());
            match self.groups.iter_mut().find(|g| g.name == panel) {
                Some(g) => g.controls.push(c.slot),
                None => self.groups.push(Group { name: panel.to_string(), controls: vec![c.slot] }),
            }
        }
        self.gather_the_knobs_that_stand_alone();
    }

    /// A value written on its own (`deep = ^1/4`) is a def with one knob, and
    /// would be a panel with one row and a header saying the same word.
    /// Two or more of those are one panel, where the first of them stood, in
    /// the order they are written. A knob given a `group` is where it was put.
    fn gather_the_knobs_that_stand_alone(&mut self) {
        let alone = |g: &Group, controls: &[Control]| match g.controls.as_slice() {
            [slot] => controls.get(*slot as usize).is_some_and(|c| c.place.is_none() && c.label == g.name && c.recording.is_none()),
            _ => false,
        };
        let Some(first) = self.groups.iter().position(|g| alone(g, &self.controls)) else { return };
        let gathered: Vec<u32> = self.groups.iter().filter(|g| alone(g, &self.controls)).map(|g| g.controls[0]).collect();
        if gathered.len() < 2 || self.groups.iter().any(|g| g.name == PIECE_PANEL) {
            return;
        }
        let controls = &self.controls;
        let mut at = 0;
        let mut kept_before = 0;
        self.groups.retain(|g| {
            let keep = !alone(g, controls);
            if keep && at < first {
                kept_before += 1;
            }
            at += 1;
            keep
        });
        self.groups.insert(kept_before, Group { name: PIECE_PANEL.to_string(), controls: gathered });
    }

    /// Every slot takes its written `init`. What an offline render does
    /// before rendering, so a print is what the source says.
    pub fn seed(&self, table: &ParamTable) {
        for c in &self.controls {
            table.set(c.slot, c.init);
        }
    }

    /// A reload: a knob the composer has been turning keeps its live value
    /// if the same `id` is still there with the same `init` (the source did
    /// not move under it); everything else is seeded. Old values are all
    /// read before any slot is written, because slot numbers shift when a
    /// control is added above another.
    pub fn adopt_values(&self, prev: Option<&Surface>, table: &ParamTable) {
        let carried: Vec<Option<f64>> = self
            .controls
            .iter()
            .map(|c| {
                let old = prev?.find(&c.id)?;
                (old.init == c.init).then(|| table.get(old.slot))
            })
            .collect();
        for (c, v) in self.controls.iter().zip(carried) {
            table.set(c.slot, v.unwrap_or(c.init));
        }
    }
}

/// A value as the language would write it: `3`, `5/2`, `-3/4`. A knob
/// lands on a float; the source wants a ratio. The nearest fraction with a
/// denominator up to 64 is taken when it is within a part in 10⁶, one up to
/// 1024 when it is exact, otherwise a short decimal. With `step`, the value is snapped first.
pub fn rational_text(v: f64, step: Option<f64>) -> String {
    let v = match step {
        Some(s) if s > 0.0 => (v / s).round() * s,
        _ => v,
    };
    if !v.is_finite() {
        return "0".to_string();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let x = v.abs();
    // Continued-fraction convergents until the denominator passes 1024.
    let (mut p0, mut q0, mut p1, mut q1) = (0i64, 1i64, 1i64, 0i64);
    let mut r = x;
    for _ in 0..64 {
        let a = r.floor();
        let (p2, q2) = (a as i64 * p1 + p0, a as i64 * q1 + q0);
        if q2 > 1024 {
            break;
        }
        (p0, q0, p1, q1) = (p1, q1, p2, q2);
        let approx = p1 as f64 / q1 as f64;
        // A small denominator may be approximate (a knob near 2/3 is 2/3);
        // a large one must be exact, or `1013/1024` replaces `0.9893`.
        let tol = if q1 <= 64 { 1e-6 } else { 1e-10 };
        if (approx - x).abs() <= tol * x.max(1.0) {
            return if q1 == 1 { format!("{sign}{p1}") } else { format!("{sign}{p1}/{q1}") };
        }
        let frac = r - a;
        if frac < 1e-12 {
            break;
        }
        r = 1.0 / frac;
    }
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{sign}{s}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::TEST_SLOT_BASE;

    #[test]
    fn rational_text_writes_what_the_language_reads() {
        assert_eq!(rational_text(2.5, None), "5/2");
        assert_eq!(rational_text(3.0, None), "3");
        assert_eq!(rational_text(-0.75, None), "-3/4");
        assert_eq!(rational_text(1.0 / 3.0, None), "1/3");
        assert_eq!(rational_text(0.0, None), "0");
        assert_eq!(rational_text(0.123456789, None), "0.1235");
        assert_eq!(rational_text(2.49, Some(0.5)), "5/2");
    }

    fn control(id: &str, init: f64) -> Control {
        Control {
            slot: 0,
            id: id.to_string(),
            label: id.to_string(),
            group: "g".into(),
            path: CtlPath::default(),
            init,
            min: 0.0,
            max: 4.0,
            step: None,
            style: CtlStyle::Slider,
            scale: None,
            unit: String::new(),
            span: None,
            text: None,
            def_offset: None,
            lead: None,
            file: None,
            structural: false,
            used: true,
            moves: None,
            place: None,
            recording: None,
            lasts: None,
        }
    }

    #[test]
    fn knobs_written_on_their_own_share_one_panel() {
        let mut surface = Surface::default();
        for (id, group) in [("loud", "main"), ("deep", "deep"), ("cutoff", "voice"), ("size", "size"), ("thick", "thick")] {
            let mut c = control(id, 1.0);
            c.group = group.to_string();
            surface.alloc(c).unwrap();
        }
        surface.regroup();
        let panels: Vec<(&str, Vec<u32>)> = surface.groups.iter().map(|g| (g.name.as_str(), g.controls.clone())).collect();
        assert_eq!(panels, vec![("main", vec![0]), (PIECE_PANEL, vec![1, 3, 4]), ("voice", vec![2])]);
        assert_eq!(surface.controls[1].group, "deep");
    }

    #[test]
    fn a_written_group_is_the_panel_a_knob_is_drawn_in() {
        let mut surface = Surface::default();
        for (id, place) in [("size", Some("body")), ("tail", Some("trail")), ("lean", Some("body")), ("alone", None)] {
            let mut c = control(id, 1.0);
            c.group = id.to_string();
            c.place = place.map(str::to_string);
            surface.alloc(c).unwrap();
        }
        surface.regroup();
        let panels: Vec<(&str, Vec<u32>)> = surface.groups.iter().map(|g| (g.name.as_str(), g.controls.clone())).collect();
        assert_eq!(panels, vec![("body", vec![0, 2]), ("trail", vec![1]), ("alone", vec![3])]);
        assert_eq!(surface.controls[0].group, "size");
    }

    #[test]
    fn adopt_carries_a_live_value_across_a_slot_shift() {
        let table = ParamTable::new();
        let mut old = Surface::default();
        let a = old.alloc(control("a", 1.0)).unwrap();
        let b = old.alloc(control("b", 2.0)).unwrap();
        old.seed(&table);
        table.set(b, 3.5); // the composer turned b

        // A control inserted above b: slots shift, b's init unchanged, a's init changed.
        let mut new = Surface::default();
        new.alloc(control("z", 9.0)).unwrap();
        let a2 = new.alloc(control("a", 1.5)).unwrap();
        let b2 = new.alloc(control("b", 2.0)).unwrap();
        new.adopt_values(Some(&old), &table);
        assert_eq!(table.get(0), 9.0);
        assert_eq!(table.get(a2), 1.5, "init moved: reseed");
        assert_eq!(table.get(b2), 3.5, "same id, same init: carried");
        let _ = (a, TEST_SLOT_BASE);
    }

    #[test]
    fn alloc_refuses_a_duplicate_id() {
        let mut s = Surface::default();
        s.alloc(control("a", 1.0)).unwrap();
        assert!(s.alloc(control("a", 1.0)).is_err());
    }
}

#[cfg(test)]
mod scale_tests {
    use super::CtlScale::{Linear, Log};

    #[test]
    fn a_log_throw_is_ratios() {
        // The middle of 1..100 is 10, of 1/4..4 is 1.
        assert!((Log.from_travel(0.5, 1.0, 100.0) - 10.0).abs() < 1e-9);
        assert!((Log.from_travel(0.5, 0.25, 4.0) - 1.0).abs() < 1e-9);
        assert!((Linear.from_travel(0.5, 1.0, 100.0) - 50.5).abs() < 1e-9);
    }

    #[test]
    fn a_zero_based_log_throw_still_reaches_zero_and_spans_60_db() {
        assert_eq!(Log.from_travel(0.0, 0.0, 4.0), 0.0);
        assert!((Log.from_travel(1.0, 0.0, 4.0) - 4.0).abs() < 1e-9);
        let mid = Log.from_travel(0.5, 0.0, 4.0);
        assert!((mid / 4.0 - 1.0 / 31.6).abs() < 0.002, "half the throw is about 30 dB down: {mid}");
    }

    #[test]
    fn travel_round_trips() {
        for (lo, hi) in [(1.0, 100.0), (0.0, 4.0), (0.25, 4.0), (-1.0, 1.0)] {
            for s in [Linear, Log] {
                for k in 0..=20 {
                    let u = k as f64 / 20.0;
                    let v = s.from_travel(u, lo, hi);
                    assert!((s.to_travel(v, lo, hi) - u).abs() < 1e-9, "{s:?} {lo}..{hi} at {u}");
                }
            }
        }
    }
}
