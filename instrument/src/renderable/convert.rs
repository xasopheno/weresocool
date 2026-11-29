use crate::Basis;
use num_rational::Rational64;
use std::hash::{Hash, Hasher};
use weresocool_ast::effects::{EffectDef, ModParam, Term as ModTerm};
use weresocool_ast::{Distortion, PointOp};
use weresocool_shared::r_to_f64;
use weresocool_synth::{VoiceBodyDef, VoiceFilterDef, LoopDef, ResonatorDef, CombDef, CrushDef, DelayDef, LimitDef, ModClock, ModDef, ModTarget, ModWave, Poly, TermDef, DistortionDef, DriveDef, DriveShape, FilterDef, FilterMode, FxDef, FxKind, GrainDef, LfoShape, PlacementDef, ReverbDef, RingDef, Signal};

/// Project a written effect into render units. `time` (in `l` units) and an
/// LFO `rate` (cycles per `l`) scale by `basis.l`, like every other length
/// in the language; the instance id is a hash of the written, basis-scaled
/// parameters so identical settings share one running effect.
/// Project a written distortion into render units. Shared by the op itself
/// and by its release pad, so the two cannot disagree.
pub(super) fn distortion_to_def(d: &Distortion) -> DistortionDef {
    match d {
                Distortion::Wavefolder { threshold, stages, input_gain, output_gain } => DistortionDef::Wavefolder {
                    threshold: r_to_f64(*threshold),
                    stages: *stages,
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::SoftClip { threshold, input_gain, output_gain } => DistortionDef::SoftClip {
                    threshold: r_to_f64(*threshold),
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Overdrive { input_gain, output_gain } => DistortionDef::Overdrive {
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Bitcrusher { bits, input_gain, output_gain } => DistortionDef::Bitcrusher {
                    bits: *bits,
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
                Distortion::Tanh { input_gain, output_gain } => DistortionDef::Tanh {
                    input_gain: r_to_f64(*input_gain),
                    output_gain: r_to_f64(*output_gain),
                },
    }
}

/// Project a written parameter into render units. `rate` is cycles per `l`, so
/// it scales with the piece's tempo like every other length; `scale` converts
/// the base and the depth into whatever unit the parameter is in. A knob on
/// the knob part is scaled the same way; `ctl_ranges` is each slot's range,
/// so a delay line is sized for where the knobs can go.
fn mod_to_signal(p: &ModParam, scale: f64, l_seconds: f64, ctl_ranges: &[(f64, f64)]) -> Signal {
    let poly = mod_param_to_poly(p, scale, l_seconds);
    // Each term reaches |depth| times what its waves can: a knob wave as
    // far as its range, any other wave a unit either way.
    let bound = poly
        .terms
        .iter()
        .map(|t| {
            t.waves.iter().fold(t.depth.abs(), |acc, w| match w.shape {
                weresocool_synth::WaveShape::Ctl { slot, offset } => {
                    let (lo, hi) = ctl_ranges.get(slot as usize).copied().unwrap_or((offset, offset));
                    acc * (lo - offset).abs().max((hi - offset).abs())
                }
                _ => acc,
            })
        })
        .sum();
    Signal { base: poly.base, terms: poly.terms, bound }
}

/// A value's knob part in render units: the coefficients scaled, the
/// offsets as written.
fn knob_terms(terms: &[weresocool_ast::KnobTerm], scale: f64) -> Vec<weresocool_synth::KnobTermDef> {
    terms
        .iter()
        .map(|k| weresocool_synth::KnobTermDef {
            coef: r_to_f64(k.coef) * scale,
            slots: k.slots.iter().map(|(s, o)| (*s, r_to_f64(*o))).collect(),
        })
        .collect()
}

/// A plugin is one unit per `name` and `state`, whatever key each place in
/// the piece pins its notes to and whatever the tempo.
fn plugin_id(p: &weresocool_ast::PluginParams) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ("Plugin", &p.name, &p.state).hash(&mut hasher);
    hasher.finish()
}

pub(super) fn effect_to_fx(def: &EffectDef, basis: &Basis, sample_rate: f64, ctl_ranges: &[(f64, f64)]) -> FxDef {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    def.hash(&mut hasher);
    basis.l.hash(&mut hasher);
    basis.f.hash(&mut hasher);
    let id = match def {
        EffectDef::Plugin(p) => plugin_id(p),
        _ => hasher.finish(),
    };

    let l_seconds = r_to_f64(basis.l);
    let f_hz = r_to_f64(basis.f);
    let signal = |p: &ModParam, scale: f64| mod_to_signal(p, scale, l_seconds, ctl_ranges);

    let kind = match def {
        EffectDef::Delay(p) => {
            let p = p.resolved();
            FxKind::Delay(DelayDef {
                time: signal(&p.time, l_seconds * sample_rate),
                feedback: signal(&p.feedback, 1.0),
                mix: signal(&p.mix, 1.0),
                damp: signal(&p.damp, 1.0),
                cross: signal(&p.cross, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Reverb(p) => {
            let p = p.resolved();
            FxKind::Reverb(ReverbDef {
                size: signal(&p.size, 1.0),
                damp: signal(&p.damp, 1.0),
                mix: signal(&p.mix, 1.0),
                decay: p.decay.as_ref().map(|d| signal(d, 1.0)),
                predelay: p.predelay.as_ref().map(|d| signal(d, l_seconds)),
                low: signal(&p.low, 1.0),
                high: signal(&p.high, 1.0),
                width: signal(&p.width, 1.0),
                freeze: signal(&p.freeze, 1.0),
                shimmer: signal(&p.shimmer, 1.0),
            })
        }
        // Same tank as `Reverb`; the mixer feeds it differently and runs it
        // wet. `mix` here is a placeholder the bus overrides.
        EffectDef::Room(p) => {
            let (size, damp) = p.resolved();
            FxKind::Room(ReverbDef::plain(signal(&size, 1.0), signal(&damp, 1.0), Signal::constant(1.0)))
        }
        EffectDef::Filter(p) => {
            let p = p.resolved();
            FxKind::Filter(FilterDef {
                cutoff_hz: signal(&p.cutoff, f_hz),
                res: signal(&p.res, 1.0),
                drive: signal(&p.drive, 1.0),
                mode: filter_mode(p.mode),
                gain: signal(&p.gain, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Drive(p) => {
            let p = p.resolved();
            FxKind::Drive(DriveDef {
                gain: signal(&p.gain, 1.0),
                out: signal(&p.out, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Ring(p) => {
            let p = p.resolved();
            FxKind::Ring(RingDef {
                rate_hz: signal(&p.fm, f_hz),
                depth: signal(&p.depth, 1.0),
            })
        }
        EffectDef::Comb(p) => {
            let p = p.resolved();
            FxKind::Comb(CombDef {
                rate_hz: signal(&p.fm, f_hz),
                feedback: signal(&p.feedback, 1.0),
                damp: signal(&p.damp, 1.0),
                mix: signal(&p.mix, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
            })
        }
        EffectDef::Resonator(p) => {
            let p = p.resolved();
            FxKind::Resonator(ResonatorDef {
                rate_hz: signal(&p.fm, f_hz),
                modes: signal(&p.modes, 1.0),
                decay: signal(&p.decay, l_seconds),
                bright: signal(&p.bright, 1.0),
                spread: signal(&p.spread, 1.0),
                mix: signal(&p.mix, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
                ratios: mode_set(p.ratios),
                strike: signal(&p.strike, 1.0),
            })
        }
        EffectDef::Loop(p) => {
            let p = p.resolved();
            FxKind::Loop(LoopDef {
                chain: p.chain.iter().map(|e| effect_to_fx(e, basis, sample_rate, ctl_ranges)).collect(),
                time: p.time.as_ref().map(|t| signal(t, l_seconds * sample_rate)),
                rate_hz: p.fm.as_ref().map(|f| signal(f, f_hz)),
                gain: signal(&p.gain, 1.0),
                damp: signal(&p.damp, 1.0),
                drive: signal(&p.drive, 1.0),
                shape: drive_shape(p.shape),
                mix: signal(&p.mix, 1.0),
            })
        }
        EffectDef::Crush(p) => {
            let p = p.resolved();
            FxKind::Crush(CrushDef {
                bits: signal(&p.bits, 1.0),
                rate_hz: signal(&p.rate, f_hz),
                mix: signal(&p.mix, 1.0),
            })
        }
        EffectDef::Plugin(p) => {
            let state = p.state.as_ref().map(|s| weresocool_synth::plugin_state_path(s).to_string_lossy().into_owned());
            weresocool_synth::plugin_preload(&p.name, state.as_deref(), sample_rate);
            FxKind::Plugin(weresocool_synth::PluginDef {
            name: p.name.clone(),
            state,
            key: p.key.as_ref().map(|k| r_to_f64(k.base).round().clamp(0.0, 127.0) as u8),
            bend: p.bend.as_ref().map_or(2.0, |b| r_to_f64(b.base)),
            level: p.level.as_ref().map_or(Signal::constant(1.0), |g| signal(g, 1.0)),
            params: p.params.iter().map(|(k, v)| (k.clone(), signal(v, 1.0))).collect(),
            })
        }
        EffectDef::Sample(p) => {
            let seconds = |r: &num_rational::Rational64| r_to_f64(*r);
            FxKind::Sample(weresocool_synth::SampleDef {
                file: weresocool_synth::sample_path(&p.file),
                from: p.from.as_ref().map_or(0.0, seconds),
                to: p.to.as_ref().map(seconds),
                part: p.part.as_ref().map_or((0.0, 1.0), |(a, b)| (seconds(a), seconds(b))),
                fine: p.fine,
                formant: p.formant,
                hit: p.hit,
                tape: p.tape(),
                gone: r_to_f64(p.gone) * l_seconds,
                root_hz: f_hz,
            })
        }
        EffectDef::Limit(p) => {
            let p = p.resolved();
            let seconds = l_seconds * sample_rate;
            FxKind::Limit(LimitDef {
                gain: signal(&p.gain, 1.0),
                ceiling: signal(&p.ceiling, 1.0),
                release: signal(&p.release, seconds),
                // A delay line's length, not a knob: the base value only.
                lookahead: r_to_f64(p.lookahead.base) * seconds,
            })
        }
        EffectDef::Grain(p) => {
            let file = p.file.as_ref().map(|f| weresocool_synth::sample_path(f));
            let mut moves: Vec<weresocool_synth::GrainStepMoves> = Vec::new();
            let mut step = |s: &weresocool_ast::effects::GrainStep| {
                use weresocool_ast::ModTarget;
                let of = |terms: &[weresocool_ast::ModTerm], target: Option<ModTarget>| -> Vec<TermDef> {
                    terms
                        .iter()
                        .filter(|t| target.is_none_or(|target| t.target == target))
                        .map(|t| TermDef { depth: r_to_f64(t.depth), waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect() })
                        .collect()
                };
                let which = if s.moves.is_empty() && s.at_moves.is_empty() {
                    0
                } else {
                    moves.push(weresocool_synth::GrainStepMoves {
                        ratio: of(&s.moves, Some(ModTarget::Fm)),
                        gain: of(&s.moves, Some(ModTarget::Gm)),
                        pan: of(&s.moves, Some(ModTarget::Pa)),
                        at: of(&s.at_moves, None),
                    });
                    moves.len() as u32
                };
                weresocool_synth::GrainStep { len: r_to_f64(s.l), ratio: r_to_f64(s.fm) * if s.back { -1.0 } else { 1.0 }, gain: r_to_f64(s.g), pan: r_to_f64(s.pan), at: r_to_f64(s.at) + r_to_f64(s.ago) * l_seconds, moves: which, on: s.on }
            };
            let rounds: Vec<Vec<Vec<weresocool_synth::GrainStep>>> = p.rounds.iter().map(|round| round.iter().map(|line| line.iter().map(&mut step).collect()).collect()).collect();
            // Written grains count their length in steps and take their
            // time from the pattern; the plain stage keeps `l` and 8 to it.
            let written = file.is_some() || !rounds.is_empty();
            let constant = |n: i64| ModParam::constant(num_rational::Rational64::from_integer(n));
            let resolved = p.resolved();
            let size = match (&p.size, written) {
                (Some(size), true) => signal(size, 1.0),
                (None, true) => signal(&constant(2), 1.0),
                (_, false) => signal(&resolved.size, l_seconds * sample_rate),
            };
            let density = match &p.density {
                None if !rounds.is_empty() => signal(&constant(1), 1.0 / l_seconds),
                _ => signal(&resolved.density, 1.0 / l_seconds),
            };
            FxKind::Grain(GrainDef {
                size,
                density,
                pitch: signal(&resolved.pitch, 1.0),
                spray: signal(&resolved.spray, l_seconds * sample_rate),
                freeze: signal(&resolved.freeze, 1.0),
                mix: signal(&resolved.mix, 1.0),
                from: signal(&p.from.clone().unwrap_or_else(|| constant(0)), sample_rate),
                to: p.to.as_ref().map_or(0.0, |to| r_to_f64(to.base) * sample_rate),
                scan: signal(&resolved.scan, 1.0),
                attack: signal(&resolved.attack, 1.0),
                sync: signal(&resolved.sync, 1.0),
                file,
                root_hz: f_hz,
                formant: p.formant.as_ref().is_some_and(|f| r_to_f64(f.base) != 0.0),
                rounds,
                moves,
                part: p.part.map_or((0.0, 1.0), |(a, b)| (r_to_f64(a), r_to_f64(b))),
            })
        }
    };
    let per_note = kind.uses_note();
    FxDef { id, kind, per_note }
}

/// Project a written modulation into render units. `rate` is cycles per `l`
/// like every other LFO; `depth` lands in the target's own units — `Fm`'s
/// ratio of `f` becomes Hz here so the voice has one frequency path.
/// One position slot in render units: `offset × scale` plus its terms, the
/// terms' depths scaled too, exactly as `Pa`'s are by `pm`.
/// A written parameter — `30`, or `Lfo { base: 30, … }` — as a polynomial in
/// time, scaled into render units.
fn mod_param_to_poly(p: &ModParam, scale: f64, l_seconds: f64) -> Poly {
    // The same terms a point slot gets: the Lfo term and the knob's delta
    // term, so a knob on a filter cutoff retunes it on the control grid.
    Poly {
        base: r_to_f64(p.base) * scale,
        terms: weresocool_ast::ModTerm::terms_of(weresocool_ast::ModTarget::Fa, p)
            .iter()
            .map(|t| TermDef {
                depth: r_to_f64(t.depth) * scale,
                waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
            })
            .collect(),
    }
}

/// `Lowpass { cutoff: 30, q: 1 }` in render units: cutoff a ratio of `f`
/// becomes Hz, `q` is as written.
pub(super) fn voice_filter_to_def(f: &weresocool_ast::effects::VoiceFilter, basis: &Basis) -> VoiceFilterDef {
    let l_seconds = r_to_f64(basis.l);
    VoiceFilterDef {
        mode: filter_mode(f.mode),
        cutoff: mod_param_to_poly(&f.cutoff, r_to_f64(basis.f), l_seconds),
        q: mod_param_to_poly(&f.q, 1.0, l_seconds),
        gain: mod_param_to_poly(&f.gain, 1.0, l_seconds),
    }
}

/// `Body { … }` in render units: `fm` stays a ratio (of the note, applied
/// by the voice), `decay` in `l` becomes seconds.
pub(super) fn voice_body_to_def(b: &weresocool_ast::VoiceBody, basis: &Basis) -> VoiceBodyDef {
    let l_seconds = r_to_f64(basis.l);
    VoiceBodyDef {
        fm: mod_param_to_poly(&b.fm, 1.0, l_seconds),
        modes: mod_param_to_poly(&b.modes, 1.0, l_seconds),
        decay: mod_param_to_poly(&b.decay, l_seconds, l_seconds),
        bright: mod_param_to_poly(&b.bright, 1.0, l_seconds),
        spread: mod_param_to_poly(&b.spread, 1.0, l_seconds),
        mix: mod_param_to_poly(&b.mix, 1.0, l_seconds),
        drive: mod_param_to_poly(&b.drive, 1.0, l_seconds),
        shape: drive_shape(b.shape),
        ratios: mode_set(b.ratios),
        strike: mod_param_to_poly(&b.strike, 1.0, l_seconds),
    }
}

fn mode_set(m: weresocool_ast::ModeSet) -> weresocool_synth::ModeSet {
    use weresocool_synth::ModeSet as S;
    match m {
        weresocool_ast::ModeSet::Free => S::Free,
        weresocool_ast::ModeSet::Bar => S::Bar,
        weresocool_ast::ModeSet::Marimba => S::Marimba,
        weresocool_ast::ModeSet::Bell => S::Bell,
        weresocool_ast::ModeSet::Drum => S::Drum,
    }
}

fn filter_mode(m: weresocool_ast::FilterMode) -> FilterMode {
    match m {
        weresocool_ast::FilterMode::Lowpass => FilterMode::Lowpass,
        weresocool_ast::FilterMode::Bandpass => FilterMode::Bandpass,
        weresocool_ast::FilterMode::Highpass => FilterMode::Highpass,
        weresocool_ast::FilterMode::Notch => FilterMode::Notch,
        weresocool_ast::FilterMode::Peak => FilterMode::Peak,
        weresocool_ast::FilterMode::Lowshelf => FilterMode::Lowshelf,
        weresocool_ast::FilterMode::Highshelf => FilterMode::Highshelf,
        weresocool_ast::FilterMode::Ladder => FilterMode::Ladder,
    }
}

fn drive_shape(s: weresocool_ast::DriveShape) -> DriveShape {
    match s {
        weresocool_ast::DriveShape::Tanh => DriveShape::Tanh,
        weresocool_ast::DriveShape::Fold => DriveShape::Fold,
        weresocool_ast::DriveShape::Clip => DriveShape::Clip,
    }
}

fn axis_poly(point_op: &PointOp, target: weresocool_ast::ModTarget, offset: Rational64, scale: Rational64, l_seconds: f64) -> Poly {
    let k = r_to_f64(scale);
    Poly {
        base: r_to_f64(offset) * k,
        terms: point_op
            .modulations
            .iter()
            .filter(|t| t.target == target)
            .map(|t| TermDef {
                depth: r_to_f64(t.depth) * k,
                waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
            })
            .collect(),
    }
}

fn wave_shape_to_def(s: &weresocool_ast::LfoShape) -> weresocool_synth::WaveShape {
    use weresocool_ast::LfoShape as S;
    use weresocool_synth::WaveShape as W;
    match s {
        S::Env(p) => W::Env(p.iter().map(|r| r_to_f64(*r)).collect()),
        S::Table(p) => W::Table(p.iter().map(|r| r_to_f64(*r)).collect()),
        S::Steps(p) => W::Steps(p.iter().map(|r| r_to_f64(*r)).collect()),
        // The parser validated the text; a failure here would be a parser bug.
        S::Fn(src) => W::Fn(weresocool_ast::fn_expr::parse(src).expect("Fn was validated at parse time")),
        S::Ctl { slot, offset } => W::Ctl { slot: *slot, offset: r_to_f64(*offset) },
        builtin => W::Builtin(lfo_shape_to_def(builtin)),
    }
}

fn wave_to_def(w: &weresocool_ast::Wave, l_seconds: f64) -> ModWave {
    ModWave {
        rate_hz: r_to_f64(w.rate) / l_seconds,
        phase: r_to_f64(w.phase),
        shape: wave_shape_to_def(&w.shape),
        clock: match w.clock {
            weresocool_ast::LfoClock::Piece => ModClock::Piece,
            weresocool_ast::LfoClock::Note => ModClock::Note,
        },
        ctl: (!w.ctl.is_empty()).then(|| weresocool_synth::WaveCtl {
            // The knobs are in cycles per `l`; the wave wants Hz.
            rate: knob_terms(&w.ctl.rate, 1.0 / l_seconds),
            phase: knob_terms(&w.ctl.phase, 1.0),
        }),
    }
}

/// The point's position for a head: the three axes and the turn as
/// polynomials in time, and the listener's frame to add after the rotation.
pub fn placement_to_def(point_op: &PointOp, basis: &Basis) -> PlacementDef {
    use weresocool_ast::ModTarget as T;
    let l = r_to_f64(basis.l);
    let one = Rational64::new(1, 1);
    PlacementDef {
        x: axis_poly(point_op, T::Xa, point_op.xa, point_op.xm, l),
        y: axis_poly(point_op, T::Ya, point_op.ya, point_op.ym, l),
        z: axis_poly(point_op, T::Za, point_op.za, point_op.zm, l),
        ry: axis_poly(point_op, T::Ry, point_op.ry, one, l),
        origin: [r_to_f64(basis.x), r_to_f64(basis.y), r_to_f64(basis.z)],
    }
}

/// Where a `Binaural` point is for a head: where the piece's header puts
/// every point (`x`, `y`, `z`; dead ahead at 1 unless it says otherwise),
/// and still. The voice's position words do not move it: they are the
/// picture's (see [`drawn_place`]). [`placement_to_def`] is the placement
/// that followed them.
pub(super) fn placement_in_the_listeners_frame(basis: &Basis) -> PlacementDef {
    PlacementDef {
        x: Poly::constant(0.0),
        y: Poly::constant(0.0),
        z: Poly::constant(0.0),
        ry: Poly::constant(0.0),
        origin: [r_to_f64(basis.x), r_to_f64(basis.y), r_to_f64(basis.z)],
    }
}

/// The voice's `Xa Ya Za`, `Xm Ym Zm` and `Ry` for the picture: what is
/// added, as values in time, apart from what multiplies.
pub(super) fn drawn_place(point_op: &PointOp, basis: &Basis) -> super::DrawnPlace {
    use weresocool_ast::ModTarget as T;
    let l = r_to_f64(basis.l);
    let one = Rational64::new(1, 1);
    super::DrawnPlace {
        add: [
            axis_poly(point_op, T::Xa, point_op.xa, one, l),
            axis_poly(point_op, T::Ya, point_op.ya, one, l),
            axis_poly(point_op, T::Za, point_op.za, one, l),
        ],
        mul: [r_to_f64(point_op.xm), r_to_f64(point_op.ym), r_to_f64(point_op.zm)],
        ry: axis_poly(point_op, T::Ry, point_op.ry, one, l),
    }
}

/// The six built-in shapes, for a bus stage's `LfoDef`. The data-carrying
/// shapes never reach a bus stage: the parser refuses them there.
fn lfo_shape_to_def(s: &weresocool_ast::LfoShape) -> LfoShape {
    match s {
        weresocool_ast::LfoShape::Sine => LfoShape::Sine,
        weresocool_ast::LfoShape::Triangle => LfoShape::Triangle,
        weresocool_ast::LfoShape::Saw => LfoShape::Saw,
        weresocool_ast::LfoShape::Square => LfoShape::Square,
        weresocool_ast::LfoShape::SampleHold => LfoShape::SampleHold,
        weresocool_ast::LfoShape::Walk => LfoShape::Walk,
        weresocool_ast::LfoShape::Env(_)
        | weresocool_ast::LfoShape::Table(_)
        | weresocool_ast::LfoShape::Steps(_)
        | weresocool_ast::LfoShape::Fn(_)
        | weresocool_ast::LfoShape::Ctl { .. } => {
            unreachable!("the parser keeps Env, Table, Steps, Fn and knobs off bus stages")
        }
    }
}

/// Project one modulation term into render units.
///
/// Depths arrive in slot units and leave in the target's: an `Fm` term is a
/// ratio of `f` and becomes Hz; an `Fa` term is Hz already; a `Gm` term is
/// divided by the point's written gain so the voice can apply `1 + v` to a
/// gain that already includes `g`; a `Pa` term is scaled by `pm`, because the
/// pan is `(pa + Σ terms) × pm` and the voice tilts by the modulated part.
pub(super) fn term_to_def(t: &ModTerm, basis: &Basis, point_op: &PointOp) -> ModDef {
    let l_seconds = r_to_f64(basis.l);
    let (target, scale) = match t.target {
        weresocool_ast::ModTarget::Fm => (ModTarget::Frequency, r_to_f64(basis.f)),
        weresocool_ast::ModTarget::Fa => (ModTarget::Frequency, 1.0),
        weresocool_ast::ModTarget::Gm => {
            // Relative to the written gain — or, when that is zero, in units
            // of the point's gain at `Gm 1` (`RenderOp::unit_g`): the wave is
            // then the whole gain. See `SynthOp::term_base`.
            let g = r_to_f64(point_op.g);
            (ModTarget::Gain, if g == 0.0 { 1.0 } else { 1.0 / g })
        }
        weresocool_ast::ModTarget::Pa => (ModTarget::Pan, r_to_f64(point_op.pm)),
        weresocool_ast::ModTarget::Index => (ModTarget::Index, 1.0),
        weresocool_ast::ModTarget::Width => (ModTarget::Width, 1.0),
        weresocool_ast::ModTarget::Macro(k) => (ModTarget::Macro(k), 1.0),
        t if t.is_position() => unreachable!("position terms are rendered by the placement, not the voice"),
        _ => unreachable!(),
    };
    ModDef {
        target,
        depth: r_to_f64(t.depth) * scale,
        waves: t.waves.iter().map(|w| wave_to_def(w, l_seconds)).collect(),
    }
}
