//! Scenes: the whole surface, saved, and a morph between two of them.
//!
//! A scene is every knob's value by the control's id, so it survives a
//! reload and a knob that moved in the file. Recalling a scene sets the
//! knobs; the morph slider walks every knob from the scene last recalled
//! toward another, so a sound evolves by hand and comes back the same
//! way. Structural knobs — the ones that rewrite the file — stay out of
//! it: a scene is a sound, not an edit.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{theme, UiAction, UiState};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Scene {
    pub name: String,
    /// Control id → value.
    pub values: BTreeMap<String, f64>,
}

/// Which scene the knobs were last set from, which one the slider walks
/// toward, and how far.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Morph {
    pub from: Option<usize>,
    pub to: Option<usize>,
    pub t: f32,
}

/// Every non-structural control's value, by id.
pub fn capture(state: &UiState) -> BTreeMap<String, f64> {
    state
        .surface
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.structural)
        .map(|(i, c)| (c.id.clone(), state.values[i]))
        .collect()
}

/// The next unused single-letter name, then `S7`, `S8` …
pub fn next_name(scenes: &[Scene]) -> String {
    for ch in 'A'..='Z' {
        let n = ch.to_string();
        if !scenes.iter().any(|s| s.name == n) {
            return n;
        }
    }
    format!("S{}", scenes.len() + 1)
}

/// Set every control that both scenes know to `a + (b − a) × t`; a control
/// only `a` knows takes `a`'s value. Returns the indices that changed.
pub fn apply_morph(state: &mut UiState, a: &Scene, b: &Scene, t: f32) -> Vec<usize> {
    let t = t.clamp(0.0, 1.0) as f64;
    let mut changed = Vec::new();
    for i in 0..state.values.len() {
        let c = &state.surface.controls[i];
        if c.structural {
            continue;
        }
        let Some(va) = a.values.get(&c.id) else { continue };
        let v = match b.values.get(&c.id) {
            Some(vb) => va + (vb - va) * t,
            None => *va,
        };
        let v = v.clamp(c.min, c.max);
        if (state.values[i] - v).abs() > 1e-12 {
            state.values[i] = v;
            changed.push(i);
        }
    }
    changed
}

/// Set every control a scene knows to its value. Returns what changed.
pub fn apply_scene(state: &mut UiState, s: &Scene) -> Vec<usize> {
    let s2 = s.clone();
    apply_morph(state, &s2, &s2, 0.0)
}

/// The scene row: one button per scene (click recalls, ⇧-click overwrites
/// with the knobs as they are, ⌥-click deletes), a `+` that saves the
/// knobs as a new scene, and the morph: a target and a slider.
pub fn scene_row(ui: &mut egui::Ui, state: &mut UiState, actions: &mut Vec<UiAction>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("scenes").weak());
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        let mut recall: Option<usize> = None;
        let mut overwrite: Option<usize> = None;
        let mut delete: Option<usize> = None;
        for i in 0..state.scenes.len() {
            let name = state.scenes[i].name.clone();
            let current = state.morph.from == Some(i) && state.morph.t == 0.0;
            let button = egui::Button::new(egui::RichText::new(&name).strong()).fill(if current { theme::accent_dim() } else { egui::Color32::TRANSPARENT });
            let r = ui.add(button).on_hover_text("click: recall   ⇧click: overwrite with the knobs   ⌥click: delete");
            if r.clicked() {
                if alt {
                    delete = Some(i);
                } else if shift {
                    overwrite = Some(i);
                } else {
                    recall = Some(i);
                }
            }
        }
        if ui.button("+").on_hover_text("save the knobs as a new scene").clicked() {
            let scene = Scene { name: next_name(&state.scenes), values: capture(state) };
            state.scenes.push(scene);
            state.morph.from = Some(state.scenes.len() - 1);
            state.morph.t = 0.0;
            actions.push(UiAction::ScenesChanged);
        }
        if let Some(i) = overwrite {
            state.scenes[i].values = capture(state);
            state.morph.from = Some(i);
            state.morph.t = 0.0;
            actions.push(UiAction::ScenesChanged);
        }
        if let Some(i) = delete {
            state.scenes.remove(i);
            let fix = |x: &mut Option<usize>| {
                *x = match *x {
                    Some(j) if j == i => None,
                    Some(j) if j > i => Some(j - 1),
                    other => other,
                }
            };
            fix(&mut state.morph.from);
            fix(&mut state.morph.to);
            actions.push(UiAction::ScenesChanged);
        }
        if let Some(i) = recall {
            let s = state.scenes[i].clone();
            for j in apply_scene(state, &s) {
                actions.push(UiAction::ParamChanged { index: j, value: state.values[j] });
            }
            state.morph.from = Some(i);
            state.morph.t = 0.0;
        }

        if state.scenes.len() >= 2 {
            ui.separator();
            ui.label(egui::RichText::new("→").weak());
            let to_name = state.morph.to.and_then(|i| state.scenes.get(i)).map(|s| s.name.clone()).unwrap_or_else(|| "…".into());
            let mut pick: Option<usize> = None;
            egui::ComboBox::from_id_salt("wsc_morph_to").selected_text(to_name).show_ui(ui, |ui| {
                for (i, s) in state.scenes.iter().enumerate() {
                    if ui.selectable_label(state.morph.to == Some(i), &s.name).clicked() {
                        pick = Some(i);
                    }
                }
            });
            if let Some(i) = pick {
                state.morph.to = Some(i);
            }
            let can = state.morph.from.is_some() && state.morph.to.is_some();
            let mut t = state.morph.t;
            ui.spacing_mut().slider_width = 140.0;
            let r = ui.add_enabled(can, egui::Slider::new(&mut t, 0.0..=1.0).show_value(false)).on_hover_text("morph from the scene last recalled toward the target");
            if r.changed() {
                state.morph.t = t;
                if let (Some(a), Some(b)) = (state.morph.from, state.morph.to) {
                    let (a, b) = (state.scenes[a].clone(), state.scenes[b].clone());
                    for j in apply_morph(state, &a, &b, t) {
                        actions.push(UiAction::ParamChanged { index: j, value: state.values[j] });
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use weresocool_shared::{Control, CtlPath, CtlStyle, Surface};

    fn control(id: &str, init: f64, structural: bool) -> Control {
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
            unit: String::new(),
            span: None,
            text: None,
            def_offset: None,
            file: None,
            structural,
        }
    }

    fn state() -> UiState {
        let mut surface = Surface::default();
        surface.alloc(control("a", 1.0, false)).unwrap();
        surface.alloc(control("b", 2.0, false)).unwrap();
        surface.alloc(control("bar", 16.0, true)).unwrap();
        surface.regroup();
        let mut st = UiState::default();
        let inits: Vec<f64> = surface.controls.iter().map(|c| c.init).collect();
        st.set_surface(surface, &inits);
        st
    }

    #[test]
    fn a_scene_captures_the_knobs_but_not_the_structural_ones_and_a_morph_walks_between_two() {
        let mut st = state();
        st.values[0] = 0.0;
        st.values[1] = 4.0;
        let a = Scene { name: "A".into(), values: capture(&st) };
        assert_eq!(a.values.len(), 2, "bar is structural: {:?}", a.values);
        st.values[0] = 2.0;
        st.values[1] = 0.0;
        let b = Scene { name: "B".into(), values: capture(&st) };
        let changed = apply_morph(&mut st, &a, &b, 0.5);
        assert_eq!(changed, vec![0, 1]);
        assert_eq!(st.values[0], 1.0);
        assert_eq!(st.values[1], 2.0);
        apply_scene(&mut st, &a);
        assert_eq!((st.values[0], st.values[1]), (0.0, 4.0));
        assert_eq!(st.values[2], 16.0, "untouched");
        assert_eq!(next_name(&[a, b]), "C");
    }
}
