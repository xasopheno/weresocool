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

fn control_row(ui: &mut egui::Ui, state: &mut UiState, i: usize, actions: &mut Vec<UiAction>) {
    let Some(c) = state.surface.controls.get(i).cloned() else { return };
    let dirty = state.is_dirty(i);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(if dirty { "●" } else { " " }).color(theme::accent()).monospace());
        let label = if c.structural { format!("{} ⟳", c.label) } else { c.label.clone() };
        let how = if c.structural { "\nstructural: letting go writes the number into the file, which reloads" } else { "" };
        ui.add_sized([120.0, 18.0], egui::Label::new(egui::RichText::new(label)).truncate())
            .on_hover_text(format!("{}\ninit {}   range {} … {}   slot {}{how}", c.id, fmt_value(c.init, None), fmt_value(c.min, None), fmt_value(c.max, None), c.slot));
        let value = &mut state.values[i];
        let response = match c.style {
            CtlStyle::Slider => {
                ui.spacing_mut().slider_width = (ui.available_width() - 150.0).max(80.0);
                slider(ui, value, c.min..=c.max, c.scale.unwrap_or_default())
            }
            CtlStyle::Knob => knob(ui, value, c.min..=c.max, c.init, c.scale.unwrap_or_default()),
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
        if let Some(step) = c.step {
            if step > 0.0 && changed {
                *value = (*value / step).round() * step;
            }
        }
        let readout = if c.unit.is_empty() { fmt_value(*value, c.step) } else { format!("{} {}", fmt_value(*value, c.step), c.unit) };
        ui.add_sized([72.0, 18.0], egui::Label::new(egui::RichText::new(readout).monospace()));
        if changed {
            actions.push(UiAction::ParamChanged { index: i, value: *value });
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
