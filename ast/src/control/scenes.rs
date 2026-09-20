//! Scenes: a delta from the written surface, weighted by a value.
//!
//! `Scene b = { "loop.Feedback.gain": 6/5, "bloom": 1/2 }` says: at weight
//! 1, those knobs sit there. The weight is the value `b` — a knob of its
//! own, and a name any value expression may use. Every knob a scene
//! names reads `written + Σ wᵢ (targetᵢ − written)`: a knob term on the
//! scene's slot with the delta as its coefficient, beside the knob's own
//! term. The linear algebra does the rest — two scenes add, a weight past
//! 1 extrapolates, a negative one goes the other way — and the ui only
//! draws knobs.

use super::{visit_params, CtlError};
use crate::effects::KnobTerm;
use crate::operations::Defs;
use crate::Term;
use num_rational::Rational64;
use std::collections::HashMap;
use weresocool_shared::{CtlPath, Scene};

/// The group every scene weight lands in.
pub const SCENES_GROUP: &str = "scenes";

/// The weight as terms: every knob and wave term of the weight's value,
/// and its constant. Each target gets these scaled by its delta.
struct Weight {
    constant: Rational64,
    terms: Vec<KnobTerm>,
}

/// If `terms` holds a knob on `slot`, add the scene's terms beside it and
/// return the delta's constant part, to fold into the base.
fn add_terms(terms: &mut Vec<KnobTerm>, slot: u32, target: Rational64, w: &Weight) -> Option<Rational64> {
    let init = terms.iter().find_map(|k| (k.slots.len() == 1 && k.slots[0].0 == slot && k.waves.is_empty()).then(|| k.slots[0].1))?;
    let delta = target - init;
    for t in &w.terms {
        terms.push(t.scaled(delta));
    }
    Some(delta * w.constant)
}

/// Wire every scene into the knobs it names. Runs after `label`, when the
/// controls have their ids.
pub fn apply_scenes(defs: &mut Defs) -> Result<(), CtlError> {
    let scenes = defs.scenes.clone();
    for scene in &scenes {
        let at = defs.spans.get_def(&format!("Scene {}", scene.name)).map(|s| s.start).unwrap_or(0);
        // The weight: the value the composer defined under this name (a
        // knob, an Lfo, arithmetic), or the knob the parser made.
        let weight = match defs.values.get(&scene.name) {
            Some(v) => {
                if v.has_later() {
                    return Err(CtlError::new(at, format!("Scene `{}`: its weight `{}` is a cell or a draw; a weight is a number, a knob, an Lfo or arithmetic over them", scene.name, scene.name)));
                }
                Weight { constant: v.constant, terms: v.knobs.clone() }
            }
            None => {
                let control = weresocool_shared::Control {
                    slot: 0,
                    id: scene.name.clone(),
                    label: scene.name.clone(),
                    group: SCENES_GROUP.to_string(),
                    path: CtlPath { def: scene.name.clone(), op: "scene".to_string(), index: 0, key: None, lfo_key: None },
                    init: 0.0,
                    min: -1.0,
                    max: 2.0,
                    step: None,
                    style: weresocool_shared::CtlStyle::Knob,
                    unit: String::new(),
                    span: None,
                    text: None,
                    def_offset: None,
                    file: None,
                    structural: false,
                };
                let slot = defs.surface.alloc(control).map_err(|m| CtlError::new(at, m))?;
                if let Some(sc) = defs.scenes.iter_mut().find(|sc| sc.name == scene.name) {
                    sc.slot = Some(slot);
                }
                defs.values.insert(scene.name.clone(), crate::effects::Value::knob(slot, Rational64::new(0, 1)));
                Weight { constant: Rational64::new(0, 1), terms: vec![KnobTerm::one(slot, Rational64::new(0, 1))] }
            }
        };
        let scene_slot = defs.scenes.iter().find(|sc| sc.name == scene.name).and_then(|sc| sc.slot);
        let weight_has_waves = weight.terms.iter().any(|t| !t.waves.is_empty());
        for (id, target) in &scene.targets {
            let Some(ctl) = defs.surface.find(id).cloned() else {
                let known: Vec<String> = defs.surface.controls.iter().filter(|c| !c.structural && c.group != SCENES_GROUP).map(|c| c.id.clone()).collect();
                let hint = weresocool_error::nearest_names(id, known.iter());
                let hint = if hint.is_empty() { String::new() } else { format!(" — did you mean {}?", hint.join(", ")) };
                return Err(CtlError::new(at, format!("Scene `{}`: no knob is named `{}`{}", scene.name, id, hint)));
            };
            if ctl.structural {
                return Err(CtlError::new(at, format!("Scene `{}`: `{}` is structural (its number lives in the file); a scene is a sound, not an edit", scene.name, id)));
            }
            if ctl.group == SCENES_GROUP {
                return Err(CtlError::new(at, format!("Scene `{}`: `{}` is a scene's weight; write the knobs, not another scene", scene.name, id)));
            }
            let slot = ctl.slot;
            let mut found = false;
            for v in defs.values.values_mut() {
                if let Some(c) = add_terms(&mut v.knobs, slot, *target, &weight) {
                    v.constant += c;
                    found = true;
                }
            }
            let names: Vec<String> = defs.ops.visible_names().into_iter().collect();
            let mut lfo_key_hit = false;
            for name in names {
                let Some(Term::Op(_)) = defs.ops.get(&name) else { continue };
                let mut term = defs.ops.get(&name).cloned().unwrap();
                let mut hit = false;
                visit_params(&mut term, &mut HashMap::new(), &mut |_, p| {
                    if let Some(c) = add_terms(&mut p.knobs, slot, *target, &weight) {
                        p.base += c;
                        hit = true;
                    }
                    if let Some(l) = p.lfo.as_mut() {
                        for (terms, base) in [(&mut l.ctl.rate, &mut l.rate), (&mut l.ctl.depth, &mut l.depth), (&mut l.ctl.phase, &mut l.phase)] {
                            if let Some(c) = add_terms(terms, slot, *target, &weight) {
                                *base += c;
                                hit = true;
                                lfo_key_hit = true;
                            }
                        }
                    }
                });
                if hit {
                    defs.ops.insert("global", &name, term);
                    found = true;
                }
            }
            if !found {
                return Err(CtlError::new(at, format!("Scene `{}`: `{}` is somewhere a scene cannot reach", scene.name, id)));
            }
            if lfo_key_hit && weight_has_waves {
                return Err(CtlError::new(at, format!("Scene `{}`: `{}` is an Lfo's rate, depth or phase, and a wave cannot ride one of those yet", scene.name, id)));
            }
        }
        defs.surface.scenes.push(Scene {
            name: scene.name.clone(),
            slot: scene_slot,
            targets: scene.targets.iter().map(|(id, t)| (id.clone(), *t.numer() as f64 / *t.denom() as f64)).collect(),
        });
    }
    if !scenes.is_empty() {
        defs.surface.regroup();
    }
    Ok(())
}
