use crate::{GetLengthRatio, NormalForm, PointOp, Term, Defs};
use colored::*;
use num_rational::{Ratio, Rational64};
use std::{
    cmp::Ordering::{Equal, Greater, Less},
    collections::VecDeque,
    fmt::Display,
};
use weresocool_error::{Error, IdError};

pub fn handle_id_error<S: Into<String> + Clone + Display + std::fmt::Debug>(
    id: S,
    defs: &Defs,
) -> Result<Term, Error> {
    match defs.ops.get(&id.clone().into()) {
        Some(result) => Ok(result.to_owned()),
        None => {
            let name: String = id.into();
            let known = defs.ops.visible_names();
            let did_you_mean = weresocool_error::nearest_names(&name, known.iter());
            println!("Not able to find {} in let defs", name.red().bold());
            Err(IdError { id: name, did_you_mean }.into_error())
        }
    }
}

pub fn modulate(input: &[PointOp], modulator: &[PointOp]) -> Vec<PointOp> {
    // Use VecDeque for O(1) pop_front instead of O(n) Vec::remove(0)
    let mut m: VecDeque<PointOp> = modulator.iter().cloned().collect();
    let mut i: VecDeque<PointOp> = input.iter().cloned().collect();
    let mut result = Vec::with_capacity(input.len() + modulator.len());

    let mut cut = CutNote::default();
    while let (Some(i_front), Some(m_front)) = (i.front_mut(), m.front()) {
        let mut inpu = i_front.clone();
        let modu = m_front.clone();
        let modu_l = modu.l;
        let inpu_l = inpu.l;

        if modu_l < inpu_l {
            cut.keeps(&mut inpu, modu_l);
            inpu.mod_by(modu, modu_l);
            result.push(inpu);
            i_front.l -= modu_l;
            m.pop_front();
        } else if modu_l > inpu_l {
            cut.keeps(&mut inpu, inpu_l);
            cut = CutNote::default();
            inpu.mod_by(modu, inpu_l);
            result.push(inpu);
            // Need to re-borrow m mutably after the immutable borrow ends
            if let Some(m_front_mut) = m.front_mut() {
                m_front_mut.l -= inpu_l;
            }
            i.pop_front();
        } else {
            cut.keeps(&mut inpu, inpu_l);
            cut = CutNote::default();
            inpu.mod_by(modu, inpu_l);
            result.push(inpu);
            i.pop_front();
            m.pop_front();
        }
    }

    result
}

/// The part of a voice between two points in time, in lengths; with no
/// end, to the end of it. A note cut at either point keeps its share of a
/// recording on it.
pub fn between(voice: &[PointOp], from: Rational64, to: Option<Rational64>) -> Vec<PointOp> {
    let mut kept = Vec::new();
    let mut starts = Rational64::from_integer(0);
    for point in voice {
        let ends = starts + point.l;
        let (a, b) = (from.max(starts), to.map_or(ends, |to| to.min(ends)));
        if b > a {
            let mut piece = point.clone();
            let mut cut = CutNote { whole: Some(point.l), gone: a - starts, place: true };
            cut.keeps(&mut piece, b - a);
            piece.l = b - a;
            kept.push(piece);
        }
        starts = ends;
    }
    kept
}

/// One note being cut into pieces by a modulator: how long it was, and how
/// much of it has gone into pieces. A `Sample` on a piece plays that
/// piece's share of the recording, and a `Grain` of a recording goes on
/// from where the note had got to, so the pieces together are one pass.
#[derive(Default)]
struct CutNote {
    whole: Option<Rational64>,
    gone: Rational64,
    /// The cut is a `Slice`, which says where in a recording; a modulator
    /// cuts a note in time.
    place: bool,
}

impl CutNote {
    /// `piece`, the next `l` of the note, keeps its share of a recording.
    fn keeps(&mut self, piece: &mut PointOp, l: Rational64) {
        let whole = *self.whole.get_or_insert(piece.l);
        let from = self.gone;
        self.gone += l;
        if whole <= Rational64::from_integer(0) || (from == Rational64::from_integer(0) && l == whole) {
            return;
        }
        for effect in piece.effects.iter_mut() {
            match effect {
                // A piece of a tape note goes on from where the note had
                // got to, at the note's own speed.
                crate::effects::EffectDef::Sample(sample) if sample.tape() && !self.place => sample.gone += from,
                crate::effects::EffectDef::Sample(sample) => sample.keep(from / whole, self.gone / whole),
                crate::effects::EffectDef::Grain(grain) if grain.file.is_some() => {
                    let (a, b) = grain.part.unwrap_or((Rational64::from_integer(0), Rational64::from_integer(1)));
                    grain.part = Some((a + (b - a) * from / whole, a + (b - a) * self.gone / whole));
                }
                _ => {}
            }
        }
    }
}

/// Like modulate, but only keeps pieces that fall within "keeper" regions.
/// A kept piece of a recording plays its own share of it, as any cut piece does.
/// op_lengths: the length of each operation in the slice
/// keeper_indices: which operation indices should be kept (not spacers)
pub fn slice_modulate(
    input: &[PointOp],
    modulator: &[PointOp],
    op_lengths: &[Rational64],
    keeper_indices: &[usize],
) -> Vec<PointOp> {
    // Use VecDeque for O(1) pop_front instead of O(n) Vec::remove(0)
    let mut m: VecDeque<PointOp> = modulator.iter().cloned().collect();
    let mut i: VecDeque<PointOp> = input.iter().cloned().collect();
    let mut result = Vec::with_capacity(input.len() + modulator.len());

    // Track our position in the overall timeline to know which operation we're in
    let mut position = Ratio::new(0i64, 1i64);
    let mut cut = CutNote::default();

    while let (Some(i_front), Some(m_front)) = (i.front_mut(), m.front()) {
        let mut inpu = i_front.clone();
        let modu = m_front.clone();
        let modu_l = modu.l;
        let inpu_l = inpu.l;

        // Determine which operation index this piece belongs to
        let op_idx = get_operation_index(position, op_lengths);
        let is_keeper = keeper_indices.contains(&op_idx);

        if modu_l < inpu_l {
            cut.keeps(&mut inpu, modu_l);
            inpu.mod_by(modu, modu_l);
            if is_keeper {
                result.push(inpu);
            }
            i_front.l -= modu_l;
            position += modu_l;
            m.pop_front();
        } else if modu_l > inpu_l {
            cut.keeps(&mut inpu, inpu_l);
            cut = CutNote::default();
            inpu.mod_by(modu, inpu_l);
            if is_keeper {
                result.push(inpu);
            }
            // Need to re-borrow m mutably after the immutable borrow ends
            if let Some(m_front_mut) = m.front_mut() {
                m_front_mut.l -= inpu_l;
            }
            position += inpu_l;
            i.pop_front();
        } else {
            cut.keeps(&mut inpu, inpu_l);
            cut = CutNote::default();
            inpu.mod_by(modu, inpu_l);
            if is_keeper {
                result.push(inpu);
            }
            position += inpu_l;
            i.pop_front();
            m.pop_front();
        }
    }

    result
}

/// Given a position in the timeline and operation lengths, return which operation index we're in
fn get_operation_index(position: Rational64, op_lengths: &[Rational64]) -> usize {
    let mut cumulative = Ratio::new(0i64, 1i64);
    for (idx, &len) in op_lengths.iter().enumerate() {
        cumulative += len;
        if position < cumulative {
            return idx;
        }
    }
    // If we're at the very end, return the last index
    op_lengths.len().saturating_sub(1)
}

pub fn pad_length(
    input: &mut NormalForm,
    max_len: Rational64,
    defs: &mut Defs,
) -> Result<(), Error> {
    let input_lr = input.get_length_ratio(input, defs)?;
    if max_len > Rational64::new(0, 1) && input_lr < max_len {
        for voice in input.operations.iter_mut() {
            voice.push(PointOp {
                fm: Ratio::new(0, 1),
                fa: Ratio::new(0, 1),
                pm: Ratio::new(1, 1),
                pa: Ratio::new(0, 1),
                g: Ratio::new(0, 1),
                l: max_len - input_lr,
                ..Default::default()
            });
        }
    }
    input.length_ratio = max_len;
    Ok(())
}

pub fn join_sequence(mut l: NormalForm, mut r: NormalForm) -> NormalForm {
    if l.operations.is_empty() {
        return r;
    }

    let diff = l.operations.len() as isize - r.operations.len() as isize;
    match diff.partial_cmp(&0).unwrap() {
        Equal => {}
        Greater => {
            for _ in 0..diff {
                r.operations.push(vec![PointOp {
                    fm: Ratio::new(0, 1),
                    fa: Ratio::new(0, 1),
                    pm: Ratio::new(1, 1),
                    pa: Ratio::new(0, 1),
                    g: Ratio::new(0, 1),
                    l: r.length_ratio,
                    ..Default::default()
                }])
            }
        }
        Less => {
            for _ in 0..-diff {
                l.operations.push(vec![PointOp {
                    fm: Ratio::new(0, 1),
                    fa: Ratio::new(0, 1),
                    pm: Ratio::new(1, 1),
                    pa: Ratio::new(0, 1),
                    g: Ratio::new(0, 1),
                    l: l.length_ratio,
                    ..Default::default()
                }])
            }
        }
    }

    let mut result = NormalForm::init_empty();
    result.operations.reserve(l.operations.len());

    for (left, right) in l.operations.iter_mut().zip(r.operations.iter_mut()) {
        left.append(right);
        // Use std::mem::take to move the Vec instead of cloning
        result.operations.push(std::mem::take(left));
    }

    result.length_ratio += r.length_ratio;
    result.length_ratio += l.length_ratio;

    result
}
