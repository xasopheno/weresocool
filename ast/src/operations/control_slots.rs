//! Which control slots a point reads.
//!
//! A slot is a place in the process's control table: a knob, or one of the
//! three the mic writes (`MIC_F`, `MIC_G`, `MIC_ON`). A point reads one
//! wherever a number on it may move, and those numbers sit in several
//! fields. [`PointOp::control_slots`] is the one walk over all of them.

use super::PointOp;
use crate::drums::{DrumArg, DrumWaves};
use crate::effect_block::EffectBlock;
use crate::effects::{
    EffectDef, KnobTerm, Later, LaterKind, Lfo, LfoShape, ModParam, PluginParams, Value, VoiceBody,
    VoiceFilter, Wave,
};
use crate::fn_expr::{self, FnExpr};
use crate::OscType;

impl PointOp {
    /// Every control slot this point reads, each once, in ascending order.
    ///
    /// Looked for in: the waves of its modulation terms (a knob is a wave,
    /// and a wave's rate and phase take knobs); its voice filters and
    /// bodies; the parameters of its bus effects, a `Loop`'s chain and a
    /// `Plugin`'s own parameters included; an `Lfo`'s rate, depth and phase
    /// wherever one is written; a `Fn` shape or `Fn` oscillator that reads
    /// a value; and a drum's live macros and the values on its arguments.
    ///
    /// Not looked for in `ext`: nothing there may reach the sound.
    pub fn control_slots(&self) -> Vec<u32> {
        let mut slots = Vec::new();
        for term in &self.modulations {
            for wave in &term.waves {
                slots_of_wave(wave, &mut slots);
            }
        }
        for VoiceFilter { cutoff, q, gain, .. } in &self.filters {
            for number in [cutoff, q, gain] {
                slots_of_param(number, &mut slots);
            }
        }
        for VoiceBody { fm, modes, decay, bright, spread, mix, drive, strike, .. } in &self.bodies {
            for number in [fm, modes, decay, bright, spread, mix, drive, strike] {
                slots_of_param(number, &mut slots);
            }
        }
        for effect in &self.effects {
            slots_of_effect(effect, &mut slots);
        }
        slots_of_oscillator(&self.osc_type, &mut slots);
        slots.sort_unstable();
        slots.dedup();
        slots
    }
}

/// The knobs a list of terms reads.
pub fn slots_of_terms(terms: &[crate::effects::Term]) -> Vec<u32> {
    let mut slots = Vec::new();
    for term in terms {
        for wave in &term.waves {
            slots_of_wave(wave, &mut slots);
        }
    }
    slots
}

/// A wave's own slot when it is a knob, the slots its `Fn` reads, and the
/// knobs on its rate and phase.
fn slots_of_wave(wave: &Wave, slots: &mut Vec<u32>) {
    slots_of_shape(&wave.shape, slots);
    slots_of_knobs(&wave.ctl.rate, slots);
    slots_of_knobs(&wave.ctl.phase, slots);
}

fn slots_of_shape(shape: &LfoShape, slots: &mut Vec<u32>) {
    match shape {
        LfoShape::Ctl { slot, .. } => slots.push(*slot),
        LfoShape::Fn(source) => slots_of_fn(source, slots),
        _ => {}
    }
}

/// The slots a `Fn` reads: each `@slot` in its text. A text that does not
/// parse reads none.
fn slots_of_fn(source: &str, slots: &mut Vec<u32>) {
    if let Ok(parsed) = fn_expr::parse(source) {
        slots_of_fn_expr(&parsed, slots);
    }
}

fn slots_of_fn_expr(expr: &FnExpr, slots: &mut Vec<u32>) {
    match expr {
        FnExpr::Slot(slot) => slots.push(*slot),
        FnExpr::Neg(inner) => slots_of_fn_expr(inner, slots),
        FnExpr::Bin(_, left, right) => {
            slots_of_fn_expr(left, slots);
            slots_of_fn_expr(right, slots);
        }
        FnExpr::Call(_, arguments) => {
            for argument in arguments {
                slots_of_fn_expr(argument, slots);
            }
        }
        FnExpr::Num(_) | FnExpr::X | FnExpr::T | FnExpr::K => {}
    }
}

/// The knobs of a polynomial's terms, and the knobs on the waves a term
/// carries.
fn slots_of_knobs(knobs: &[KnobTerm], slots: &mut Vec<u32>) {
    for knob in knobs {
        slots.extend(knob.slots.iter().map(|(slot, _)| *slot));
        for wave in &knob.waves {
            slots_of_wave(wave, slots);
        }
    }
}

/// What is not known until the visit, where a point still carries it: a
/// cell's elements, a draw's ends, and the coefficient on each.
fn slots_of_laters(laters: &[Later], slots: &mut Vec<u32>) {
    for later in laters {
        slots_of_value(&later.coef, slots);
        match &later.kind {
            LaterKind::Cycle(elements) => {
                for element in elements {
                    slots_of_value(element, slots);
                }
            }
            LaterKind::Range(low, high) => {
                slots_of_value(low, slots);
                slots_of_value(high, slots);
            }
            LaterKind::Name(_) | LaterKind::Choice(_) => {}
        }
    }
}

fn slots_of_value(value: &Value, slots: &mut Vec<u32>) {
    slots_of_knobs(&value.knobs, slots);
    slots_of_laters(&value.later, slots);
}

/// An Lfo's shape, and the knobs on its rate, depth and phase.
fn slots_of_lfo(lfo: &Lfo, slots: &mut Vec<u32>) {
    slots_of_shape(&lfo.shape, slots);
    for knobs in [&lfo.ctl.rate, &lfo.ctl.depth, &lfo.ctl.phase] {
        slots_of_knobs(knobs, slots);
    }
    for laters in [&lfo.ctl.rate_later, &lfo.ctl.depth_later, &lfo.ctl.phase_later] {
        slots_of_laters(laters, slots);
    }
}

/// A written parameter: its knobs, what it resolves later, and its Lfo.
fn slots_of_param(param: &ModParam, slots: &mut Vec<u32>) {
    slots_of_knobs(&param.knobs, slots);
    slots_of_laters(&param.later, slots);
    if let Some(lfo) = &param.lfo {
        slots_of_lfo(lfo, slots);
    }
}

fn slots_of_block<P: EffectBlock>(block: &P, slots: &mut Vec<u32>) {
    for (_, number) in block.numbers() {
        slots_of_param(number, slots);
    }
}

fn slots_of_effect(effect: &EffectDef, slots: &mut Vec<u32>) {
    match effect {
        EffectDef::Delay(block) => slots_of_block(block, slots),
        EffectDef::Reverb(block) => slots_of_block(block, slots),
        EffectDef::Filter(block) => slots_of_block(block, slots),
        EffectDef::Drive(block) => slots_of_block(block, slots),
        EffectDef::Ring(block) => slots_of_block(block, slots),
        EffectDef::Comb(block) => slots_of_block(block, slots),
        EffectDef::Crush(block) => slots_of_block(block, slots),
        EffectDef::Grain(block) => {
            slots_of_block(block, slots);
            for step in block.rounds.iter().flatten().flatten() {
                slots.extend(slots_of_terms(&step.moves));
                slots.extend(slots_of_terms(&step.at_moves));
            }
        }
        EffectDef::Limit(block) => slots_of_block(block, slots),
        EffectDef::Room(block) => slots_of_block(block, slots),
        EffectDef::Resonator(block) => slots_of_block(block, slots),
        EffectDef::Loop(block) => {
            slots_of_block(block, slots);
            for stage in &block.chain {
                slots_of_effect(stage, slots);
            }
        }
        EffectDef::Plugin(PluginParams { key, bend, level, params, .. }) => {
            for number in [key, bend, level].into_iter().flatten() {
                slots_of_param(number, slots);
            }
            for (_, number) in params {
                slots_of_param(number, slots);
            }
        }
        EffectDef::Sample(sample) => slots.extend(slots_of_terms(&sample.moved)),
    }
}

/// A drum's live macros, each a slot read at the hit, and the values on
/// its arguments.
fn slots_of_drum(live: &[(String, u32)], waves: &DrumWaves, slots: &mut Vec<u32>) {
    slots.extend(live.iter().map(|(_, slot)| *slot));
    for DrumArg { value, .. } in &waves.0 {
        slots_of_value(value, slots);
    }
}

fn slots_of_oscillator(oscillator: &OscType, slots: &mut Vec<u32>) {
    match oscillator {
        OscType::Fn { src } => slots_of_fn(src, slots),
        OscType::Kick { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Snare { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::HiHat { params: Some(p), .. } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Clap { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Rimshot { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Tom { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Ride { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Crash { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Shaker { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        OscType::Cowbell { params: Some(p) } => slots_of_drum(&p.live, &p.waves, slots),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{FilterMode, LfoClock, LfoCtl, ModTarget, ReverbParams, Term, WaveCtl};
    use num_rational::Rational64;
    use weresocool_shared::{MIC_F, MIC_G, MIC_ON};

    fn whole(n: i64) -> Rational64 {
        Rational64::from_integer(n)
    }

    /// A parameter written as a knob on `slot`.
    fn knob_on(slot: u32) -> ModParam {
        ModParam::from_value(&Value::knob(slot, whole(1)))
    }

    fn lfo_with(shape: LfoShape, ctl: LfoCtl) -> Lfo {
        Lfo { rate: whole(1), depth: whole(1), shape, phase: whole(0), clock: LfoClock::Piece, ctl }
    }

    #[test]
    fn a_plain_point_reads_no_slot() {
        assert!(PointOp::default().control_slots().is_empty());
    }

    #[test]
    fn a_knob_on_a_slot_is_a_wave_on_the_point() {
        let mut point = PointOp::default();
        for (target, slot) in [(ModTarget::Fm, MIC_F), (ModTarget::Gm, MIC_G)] {
            point.modulations.extend(Term::terms_of(target, &knob_on(slot)));
        }
        assert_eq!(point.control_slots(), vec![MIC_F, MIC_G]);
    }

    #[test]
    fn a_slot_is_listed_once_however_often_it_is_read() {
        let mut point = PointOp::default();
        point.modulations.extend(Term::terms_of(ModTarget::Fm, &knob_on(7)));
        point.modulations.extend(Term::terms_of(ModTarget::Gm, &knob_on(7)));
        point.modulations.extend(Term::terms_of(ModTarget::Pa, &knob_on(3)));
        assert_eq!(point.control_slots(), vec![3, 7]);
    }

    #[test]
    fn a_knob_on_a_wave_s_rate_is_read() {
        let wave = Wave {
            rate: whole(1),
            shape: LfoShape::Sine,
            phase: whole(0),
            clock: LfoClock::Piece,
            ctl: WaveCtl { rate: knob_on(11).knobs, phase: knob_on(12).knobs },
        };
        let mut point = PointOp::default();
        point.modulations.push(Term { target: ModTarget::Fm, depth: whole(1), waves: vec![wave] });
        assert_eq!(point.control_slots(), vec![11, 12]);
    }

    #[test]
    fn a_filter_s_cutoff_on_the_mic_is_read() {
        let mut point = PointOp::default();
        point.filters.push(VoiceFilter {
            mode: FilterMode::from_name("Lowpass").expect("a filter mode"),
            cutoff: knob_on(MIC_G),
            q: ModParam::constant(whole(1)),
            gain: ModParam::constant(whole(1)),
        });
        assert_eq!(point.control_slots(), vec![MIC_G]);
    }

    #[test]
    fn a_body_s_number_on_the_mic_is_read() {
        let mut point = PointOp::default();
        point.bodies.push(VoiceBody { decay: knob_on(MIC_ON), ..Default::default() });
        assert_eq!(point.control_slots(), vec![MIC_ON]);
    }

    #[test]
    fn an_effect_s_parameter_and_its_lfo_s_own_rate_are_read() {
        let rate_on_a_knob = LfoCtl { rate: knob_on(21).knobs, ..Default::default() };
        let wobbling = ModParam {
            lfo: Some(lfo_with(LfoShape::Sine, rate_on_a_knob)),
            ..ModParam::constant(whole(1))
        };
        let mut point = PointOp::default();
        point.effects.push(EffectDef::Reverb(ReverbParams {
            mix: Some(knob_on(MIC_G)),
            size: Some(wobbling),
            ..Default::default()
        }));
        assert_eq!(point.control_slots(), vec![21, MIC_G]);
    }

    #[test]
    fn a_stage_inside_a_loop_is_read() {
        let inner = EffectDef::Reverb(ReverbParams { mix: Some(knob_on(5)), ..Default::default() });
        let mut point = PointOp::default();
        point.effects.push(EffectDef::Loop(crate::effects::LoopParams {
            chain: vec![inner],
            gain: Some(knob_on(6)),
            ..Default::default()
        }));
        assert_eq!(point.control_slots(), vec![5, 6]);
    }

    #[test]
    fn a_plugin_s_own_parameter_is_read() {
        let mut point = PointOp::default();
        point.effects.push(EffectDef::Plugin(PluginParams {
            name: "unit".to_string(),
            level: Some(knob_on(8)),
            params: vec![("cutoff".to_string(), knob_on(9))],
            ..Default::default()
        }));
        assert_eq!(point.control_slots(), vec![8, 9]);
    }

    #[test]
    fn a_fn_that_reads_a_slot_is_read_as_a_shape_and_as_an_oscillator() {
        let mut point = PointOp::default();
        point.modulations.push(Term {
            target: ModTarget::Gm,
            depth: whole(1),
            waves: vec![Wave {
                rate: whole(1),
                shape: LfoShape::Fn("x * @31".to_string()),
                phase: whole(0),
                clock: LfoClock::Piece,
                ctl: WaveCtl::default(),
            }],
        });
        point.osc_type = OscType::Fn { src: "sin(x) * (@32 - 1)".to_string() };
        assert_eq!(point.control_slots(), vec![31, 32]);
    }

    #[test]
    fn a_drum_s_live_macro_is_read() {
        let mut point = PointOp::default();
        point.osc_type = OscType::Kick {
            params: Some(crate::ast::KickParams {
                live: vec![("tone".to_string(), 41)],
                ..Default::default()
            }),
        };
        assert_eq!(point.control_slots(), vec![41]);
    }
}
