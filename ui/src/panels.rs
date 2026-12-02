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

/// Which of a surface's controls a panel shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Showing {
    #[default]
    Everything,
    /// Every knob but a place in a recording.
    Knobs,
    /// The places in recordings, each picked on its recording.
    Samples,
}

impl Showing {
    fn has(self, control: &weresocool_shared::Control) -> bool {
        match self {
            Showing::Everything => true,
            Showing::Knobs => control.recording.is_none(),
            Showing::Samples => control.recording.is_some(),
        }
    }
}

pub fn surface_panels(ui: &mut egui::Ui, state: &mut UiState, actions: &mut Vec<UiAction>) {
    surface_panels_showing(ui, state, actions, Showing::Everything, |_| {});
}

/// The surface's groups, only the controls `showing` has, and `after`
/// drawn under them in the same scroll.
pub fn surface_panels_showing(ui: &mut egui::Ui, state: &mut UiState, actions: &mut Vec<UiAction>, showing: Showing, after: impl FnOnce(&mut egui::Ui)) {
    if !state.surface.controls.iter().any(|c| showing.has(c)) {
        match showing {
            Showing::Samples => theme::nothing_here(ui, "No samples in this piece.", "A Sample(\"file.wav\") with a from and a to is picked here."),
            _ => {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("No knobs. Put a ^ on a number:").weak());
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Gm ^2 { max: 4 }     Lfo { base: 8, rate: ^1/4 }     Delay Ctl { time: 3/16, mix: 1/3 }").monospace());
            }
        }
        after(ui);
        return;
    }
    let any_solo = state.groups.iter().any(|g| g.soloed);

    state.widget_rects.clear();
    state.switch_rects.clear();
    state.strip_rects.clear();
    find_box(ui, state);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if found_or_pinned(ui, state, actions, showing) {
            after(ui);
            return;
        }
        let group_names: Vec<String> = state.surface.groups.iter().map(|g| g.name.clone()).collect();
        for gname in group_names {
            let mut slots: Vec<u32> = state.surface.groups.iter().find(|g| g.name == gname).map(|g| g.controls.clone()).unwrap_or_default();
            slots.retain(|slot| state.surface.controls.get(*slot as usize).is_some_and(|c| showing.has(c)));
            if slots.is_empty() {
                continue;
            }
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
                        if theme::chip(ui, "M", m).on_hover_text("mute").clicked() {
                            m = !m;
                            if let Some(i) = meta_i {
                                state.groups[i].muted = m;
                            }
                            actions.push(UiAction::Mute { group: gname.clone(), on: m });
                        }
                        let mut s = soloed;
                        if theme::chip(ui, "S", s).on_hover_text("solo").clicked() {
                            s = !s;
                            if let Some(i) = meta_i {
                                state.groups[i].soloed = s;
                            }
                            actions.push(UiAction::Solo { group: gname.clone(), on: s });
                        }
                    }
                    // A group with stages that have a `mix` can be switched
                    // off whole: every stage dry, every knob where it was.
                    let mixes = mixes_of(state, &gname);
                    if !mixes.is_empty() {
                        let mut on = !mixes.iter().all(|i| state.bypassed.contains(&state.surface.controls[*i].id));
                        let hint = if on { "switch every stage in this group off: dry, knobs stay" } else { "switch the stages back on" };
                        let r = theme::power(ui, on).on_hover_text(hint);
                        state.switch_rects.push((gname.clone(), r.rect));
                        if r.clicked() {
                            on = !on;
                            for i in mixes {
                                set_bypass(state, i, on, actions);
                            }
                        }
                    }
                });
                if open {
                    ui.indent("body", |ui| {
                        if dimmed {
                            ui.style_mut().visuals.override_text_color = Some(theme::dim());
                        }
                        for slot in &slots {
                            // A moving macro's amount is drawn under its centre.
                            if state.surface.controls.get(*slot as usize).is_some_and(is_amount) {
                                continue;
                            }
                            // A recording's `from` and `to` are picked
                            // on the recording, over the two knobs.
                            if let Some(pair) = crate::stretch::pair_starting_at(state, *slot as usize) {
                                crate::stretch::picker(ui, state, &pair, actions);
                            }
                            control_row(ui, state, *slot as usize, actions);
                        }
                    });
                }
                ui.add_space(6.0);
            });
        }
        after(ui);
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

/// The find box: what is typed narrows the panel to the knobs that have it.
fn find_box(ui: &mut egui::Ui, state: &mut UiState) {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 30.0).max(60.0);
        ui.add(egui::TextEdit::singleline(&mut state.find).desired_width(width));
        if !state.find.is_empty() && ui.small_button("✕").on_hover_text("show every knob").clicked() {
            state.find.clear();
        }
    });
    ui.add_space(4.0);
}

/// The knobs `find` has, by control index: the name or the panel holds
/// every word typed, whatever the case.
pub fn found(state: &UiState, showing: Showing) -> Vec<usize> {
    let wanted: Vec<String> = state.find.split_whitespace().map(str::to_lowercase).collect();
    let shown: Vec<u32> = state.surface.groups.iter().flat_map(|g| g.controls.iter().copied()).collect();
    shown
        .into_iter()
        .map(|slot| slot as usize)
        .filter(|i| {
            let Some(c) = state.surface.controls.get(*i) else { return false };
            let said = format!("{} {} {}", c.label, c.group, c.place.as_deref().unwrap_or("")).to_lowercase();
            showing.has(c) && !is_amount(c) && wanted.iter().all(|w| said.contains(w))
        })
        .collect()
}

/// With something typed: the knobs found, as one list, and nothing else
/// (`true`). With nothing typed: the pinned knobs, above the panels.
fn found_or_pinned(ui: &mut egui::Ui, state: &mut UiState, actions: &mut Vec<UiAction>, showing: Showing) -> bool {
    if !state.find.trim().is_empty() {
        let rows = found(state, showing);
        if rows.is_empty() {
            ui.label(egui::RichText::new("no knob has that").color(theme::dim()));
        }
        ui.push_id("wsc_found", |ui| {
            for i in rows {
                control_row(ui, state, i, actions);
            }
        });
        return true;
    }
    let pinned: Vec<usize> = state
        .pinned
        .iter()
        .filter_map(|id| state.surface.controls.iter().position(|c| c.id == *id))
        .filter(|i| state.surface.controls.get(*i).is_some_and(|c| c.used && showing.has(c)))
        .collect();
    if !pinned.is_empty() {
        ui.push_id("wsc_pinned", |ui| {
            for i in pinned {
                control_row(ui, state, i, actions);
            }
        });
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
    }
    false
}

/// What a voice carrying `tags` (the defs it came through) plays at: nothing
/// if any of them is muted, or if something is soloed and none of them is;
/// otherwise as written. One voice, every tag, one answer — `bell | echo` is
/// out when either is muted and in when either is soloed.
pub fn gain_for_tags(tags: &[&str], groups: &[GroupMeta]) -> f64 {
    let has = |name: &str| tags.iter().any(|t| *t == name);
    if groups.iter().any(|g| g.taggable && g.muted && has(&g.name)) {
        return 0.0;
    }
    let any_solo = groups.iter().any(|g| g.soloed);
    if any_solo && !groups.iter().any(|g| g.soloed && has(&g.name)) {
        return 0.0;
    }
    1.0
}

/// How far back a moving knob's lane reaches.
const LANE_SPAN: std::time::Duration = std::time::Duration::from_secs(4);
/// How long a hit's marker stays lit on the knob.
const MARKER_FADE: f32 = 0.35;

/// The knob on how far a moving macro moves (`^1/2 + ^1/4 * Rr(-1..1)`: the
/// `1/4`), a `depth` on the macro's path. Drawn under the centre's row.
fn is_amount(c: &weresocool_shared::Control) -> bool {
    c.moves.is_some() && c.path.lfo_key == Some(weresocool_shared::CtlKey::Depth)
}

/// A stage's `mix` knob is its switch: at zero the stage is dry, which is
/// what "off" is for a `Delay`, a `Reverb`, a `Crush`. (Not a `mix` Lfo's
/// depth, and not a `Filter`, which has no dry to fall back to.)
pub fn is_switch(c: &weresocool_shared::Control) -> bool {
    c.path.key.as_deref() == Some("mix") && c.path.lfo_key.is_none()
}

/// The `mix` knobs in a group, by control index: the stages its `⏻` throws.
pub fn mixes_of(state: &UiState, group: &str) -> Vec<usize> {
    state.surface.controls.iter().enumerate().filter(|(_, c)| c.group == group && is_switch(c)).map(|(i, _)| i).collect()
}

/// Switch the stage whose `mix` is control `i` off (`on: false`) or back on,
/// and ask the host to write the slot. The value is untouched.
pub fn set_bypass(state: &mut UiState, i: usize, on: bool, actions: &mut Vec<UiAction>) {
    let Some(c) = state.surface.controls.get(i) else { return };
    let changed = if on { state.bypassed.remove(&c.id) } else { state.bypassed.insert(c.id.clone()) };
    if changed {
        actions.push(UiAction::Bypass { id: c.id.clone(), on });
    }
}

/// The amounts that belong under this centre: same def, drum and key. (Not
/// the index: a second knob on one argument is told apart by it.)
fn amounts_of(state: &UiState, c: &weresocool_shared::Control) -> Vec<usize> {
    state
        .surface
        .controls
        .iter()
        .enumerate()
        .filter(|(_, a)| is_amount(a) && a.path.def == c.path.def && a.path.op == c.path.op && a.path.key == c.path.key)
        .map(|(i, _)| i)
        .collect()
}

fn control_row(ui: &mut egui::Ui, state: &mut UiState, i: usize, actions: &mut Vec<UiAction>) {
    let Some(c) = state.surface.controls.get(i).cloned() else { return };
    let dirty = state.is_dirty(i);
    // A drum macro that moves from hit to hit: the hits are drawn on the
    // knob and in a lane under it, with the amount of each thing that moves
    // it between the two.
    let moving = c.moves.is_some() && c.style == CtlStyle::Slider;
    let amounts = if moving { amounts_of(state, &c) } else { Vec::new() };
    let mut slider_rect = None;
    // A stage's mix is its switch; off, the row dims and the knob stays.
    let switch = is_switch(&c);
    let off = switch && state.bypassed.contains(&c.id);
    ui.horizontal(|ui| {
        if off {
            ui.style_mut().visuals.override_text_color = Some(theme::dim());
        }
        ui.label(egui::RichText::new(if dirty { "●" } else { " " }).color(theme::accent()).monospace());
        let is_pinned = state.pinned.contains(&c.id);
        let pin = egui::RichText::new(if is_pinned { "★" } else { "☆" }).color(if is_pinned { theme::accent() } else { theme::dim() });
        let hint = if is_pinned { "let this knob go back to its panel only" } else { "keep this knob at the top" };
        if ui.add(egui::Label::new(pin).sense(egui::Sense::click())).on_hover_text(hint).clicked() {
            if is_pinned {
                state.pinned.retain(|id| *id != c.id);
            } else {
                state.pinned.push(c.id.clone());
            }
            actions.push(UiAction::TogglePinned(c.id.clone()));
        }
        let mut label = if c.structural { format!("{} ⟳", c.label) } else { c.label.clone() };
        if let Some(m) = &c.moves {
            label.push_str(&format!(" · {m}"));
        }
        let how = if c.structural { "\nstructural: letting go writes the number into the file, which reloads" } else { "" };
        let what = c.moves.as_deref().map(|m| format!("\nmoves from hit to hit on {m}; the hits show under the knob")).unwrap_or_default();
        // A moving knob folds what moves it away until asked: `+` by its name.
        let label_w = if moving || switch { 84.0 } else { 106.0 };
        ui.add_sized([label_w, 18.0], egui::Label::new(egui::RichText::new(label)).truncate())
            .on_hover_text(format!("{}\ninit {}   range {} … {}   slot {}{how}{what}", c.id, fmt_value(c.init, None), fmt_value(c.min, None), fmt_value(c.max, None), c.slot));
        if switch {
            let mut on = !off;
            let hint = if on { "switch this stage off: dry, the knob stays" } else { "switch this stage back on" };
            if theme::power(ui, on).on_hover_text(hint).clicked() {
                on = !on;
                set_bypass(state, i, on, actions);
            }
        }
        if moving {
            let open = state.mods_open.contains(&c.id);
            let hint = if open { "hide what moves this knob" } else { "show what moves this knob, and how far" };
            if ui.add_sized([18.0, 18.0], egui::Button::new(if open { "−" } else { "+" }).small()).on_hover_text(hint).clicked() {
                if open {
                    state.mods_open.remove(&c.id);
                } else {
                    state.mods_open.insert(c.id.clone());
                }
                actions.push(UiAction::ToggleMods(c.id.clone()));
            }
        }
        let scale = c.scale.unwrap_or_default();
        let value = &mut state.values[i];
        let response = match c.style {
            CtlStyle::Slider => {
                ui.spacing_mut().slider_width = (ui.available_width() - 150.0).max(80.0);
                slider(ui, value, c.min..=c.max, scale)
            }
            CtlStyle::Knob => knob(ui, value, c.min..=c.max, c.init, scale),
            CtlStyle::Toggle => {
                let mut on = *value >= 0.5;
                let r = theme::switch(ui, &mut on, "");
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
        if moving {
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
        if ui.add_enabled(dirty, egui::Button::new("↶").small()).on_hover_text("back to the written value").clicked() {
            state.values[i] = c.init;
            actions.push(UiAction::Reset(i));
        }
    });
    // Under a moving knob, when opened: the knobs on what moves it, then
    // where the hits have landed.
    let Some(rect) = slider_rect else { return };
    if !moving || !state.mods_open.contains(&c.id) {
        return;
    }
    let tier = tier_of(state, &c, &amounts);
    if !tier.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space((rect.left() - ui.cursor().left()).max(0.0));
            for (ti, label, what) in tier {
                tier_knob(ui, state, ti, &label, &what, actions);
                ui.add_space(12.0);
            }
        });
    }
    if let Some(m) = &c.moves {
        // The lane shows hits, and only a drum's macro reports them.
        if c.path.key.is_some() {
            lane(ui, &c, m, state.values[i], rect.left(), rect.width());
        }
    }
}

/// The knobs that describe how a macro moves: its own amounts (`× draw`,
/// `draw from`, `draw to`), then the knobs of every named thing that moves
/// it (`drift rate`, `drift depth`) — the same knobs as in that value's
/// group, shown again here where they are heard. Each with its label and a
/// line on what it is.
fn tier_of(state: &UiState, c: &weresocool_shared::Control, amounts: &[usize]) -> Vec<(usize, String, String)> {
    let mut tier: Vec<(usize, String, String)> = Vec::new();
    let mut movers: Vec<String> = c.moves.iter().cloned().collect();
    for &ai in amounts {
        let Some(a) = state.surface.controls.get(ai) else { continue };
        let m = a.moves.clone().unwrap_or_default();
        let base = m.strip_suffix(" from").or_else(|| m.strip_suffix(" to")).unwrap_or(&m).to_string();
        let label = if m == base { format!("× {m}") } else { m.clone() };
        let what = if m == base {
            format!("how far `{base}` moves the knob either side; below zero it pulls the other way")
        } else {
            format!("the {} end of the draw's range", if m.ends_with(" from") { "low" } else { "high" })
        };
        tier.push((ai, label, what));
        if !movers.contains(&base) {
            movers.push(base);
        }
    }
    for m in movers {
        for (j, d) in state.surface.controls.iter().enumerate() {
            if d.used && d.group == m && !is_amount(d) && !tier.iter().any(|(t, _, _)| *t == j) {
                tier.push((j, d.label.clone(), format!("a knob of `{m}`, as in its own group")));
            }
        }
    }
    tier
}

/// One knob of a macro's motion: the knob, its number, and its label under
/// it. Double-click puts it back.
fn tier_knob(ui: &mut egui::Ui, state: &mut UiState, ti: usize, label: &str, what: &str, actions: &mut Vec<UiAction>) {
    let Some(a) = state.surface.controls.get(ti).cloned() else { return };
    let dirty = state.is_dirty(ti);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let value = &mut state.values[ti];
        let response = knob(ui, value, a.min..=a.max, a.init, a.scale.unwrap_or_default())
            .on_hover_text(format!("{}\n{what}\ninit {}   range {} … {}\ndouble-click: back to the written value", a.id, fmt_value(a.init, None), fmt_value(a.min, None), fmt_value(a.max, None)));
        let changed = response.changed();
        state.widget_rects.push((ti, response.rect));
        let value = *value;
        let col = if dirty { theme::accent() } else { theme::panel_text_color() };
        ui.label(egui::RichText::new(fmt_value(value, a.step)).monospace().small().color(col));
        let base = a.moves.as_deref().map(|m| m.strip_suffix(" from").or_else(|| m.strip_suffix(" to")).unwrap_or(m).to_string()).unwrap_or_else(|| a.group.clone());
        ui.label(egui::RichText::new(label).weak().small()).on_hover_text(what_is(&base));
        if changed {
            actions.push(UiAction::ParamChanged { index: ti, value });
        }
    });
}

/// A line on what moves a macro, in the language's own terms.
fn what_is(mover: &str) -> String {
    match mover {
        "draw" => "a draw (`Rr`, `Rc`): a new value every hit, under `rand_seed`".to_string(),
        "cell" => "a cell `[a, b, c]`: one value per step, round and round with the Repeat".to_string(),
        "wave" => "an Lfo: read on the piece clock where each hit falls".to_string(),
        name => format!("the value `{name}`, as it is at each hit"),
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
/// the knob's value to where the hit landed — up is more, down is less — in
/// the knob's own travel, so the lane's edges are the knob's ends. What
/// moves it has a shape you can see: a cell a pattern that repeats, a draw
/// a scatter, a `Walk` a slow wave.
fn lane(ui: &mut egui::Ui, c: &weresocool_shared::Control, moves: &str, centre: f64, left: f32, width: f32) {
    let h = 34.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h + 6.0), egui::Sense::hover());
    let lane = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 3.0), egui::vec2(width, h));
    let painter = ui.painter_at(lane.expand(2.0));
    painter.rect_filled(lane, 3.0, theme::dim().gamma_multiply(0.12));
    let mid = lane.center().y;
    let half = h / 2.0 - 2.0;
    let scale = c.scale.unwrap_or_default();
    let (lo, hi) = (c.min, c.max);
    let travel = |v: f64| scale.to_travel(v.clamp(lo, hi), lo, hi) as f32;
    // The knob's value is the line through the middle; a hit at either end
    // of the knob's range reaches the lane's edge.
    painter.line_segment([egui::pos2(lane.left(), mid), egui::pos2(lane.right(), mid)], egui::Stroke::new(1.0_f32, theme::dim().gamma_multiply(0.6)));
    let hits = weresocool_shared::HitTrail::global().recent(c.slot, LANE_SPAN);
    let span = LANE_SPAN.as_secs_f32();
    let at = travel(centre);
    for (v, age) in &hits {
        let x = lane.right() - (age / span) * lane.width();
        let off = (travel(*v) - at).clamp(-1.0, 1.0);
        let y = mid - off * 2.0 * half;
        let fresh = *age < MARKER_FADE;
        let col = if fresh { theme::playhead() } else { theme::accent().gamma_multiply(0.85) };
        painter.line_segment([egui::pos2(x, mid), egui::pos2(x, y)], egui::Stroke::new(2.0_f32, col));
        painter.circle_filled(egui::pos2(x, y), 2.0, col);
    }
    painter.text(egui::pos2(lane.left() + 4.0, lane.top() + 2.0), egui::Align2::LEFT_TOP, moves, egui::FontId::proportional(10.0), theme::dim());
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
    fn what_is_typed_finds_knobs_by_name_or_panel_whatever_the_case() {
        let mut surface = Surface::default();
        for (id, group) in [("deep", "deep"), ("thick", "thick"), ("cutoff", "voice")] {
            let mut c = control(id, 1.0);
            c.group = group.into();
            surface.alloc(c).unwrap();
        }
        surface.regroup();
        let mut state = UiState::default();
        state.set_surface(surface, &[]);
        state.find = "DE".into();
        assert_eq!(found(&state, Showing::Knobs), vec![0]);
        state.find = "voice".into();
        assert_eq!(found(&state, Showing::Knobs), vec![2]);
        state.find = "t c".into();
        assert_eq!(found(&state, Showing::Knobs), vec![1, 2]);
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

    /// A drum macro that moves folds what moves it away; opened, the
    /// amount knob and the lane sit under it, and the next row below those.
    /// The amount never has a row of its own.
    #[test]
    fn a_moving_knob_folds_its_amount_and_lane_under_it() {
        let path = |lfo_key| CtlPath { def: "snare".into(), op: "Snare".into(), index: 0, key: Some("tone".into()), lfo_key };
        let mut moving = control("snare.Snare.tone", 0.5);
        moving.max = 1.0;
        moving.path = path(None);
        moving.moves = Some("draw".into());
        let mut still = control("snare.Snare.length", 0.5);
        still.max = 1.0;
        let mut amount = control("snare.Snare.tone.depth", 0.25);
        amount.min = -1.0;
        amount.max = 1.0;
        amount.path = path(Some(weresocool_shared::CtlKey::Depth));
        amount.moves = Some("draw".into());
        let mut state = state_with(vec![moving, still, amount]);
        // Folded: the centre and the next row, nothing between, no row for the amount.
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        assert!(!state.widget_rects.iter().any(|(j, _)| *j == 2), "folded away, and not a row of its own");
        // Opened: the amount knob under its centre, then the lane, then the next row.
        state.mods_open.insert("snare.Snare.tone".into());
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        let rect = |i: usize| state.widget_rects.iter().find(|(j, _)| *j == i).map(|(_, r)| *r).expect("drawn");
        assert!(rect(2).top() > rect(0).bottom(), "the amount sits under its centre: {:?} {:?}", rect(0), rect(2));
        assert!(rect(1).top() - rect(2).bottom() > 30.0, "then the lane, then the next row: {:?} {:?}", rect(2), rect(1));
        assert!(rect(2).left() >= rect(0).left() - 2.0, "under the slider, not the label: {:?} {:?}", rect(0), rect(2));
        assert_eq!(state.widget_rects.iter().filter(|(j, _)| *j == 2).count(), 1, "the amount is drawn once");
    }

    /// A macro moved by a named value shows that value's knobs in its tier
    /// as well as in their own group.
    #[test]
    fn a_named_movers_knobs_show_under_the_macro_too() {
        let mut moving = control("kick.Kick.tone", 0.5);
        moving.max = 1.0;
        moving.path = CtlPath { def: "kick".into(), op: "Kick".into(), index: 0, key: Some("tone".into()), lfo_key: None };
        moving.moves = Some("drift".into());
        let mut rate = control("drift.rate", 0.125);
        rate.group = "drift".into();
        rate.label = "drift rate".into();
        rate.path = CtlPath { def: "drift".into(), op: "value".into(), index: 0, key: None, lfo_key: Some(weresocool_shared::CtlKey::Rate) };
        let mut state = state_with(vec![moving, rate]);
        state.mods_open.insert("kick.Kick.tone".into());
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        let rects: Vec<egui::Rect> = state.widget_rects.iter().filter(|(j, _)| *j == 1).map(|(_, r)| *r).collect();
        assert_eq!(rects.len(), 2, "in its own group and under the kick: {rects:?}");
        let centre = state.widget_rects.iter().find(|(j, _)| *j == 0).map(|(_, r)| *r).unwrap();
        assert!(rects.iter().any(|r| r.top() > centre.bottom() && r.left() >= centre.left() - 2.0), "one of them under the kick's knob");
    }

    /// A stage with a `mix` has a switch; its group has one that throws
    /// every stage in it. Off, the knob keeps its value: the host reads
    /// zero, the surface reads what was turned.
    #[test]
    fn a_stage_with_a_mix_switches_off_dry_and_its_group_throws_them_all() {
        use crate::UiAction;
        let stage = |def: &str, op: &str, key: &str, lfo_key: Option<weresocool_shared::CtlKey>| {
            let suffix = if lfo_key.is_some() { ".depth" } else { "" };
            let mut c = control(&format!("{def}.{op}.{key}{suffix}"), 0.5);
            c.group = def.into();
            c.max = 1.0;
            c.path = CtlPath { def: def.into(), op: op.into(), index: 0, key: Some(key.into()), lfo_key };
            c
        };
        let mut state = state_with(vec![
            stage("throw", "Delay", "time", None),
            stage("throw", "Delay", "mix", None),
            stage("throw", "Reverb", "mix", None),
            stage("throw", "Reverb", "mix", Some(weresocool_shared::CtlKey::Depth)),
            stage("hall", "Reverb", "mix", None),
            stage("hall", "Filter", "cutoff", None),
        ]);
        let ids = |v: Vec<usize>| v.into_iter().map(|i| state.surface.controls[i].id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(mixes_of(&state, "throw")), ["throw.Delay.mix", "throw.Reverb.mix"], "the mixes, not a time nor a mix's depth");
        assert_eq!(ids(mixes_of(&state, "hall")), ["hall.Reverb.mix"]);
        assert!(!state.surface.controls.iter().any(|c| c.path.key.as_deref() == Some("cutoff") && is_switch(c)), "a filter has no dry to fall back to");

        let mut actions = Vec::new();
        for i in mixes_of(&state, "throw") {
            set_bypass(&mut state, i, false, &mut actions);
        }
        assert_eq!(actions, [UiAction::Bypass { id: "throw.Delay.mix".into(), on: false }, UiAction::Bypass { id: "throw.Reverb.mix".into(), on: false }]);
        assert!(state.bypassed.contains("throw.Reverb.mix") && !state.bypassed.contains("hall.Reverb.mix"), "the group's own, no other's");
        assert_eq!(state.values[1], 0.5, "the knob keeps its value");
        assert!(!state.is_dirty(1), "and is not a turn to save");
        // The panel draws with rows switched off, and the knob is still there to turn.
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        assert!(state.widget_rects.iter().any(|(j, _)| *j == 1), "an off stage's knob is drawn");
        // The header's switch throws the group: off, then on again.
        let click = |state: &mut UiState| {
            let r = state.switch_rects.iter().find(|(g, _)| g == "throw").map(|(_, r)| *r).expect("a switch in throw's header");
            drag_between(state, r.center(), r.center())
        };
        for i in mixes_of(&state, "throw") {
            set_bypass(&mut state, i, true, &mut actions);
        }
        drag_between(&mut state, egui::pos2(-10.0, -10.0), egui::pos2(-10.0, -10.0));
        let acts = click(&mut state);
        assert_eq!(acts, [UiAction::Bypass { id: "throw.Delay.mix".into(), on: false }, UiAction::Bypass { id: "throw.Reverb.mix".into(), on: false }], "one click, both off");
        assert!(state.bypassed.contains("throw.Delay.mix") && state.bypassed.contains("throw.Reverb.mix"));
        assert!(!state.bypassed.contains("hall.Reverb.mix"), "not the hall's");
        let acts = click(&mut state);
        assert!(acts.iter().all(|a| matches!(a, UiAction::Bypass { on: true, .. })) && acts.len() == 2, "and back on: {acts:?}");
        assert!(state.bypassed.is_empty());
        // Switching off twice is one action; back on is another.
        let mut actions = Vec::new();
        set_bypass(&mut state, 1, false, &mut actions);
        set_bypass(&mut state, 1, false, &mut actions);
        assert_eq!(actions.len(), 1, "already off");
        set_bypass(&mut state, 1, true, &mut actions);
        assert_eq!(actions.last(), Some(&UiAction::Bypass { id: "throw.Delay.mix".into(), on: true }));
        assert!(!state.bypassed.contains("throw.Delay.mix"));
    }

    /// A voice under two defs is decided by both at once: muting the echo
    /// takes the bell with it, soloing the bell keeps it though the echo is
    /// not soloed, and muting the bell holds however many defs come after.
    #[test]
    fn a_voice_under_two_defs_is_muted_by_either_and_soloed_by_either() {
        let meta = |name: &str, muted: bool, soloed: bool| GroupMeta { name: name.into(), taggable: true, gm_control: None, muted, soloed };
        let quiet = [meta("bell", false, false), meta("echo", false, false), meta("reese", false, false)];
        assert_eq!(gain_for_tags(&["bell", "echo"], &quiet), 1.0);
        let bell_muted = [meta("bell", true, false), meta("echo", false, false), meta("reese", false, false)];
        assert_eq!(gain_for_tags(&["bell", "echo"], &bell_muted), 0.0, "muted, whatever comes after it");
        assert_eq!(gain_for_tags(&["reese"], &bell_muted), 1.0);
        let echo_muted = [meta("bell", false, false), meta("echo", true, false), meta("reese", false, false)];
        assert_eq!(gain_for_tags(&["bell", "echo"], &echo_muted), 0.0, "an effect def's mute takes what came through it");
        let bell_solo = [meta("bell", false, true), meta("echo", false, false), meta("reese", false, false)];
        assert_eq!(gain_for_tags(&["bell", "echo"], &bell_solo), 1.0, "soloed: heard though its echo is not");
        assert_eq!(gain_for_tags(&["reese"], &bell_solo), 0.0);
        let mut untaggable = quiet.clone();
        untaggable[0].taggable = false;
        untaggable[0].muted = true;
        assert_eq!(gain_for_tags(&["bell", "echo"], &untaggable), 1.0, "a group the engine cannot fade is muted through its Gm, not here");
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
