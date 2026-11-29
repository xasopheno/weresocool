use crate::datagen::{csv2d_to_normalform, mod_1d::csv1d_to_normalform};
use crate::effects::{EffectDef, ResolveLater};
use crate::operations::Rational64;
use crate::operations::{
    helpers::*, substitute::insert_function_args, GetLengthRatio, NormalForm, Normalize, Substitute, Defs,
};
use crate::{Distortion, FunDef, Op, OscType, Term, Term::*};
use num_rational::Ratio;
use num_traits::CheckedMul;
use weresocool_error::Error;
use weresocool_shared::lossy_rational_mul;

/// A bus stage as it lands on the points it is piped onto: its numbers
/// resolved at this visit (a cell's element, a draw's roll), then the
/// stage added to the end of every point's chain.
/// A grain pattern is written out for this many grains, and then it comes
/// round to the first again; and never more times than this.
const GRAINS_WRITTEN_OUT: usize = 2048;
const MOST_ROUNDS: usize = 512;

fn put_on_the_bus<P: ResolveLater>(
    input: &mut NormalForm,
    defs: &Defs,
    params: &P,
    stage: fn(P) -> EffectDef,
) -> Result<(), Error> {
    let params = params.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
    let stage = stage(params);
    input.fmap_mut(|op| op.effects.push(stage.clone()));
    Ok(())
}

impl Normalize for Op {
    #[allow(clippy::cognitive_complexity)]
    fn apply_to_normal_form(
        &self,
        input: &mut NormalForm,
        defs: &mut Defs,
    ) -> Result<(), Error> {
        match self {
            // EXTENSION OPS — one arm; all bodies live in ext::normalize_ext_op
            // (the extension module owns its own normalization).
            Op::Ext(ext_op) => {
                crate::operations::ext::normalize_ext_op(ext_op, input, defs);
            }
            Op::AsIs => {}
            // Positional playback-start marker. Capture the cumulative
            // beat-time the NF has reached at this point — that's the
            // time the renderer should seek to before the first frame.
            // Multiple `Start` markers in the same NF overwrite this
            // field, so the LAST one in the chain wins (which IS the
            // composer's intent: "move the marker around to scrub").
            // No-op for length: see get_length_ratio.rs (returns 1/1).
            // Caveat: only useful at the top level of `main`. Inside
            // Sequence/Lerp/Choose the sub-NF's start_at is dropped
            // when composed into the outer NF (see the start_at: None
            // fallback in the Mul/MulAssign/Overlay branches). Document.
            Op::Start => {
                input.start_at = Some(input.length_ratio);
            }
            // None (source keyword) / Mute (variant name): kill — silence.
            // Same effect as `Gm 0`; preserves length. The semantic
            // difference from Out is that None doesn't zero length, so
            // `None | Lm 3` is "3 base units of silence."
            Op::Mute => {
                input.fmap_mut(|op| {
                    op.g = Ratio::new(0, 1);
                });
            }
            Op::Out => {
                input.fmap_mut(|op| {
                    op.is_out = true;
                    op.fm = Ratio::new(0, 1);
                    op.fa = Ratio::new(0, 1);
                    op.g = Ratio::new(0, 1);
                    op.l = Ratio::new(0, 1)
                });
            }
            Op::Lambda {
                term,
                input_name,
                scope,
            } => {
                if let Some(name) = input_name {
                    defs.ops.insert(scope, name, Term::Nf(input.to_owned()));
                }
                let mut nf = NormalForm::init();
                term.apply_to_normal_form(&mut nf, defs)?;
                *input = nf;
            }

            Op::Id(id) => {
                handle_id_error(id, defs)?.apply_to_normal_form(input, defs)?;
                // Every point that came through this def belongs to its
                // group: the mixer mutes and solos by it.
                input.fmap_mut(|op| {
                    if !op.groups.0.contains(id) {
                        op.groups.0.insert(id.clone());
                    }
                });
            }

            Op::FMOsc { defs } => input.fmap_mut(|op| {
                op.osc_type = OscType::Fm {
                    defs: defs.to_owned(),
                }
            }),
            Op::FmOsc2 { ratio, index, feedback } => {
                let index = &index.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Fm2 { ratio: *ratio, index: index.base, feedback: *feedback };
                    op.modulations.retain(|t| t.target != crate::effects::ModTarget::Index);
                    op.add_slot(crate::effects::ModTarget::Index, index);
                })
            }
            Op::FnWave { src } => input.fmap_mut(|op| op.osc_type = OscType::Fn { src: src.clone() }),
            Op::TableWave { points } => input.fmap_mut(|op| op.osc_type = OscType::Table { points: points.clone() }),
            Op::Strike { hard } => input.fmap_mut(|op| op.osc_type = OscType::Strike { hard: *hard }),
            Op::Bow { pressure, velocity } => input.fmap_mut(|op| op.osc_type = OscType::Bow { pressure: *pressure, velocity: *velocity }),
            Op::VoiceFilter { filter } => {
                let filter = filter.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| op.filters.push(filter.clone()));
            }
            Op::Body { body } => {
                let body = body.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| op.bodies.push(body.clone()));
            }

            Op::CSV1d { path, scale } => {
                csv1d_to_normalform(path, *scale)?.apply_to_normal_form(input, defs)?;
            }

            Op::CSV2d { path, scales } => {
                csv2d_to_normalform(path, scales.clone())?.apply_to_normal_form(input, defs)?;
            }

            #[cfg(feature = "from-sound")]
            Op::FromSound { path, voices, fps } => {
                crate::datagen::from_sound::from_sound_to_normalform(path, *voices, *fps)?
                    .apply_to_normal_form(input, defs)?;
            }
            #[cfg(not(feature = "from-sound"))]
            Op::FromSound { .. } => {
                return Err(weresocool_error::Error::with_msg(
                    "FromSound requires the from-sound feature",
                ));
            }

            #[cfg(feature = "from-sound")]
            Op::FromSoundYin { path, fps } => {
                crate::datagen::from_sound::from_sound_yin_to_normalform(path, *fps)?
                    .apply_to_normal_form(input, defs)?;
            }
            #[cfg(not(feature = "from-sound"))]
            Op::FromSoundYin { .. } => {
                return Err(weresocool_error::Error::with_msg(
                    "FromSoundYin requires the from-sound feature",
                ));
            }

            // Resolve a named recording from the registry the host seeded.
            // Hit: apply its NormalForm like an inline def. Miss: do NOT
            // error — leave the NF untouched (silent placeholder) and record
            // the name so the host can pre-arm a track for it.
            Op::Perform { name } => {
                let recording = defs.recordings.get(name).cloned();
                match recording {
                    Some(nf) => nf.apply_to_normal_form(input, defs)?,
                    None => {
                        defs.pending_performs.insert(name.clone());
                    }
                }
            }

            Op::FunctionCall { name, args } => {
                let f = handle_id_error(name.to_string(), defs)?;
                let scope = insert_function_args(&f, args, defs)?;
                // The arguments live as long as the body.
                let popped = |defs: &mut Defs, scope: &str| {
                    defs.ops.pop_scope(scope);
                    defs.value_frames.pop();
                };

                match f {
                    Term::FunDef(fun) => {
                        let FunDef { term, .. } = fun;
                        match *term {
                            Term::Op(op) => {
                                let result = op.substitute(input, defs).and_then(|result_op| result_op.apply_to_normal_form(input, defs));
                                popped(defs, &scope);
                                result?
                            }
                            Term::Nf(_) => {
                                println!("Function Op stored in NormalForm");
                                return Err(Error::with_msg("Function Op stored in NormalForm"));
                            }
                            Term::FunDef(_) => {
                                println!("Function Op stored in FunDef");
                                return Err(Error::with_msg("Function Op stored in FunDef"));
                            }
                        }
                    }
                    _ => {
                        println!("FunctionCall does not point to FunctionDef");
                        return Err(Error::with_msg(
                            "FunctionCall does not point to FunctionDef",
                        ));
                    }
                }
            }

            Op::Tag(name) => {
                let name = name.to_string();
                input.fmap_mut(|op| {
                    op.names.insert(name.clone());
                })
            }

            Op::Keeper(_) => {
                // Keeper acts like AsIs - it's just a marker for Slice
            }

            Op::Part { from, to } => {
                let nothing = Rational64::from_integer(0);
                let (from, from_moves, mut slots) = match from {
                    Some(from) => slice_end(from, defs)?,
                    None => (nothing, Vec::new(), Vec::new()),
                };
                let (to, to_moves) = match to {
                    Some(to) => {
                        let (to, moves, more) = slice_end(to, defs)?;
                        slots.extend(more);
                        (Some(to), moves)
                    }
                    None => (None, Vec::new()),
                };
                // In a grain's pattern a slice of one note of a recording
                // whose two ends move together is as long whatever they
                // do: only where it starts moves, and each grain reads
                // that as it starts. Anywhere else a knob on an end
                // rewrites the piece.
                let a_note_of_a_recording = |voice: &Vec<crate::PointOp>| voice.len() == 1 && matches!(voice[0].effects.last(), Some(EffectDef::Sample(_)));
                let read_by_each_grain = defs.in_a_pattern && !from_moves.is_empty() && to.is_some() && from_moves == to_moves && input.operations.iter().all(a_note_of_a_recording);
                if to.is_none() || to_moves == from_moves {
                    place_in_a_recording(input, defs, from, &from_moves, to.map(|to| to - from));
                }
                if !read_by_each_grain && !slots.is_empty() {
                    defs.surface.mark_structural(&slots, "Slice", None, None);
                }
                let shares: Vec<Rational64> = input
                    .operations
                    .iter()
                    .map(|voice| match voice.first().map(|point| (point.l, point.effects.last())) {
                        Some((l, Some(EffectDef::Sample(sample)))) if l > nothing => sample.part.map_or(Rational64::from_integer(1), |(a, b)| b - a) / l,
                        _ => nothing,
                    })
                    .collect();
                let long = input.length_ratio;
                if from < nothing || to.is_some_and(|to| to <= from) {
                    let asked = to.map_or(format!("{from}.."), |to| format!("{from}..{to}"));
                    return Err(Error::with_msg(format!("Slice {asked} is no part of anything: a slice runs forwards from the start, Slice 2..3")));
                }
                // A slice that reaches past the end is what there is. One
                // that starts past it takes nothing: a mistake in what the
                // piece plays, and nothing yet in a def that is only a
                // slice, which does not know what it will be on.
                if defs.playing && from >= long {
                    let asked = to.map_or(format!("{from}.."), |to| format!("{from}..{to}"));
                    return Err(Error::with_msg(format!("Slice {asked} takes nothing: what it is on is {long} long")));
                }
                for (voice, share) in input.operations.iter_mut().zip(shares) {
                    *voice = crate::operations::helpers::between(voice, from, to);
                    // In a grain's pattern a slice with no end is cut
                    // from there on for as long as the grain's note lasts.
                    if defs.in_a_pattern && to.is_none() {
                        for point in voice.iter_mut() {
                            if let Some(EffectDef::Sample(sample)) = point.effects.last_mut() {
                                sample.on = true;
                            }
                        }
                    }
                    if !read_by_each_grain {
                        continue;
                    }
                    for point in voice.iter_mut() {
                        if let Some(EffectDef::Sample(sample)) = point.effects.last_mut() {
                            sample.moved.extend(from_moves.iter().map(|k| crate::effects::Term { target: crate::effects::ModTarget::Fa, depth: k.coef * share, waves: k.waves() }));
                        }
                    }
                }
                input.length_ratio = (to.map_or(long, |to| to.min(long)) - from).max(nothing);
            }

            // What came in, once through each of these, one after another.
            Op::Slice { operations } => {
                let mut result = NormalForm::init_empty();
                for slice in operations {
                    let mut piece = input.clone();
                    slice.apply_to_normal_form(&mut piece, defs)?;
                    result = join_sequence(result, piece);
                }
                *input = result
            }

            Op::FInvert => input.fmap_mut(|op| {
                if *op.fm.numer() != 0 {
                    op.fm = op.fm.recip();
                }
            }),

            Op::Reverse => {
                // The passage turned round: its notes in the other order,
                // and each of them turned round too.
                for voice in input.operations.iter_mut() {
                    voice.reverse();
                    for point in voice.iter_mut() {
                        point.backwards = !point.backwards;
                    }
                }
            }

            Op::Reverb { params } => put_on_the_bus(input, defs, params, EffectDef::Reverb)?,
            Op::Delay { params } => put_on_the_bus(input, defs, params, EffectDef::Delay)?,
            Op::Filter { params } => put_on_the_bus(input, defs, params, EffectDef::Filter)?,
            Op::Drive { params } => put_on_the_bus(input, defs, params, EffectDef::Drive)?,
            Op::Ring { params } => put_on_the_bus(input, defs, params, EffectDef::Ring)?,
            Op::Comb { params } => put_on_the_bus(input, defs, params, EffectDef::Comb)?,
            Op::Crush { params } => put_on_the_bus(input, defs, params, EffectDef::Crush)?,
            // The pattern is a passage of its own, normalized on a unit
            // point: each of its voices is a line of grains and each of its
            // notes a grain. A note that is a slice of a recording is a
            // grain cut from the recording there; any other is cut from
            // what is passing through, `Lag` that far back.
            Op::Grain { params, pattern } => {
                let mut params = params.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                // What it draws at random it draws again each time it comes
                // round, as under a `Repeat`. One that draws nothing is
                // written out once.
                let mut recording: Option<crate::effects::SampleParams> = None;
                if let Some(term) = pattern {
                    let mut steps = |defs: &mut Defs| -> Result<Vec<Vec<crate::effects::GrainStep>>, Error> {
                        let mut nf = NormalForm::init();
                        let already = std::mem::replace(&mut defs.in_a_pattern, true);
                        let applied = term.apply_to_normal_form(&mut nf, defs);
                        defs.in_a_pattern = already;
                        applied?;
                        let mut lines = Vec::with_capacity(nf.operations.len());
                        for voice in &nf.operations {
                            let mut line = Vec::with_capacity(voice.len());
                            for point in voice {
                                if *point.fm.numer() < 0 {
                                    return Err(Error::with_msg("a grain's `Fm` is its pitch, and no pitch is below nothing. A grain played backwards is `Reverse`: Grain [Fm 2 | Reverse], and by chance Grain [Choose [AsIs, Reverse]]"));
                                }
                                if let Some(what) = more_than_a_grain_carries(point) {
                                    return Err(Error::with_msg(format!("a grain is its pitch, level, side, length and direction, and the part of a recording it is: `Fm`, `Gm`, `Pa`, `Lm`, `Reverse` and `Slice`. {what} in a grain's pattern would not be heard; put it after the Grain, where it is on the whole cloud")));
                                }
                                // A grain reads its pitch, level, side and
                                // place as it starts, so a knob or a wave on
                                // one of those is live. The rest of the
                                // pattern is written out here and not read
                                // again: a knob there rewrites the source.
                                use crate::effects::ModTarget;
                                let moves: Vec<crate::effects::Term> = point
                                    .modulations
                                    .iter()
                                    .filter(|t| matches!(t.target, ModTarget::Fm | ModTarget::Gm | ModTarget::Pa))
                                    .map(|t| if t.target == ModTarget::Pa { t.scaled(point.pm) } else { t.clone() })
                                    .collect();
                                let mut at_moves = Vec::new();
                                let mut read_live = crate::operations::control_slots::slots_of_terms(&moves);
                                if let Some(EffectDef::Sample(sample)) = point.effects.last() {
                                    read_live.extend(crate::operations::control_slots::slots_of_terms(&sample.moved));
                                }
                                for slot in point.control_slots() {
                                    if read_live.contains(&slot) {
                                        continue;
                                    }
                                    if let Some(control) = defs.surface.controls.get_mut(slot as usize) {
                                        control.structural = true;
                                    }
                                }
                                let nothing = Rational64::from_integer(0);
                                let at = match point.effects.last() {
                                    Some(EffectDef::Sample(sample)) => {
                                        match &recording {
                                            None => recording = Some(crate::effects::SampleParams { part: None, moved: Vec::new(), on: false, ..sample.clone() }),
                                            Some(one) if (&one.file, one.from, one.to) == (&sample.file, sample.from, sample.to) => {}
                                            Some(one) => return Err(Error::with_msg(format!("a Grain cuts its grains from one recording, and this pattern has `{}` and `{}` in it: give each its own Grain", one.file, sample.file))),
                                        }
                                        // How far into the stretch this slice starts, in seconds.
                                        let seconds = sample.seconds().map_err(Error::with_msg)?.unwrap_or(0.0);
                                        let seconds = Rational64::new((seconds * 1_000_000.0).round() as i64, 1_000_000);
                                        at_moves = sample.moved.iter().map(|t| t.scaled(seconds)).collect();
                                        sample.part.map_or(nothing, |(from, _)| from * seconds)
                                    }
                                    _ if recording.is_some() && !point.is_rest() => {
                                        return Err(Error::with_msg("a pattern is grains of a recording or grains of what passes through, and this one has both: every note in it is a slice of the recording, or none is"));
                                    }
                                    _ => nothing,
                                };
                                line.push(crate::effects::GrainStep { l: point.l, fm: point.fm, g: point.g, pan: point.pa * point.pm, at, ago: point.lag, back: point.backwards, moves, at_moves, on: matches!(point.effects.last(), Some(EffectDef::Sample(sample)) if sample.on) });
                            }
                            lines.push(line);
                        }
                        Ok(lines)
                    };
                    let (saved_rand_ctx, saved_visit) = (defs.rand_ctx, defs.visit);
                    let first = steps(defs)?;
                    let in_a_round = first.iter().map(|line| line.len()).max().unwrap_or(1).max(1);
                    let mut rounds = vec![first];
                    let mut all_alike = true;
                    for round in 1..(GRAINS_WRITTEN_OUT / in_a_round).clamp(2, MOST_ROUNDS) {
                        if round == 4 && all_alike {
                            break;
                        }
                        defs.rand_ctx = defs.rand_ctx.bump_epoch();
                        defs.visit = saved_visit + round as u64;
                        let next = steps(defs)?;
                        all_alike &= next == rounds[0];
                        rounds.push(next);
                    }
                    if all_alike {
                        rounds.truncate(1);
                    }
                    defs.rand_ctx = saved_rand_ctx;
                    defs.visit = saved_visit;
                    params.rounds = rounds;
                }
                if let Some(sample) = &recording {
                    let number = |r: num_rational::Rational64| crate::effects::ModParam::constant(r);
                    params.file = Some(sample.file.clone());
                    params.from = sample.from.map(number);
                    params.to = sample.to.map(number);
                    params.formant = sample.formant.then(|| number(num_rational::Rational64::from_integer(1)));
                }
                // Written grains are the whole sound: how much of it, and
                // beside what, is said the way it is for any other sound.
                if pattern.is_some() {
                    let what = if params.file.is_some() { "Grain of a recording" } else { "Grain [ … ]" };
                    if params.mix.is_some() {
                        return Err(Error::with_msg(format!("{what} has no `mix`: its level is `Gm`, and to hear it beside the sound it is on, write Overlay [AsIs, Grain [ … ] | Gm 1/2]")));
                    }
                    if params.pitch.is_some() {
                        return Err(Error::with_msg(format!("{what} has no `pitch`: a grain is tuned with `Fm`, in the pattern or on the note it is on")));
                    }
                    if params.spray.is_some() {
                        return Err(Error::with_msg(format!("{what} has no `spray`: where a grain is cut is in the pattern, a `Slice` of the recording, or `Lag` for how far back in what passes through")));
                    }
                    if params.file.is_some() && params.freeze.is_some() {
                        return Err(Error::with_msg(format!("{what} has no `freeze`: a recording is held still with `scan: 0`")));
                    }
                    params.mix = Some(crate::effects::ModParam::constant(num_rational::Rational64::from_integer(1)));
                }
                if params.file.is_none() {
                    if let Some((key, _)) = [("scan", &params.scan), ("sync", &params.sync)].iter().find(|(_, v)| v.is_some()) {
                        return Err(Error::with_msg(format!("Grain has no `{key}` here: that is for grains of a recording, whose pattern is slices of it, Grain [Sample(\"take.wav\") | Slice 0..1/10] {{ … }}")));
                    }
                }
                input.fmap_mut(|op| op.effects.push(EffectDef::Grain(params.clone())))
            }
            Op::Plugin { params } => put_on_the_bus(input, defs, params, EffectDef::Plugin)?,

            Op::Video { file } => {
                let l = *defs.basis_l.numer() as f64 / *defs.basis_l.denom() as f64;
                let by = match crate::effects::film_seconds(file).map_err(Error::with_msg)? {
                    Some(seconds) if l > 0.0 => num_rational::Rational64::new((seconds / l * 1000.0).round().max(1.0) as i64, 1000),
                    _ => num_rational::Rational64::from_integer(1),
                };
                Op::Silence { m: by.into() }.apply_to_normal_form(input, defs)?;
            }

            Op::Sample { params } => {
                if let Some(seconds) = params.seconds().map_err(Error::with_msg)? {
                    let l = *defs.basis_l.numer() as f64 / *defs.basis_l.denom() as f64;
                    if l > 0.0 {
                        let thousandths = (seconds / l * 1000.0).round().max(1.0) as i64;
                        Op::Length { m: num_rational::Rational64::new(thousandths, 1000).into() }.apply_to_normal_form(input, defs)?;
                    }
                }
                input.fmap_mut(|op| op.effects.push(crate::effects::EffectDef::Sample(params.clone())))
            }

            Op::Limit { params } => put_on_the_bus(input, defs, params, EffectDef::Limit)?,
            Op::Resonator { params } => put_on_the_bus(input, defs, params, EffectDef::Resonator)?,


            // The stages inside are normalized on a unit point of their
            // own and their effects taken; anything else in there is a
            // mistake the composer hears about.
            Op::Loop { chain, params } => {
                let mut inner: Vec<crate::effects::EffectDef> = Vec::new();
                for term in chain {
                    let mut nf = NormalForm::init();
                    term.apply_to_normal_form(&mut nf, defs)?;
                    let point = nf.operations.first().and_then(|v| v.first()).cloned().unwrap_or_default();
                    if point.effects.is_empty() || nf.operations.len() != 1 || nf.operations[0].len() != 1 {
                        return Err(Error::with_msg("a Loop holds bus stages — Filter, Drive, Ring, Comb, Crush, Delay, Reverb, Grain, Resonator, Limit, another Loop — nothing that makes a note"));
                    }
                    inner.extend(point.effects);
                }
                let mut params = params.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                params.chain = inner;
                input.fmap_mut(|op| op.effects.push(crate::effects::EffectDef::Loop(params.clone())))
            }

            // Position is three offset slots and a turn. `At` is the legacy
            // spelling and lands in the same slots; `z` was absolute there, so
            // it becomes an offset from the reference distance of 1.
            Op::Xa { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| { op.placed = true; op.xa += a.base; op.add_slot(crate::effects::ModTarget::Xa, a); })
            }
            Op::Ya { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| { op.placed = true; op.ya += a.base; op.add_slot(crate::effects::ModTarget::Ya, a); })
            }
            Op::Za { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| { op.placed = true; op.za += a.base; op.add_slot(crate::effects::ModTarget::Za, a); })
            }
            Op::Ry { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| { op.placed = true; op.ry += a.base; op.add_slot(crate::effects::ModTarget::Ry, a); })
            }
            Op::Xm { m } => {
                let m = resolve_const(m, "Xm", defs)?;
                input.fmap_mut(|op| { op.placed = true; op.xm *= m })
            }
            Op::Ym { m } => {
                let m = resolve_const(m, "Ym", defs)?;
                input.fmap_mut(|op| { op.placed = true; op.ym *= m })
            }
            Op::Zm { m } => {
                let m = resolve_const(m, "Zm", defs)?;
                input.fmap_mut(|op| { op.placed = true; op.zm *= m })
            }
            Op::Binaural => input.fmap_mut(|op| { op.binaural = true; op.placed = true; }),
            Op::At { placement } => {
                let placement = &placement.resolve_later(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                use crate::effects::ModTarget;
                if let Some(x) = &placement.x { op.xa += x.base; op.add_slot(ModTarget::Xa, x); }
                if let Some(y) = &placement.y { op.ya += y.base; op.add_slot(ModTarget::Ya, y); }
                if let Some(z) = &placement.z {
                    op.za += z.base - Rational64::new(1, 1);
                    op.add_slot(ModTarget::Za, z);
                }
                op.binaural = true;
                op.placed = true;
                })
            }

            // A stage like `Reverb`; what makes it a room is what the mixer
            // feeds it, not where it sits.
            Op::Room { params } => put_on_the_bus(input, defs, params, EffectDef::Room)?,

            Op::Wavefolder {
                threshold,
                stages,
                input_gain,
                output_gain,
            } => {
                input.fmap_mut(|op| {
                    op.distortions.push(Distortion::Wavefolder {
                        threshold: *threshold,
                        stages: (*stages).clamp(1, 8) as u8,
                        input_gain: *input_gain,
                        output_gain: *output_gain,
                    });
                });
            }

            Op::SoftClip { threshold, input_gain, output_gain } => {
                input.fmap_mut(|op| {
                    op.distortions.push(Distortion::SoftClip {
                        threshold: *threshold,
                        input_gain: *input_gain,
                        output_gain: *output_gain,
                    });
                });
            }

            Op::Overdrive { input_gain, output_gain } => {
                input.fmap_mut(|op| {
                    op.distortions.push(Distortion::Overdrive {
                        input_gain: *input_gain,
                        output_gain: *output_gain,
                    });
                });
            }

            Op::Bitcrusher { bits, input_gain, output_gain } => {
                input.fmap_mut(|op| {
                    op.distortions.push(Distortion::Bitcrusher {
                        bits: (*bits).clamp(1, 16) as u8,
                        input_gain: *input_gain,
                        output_gain: *output_gain,
                    });
                });
            }

            Op::Tanh { input_gain, output_gain } => {
                input.fmap_mut(|op| {
                    op.distortions.push(Distortion::Tanh {
                        input_gain: *input_gain,
                        output_gain: *output_gain,
                    });
                });
            }

            Op::AD { attack, decay, asr } => input.fmap_mut(|op| {
                op.attack *= attack;
                op.decay *= decay;
                op.asr = *asr;
            }),

            Op::Portamento { m } => input.fmap_mut(|op| {
                op.portamento *= m;
            }),

            Op::Key { key } => input.fmap_mut(|op| {
                if let Some(crate::effects::EffectDef::Plugin(p)) = op.effects.iter_mut().rev().find(|e| matches!(e, crate::effects::EffectDef::Plugin(_))) {
                    p.key = Some(crate::effects::ModParam::constant(*key));
                }
            }),


            Op::Sine { pow } => input.fmap_mut(|op| op.osc_type = OscType::Sine { pow: *pow }),

            Op::Triangle { pow } => {
                input.fmap_mut(|op| op.osc_type = OscType::Triangle { pow: *pow })
            }

            Op::Saw => input.fmap_mut(|op| op.osc_type = OscType::Saw),

            Op::Square { width } => {
                let width = match width {
                    Some(w) => Some(w.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?),
                    None => None,
                };
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Square { width: width.as_ref().map(|w| w.base) };
                    op.modulations.retain(|t| t.target != crate::effects::ModTarget::Width);
                    if let Some(w) = &width {
                        op.add_slot(crate::effects::ModTarget::Width, w);
                    }
                })
            }

            Op::Noise => input.fmap_mut(|op| op.osc_type = OscType::Noise),

            Op::Kick { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Kick { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Snare { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Snare { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::HiHat { open, params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::HiHat { open: *open, params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Clap { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Clap { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Rimshot { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Rimshot { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Tom { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Tom { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Ride { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Ride { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Crash { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Crash { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Shaker { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Shaker { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            Op::Cowbell { params } => {
                let (params, moves) = drum_visit(params, defs)?;
                input.fmap_mut(|op| {
                    op.osc_type = OscType::Cowbell { params: params.clone() };
                    drum_moves(op, &moves);
                })
            }

            // The slot is a polynomial: constant plus terms. A multiplicative op
            // multiplies the whole polynomial by `base + lfo`, and the terms are
            // handled BEFORE the constant is updated because the product needs
            // the constant as it was.
            Op::TransposeM { m } => {
                let m = &m.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                    let current = op.fm;
                    op.mul_slot(crate::effects::ModTarget::Fm, current, m);
                    op.fm = current
                        .checked_mul(&m.base)
                        .unwrap_or_else(|| lossy_rational_mul(current, m.base))
                })
            }

            Op::TransposeA { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                    op.fa += a.base;
                    op.add_slot(crate::effects::ModTarget::Fa, a);
                })
            }

            Op::PanA { a } => {
                let a = &a.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                    op.pa += a.base;
                    op.add_slot(crate::effects::ModTarget::Pa, a);
                })
            }

            Op::PanM { m, .. } => {
                let m = resolve_const(m, "Pm", defs)?;
                input.fmap_mut(|op| {
                    op.pm = op
                        .pm
                        .checked_mul(&m)
                        .unwrap_or_else(|| lossy_rational_mul(op.pm, m))
                })
            }

            Op::Gain { m } => {
                let m = &m.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
                input.fmap_mut(|op| {
                    let current = op.g;
                    op.mul_slot(crate::effects::ModTarget::Gm, current, m);
                    op.g = current
                        .checked_mul(&m.base)
                        .unwrap_or_else(|| lossy_rational_mul(current, m.base))
                })
            }

            Op::Lag { m } => {
                let m = resolve_const(m, "Lag", defs)?;
                input.fmap_mut(|op| op.lag += m);
            }
            Op::Length { m, .. } => {
                let m = resolve_const(m, "Lm", defs)?;
                input.fmap_mut(|op| {
                    op.l =
                        op.l.checked_mul(&m)
                            .unwrap_or_else(|| lossy_rational_mul(op.l, m))
                });

                input.length_ratio *= m;
            }


            Op::Silence { m } => {
                let m = resolve_const(m, "Silence", defs)?;
                input.fmap_mut(|op| {
                    op.fm = Ratio::new(0, 1);
                    op.fa = Ratio::new(0, 1);
                    op.g = Ratio::new(0, 1);
                    op.l *= m;
                });

                input.length_ratio *= m;
            }

            Op::Sequence { operations, .. } => {
                apply_sequence(operations, &[], input, defs)?;
            }

            // A pipe. Each op applies in turn — except that a `Seq`,
            // `Overlay` or `Accum` takes inside the ops before it that read a
            // cell (`x | Lm [2, 1] | Seq [a, b, c]`), and applies them per
            // child at the child's visit: the cell steps with the children.
            // From the first such op on, EVERY op up to the distributor
            // goes inside, so the order of application is kept; each keeps
            // the rand_ctx it would have had, so a draw among them rolls as
            // it did. With no distributor after them they apply here as
            // before, and so does a chain with no cell in it.
            Op::Compose { operations, .. } => {
                let saved_rand_ctx = defs.rand_ctx;
                // Each composed operation gets a unique rand_ctx based on its position
                apply_pipe(operations, &|i| saved_rand_ctx.child_ord(i as u64), input, defs)?;
                defs.rand_ctx = saved_rand_ctx;
            }

            Op::WithLengthRatioOf {
                with_length_of,
                main: _,
            } => {
                // Use the actual length of the already-normalized input
                // (not re-evaluated from main, which would make different random choices)
                let main_length = input.length_ratio;
                let target_length = with_length_of.get_length_ratio(input, defs)?;
                let ratio = target_length / main_length;
                let new_op = Op::Length { m: ratio.into() };

                new_op.apply_to_normal_form(input, defs)?;

                input.length_ratio = target_length;
            }

            Op::Focus {
                name,
                main,
                op_to_apply,
            } => {
                main.apply_to_normal_form(input, defs)?;
                let (named, rest) = input.clone().partition(name.to_string());

                let mut nf = NormalForm::init();
                op_to_apply.apply_to_normal_form(&mut nf, defs)?;
                let named_applied = nf * named;

                let mut result = NormalForm::init();

                Op::Overlay {
                    operations: vec![Nf(rest), Nf(named_applied)],
                }
                .apply_to_normal_form(&mut result, defs)?;

                *input = result
            }

            Op::ModulateBy { operations, output } => {
                // Build the modulator and track which operations are "keepers" ($a syntax)
                let mut modulator = NormalForm::init_empty();
                let mut keeper_indices: Vec<usize> = vec![];
                let mut keeper_names: Vec<String> = vec![];

                for (idx, op) in operations.iter().enumerate() {
                    let mut nf = NormalForm::init();

                    // Extract keeper name if this is a keeper
                    let keeper_name = match op {
                        Term::Op(Op::Keeper(name)) => Some(name.clone()),
                        Term::Op(Op::Compose { operations, .. }) if !operations.is_empty() => {
                            match &operations[0] {
                                Term::Op(Op::Keeper(name)) => Some(name.clone()),
                                _ => None,
                            }
                        }
                        _ => None,
                    };

                    if let Some(name) = keeper_name {
                        keeper_indices.push(idx);
                        keeper_names.push(name);
                    }

                    op.apply_to_normal_form(&mut nf, defs)?;
                    modulator = join_sequence(modulator, nf);
                }

                // Scale modulator to match input length
                Op::Length {
                    m: (input.length_ratio / modulator.length_ratio).into(),
                }
                .apply_to_normal_form(&mut modulator, defs)?;

                // If we have keepers, use slice behavior; otherwise normal modulate
                if keeper_indices.is_empty() {
                    // Normal ModulateBy behavior
                    let result_operations: Vec<_> = modulator
                        .operations
                        .iter()
                        .flat_map(|modulation_line| {
                            input
                                .operations
                                .iter()
                                .map(|input_line| modulate(input_line, modulation_line))
                                .collect::<Vec<_>>()
                        })
                        .collect();

                    let mut result = NormalForm::init_empty();
                    result.operations = result_operations;
                    result.length_ratio = input.length_ratio;

                    *input = result
                } else {
                    // Slice behavior - only return keeper pieces
                    // Compute the lengths of each original operation (after scaling)
                    let mut op_lengths: Vec<Rational64> = vec![];
                    let scale = input.length_ratio / operations.iter().try_fold(
                        Ratio::from_integer(0),
                        |acc, op| -> Result<Rational64, Error> {
                            Ok(acc + op.get_length_ratio(input, defs)?)
                        }
                    )?;

                    for op in operations.iter() {
                        let len = op.get_length_ratio(input, defs)? * scale;
                        op_lengths.push(len);
                    }

                    if let Some(output_ops) = output {
                        // Output mapping mode - extract each keeper separately and bind by name
                        let scope = defs.ops.create_uuid_scope();

                        // Extract each keeper slice individually
                        for (i, &keeper_idx) in keeper_indices.iter().enumerate() {
                            let single_keeper = vec![keeper_idx];
                            let keeper_ops: Vec<_> = modulator
                                .operations
                                .iter()
                                .flat_map(|modulation_line| {
                                    input
                                        .operations
                                        .iter()
                                        .map(|input_line| {
                                            slice_modulate(input_line, modulation_line, &op_lengths, &single_keeper)
                                        })
                                        .collect::<Vec<_>>()
                                })
                                .collect();

                            let mut keeper_nf = NormalForm::init_empty();
                            keeper_nf.operations = keeper_ops;
                            keeper_nf.length_ratio = op_lengths[keeper_idx];

                            // Bind this keeper to its name in the scope
                            defs.ops.insert(&scope, &keeper_names[i], Nf(keeper_nf));
                        }

                        // Now resolve the output operations against the bound names
                        let mut result = NormalForm::init_empty();
                        for output_op in output_ops {
                            let mut nf = NormalForm::init();
                            if let Err(e) = output_op.apply_to_normal_form(&mut nf, defs) {
                                defs.ops.pop_scope(&scope);
                                return Err(e);
                            }
                            result = join_sequence(result, nf);
                        }
                        defs.ops.pop_scope(&scope);

                        *input = result
                    } else {
                        // No output mapping - return all keepers in order
                        let result_operations: Vec<_> = modulator
                            .operations
                            .iter()
                            .flat_map(|modulation_line| {
                                input
                                    .operations
                                    .iter()
                                    .map(|input_line| {
                                        slice_modulate(input_line, modulation_line, &op_lengths, &keeper_indices)
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .collect();

                        // Calculate the length of just the keeper pieces
                        let keeper_length: Rational64 = keeper_indices
                            .iter()
                            .map(|&idx| op_lengths[idx])
                            .sum();

                        let mut result = NormalForm::init_empty();
                        result.operations = result_operations;
                        result.length_ratio = keeper_length;

                        *input = result
                    }
                }
            }

            Op::Choose { operations } => {
                if operations.is_empty() {
                    return Err(Error::with_msg("Empty Choose!"));
                }
                // Use rand_ctx to select an index
                let n = std::num::NonZeroUsize::new(operations.len())
                    .ok_or_else(|| Error::with_msg("Choose with zero operations"))?;
                let idx = defs.rand_ctx.index(n, 0);
                // Normalize the selected operation
                operations[idx].apply_to_normal_form(input, defs)?;
            }

            Op::Repeat { operations, count } => {
                let count = *count as usize;
                let mut result = NormalForm::init_empty();
                result.operations.reserve(count * input.operations.len());
                let saved_rand_ctx = defs.rand_ctx;
                let saved_visit = defs.visit;

                let last_i = count.saturating_sub(1);
                for i in 0..count {
                    // Bump epoch for each iteration so Choose gets fresh randomness
                    defs.rand_ctx = defs.rand_ctx.bump_epoch();
                    defs.visit = i as u64;
                    // For the final iteration, move `input` instead of cloning —
                    // we overwrite it with `result` immediately after the loop.
                    let mut working = if i == last_i {
                        std::mem::replace(input, NormalForm::init_empty())
                    } else {
                        input.clone()
                    };

                    // The ops `Repeat` bound from its left are a pipe: same
                    // rules as `Compose`, so a cell before a `Seq` in them
                    // still steps with the `Seq`. One rand_ctx for all of
                    // them, as before.
                    let ctx = defs.rand_ctx;
                    apply_pipe(operations, &|_| ctx, &mut working, defs)?;

                    result = join_sequence(result, working);
                }

                defs.rand_ctx = saved_rand_ctx;
                defs.visit = saved_visit;
                *input = result
            }

            Op::ValueArg(_) => {
                return Err(Error::with_msg("a value where an op goes: a value is an argument to a function, or sits in a slot like `Fm`"));
            }

            Op::Cycle { operations } => {
                if operations.is_empty() {
                    return Err(Error::with_msg("Empty Cycle!"));
                }
                operations[defs.visit as usize % operations.len()].apply_to_normal_form(input, defs)?;
            }

            Op::Accum { operations, count } => {
                apply_accum(operations, *count, &[], input, defs)?;
            }

            Op::Overlay { operations, .. } => {
                apply_overlay(operations, &[], input, defs)?;
            }
        }
        Ok(())
    }
}

/// A pipe: ops applied in turn, `ctx_of(i)` the rand_ctx for the i-th —
/// except that a `Seq`, `Overlay` or `Accum` takes inside the ops before it
/// that read a cell (`x | Lm [2, 1] | Seq [a, b, c]`), and applies them per
/// child at the child's visit: the cell steps with the children. From the
/// first such op on, EVERY op up to the distributor goes inside, so the
/// order of application is kept; each keeps the rand_ctx it would have had,
/// so a draw among them rolls as it did. With no distributor after them
/// they apply here as before, and so does a chain with no cell in it.
/// `Compose` is a pipe, and so is the list `Repeat` binds from its left.
fn apply_pipe(
    operations: &[Term],
    ctx_of: &dyn Fn(usize) -> crate::rand_ctx::RandCtx,
    input: &mut NormalForm,
    defs: &mut Defs,
) -> Result<(), Error> {
    let mut pending: Vec<(crate::rand_ctx::RandCtx, &Term)> = Vec::new();
    for (i, op) in operations.iter().enumerate() {
        let ctx = ctx_of(i);
        if !pending.is_empty() {
            if let Term::Op(distributor) = op {
                defs.rand_ctx = ctx;
                let taken = match distributor {
                    Op::Sequence { operations, .. } => {
                        apply_sequence(operations, &pending, input, defs)?;
                        true
                    }
                    Op::Overlay { operations, .. } => {
                        apply_overlay(operations, &pending, input, defs)?;
                        true
                    }
                    Op::Accum { operations, count } => {
                        apply_accum(operations, *count, &pending, input, defs)?;
                        true
                    }
                    _ => false,
                };
                if taken {
                    pending.clear();
                    continue;
                }
            }
            pending.push((ctx, op));
            continue;
        }
        if crate::operations::steps_by_visit::steps_by_visit(op, defs) {
            pending.push((ctx, op));
            continue;
        }
        defs.rand_ctx = ctx;
        op.apply_to_normal_form(input, defs)?;
    }
    for (ctx, op) in pending {
        defs.rand_ctx = ctx;
        op.apply_to_normal_form(input, defs)?;
    }
    Ok(())
}

/// Ops a `Seq`, `Overlay` or `Accum` took from before it in the pipe, each
/// with the rand_ctx it had there. Applied to the input per child, at the
/// child's visit, before the child's own op. See `Op::Compose`.
type Prefix<'a> = [(crate::rand_ctx::RandCtx, &'a Term)];

fn apply_prefix(prefix: &Prefix, input: &mut NormalForm, defs: &mut Defs) -> Result<(), Error> {
    for (ctx, op) in prefix {
        defs.rand_ctx = *ctx;
        op.apply_to_normal_form(input, defs)?;
    }
    Ok(())
}

fn apply_sequence(operations: &[Term], prefix: &Prefix, input: &mut NormalForm, defs: &mut Defs) -> Result<(), Error> {
    let mut result = NormalForm::init_empty();
    result.operations.reserve(operations.len() * input.operations.len());
    let saved_rand_ctx = defs.rand_ctx;
    let saved_visit = defs.visit;
    let last_i = operations.len().saturating_sub(1);
    for (i, op) in operations.iter().enumerate() {
        defs.visit = i as u64;
        // For the final iteration, move `input` instead of cloning —
        // we overwrite it with `result` immediately after the loop.
        let mut working = if i == last_i {
            std::mem::replace(input, NormalForm::init_empty())
        } else {
            input.clone()
        };
        apply_prefix(prefix, &mut working, defs)?;
        // Each sequence item gets a unique rand_ctx based on its index
        defs.rand_ctx = saved_rand_ctx.child_ord(i as u64);
        op.apply_to_normal_form(&mut working, defs)?;

        // Propagate `Start` markers up through Sequence:
        // when one of the operands carried a positional
        // `| Start`, its inner `start_at` is the beat-time
        // of the marker WITHIN that operand. Translate to
        // outer time by adding `result.length_ratio` —
        // i.e. the cumulative offset of everything Seq has
        // already concatenated. Last-wins, so a marker
        // later in the list overwrites earlier ones.
        //
        // Without this, dropping `| Start` inside a Seq
        // would silently do nothing (`join_sequence` resets
        // `start_at` to None on the fresh result NF). With
        // it, the natural cull.socool pattern works:
        //   Seq [
        //       Fm 0 | Lm 3,
        //       Fm 3/2 | Lm 2 | Start,    -- play from here
        //       Fm 4/3 | Lm 2,
        //   ]
        let working_start_at = working.start_at;
        let offset_before_working = result.length_ratio;
        result = join_sequence(result, working);
        if let Some(inner) = working_start_at {
            result.start_at = Some(offset_before_working + inner);
        }
    }
    defs.rand_ctx = saved_rand_ctx;
    defs.visit = saved_visit;

    *input = result;
    Ok(())
}

fn apply_overlay(operations: &[Term], prefix: &Prefix, input: &mut NormalForm, defs: &mut Defs) -> Result<(), Error> {
    if operations.is_empty() {
        return Err(Error::with_msg("Empty Overlay!"));
    }

    let saved_rand_ctx = defs.rand_ctx;
    let saved_visit = defs.visit;
    let last_i = operations.len() - 1;
    let mut normal_forms: Vec<NormalForm> = Vec::with_capacity(operations.len());
    for (i, op) in operations.iter().enumerate() {
        defs.visit = i as u64;
        // For the final iteration, move `input` instead of cloning —
        // `*input` is unconditionally overwritten at the end.
        let mut working = if i == last_i {
            std::mem::replace(input, NormalForm::init_empty())
        } else {
            input.clone()
        };
        apply_prefix(prefix, &mut working, defs)?;
        // Each overlay item gets a unique rand_ctx based on its index
        defs.rand_ctx = saved_rand_ctx.child_ord(i as u64);
        op.apply_to_normal_form(&mut working, defs)?;
        normal_forms.push(working);
    }
    defs.rand_ctx = saved_rand_ctx;
    defs.visit = saved_visit;

    let max_lr = normal_forms
        .iter()
        .map(|nf: &NormalForm| nf.length_ratio)
        .max()
        .ok_or_else(|| Error::with_msg("Failed to compute max length ratio"))?;

    let total_ops: usize = normal_forms.iter().map(|nf| nf.operations.len()).sum();
    let mut result = Vec::with_capacity(total_ops);

    for mut nf in normal_forms {
        pad_length(&mut nf, max_lr, defs)?;
        result.append(&mut nf.operations);
    }

    *input = NormalForm {
        operations: result,
        length_ratio: max_lr,
        // This is the Overlay branch — overlay doesn't
        // emit a Start of its own; inherit nothing here.
        // The caller's Start (if any) survives because it
        // applies AFTER overlay returns.
        start_at: None,
    };
    Ok(())
}

fn apply_accum(operations: &[Term], count: Option<usize>, prefix: &Prefix, input: &mut NormalForm, defs: &mut Defs) -> Result<(), Error> {
    let steps = accum_steps(operations, count)?;
    let saved_rand_ctx = defs.rand_ctx;
    let saved_visit = defs.visit;
    let mut result = NormalForm::init_empty();
    for k in 0..steps.len() {
        let mut working = input.clone();
        // The ops taken from before `Accum` read the step as their visit.
        defs.visit = k as u64;
        apply_prefix(prefix, &mut working, defs)?;
        // Step j reads visit j whichever step it is compounded
        // into, so a cell or a draw inside is one value per step.
        for (j, step) in steps.iter().take(k + 1).enumerate() {
            defs.rand_ctx = saved_rand_ctx.child_ord(j as u64);
            defs.visit = j as u64;
            step.apply_to_normal_form(&mut working, defs)?;
        }
        result = join_sequence(result, working);
    }
    defs.rand_ctx = saved_rand_ctx;
    defs.visit = saved_visit;
    *input = result;
    Ok(())
}

/// The steps `Accum` compounds: its list, cycled to `count` steps when a
/// count is written.
pub fn accum_steps(operations: &[Term], count: Option<usize>) -> Result<Vec<Term>, Error> {
    if operations.is_empty() {
        return Err(Error::with_msg("Accum needs at least one step: `Accum [Fm 9/8, Fm 10/9]` or `Accum 8 [Fm Rc(9/8, 8/9)]`"));
    }
    let n = count.unwrap_or(operations.len());
    Ok((0..n).map(|j| operations[j % operations.len()].clone()).collect())
}

/// A constant position's number at this visit. A knob folded on the way
/// (a named value's knob used as a length) is structural: it cannot reach
/// the sound from the table, so the surface is told.
/// What is written on a grain's note that a grain cannot carry, if anything.
fn more_than_a_grain_carries(point: &crate::PointOp) -> Option<&'static str> {
    use crate::effects::ModTarget;
    let not_read = point.modulations.iter().any(|term| !matches!(term.target, ModTarget::Fm | ModTarget::Gm | ModTarget::Pa));
    if not_read {
        Some("A knob or an `Lfo` on anything but its pitch, level and side")
    } else if !point.filters.is_empty() {
        Some("A filter")
    } else if !point.bodies.is_empty() {
        Some("A `Body`")
    } else if !point.distortions.is_empty() {
        Some("A distortion")
    } else if !matches!(point.effects.as_slice(), [] | [EffectDef::Sample(_)]) {
        Some("A bus stage")
    } else {
        None
    }
}

/// One end of a slice: the number, what of it a knob or a wave still
/// moves, and the knobs in it.
/// Where a slice starts, when that is one knob and what is cut is a whole
/// recording with a second to each length: the knob is then a time in the
/// recording, from its start to its end unless a range was written, and a
/// host draws it on the recording's outline. `long` is how far on the end
/// is, when the slice has one.
fn place_in_a_recording(input: &NormalForm, defs: &mut Defs, from: Rational64, moves: &[crate::effects::KnobTerm], long: Option<Rational64>) {
    let seconds = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
    let [knob] = moves else { return };
    let [(slot, written)] = knob.slots.as_slice() else { return };
    if !knob.waves.is_empty() || knob.coef != Rational64::from_integer(1) || *written != from || defs.basis_l != Rational64::from_integer(1) {
        return;
    }
    let mut recording: Option<(String, f64)> = None;
    for voice in &input.operations {
        let [point] = voice.as_slice() else { return };
        let Some(EffectDef::Sample(sample)) = point.effects.last() else { return };
        let Some(whole) = crate::effects::recording_seconds(&sample.file) else { return };
        let cut = sample.from.is_some() || sample.to.is_some() || sample.part.is_some();
        if cut || (seconds(point.l) - whole).abs() > 0.002 || recording.as_ref().is_some_and(|(file, _)| *file != sample.file) {
            return;
        }
        recording = Some((sample.file.clone(), whole));
    }
    let (Some((file, whole)), Some(control)) = (recording, defs.surface.controls.get_mut(*slot as usize)) else { return };
    if control.recording.is_none() {
        let (lowest, highest, _) = crate::control::default_range(&control.path, control.init);
        if control.min == lowest {
            control.min = 0.0;
        }
        if control.max == highest {
            control.max = whole;
        }
        control.scale = Some(crate::control::CtlScale::Linear);
        control.unit = "s".to_string();
        control.recording = Some(file);
    }
    control.lasts = long.map(seconds);
}

fn slice_end(m: &crate::effects::Const, defs: &mut Defs) -> Result<(Rational64, Vec<crate::effects::KnobTerm>, Vec<u32>), Error> {
    match m {
        crate::effects::Const::Fixed(r) => Ok((*r, Vec::new(), Vec::new())),
        crate::effects::Const::Later(v) => {
            let r = v.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
            let slots = r.knob_slots();
            Ok((r.constant, r.knobs, slots))
        }
    }
}

pub fn resolve_const(m: &crate::effects::Const, op: &str, defs: &mut Defs) -> Result<Rational64, Error> {
    let (r, slots) = m.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
    if !slots.is_empty() {
        defs.surface.mark_structural(&slots, op, None, None);
    }
    Ok(r)
}

/// A drum's written arguments at this visit. Each name, cell, draw or wave
/// resolves to its number for this note and sets the argument; what is
/// left moving on a macro — a wave, a knob inside one — comes back as terms
/// for the voice to read at the hit (`ModTarget::Macro`).
fn drum_visit<P: crate::ast::DrumArgs + Clone>(
    params: &Option<P>,
    defs: &Defs,
) -> Result<(Option<P>, Vec<(u8, crate::effects::ModParam)>), Error> {
    let Some(p) = params else { return Ok((None, Vec::new())) };
    if p.waves().0.is_empty() {
        return Ok((Some(p.clone()), Vec::new()));
    }
    let mut out = p.clone();
    let mut moves = Vec::new();
    for arg in &p.waves().0 {
        let key = &arg.key;
        let r = arg.value.resolve(&defs.value_env(), &defs.rand_ctx, defs.visit).map_err(Error::with_msg)?;
        out.set_arg(key, r.constant);
        if !r.knobs.is_empty() {
            let Some(k) = crate::drum_presets::macro_index(key) else {
                return Err(Error::with_msg(format!(
                    "`{key}` is read once when the piece is built and cannot move; a drum's macros can"
                )));
            };
            moves.push((k, crate::effects::ModParam { base: Rational64::new(0, 1), lfo: None, knobs: r.knobs, later: Vec::new() }));
        }
    }
    Ok((Some(out), moves))
}

/// Put a drum's moving macros on the point, replacing any it carried.
fn drum_moves(op: &mut crate::PointOp, moves: &[(u8, crate::effects::ModParam)]) {
    op.modulations.retain(|t| !matches!(t.target, crate::effects::ModTarget::Macro(_)));
    for (k, m) in moves {
        op.add_slot(crate::effects::ModTarget::Macro(*k), m);
    }
}

