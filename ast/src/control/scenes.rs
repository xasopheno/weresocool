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

/// If `terms` holds a knob on `slot`, add the scene's term beside it.
fn add_term(terms: &mut Vec<KnobTerm>, slot: u32, target: Rational64, weight_slot: u32) -> bool {
    let Some(init) = terms.iter().find_map(|k| (k.slots.len() == 1 && k.slots[0].0 == slot).then(|| k.slots[0].1)) else {
        return false;
    };
    terms.push(KnobTerm { coef: target - init, slots: vec![(weight_slot, Rational64::new(0, 1))] });
    true
}

/// Wire every scene into the knobs it names. Runs after `label`, when the
/// controls have their ids.
pub fn apply_scenes(defs: &mut Defs) -> Result<(), CtlError> {
    let scenes = defs.scenes.clone();
    for scene in &scenes {
        let at = defs.spans.get_def(&scene.name).map(|s| s.start).unwrap_or(0);
        {
            let Some(c) = defs.surface.controls.get_mut(scene.slot as usize) else { continue };
            c.group = SCENES_GROUP.to_string();
            c.id = scene.name.clone();
            c.label = scene.name.clone();
            c.path = CtlPath { def: scene.name.clone(), op: "scene".to_string(), index: 0, key: None, lfo_key: None };
            c.unit = String::new();
        }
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
                if add_term(&mut v.knobs, slot, *target, scene.slot) {
                    found = true;
                }
            }
            let names: Vec<String> = defs.ops.visible_names().into_iter().collect();
            for name in names {
                let Some(Term::Op(_)) = defs.ops.get(&name) else { continue };
                let mut term = defs.ops.get(&name).cloned().unwrap();
                let mut hit = false;
                visit_params(&mut term, &mut HashMap::new(), &mut |_, p| {
                    if add_term(&mut p.knobs, slot, *target, scene.slot) {
                        hit = true;
                    }
                    if let Some(l) = p.lfo.as_mut() {
                        for terms in [&mut l.ctl.rate, &mut l.ctl.depth, &mut l.ctl.phase] {
                            if add_term(terms, slot, *target, scene.slot) {
                                hit = true;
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
        }
        defs.surface.scenes.push(Scene {
            name: scene.name.clone(),
            slot: scene.slot,
            targets: scene.targets.iter().map(|(id, t)| (id.clone(), *t.numer() as f64 / *t.denom() as f64)).collect(),
        });
    }
    if !scenes.is_empty() {
        defs.surface.regroup();
    }
    Ok(())
}
