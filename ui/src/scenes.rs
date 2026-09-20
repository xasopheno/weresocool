//! Scenes, from the surface's side.
//!
//! A scene lives in the piece: `Scene b = { "loop.Feedback.gain": 6/5 }`,
//! and its weight `b` is a knob like any other, in the `scenes` group. The
//! surface only adds the gesture that writes one: `+ scene` takes every
//! knob as it sounds now — its own value plus what the scenes already
//! weighted in — and appends a `Scene` block naming the ones that differ
//! from the source. After the reload the new weight is set to 1 and the
//! knobs it captured go back to their written values, so what plays does
//! not change; what changed is that it now has a name and a knob.

use crate::UiState;
use weresocool_shared::rational_text;

/// The next unused single-letter name, then `S7`, `S8` …
pub fn next_name(taken: &[String]) -> String {
    for ch in 'A'..='Z' {
        let n = ch.to_string();
        if !taken.contains(&n) {
            return n;
        }
    }
    format!("S{}", taken.len() + 1)
}

/// What control `i` sounds like now: its knob plus every scene's weighted
/// delta on it.
pub fn effective(state: &UiState, i: usize) -> f64 {
    let c = &state.surface.controls[i];
    let mut v = state.values[i];
    for scene in &state.surface.scenes {
        // A weight the composer wrote as a value of their own (an Lfo, say)
        // has no knob here; what it adds now cannot be read from the panel.
        let Some(slot) = scene.slot else { continue };
        let Some(w) = state.values.get(slot as usize) else { continue };
        if let Some((_, target)) = scene.targets.iter().find(|(id, _)| *id == c.id) {
            v += w * (target - c.init);
        }
    }
    v
}

/// The `Scene` block for the surface as it sounds now, and the ids it
/// names. `None` when nothing differs from the source.
pub fn capture(state: &UiState) -> Option<(String, String, Vec<String>)> {
    let taken: Vec<String> = state.surface.scenes.iter().map(|s| s.name.clone()).collect();
    let name = next_name(&taken);
    let mut lines = Vec::new();
    let mut ids = Vec::new();
    for (i, c) in state.surface.controls.iter().enumerate() {
        if c.structural || c.group == weresocool_shared_scenes_group() || c.file.is_some() {
            continue;
        }
        let v = effective(state, i);
        if (v - c.init).abs() < 1e-9 {
            continue;
        }
        lines.push(format!("    \"{}\": {},", c.id, rational_text(v, c.step)));
        ids.push(c.id.clone());
    }
    if lines.is_empty() {
        return None;
    }
    let text = format!("\nScene {name} = {{\n{}\n}}\n", lines.join("\n"));
    Some((name, text, ids))
}

fn weresocool_shared_scenes_group() -> &'static str {
    "scenes"
}

#[cfg(test)]
mod tests {
    use super::*;
    use weresocool_shared::{Control, CtlPath, CtlStyle, Scene, Surface};

    fn control(id: &str, init: f64, structural: bool) -> Control {
        Control {
            slot: 0,
            id: id.into(),
            label: id.into(),
            group: "g".into(),
            path: CtlPath::default(),
            init,
            min: -1.0,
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

    #[test]
    fn a_capture_writes_what_sounds_now_including_the_scenes_already_weighted_in() {
        let mut surface = Surface::default();
        surface.alloc(control("a.Fm", 1.0, false)).unwrap();
        surface.alloc(control("b.Gm", 2.0, false)).unwrap();
        surface.alloc(control("bar", 16.0, true)).unwrap();
        let mut w = control("A", 0.0, false);
        w.group = "scenes".into();
        surface.alloc(w).unwrap();
        surface.scenes.push(Scene { name: "A".into(), slot: Some(3), targets: vec![("a.Fm".into(), 3.0)] });
        surface.regroup();
        let mut st = UiState::default();
        let inits: Vec<f64> = surface.controls.iter().map(|c| c.init).collect();
        st.set_surface(surface, &inits);
        assert!(capture(&st).is_none(), "nothing differs yet");
        st.values[3] = 0.5; // scene A at half: a.Fm sounds at 2
        st.values[1] = 2.5;
        let (name, text, ids) = capture(&st).unwrap();
        assert_eq!(name, "B");
        assert_eq!(ids, vec!["a.Fm", "b.Gm"]);
        assert!(text.contains("\"a.Fm\": 2,"), "{text}");
        assert!(text.contains("\"b.Gm\": 5/2,"), "{text}");
        assert!(!text.contains("bar"), "structural stays out");
        assert!(text.starts_with("\nScene B = {"));
    }
}
