//! The stretch of a recording a `Sample` plays, picked on the recording
//! itself: its outline, a handle on `from` and one on `to`, and a mark
//! under each stretch that holds one pitch. Drawn over the two knobs it
//! moves, which stay as they are for typing-fine work.
//!
//! Drag across the recording to choose from there to there, or drag a
//! handle to move one end. Scroll to come closer or stand back, and
//! sideways to move along; the strip above is all of the recording, and a
//! click or a drag in it moves what is in view. Click a mark to take that
//! note.
//!
//! Where a `Slice` of a recording starts is picked the same way: one
//! handle, with the slice's own length after it. A click or a drag puts
//! the start there, and a click on a mark puts it at that note.

use crate::{theme, UiAction, UiState};
use egui::{pos2, vec2, Rect, Sense, Stroke};
use weresocool_shared::Recording;

const HEIGHT: f32 = 96.0;
/// The strip above it that shows all of the recording and what part is in
/// view.
const MAP: f32 = 12.0;
/// How near a handle the pointer has to be to take it, in points.
const GRAB: f32 = 7.0;
/// The band along the bottom where the held notes are marked.
const MARKS: f32 = 10.0;
/// A drag held this near an end of the outline moves the view along.
const NEAR_AN_EDGE: f32 = 14.0;
/// `from` and `to` come no closer than this, in seconds.
const CLOSEST: f64 = 0.01;
/// The view comes no closer than this many seconds across.
const NEAREST: f64 = 0.05;

/// The `from` and `to` knobs of one `Sample`, either of which may be there
/// without the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub from: Option<usize>,
    pub to: Option<usize>,
    pub file: String,
    /// With a `from` and no `to`: how many seconds on the end is, moving
    /// with the start. The start of a `Slice`.
    pub lasts: Option<f64>,
}

impl Pair {
    fn first(&self) -> usize {
        self.from.into_iter().chain(self.to).min().unwrap_or(0)
    }
}

/// What the pointer took hold of when it went down.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    From,
    To,
    /// Both ends, drawn out from where the pointer went down.
    Both,
    /// The whole stretch, as long as it is, moved along with the pointer.
    Along,
}

/// The part of the recording in view, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub from: f64,
    pub to: f64,
}

impl View {
    /// The chosen stretch with room either side, or the whole recording
    /// when the stretch is most of it.
    pub fn around(from: f64, to: f64, whole: f64) -> View {
        let chosen = (to - from).max(0.0);
        if chosen * 2.0 >= whole {
            return View { from: 0.0, to: whole };
        }
        let room = (chosen * 1.5).max(0.5);
        View { from: from - room, to: to + room }.within(whole)
    }

    fn within(self, whole: f64) -> View {
        let across = (self.to - self.from).clamp(NEAREST.min(whole), whole.max(NEAREST));
        let from = self.from.clamp(0.0, (whole - across).max(0.0));
        View { from, to: from + across }
    }

    fn x_of(&self, t: f64, rect: Rect) -> f32 {
        rect.left() + ((t - self.from) / (self.to - self.from)) as f32 * rect.width()
    }

    fn t_of(&self, x: f32, rect: Rect) -> f64 {
        self.from + ((x - rect.left()) / rect.width()) as f64 * (self.to - self.from)
    }
}

/// The pair control `i` belongs to, when `i` is the first of it: the row
/// the picker is drawn over. A `from` goes with the `to` written nearest
/// it on the same recording in the same def.
pub fn pair_starting_at(state: &UiState, i: usize) -> Option<Pair> {
    let controls = &state.surface.controls;
    let key = |j: usize| controls[j].path.key.as_deref();
    let c = controls.get(i)?;
    let file = c.recording.clone()?;
    if !matches!(key(i), Some("from" | "to")) {
        return Some(Pair { from: Some(i), to: None, file, lasts: c.lasts });
    }
    let nearest = |j: usize, wanted: &str| {
        let at = controls[j].span.map(|s| s.0 as i64).unwrap_or(0);
        (0..controls.len())
            .filter(|k| key(*k) == Some(wanted) && controls[*k].recording == controls[j].recording && controls[*k].group == controls[j].group)
            .min_by_key(|k| (controls[*k].span.map(|s| s.0 as i64).unwrap_or(0) - at).abs())
    };
    let other = match key(i)? {
        "from" => nearest(i, "to").filter(|to| nearest(*to, "from") == Some(i)),
        "to" => nearest(i, "from").filter(|from| nearest(*from, "to") == Some(i)),
        _ => return None,
    };
    let pair = match key(i)? {
        "from" => Pair { from: Some(i), to: other, file, lasts: None },
        _ => Pair { from: other, to: Some(i), file, lasts: None },
    };
    (pair.first() == i).then_some(pair)
}

fn set(state: &mut UiState, actions: &mut Vec<UiAction>, index: usize, seconds: f64) {
    let Some(c) = state.surface.controls.get(index) else { return };
    let value = ((seconds.clamp(c.min, c.max)) * 1000.0).round() / 1000.0;
    if state.values[index] != value {
        state.values[index] = value;
        actions.push(UiAction::ParamChanged { index, value });
    }
}

/// The stretch as a piece writes it, to paste into one.
pub fn as_written(file: &str, from: f64, to: f64) -> String {
    let number = |t: f64| {
        let said = format!("{t:.3}");
        said.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!("Sample(\"{file}\") Ctl {{ from: {}, to: {} }}", number(from), number(to))
}

/// Start the stretch at `start`, as long as it was.
fn move_along(state: &mut UiState, actions: &mut Vec<UiAction>, pair: &Pair, start: f64, long: f64, whole: f64) {
    let (Some(from), Some(to)) = (pair.from, pair.to) else { return };
    let start = ((start.clamp(0.0, (whole - long).max(0.0))) * 1000.0).round() / 1000.0;
    set(state, actions, from, start);
    set(state, actions, to, start + long);
}

fn let_go(state: &UiState, actions: &mut Vec<UiAction>, index: Option<usize>) {
    if let Some(index) = index.filter(|i| state.is_dirty(*i)) {
        actions.push(UiAction::Released { index });
    }
}

pub fn picker(ui: &mut egui::Ui, state: &mut UiState, pair: &Pair, actions: &mut Vec<UiAction>) {
    let Some(recording) = weresocool_shared::recording_of(&pair.file) else {
        ui.label(egui::RichText::new(format!("reading {}", pair.file)).color(theme::dim()).small());
        return;
    };
    let whole = recording.seconds;
    if !(whole > 0.0) {
        return;
    }
    let chosen = |state: &UiState| {
        let from = pair.from.map_or(0.0, |i| state.values[i]);
        let to = match (pair.to, pair.lasts) {
            (Some(i), _) => state.values[i],
            (None, Some(lasts)) => (from + lasts).min(whole),
            (None, None) => whole,
        };
        (from, to)
    };
    let both = pair.from.is_some() && pair.to.is_some();
    let (from, to) = chosen(state);
    let id = ui.id().with(("stretch", pair.first()));
    let mut view: View = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| View::around(from, to, whole));

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{}   {from:.3} to {to:.3} s", pair.file)).color(theme::dim()).small());
        if ui.small_button("all").on_hover_text("see the whole recording").clicked() {
            view = View { from: 0.0, to: whole };
        }
        if ui.small_button("near").on_hover_text("see what is chosen").clicked() {
            view = View::around(from, to, whole);
        }
        if both {
            let mut kept: bool = ui.data(|d| d.get_temp(id.with("kept"))).unwrap_or(false);
            if ui.selectable_label(kept, egui::RichText::new(if kept { "🔒" } else { "🔓" }).small()).on_hover_text("lock the length: a drag moves the stretch").clicked() {
                kept = !kept;
                ui.data_mut(|d| d.insert_temp(id.with("kept"), kept));
            }
            if ui.small_button("copy").on_hover_text("copy this stretch as a Sample to paste in a piece").clicked() {
                ui.ctx().copy_text(as_written(&pair.file, from, to));
                actions.push(UiAction::Copy(as_written(&pair.file, from, to)));
            }
        }
    });
    let across = (ui.available_width() - 12.0).max(120.0);

    let (map, on_map) = ui.allocate_exact_size(vec2(across, MAP), Sense::click_and_drag());
    let all = View { from: 0.0, to: whole };
    if let (true, Some(pointer)) = (on_map.dragged() || on_map.clicked(), on_map.interact_pointer_pos()) {
        let half = (view.to - view.from) / 2.0;
        let middle = all.t_of(pointer.x, map);
        view = View { from: middle - half, to: middle + half }.within(whole);
    }

    let (rect, response) = ui.allocate_exact_size(vec2(across, HEIGHT), Sense::click_and_drag());
    state.strip_rects.push((pair.first(), rect));
    let marks = Rect::from_min_max(pos2(rect.left(), rect.bottom() - MARKS), rect.max);

    if response.drag_started() {
        let x = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos()).map_or(rect.center().x, |p| p.x);
        let handles = [(pair.from, from, Held::From), (pair.to, to, Held::To)];
        let held = handles
            .iter()
            .filter(|(index, _, _)| index.is_some())
            .map(|(_, t, held)| ((view.x_of(*t, rect) - x).abs(), *held))
            .filter(|(away, _)| *away <= GRAB)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(if both { Held::Both } else { Held::From }, |(_, held)| held);
        let kept = both && ui.data(|d| d.get_temp(id.with("kept"))).unwrap_or(false);
        // An end of a stretch is drawn out from the other end, so one
        // dragged past the other goes on as the other.
        let (held, pressed) = match held {
            // Its length kept, the stretch is carried by where it was
            // taken hold of: `pressed` is how far that is from its start.
            _ if kept => (Held::Along, view.t_of(x, rect) - from),
            Held::From if both => (Held::Both, to),
            Held::To if both => (Held::Both, from),
            _ => (held, view.t_of(x, rect)),
        };
        ui.data_mut(|d| {
            d.insert_temp(id.with("held"), held);
            d.insert_temp(id.with("pressed"), pressed);
        });
    }
    let held: Option<Held> = ui.data(|d| d.get_temp(id.with("held")));
    if let (true, Some(held), Some(pointer)) = (response.dragged(), held, response.interact_pointer_pos()) {
        // Held at an edge or past it, the view moves along under the
        // pointer, faster the further out it is.
        let past = (pointer.x - (rect.right() - NEAR_AN_EDGE)).max(0.0) + (pointer.x - (rect.left() + NEAR_AN_EDGE)).min(0.0);
        if past != 0.0 {
            let by = (past / rect.width()) as f64 * (view.to - view.from) * ui.input(|i| i.stable_dt.min(0.1)) as f64 * 8.0;
            view = View { from: view.from + by, to: view.to + by }.within(whole);
            ui.ctx().request_repaint();
        }
        let t = view.t_of(pointer.x.clamp(rect.left(), rect.right()), rect);
        match held {
            Held::From => set(state, actions, pair.from.unwrap_or(0), if pair.to.is_some() { t.min(to - CLOSEST) } else { t }),
            Held::To => set(state, actions, pair.to.unwrap_or(0), t.max(from + CLOSEST)),
            Held::Along => {
                let into: f64 = ui.data(|d| d.get_temp(id.with("pressed"))).unwrap_or(0.0);
                move_along(state, actions, pair, t - into, to - from, whole);
            }
            Held::Both => {
                let pressed: f64 = ui.data(|d| d.get_temp(id.with("pressed"))).unwrap_or(t);
                let (a, b) = (pressed.min(t).clamp(0.0, whole - CLOSEST), pressed.max(t));
                set(state, actions, pair.from.unwrap_or(0), a);
                set(state, actions, pair.to.unwrap_or(0), b.max(a + CLOSEST));
            }
        }
    }
    if response.drag_stopped() {
        match held {
            Some(Held::From) => let_go(state, actions, pair.from),
            Some(Held::To) => let_go(state, actions, pair.to),
            Some(Held::Both | Held::Along) => {
                let_go(state, actions, pair.from);
                let_go(state, actions, pair.to);
            }
            None => {}
        }
        ui.data_mut(|d| d.remove::<Held>(id.with("held")));
    }
    if let (true, Some(pointer)) = (response.clicked(), response.interact_pointer_pos()) {
        let t = view.t_of(pointer.x, rect);
        match recording.steady_at(t).filter(|_| marks.contains(pointer)).cloned() {
            Some(note) => {
                if let Some(i) = pair.from {
                    set(state, actions, i, note.from);
                }
                if let Some(i) = pair.to {
                    set(state, actions, i, note.to);
                }
                let_go(state, actions, pair.from);
                let_go(state, actions, pair.to);
            }
            None if !both => {
                if let Some(i) = pair.from.or(pair.to) {
                    set(state, actions, i, t);
                    let_go(state, actions, Some(i));
                }
            }
            // Its length kept, a click starts the stretch there.
            None if ui.data(|d| d.get_temp(id.with("kept"))).unwrap_or(false) => {
                move_along(state, actions, pair, t, to - from, whole);
                let_go(state, actions, pair.from);
                let_go(state, actions, pair.to);
            }
            None => {}
        }
    }
    if let Some(pointer) = response.hover_pos() {
        let (scroll, pinch) = ui.input_mut(|i| (std::mem::take(&mut i.smooth_scroll_delta), i.zoom_delta()));
        let closer = (pinch as f64) * (scroll.y as f64 * 0.01).exp();
        if closer != 1.0 || scroll.x != 0.0 {
            let about = view.t_of(pointer.x, rect);
            let along = -(scroll.x / rect.width()) as f64 * (view.to - view.from);
            view = View { from: about - (about - view.from) / closer + along, to: about + (view.to - about) / closer + along }.within(whole);
        }
    }
    ui.data_mut(|d| d.insert_temp(id, view));

    let (from, to) = chosen(state);
    let painter = ui.painter_at(map);
    painter.rect_filled(map, 2.0, theme::track());
    draw_outline(&painter, &recording, all, map, (from, to));
    let seen = Rect::from_min_max(pos2(all.x_of(view.from, map), map.top()), pos2(all.x_of(view.to, map).max(all.x_of(view.from, map) + 2.0), map.bottom()));
    painter.rect_stroke(seen, 1.0, Stroke::new(1.0f32, theme::accent()), egui::StrokeKind::Inside);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, theme::track());
    let (left, right) = (view.x_of(from, rect).clamp(rect.left(), rect.right()), view.x_of(to, rect).clamp(rect.left(), rect.right()));
    painter.rect_filled(Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom())), 0.0, theme::accent_dim());
    draw_outline(&painter, &recording, view, Rect::from_min_max(rect.min, pos2(rect.right(), marks.top())), (from, to));
    for note in recording.steady.iter().filter(|n| n.to >= view.from && n.from <= view.to) {
        let (a, b) = (view.x_of(note.from, rect).max(rect.left()), view.x_of(note.to, rect).min(rect.right()));
        let taken = (note.from - from).abs() < 0.002 && (pair.to.is_none() || (note.to - to).abs() < 0.002);
        let colour = if taken { theme::accent() } else { theme::dim() };
        painter.rect_filled(Rect::from_min_max(pos2(a, marks.top() + 2.0), pos2(b.max(a + 1.0), marks.bottom() - 1.0)), 1.0, colour);
    }
    for (index, t) in [(pair.from, from), (pair.to, to)] {
        if index.is_some() && t >= view.from && t <= view.to {
            let x = view.x_of(t, rect);
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5f32, theme::accent()));
            painter.rect_filled(Rect::from_center_size(pos2(x, rect.top() + 3.0), vec2(5.0, 6.0)), 1.0, theme::accent());
        }
    }
    if let Some(pointer) = response.hover_pos() {
        let t = view.t_of(pointer.x, rect);
        let said = match recording.steady_at(t).filter(|_| marks.contains(pointer)) {
            Some(note) => format!("{:.0} Hz   {:.2} to {:.2} s", note.hz, note.from, note.to),
            None => format!("{t:.2} s"),
        };
        response.on_hover_text_at_pointer(said);
    }
}

/// The recording's outline across `rect`, as tall as the loudest thing in
/// view, and brighter inside the chosen stretch.
fn draw_outline(painter: &egui::Painter, recording: &Recording, view: View, rect: Rect, chosen: (f64, f64)) {
    let (lowest, highest) = recording.reach(view.from, view.to);
    let tallest = lowest.abs().max(highest.abs()).max(1e-4);
    let (middle, half) = (rect.center().y, rect.height() * 0.5 - 2.0);
    for column in 0..rect.width().ceil() as usize {
        let x = rect.left() + column as f32;
        let (a, b) = (view.t_of(x, rect), view.t_of(x + 1.0, rect));
        if b < 0.0 || a > recording.seconds {
            continue;
        }
        let (low, high) = recording.reach(a, b);
        let inside = b >= chosen.0 && a <= chosen.1;
        let colour = if inside { theme::panel_text_color() } else { theme::dim() };
        let (top, bottom) = (middle - high / tallest * half, middle - low / tallest * half);
        painter.line_segment([pos2(x + 0.5, top.min(bottom - 1.0)), pos2(x + 0.5, bottom)], Stroke::new(1.0f32, colour));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::surface_panels;
    use std::sync::Arc;
    use weresocool_shared::{Control, CtlPath, CtlStyle, Steady, Surface};

    /// Ten seconds, with a note held from 6 to 7.
    fn take(_file: &str) -> Option<Arc<Recording>> {
        Some(Arc::new(Recording { seconds: 10.0, outline: vec![(-0.5, 0.5); 1000], steady: vec![Steady { from: 6.0, to: 7.0, hz: 220.0 }] }))
    }

    fn time(key: &str, at: f64, written_at: usize) -> Control {
        Control {
            slot: 0,
            id: format!("a.Sample.{key}"),
            label: format!("Sample {key}"),
            group: "a".into(),
            path: CtlPath { def: "a".into(), op: "Sample".into(), index: 0, key: Some(key.into()), lfo_key: None },
            init: at,
            min: 0.0,
            max: 10.0,
            step: None,
            style: CtlStyle::Slider,
            scale: None,
            unit: "s".into(),
            span: Some((written_at, written_at + 1)),
            text: None,
            def_offset: None,
            lead: None,
            file: None,
            structural: true,
            used: true,
            moves: None,
            place: None,
            recording: Some("take.wav".into()),
            lasts: None,
        }
    }

    fn a_stretch_from_2_to_4() -> UiState {
        weresocool_shared::set_recording_of(take);
        let mut surface = Surface::default();
        surface.alloc(time("from", 2.0, 30)).unwrap();
        surface.alloc(time("to", 4.0, 40)).unwrap();
        surface.regroup();
        let mut state = UiState::default();
        state.set_surface(surface, &[2.0, 4.0]);
        state
    }

    /// Runs the panel through frames of pointer events and gives back what
    /// it asked for.
    fn with_pointer(state: &mut UiState, events: impl Fn(Rect) -> Vec<Vec<egui::Event>>) -> Vec<UiAction> {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
        let mut actions = Vec::new();
        let mut frame = |state: &mut UiState, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| surface_panels(ui, state, &mut actions));
            });
        };
        frame(state, vec![]);
        let rect = state.strip_rects.first().expect("a picker is drawn").1;
        for events in events(rect) {
            frame(state, events);
        }
        frame(state, vec![]);
        actions
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn one_picker_is_drawn_for_a_from_and_its_to() {
        let mut state = a_stretch_from_2_to_4();
        assert_eq!(pair_starting_at(&state, 0), Some(Pair { from: Some(0), to: Some(1), file: "take.wav".into(), lasts: None }));
        assert_eq!(pair_starting_at(&state, 1), None, "the `to` is on the picker its `from` drew");
        with_pointer(&mut state, |_| vec![]);
        assert_eq!(state.strip_rects.len(), 1);
    }

    #[test]
    fn dragging_a_handle_moves_that_end_and_lets_go_of_it() {
        let mut state = a_stretch_from_2_to_4();
        let view = View::around(2.0, 4.0, 10.0);
        let actions = with_pointer(&mut state, |rect| {
            let (grab, drop) = (pos2(view.x_of(4.0, rect), rect.center().y), pos2(view.x_of(5.5, rect), rect.center().y));
            vec![vec![egui::Event::PointerMoved(grab), button(grab, true)], vec![egui::Event::PointerMoved(pos2(grab.x + 6.0, grab.y))], vec![egui::Event::PointerMoved(drop)], vec![button(drop, false)]]
        });
        assert_eq!(state.values[0], 2.0, "`from` stays");
        assert!((state.values[1] - 5.5).abs() < 0.03, "`to` is where it was dropped: {}", state.values[1]);
        assert!(actions.contains(&UiAction::Released { index: 1 }) && !actions.contains(&UiAction::Released { index: 0 }));
    }

    #[test]
    fn a_handle_dragged_past_the_other_goes_on_as_the_other() {
        let mut state = a_stretch_from_2_to_4();
        let view = View::around(2.0, 4.0, 10.0);
        with_pointer(&mut state, |rect| {
            let (grab, drop) = (pos2(view.x_of(2.0, rect), rect.center().y), pos2(view.x_of(6.0, rect), rect.center().y));
            vec![vec![egui::Event::PointerMoved(grab), button(grab, true)], vec![egui::Event::PointerMoved(pos2(grab.x + 6.0, grab.y))], vec![egui::Event::PointerMoved(drop)], vec![button(drop, false)]]
        });
        assert!(state.values[0] == 4.0 && (state.values[1] - 6.0).abs() < 0.03, "{:?}", state.values);
    }

    #[test]
    fn dragging_across_the_recording_chooses_from_there_to_there() {
        for (down, up) in [(5.0, 6.0), (6.0, 5.0), (0.5, 1.0)] {
            let mut state = a_stretch_from_2_to_4();
            let view = View::around(2.0, 4.0, 10.0);
            let actions = with_pointer(&mut state, |rect| {
                let (grab, drop) = (pos2(view.x_of(down, rect), rect.center().y), pos2(view.x_of(up, rect), rect.center().y));
                vec![vec![egui::Event::PointerMoved(grab), button(grab, true)], vec![egui::Event::PointerMoved(pos2(grab.x + 6.0, grab.y))], vec![egui::Event::PointerMoved(drop)], vec![button(drop, false)]]
            });
            let (a, b) = (f64::min(down, up), f64::max(down, up));
            assert!((state.values[0] - a).abs() < 0.03 && (state.values[1] - b).abs() < 0.03, "{down} to {up}: {:?}", state.values);
            assert!(actions.contains(&UiAction::Released { index: 0 }) && actions.contains(&UiAction::Released { index: 1 }));
        }
    }

    #[test]
    fn a_click_on_the_recording_leaves_a_stretch_as_it_is() {
        let mut state = a_stretch_from_2_to_4();
        let actions = with_pointer(&mut state, |rect| vec![vec![egui::Event::PointerMoved(rect.center()), button(rect.center(), true)], vec![button(rect.center(), false)]]);
        assert_eq!((state.values[0], state.values[1]), (2.0, 4.0));
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn clicking_a_held_note_s_mark_takes_the_note() {
        let mut state = a_stretch_from_2_to_4();
        let view = View::around(2.0, 4.0, 10.0);
        let actions = with_pointer(&mut state, |rect| {
            let mark = pos2(view.x_of(6.5, rect), rect.bottom() - 3.0);
            vec![vec![egui::Event::PointerMoved(mark), button(mark, true)], vec![button(mark, false)]]
        });
        assert_eq!((state.values[0], state.values[1]), (6.0, 7.0));
        assert!(actions.contains(&UiAction::Released { index: 0 }) && actions.contains(&UiAction::Released { index: 1 }));
    }

    fn a_slice_for_a_second_starting_at(at: f64) -> UiState {
        weresocool_shared::set_recording_of(take);
        let mut place = time("from", at, 30);
        place.path = CtlPath { def: "a".into(), op: "Slice".into(), index: 0, key: None, lfo_key: None };
        place.lasts = Some(1.0);
        let mut surface = Surface::default();
        surface.alloc(place).unwrap();
        surface.regroup();
        let mut state = UiState::default();
        state.set_surface(surface, &[at]);
        state
    }

    #[test]
    fn a_slice_starts_where_the_pointer_is_dragged_to_or_clicks() {
        let mut state = a_slice_for_a_second_starting_at(2.0);
        assert_eq!(pair_starting_at(&state, 0), Some(Pair { from: Some(0), to: None, file: "take.wav".into(), lasts: Some(1.0) }));
        let view = View::around(2.0, 3.0, 10.0);
        let actions = with_pointer(&mut state, |rect| {
            let (grab, drop) = (pos2(view.x_of(2.5, rect), rect.center().y), pos2(view.x_of(3.5, rect), rect.center().y));
            vec![vec![egui::Event::PointerMoved(grab), button(grab, true)], vec![egui::Event::PointerMoved(pos2(grab.x + 6.0, grab.y))], vec![egui::Event::PointerMoved(drop)], vec![button(drop, false)]]
        });
        assert!((state.values[0] - 3.5).abs() < 0.03, "{}", state.values[0]);
        assert!(actions.contains(&UiAction::Released { index: 0 }));
        let view = View::around(state.values[0], state.values[0] + 1.0, 10.0);
        let actions = with_pointer(&mut state, |rect| {
            let there = pos2(view.x_of(2.5, rect), rect.center().y);
            vec![vec![egui::Event::PointerMoved(there), button(there, true)], vec![button(there, false)]]
        });
        assert!((state.values[0] - 2.5).abs() < 0.03, "{}", state.values[0]);
        assert!(actions.contains(&UiAction::Released { index: 0 }));
    }

    #[test]
    fn a_click_on_a_held_note_s_mark_starts_the_slice_at_the_note() {
        let mut state = a_slice_for_a_second_starting_at(5.0);
        let view = View::around(5.0, 6.0, 10.0);
        with_pointer(&mut state, |rect| {
            let mark = pos2(view.x_of(6.5, rect), rect.bottom() - 3.0);
            vec![vec![egui::Event::PointerMoved(mark), button(mark, true)], vec![button(mark, false)]]
        });
        assert_eq!(state.values[0], 6.0);
    }

    #[test]
    fn a_time_in_a_recording_is_written_as_a_decimal() {
        let from = time("from", 2.0, 30);
        assert_eq!((from.written(76.1), from.written(76.3127), from.written(3.0)), ("76.1".to_string(), "76.313".to_string(), "3".to_string()));
        let ratio = Control { recording: None, ..from };
        assert_eq!(ratio.written(2.5), "5/2");
    }

    #[test]
    fn a_stretch_is_copied_as_a_piece_writes_it() {
        assert_eq!(as_written("cello.wav", 25.397, 25.828), "Sample(\"cello.wav\") Ctl { from: 25.397, to: 25.828 }");
        assert_eq!(as_written("a.wav", 2.0, 4.5), "Sample(\"a.wav\") Ctl { from: 2, to: 4.5 }");
    }

    #[test]
    fn a_stretch_moved_along_keeps_its_length() {
        let mut state = a_stretch_from_2_to_4();
        let pair = pair_starting_at(&state, 0).unwrap();
        let mut actions = Vec::new();
        move_along(&mut state, &mut actions, &pair, 5.25, 2.0, 10.0);
        assert_eq!((state.values[0], state.values[1]), (5.25, 7.25));
        move_along(&mut state, &mut actions, &pair, 9.5, 2.0, 10.0);
        assert_eq!((state.values[0], state.values[1]), (8.0, 10.0), "it stops at the end of the recording, as long as it was");
    }
}
