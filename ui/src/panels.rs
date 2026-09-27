//! The generated knobs: one collapsible group per def, one row per
//! control, rendered by its style.

use crate::widgets::{fmt_value, knob, slider};
use crate::{theme, UiAction, UiState};
use weresocool_shared::{CtlStyle, Surface};

/// What the host knows about a group beyond its controls.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupMeta {
    pub name: String,
    /// The def carries a `#tag`, so the engine can fade it live.
    pub taggable: bool,
    /// Otherwise: the group's `Gm` control, if it has one, stands in.
    pub gm_control: Option<usize>,
    pub muted: bool,
    pub soloed: bool,
}

impl GroupMeta {
    /// Rebuild for a surface, keeping mute/solo/taggable for names that persist.
    pub fn from_surface(surface: &Surface, prev: &[GroupMeta]) -> Vec<GroupMeta> {
        surface
            .groups
            .iter()
            .map(|g| {
                let old = prev.iter().find(|p| p.name == g.name);
                let gm_control = surface
                    .controls
                    .iter()
                    .position(|c| c.group == g.name && c.path.op == "Gm" && c.path.key.is_none() && c.path.lfo_key.is_none());
                GroupMeta {
                    name: g.name.clone(),
                    taggable: old.is_some_and(|o| o.taggable),
                    gm_control,
                    muted: old.is_some_and(|o| o.muted),
                    soloed: old.is_some_and(|o| o.soloed),
                }
            })
            .collect()
    }
}

/// Carry values across a reload: a control whose id persists with the same
/// init keeps the value it had; anything else takes its init. Slots may
/// have moved; ids are the identity.
pub fn rebind_values(old: &Surface, old_values: &[f64], new: &Surface) -> Vec<f64> {
    new.controls
        .iter()
        .map(|c| match old.controls.iter().position(|o| o.id == c.id && o.init == c.init) {
            Some(i) => old_values.get(i).copied().unwrap_or(c.init),
            None => c.init,
        })
        .collect()
}

pub fn surface_panels(ui: &mut egui::Ui, state: &mut UiState, actions: &mut Vec<UiAction>) {
    if state.surface.controls.is_empty() {
        ui.add_space(8.0);
        ui.label(egui::RichText::new("No knobs. Put a ^ on a number:").weak());
        ui.add_space(4.0);
        ui.label(egui::RichText::new("Gm ^2 { max: 4 }     Lfo { base: 8, rate: ^1/4 }     Delay Ctl { time: 3/16, mix: 1/3 }").monospace());
        return;
    }
    let any_solo = state.groups.iter().any(|g| g.soloed);

    state.widget_rects.clear();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let group_names: Vec<String> = state.surface.groups.iter().map(|g| g.name.clone()).collect();
        for gname in group_names {
            let slots: Vec<u32> = state.surface.groups.iter().find(|g| g.name == gname).map(|g| g.controls.clone()).unwrap_or_default();
            let meta_i = state.groups.iter().position(|m| m.name == gname);
            let (taggable, gm_control, muted, soloed) = meta_i
                .map(|i| (state.groups[i].taggable, state.groups[i].gm_control, state.groups[i].muted, state.groups[i].soloed))
                .unwrap_or((false, None, false, false));
            let dimmed = muted || (any_solo && !soloed);
            let n_dirty = slots.iter().filter(|s| state.is_dirty(**s as usize)).count();

            // A header row of our own, and the rows below it. (A
            // `CollapsingHeader` inside a horizontal row laid its body out
            // in that row, and the group after it landed on top of the
            // last knobs — which then would not move.)
            let open = !state.collapsed.contains(&gname);
            ui.push_id(("wsc_group", &gname), |ui| {
                ui.horizontal(|ui| {
                    let arrow = if open { "▾" } else { "▸" };
                    let title = format!("{arrow} {}{gname}  ({n_dirty}/{})", if n_dirty > 0 { "● " } else { "" }, slots.len());
                    let color = if dimmed { theme::dim() } else { theme::panel_text_color() };
                    let header = ui.add(egui::Label::new(egui::RichText::new(title).color(color).strong()).sense(egui::Sense::click()));
                    if header.clicked() {
                        actions.push(UiAction::ToggleCollapsed(gname.clone()));
                        if open {
                            state.collapsed.insert(gname.clone());
                        } else {
                            state.collapsed.remove(&gname);
                        }
                    }
                    crate::meter(ui, state.levels.get(&gname), egui::vec2(90.0, 10.0));
                    if taggable || gm_control.is_some() {
                        let mut m = muted;
                        if ui.toggle_value(&mut m, "M").on_hover_text("mute").changed() {
                            if let Some(i) = meta_i {
                                state.groups[i].muted = m;
                            }
                            actions.push(UiAction::Mute { group: gname.clone(), on: m });
                        }
                        let mut s = soloed;
                        if ui.toggle_value(&mut s, "S").on_hover_text("solo").changed() {
                            if let Some(i) = meta_i {
                                state.groups[i].soloed = s;
                            }
                            actions.push(UiAction::Solo { group: gname.clone(), on: s });
                        }
                    }
                });
                if open {
                    ui.indent("body", |ui| {
                        if dimmed {
                            ui.style_mut().visuals.override_text_color = Some(theme::dim());
                        }
                        for slot in &slots {
                            // A modulated knob's amount and source are drawn on its row.
                            if state.surface.controls.iter().any(|c| c.band == Some(*slot) || c.picks == Some(*slot)) {
                                continue;
                            }
                            control_row(ui, state, *slot as usize, actions);
                        }
                    });
                }
                ui.add_space(6.0);
            });
        }
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            let n = state.dirty_count();
            // A structural turn is already in the piece the surface is
            // playing, but not yet in the file, so it counts as unsaved
            // even though its value now equals its written number.
            let any = n > 0 || state.unsaved;
            let label = if n > 0 { format!("Save to source ({n})") } else { "Save to source".to_string() };
            if ui.add_enabled(any, egui::Button::new(label)).on_hover_text("write the turned knobs into the .socool file  [⌘S]").clicked() {
                actions.push(UiAction::Save);
            }
            if ui.add_enabled(n > 0, egui::Button::new("Reset all")).clicked() {
                for i in 0..state.values.len() {
                    if state.is_dirty(i) {
                        let init = state.surface.controls[i].init;
                        state.values[i] = init;
                        actions.push(UiAction::Reset(i));
                    }
                }
            }
        });
    });
}

/// A drum's macro: a knob that can move on a source.
fn can_move(c: &weresocool_shared::Control) -> bool {
    const DRUMS: &[&str] = &["Kick", "Snare", "HiHat", "OpenHat", "Clap", "Rimshot", "Tom", "Ride", "Crash", "Shaker", "Cowbell"];
    const MACROS: &[&str] = &["attack", "body", "tone", "length", "wires", "metal", "spread", "density"];
    c.file.is_none()
        && c.path.lfo_key.is_none()
        && DRUMS.contains(&c.path.op.as_str())
        && c.path.key.as_deref().is_some_and(|k| MACROS.contains(&k))
}

/// How far back a moving knob's lane reaches.
const LANE_SPAN: std::time::Duration = std::time::Duration::from_secs(4);
/// How long a hit's marker stays lit on the knob.
const MARKER_FADE: f32 = 0.35;

/// The modulation sources, in `DRUM_SOURCES` order, with what each does.
const SOURCES: [(&str, &str); 5] = [
    ("off", "no modulation: the drum sits at the knob"),
    ("random", "a new random value every hit"),
    ("drift", "a slow, smooth random wander"),
    ("accent", "strongest on the one, then the half bar, the quarters; weakest off the beat"),
    ("build", "a ramp: rises to the end of the pattern's repeat, then starts again"),
];

/// A source's shape, drawn small in `r`: what it does to the knob over a
/// few hits, so the name is not all there is to go on.
fn source_icon(painter: &egui::Painter, r: egui::Rect, source: &str, col: egui::Color32) {
    let stroke = egui::Stroke::new(1.5_f32, col);
    let at = |x: f32, y: f32| egui::pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    let bars = |hs: &[f32]| {
        for (k, h) in hs.iter().enumerate() {
            let x = (k as f32 + 0.5) / hs.len() as f32;
            painter.line_segment([at(x, 0.0), at(x, *h)], stroke);
        }
    };
    match source {
        "off" => {
            painter.line_segment([at(0.0, 0.5), at(1.0, 0.5)], stroke);
        }
        "random" => bars(&[0.7, 0.25, 0.95, 0.45, 0.15, 0.8]),
        "drift" => {
            let pts: Vec<egui::Pos2> = (0..=16).map(|k| {
                let x = k as f32 / 16.0;
                at(x, 0.5 + 0.38 * (x * std::f32::consts::TAU * 0.9 + 0.6).sin())
            }).collect();
            painter.add(egui::Shape::line(pts, stroke));
        }
        "accent" => bars(&[1.0, 0.25, 0.6, 0.25, 0.9, 0.25, 0.6, 0.25]),
        "build" => bars(&[0.15, 0.3, 0.45, 0.6, 0.75, 0.9]),
        _ => {}
    }
}

/// A source button: its shape, then its name.
fn source_button(ui: &mut egui::Ui, source: &str, what: &str, selected: bool) -> egui::Response {
    let font = egui::FontId::proportional(12.0);
    let text_w = ui.fonts_mut(|f| f.layout_no_wrap(source.to_string(), font.clone(), egui::Color32::WHITE).size().x);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0 + text_w + 8.0, 20.0), egui::Sense::click());
    let visuals = ui.style().interact_selectable(&resp, selected);
    ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    let icon = egui::Rect::from_min_size(rect.left_top() + egui::vec2(5.0, 4.0), egui::vec2(16.0, 12.0));
    source_icon(ui.painter(), icon, source, visuals.fg_stroke.color);
    ui.painter().text(egui::pos2(icon.right() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, source, font, visuals.fg_stroke.color);
    resp.on_hover_text(what)
}

fn control_row(ui: &mut egui::Ui, state: &mut UiState, i: usize, actions: &mut Vec<UiAction>) {
    let Some(c) = state.surface.controls.get(i).cloned() else { return };
    let dirty = state.is_dirty(i);
    // A modulated centre: the indices of its amount knob and its source
    // knob, both drawn on this row rather than as rows of their own.
    let band_i = c.band.and_then(|slot| state.surface.controls.iter().position(|d| d.slot == slot));
    let pick_i = c.picks.and_then(|slot| state.surface.controls.iter().position(|d| d.slot == slot));
    let moving = band_i.is_some() && pick_i.is_some();
    let source_now: String = pick_i
        .and_then(|p| SOURCES.get(state.values[p].round().max(0.0) as usize))
        .map(|(s, _)| s.to_string())
        .unwrap_or_else(|| "off".to_string());
    let mut slider_rect = None;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(if dirty { "●" } else { " " }).color(theme::accent()).monospace());
        let mut label = if c.structural { format!("{} ⟳", c.label) } else { c.label.clone() };
        if let Some(m) = &c.moves {
            label.push_str(&format!(" ~{}", m.rsplit('.').next().unwrap_or(m)));
        }
        let how = if c.structural { "\nstructural: letting go writes the number into the file, which reloads" } else { "" };
        ui.add_sized([120.0, 18.0], egui::Label::new(egui::RichText::new(label)).truncate())
            .on_hover_text(format!("{}\ninit {}   range {} … {}   slot {}{how}", c.id, fmt_value(c.init, None), fmt_value(c.min, None), fmt_value(c.max, None), c.slot));
        let scale = c.scale.unwrap_or_default();
        let value = &mut state.values[i];
        let response = match c.style {
            CtlStyle::Slider => {
                ui.spacing_mut().slider_width = (ui.available_width() - if can_move(&c) { 170.0 } else { 150.0 }).max(80.0);
                slider(ui, value, c.min..=c.max, scale)
            }
            CtlStyle::Knob => knob(ui, value, c.min..=c.max, c.init, scale),
            CtlStyle::Toggle => {
                let mut on = *value >= 0.5;
                let r = ui.checkbox(&mut on, "");
                if r.changed() {
                    *value = if on { 1.0 } else { 0.0 };
                }
                r
            }
        };
        let changed = response.changed();
        state.widget_rects.push((i, response.rect));
        slider_rect = Some(response.rect);
        let value = &mut state.values[i];
        if let Some(step) = c.step {
            if step > 0.0 && changed {
                *value = (*value / step).round() * step;
            }
        }
        let value = *value;
        if moving && c.style == CtlStyle::Slider {
            marker(ui, &c, response.rect);
        }
        let readout = if c.unit.is_empty() { fmt_value(value, c.step) } else { format!("{} {}", fmt_value(value, c.step), c.unit) };
        ui.add_sized([72.0, 18.0], egui::Label::new(egui::RichText::new(readout).monospace()));
        if changed {
            actions.push(UiAction::ParamChanged { index: i, value });
        }
        // A structural control saves when the pointer lets go (or on a
        // click that set it in one step).
        if c.structural && (response.drag_stopped() || (changed && !response.dragged())) && state.is_dirty(i) {
            actions.push(UiAction::Released { index: i });
        }
        if can_move(&c) && !moving && ui.small_button("mod").on_hover_text("modulate this drum around the knob as it plays").clicked() {
            actions.push(UiAction::SetSource { index: i, source: Some("random".to_string()), depth: 0.25 });
        }
        if ui.add_enabled(dirty, egui::Button::new("↶").small()).on_hover_text("back to the written value").clicked() {
            state.values[i] = c.init;
            actions.push(UiAction::Reset(i));
        }
    });
    // Under a moving knob: what moves it, how much, and what it has done.
    if let (true, Some(bi), Some(pi), Some(rect)) = (moving, band_i, pick_i, slider_rect) {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            ui.label(egui::RichText::new("mod").weak()).on_hover_text("what moves this drum around its knob as it plays, and how far");
            for (k, (s, what)) in SOURCES.iter().enumerate() {
                if source_button(ui, s, what, source_now == *s).clicked() && source_now != *s {
                    // A knob like any other: heard on the next hit, nothing
                    // reloaded; ⌘S writes the word into the file.
                    state.values[pi] = k as f64;
                    actions.push(UiAction::ParamChanged { index: pi, value: k as f64 });
                }
            }
            ui.add_space(8.0);
            let mut amount = state.values[bi];
            let r = ui
                .add(egui::Slider::new(&mut amount, 0.0..=1.0).show_value(false).text("amount"))
                .on_hover_text("how far either side of the knob it goes");
            if r.changed() {
                state.values[bi] = amount;
                actions.push(UiAction::ParamChanged { index: bi, value: amount });
            }
        });
        lane(ui, &c, &source_now, state.values[i], state.values[bi], rect.left(), rect.width());
    }
}

/// On a moving knob's slider: where the last hit put it, lit for a moment
/// and fading, so the knob visibly moves in time with the drum.
fn marker(ui: &mut egui::Ui, c: &weresocool_shared::Control, rect: egui::Rect) {
    let scale = c.scale.unwrap_or_default();
    let (lo, hi) = (c.min, c.max);
    let hits = weresocool_shared::HitTrail::global().recent(c.slot, std::time::Duration::from_secs_f32(MARKER_FADE));
    if let Some(&(v, age)) = hits.last() {
        let x = rect.left() + scale.to_travel(v.clamp(lo, hi), lo, hi) as f32 * rect.width();
        let a = 1.0 - (age / MARKER_FADE).clamp(0.0, 1.0);
        let painter = ui.painter_at(rect.expand(6.0));
        painter.line_segment([egui::pos2(x, rect.top() - 2.0), egui::pos2(x, rect.bottom() + 2.0)], egui::Stroke::new(3.0_f32, theme::playhead().gamma_multiply(a)));
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// A moving knob's lane: the last few seconds, one bar per hit, drawn from
/// the knob's value to where the hit landed — up is more, down is less —
/// with the amount either side as the lane's edges. Each source has a shape
/// you can see: `accent` a pattern that repeats, `build` a staircase,
/// `random` a scatter, `drift` a slow wave.
fn lane(ui: &mut egui::Ui, c: &weresocool_shared::Control, source: &str, centre: f64, amount: f64, left: f32, width: f32) {
    let h = 34.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h + 6.0), egui::Sense::hover());
    let lane = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 3.0), egui::vec2(width, h));
    let painter = ui.painter_at(lane.expand(2.0));
    painter.rect_filled(lane, 3.0, theme::dim().gamma_multiply(0.12));
    let mid = lane.center().y;
    let half = h / 2.0 - 2.0;
    // The knob's value is the line through the middle; the amount is the
    // lane's height, so a full bar is as far as it goes.
    painter.line_segment([egui::pos2(lane.left(), mid), egui::pos2(lane.right(), mid)], egui::Stroke::new(1.0_f32, theme::dim().gamma_multiply(0.6)));
    let hits = weresocool_shared::HitTrail::global().recent(c.slot, LANE_SPAN);
    let span = LANE_SPAN.as_secs_f32();
    for (v, age) in &hits {
        let x = lane.right() - (age / span) * lane.width();
        let off = if amount > 0.0 { ((v - centre) / amount).clamp(-1.0, 1.0) as f32 } else { 0.0 };
        let y = mid - off * half;
        let fresh = *age < MARKER_FADE;
        let col = if fresh { theme::playhead() } else { theme::accent().gamma_multiply(0.85) };
        painter.line_segment([egui::pos2(x, mid), egui::pos2(x, y)], egui::Stroke::new(2.0_f32, col));
        painter.circle_filled(egui::pos2(x, y), 2.0, col);
    }
    // What the source does, in words, in the lane's corner.
    let what = SOURCES.iter().find(|(s, _)| *s == source).map(|(_, w)| *w).unwrap_or("");
    painter.text(egui::pos2(lane.left() + 4.0, lane.top() + 2.0), egui::Align2::LEFT_TOP, format!("{source} — {what}"), egui::FontId::proportional(10.0), theme::dim());
    if hits.is_empty() {
        painter.text(lane.center(), egui::Align2::CENTER_CENTER, "hits show here as it plays", egui::FontId::proportional(11.0), theme::dim());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use weresocool_shared::{Control, CtlPath};

    fn control(id: &str, init: f64) -> Control {
        Control {
            slot: 0,
            id: id.into(),
            label: id.into(),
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
            file: None,
            structural: false,
            used: true,
            moves: None,
            band: None,
            source: None,
            picks: None,
            choices: None,
        }
    }

    /// Drive the panel with a pointer: press inside a widget, drag right,
    /// release. Returns the value after.
    fn drag(state: &mut UiState, index: usize) -> f64 {
        use crate::UiAction;
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut actions: Vec<UiAction> = Vec::new();
        let frame = |ctx: &egui::Context, state: &mut UiState, actions: &mut Vec<UiAction>, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| surface_panels(ui, state, actions));
            });
        };
        frame(&ctx, state, &mut actions, vec![]);
        let rect = state.widget_rects.iter().find(|(i, _)| *i == index).map(|(_, r)| *r).expect("widget drawn");
        let from = egui::pos2(rect.left() + rect.width() * 0.2, rect.center().y);
        let to = egui::pos2(rect.left() + rect.width() * 0.7, rect.center().y);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(from), press(from, true)]);
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(egui::pos2(from.x + 20.0, from.y))]);
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(to)]);
        frame(&ctx, state, &mut actions, vec![press(to, false)]);
        frame(&ctx, state, &mut actions, vec![]);
        state.values[index]
    }

    fn state_with(controls: Vec<Control>) -> UiState {
        let mut surface = Surface::default();
        for c in controls {
            surface.alloc(c).unwrap();
        }
        surface.regroup();
        let mut state = UiState::default();
        let inits: Vec<f64> = surface.controls.iter().map(|c| c.init).collect();
        state.set_surface(surface, &inits);
        state
    }

    #[test]
    fn every_slider_drags_whatever_its_range_and_whatever_precedes_it() {
        let mut wide = control("wide", 1.0);
        wide.max = 4.0;
        let mut k = control("k", 1.0);
        k.style = CtlStyle::Knob;
        let mut unit = control("unit", 0.25);
        unit.max = 1.0;
        let mut after = control("after", 1.0);
        after.max = 4.0;
        let mut state = state_with(vec![wide, k, unit, after]);
        for (i, name) in [(0, "wide"), (2, "unit"), (3, "after")] {
            let before = state.values[i];
            let v = drag(&mut state, i);
            assert!(v > before, "{name}: dragged right but stayed at {v}");
        }
    }

    /// Press at `from`, drag to `to`, release, over the panel.
    fn drag_between(state: &mut UiState, from: egui::Pos2, to: egui::Pos2) -> Vec<crate::UiAction> {
        use crate::UiAction;
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut actions: Vec<UiAction> = Vec::new();
        let frame = |ctx: &egui::Context, state: &mut UiState, actions: &mut Vec<UiAction>, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| surface_panels(ui, state, actions));
            });
        };
        frame(&ctx, state, &mut actions, vec![]);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(from), press(from, true)]);
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(egui::pos2(from.x + 4.0, from.y))]);
        frame(&ctx, state, &mut actions, vec![egui::Event::PointerMoved(to)]);
        frame(&ctx, state, &mut actions, vec![press(to, false)]);
        actions
    }

    /// A drum's centre on `beat`, with its depth knob as slot 1.
    fn moving_centre() -> UiState {
        let mut centre = control("snare.Snare.tone", 0.5);
        centre.max = 1.0;
        centre.path = CtlPath { def: "snare".into(), op: "Snare".into(), index: 0, key: Some("tone".into()), lfo_key: None };
        centre.band = Some(1);
        centre.picks = Some(2);
        centre.source = Some("accent".into());
        let mut depth = control("snare.Snare.tone.depth", 0.2);
        depth.max = 1.0;
        depth.path = CtlPath { def: "snare".into(), op: "Snare".into(), index: 0, key: Some("tone".into()), lfo_key: Some(weresocool_shared::CtlKey::Depth) };
        let mut pick = control("snare.Snare.tone.source", 3.0);
        pick.path = CtlPath { def: "snare".into(), op: "Snare".into(), index: 0, key: Some("tone".into()), lfo_key: Some(weresocool_shared::CtlKey::Source) };
        pick.choices = Some(["off", "random", "drift", "accent", "build"].iter().map(|s| s.to_string()).collect());
        state_with(vec![centre, depth, pick])
    }

    #[test]
    fn a_moving_knobs_amount_has_no_row_of_its_own() {
        let mut state = moving_centre();
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        assert!(state.widget_rects.iter().any(|(i, _)| *i == 0), "the centre has its row");
        assert!(!state.widget_rects.iter().any(|(i, _)| *i == 1), "the amount sits under its knob, not as a row");
        assert!(!state.widget_rects.iter().any(|(i, _)| *i == 2), "so does its source");
    }

    #[test]
    fn values_follow_ids_across_a_reload() {
        let mut old = Surface::default();
        old.alloc(control("a", 1.0)).unwrap();
        old.alloc(control("b", 2.0)).unwrap();
        let old_values = vec![1.0, 3.5];
        let mut new = Surface::default();
        new.alloc(control("z", 9.0)).unwrap();
        new.alloc(control("b", 2.0)).unwrap();
        new.alloc(control("a", 1.5)).unwrap();
        assert_eq!(rebind_values(&old, &old_values, &new), vec![9.0, 3.5, 1.5]);
    }
}
