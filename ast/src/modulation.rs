use crate::rand_ctx::RandCtx;
use crate::value::*;
use num_rational::Rational64;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    /// `Sh`: sample-and-hold — a new random level each cycle, held.
    SampleHold,
    /// `Walk`: the same random levels, glided between.
    Walk,
    /// `Env [a, b, c, …]`: ONE SHOT. The points sit equally spaced across one
    /// cycle, straight lines between them; before the cycle the first point
    /// holds, after it the last does. On the note clock this is an envelope
    /// — and a rest continues the note's clock, so it stays where it ended.
    Env(Vec<Rational64>),
    /// `Table [a, b, c, …]`: the same points, PERIODIC — the last glides back
    /// to the first and the cycle repeats. Any periodic shape, by samples.
    Table(Vec<Rational64>),
    /// `Steps [a, b, c, …]`: periodic and HELD — each value for its share of
    /// the cycle, no glide. A step sequencer, on a gain or a pitch.
    Steps(Vec<Rational64>),
    /// `Fn \`…\``: a function of the phase — see [`crate::fn_expr`].
    Fn(String),
    /// A knob: the value in the process's control table at `slot`, less
    /// `offset`. Never written in source — the promote pass and `Ctl { }`
    /// put it here (see [`crate::control`]). Rate, phase and clock are
    /// ignored. LAST, so the variants before it keep their hash: the
    /// snapshot suite hashes the AST.
    Ctl { slot: u32, offset: Rational64 },
}

impl LfoShape {
    /// Only the six built-in shapes may drive a bus stage's parameter; the
    /// data-carrying ones belong to the point's own slots.
    pub fn is_builtin(&self) -> bool {
        !matches!(
            self,
            LfoShape::Env(_) | LfoShape::Table(_) | LfoShape::Steps(_) | LfoShape::Fn(_) | LfoShape::Ctl { .. }
        )
    }
}

/// Knobs on an `Lfo { }` block's own keys. Empty for an ordinary Lfo — and
/// then not hashed, so a piece without knobs hashes as it always did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct LfoCtl {
    pub rate: Vec<KnobTerm>,
    pub depth: Vec<KnobTerm>,
    pub phase: Vec<KnobTerm>,
    #[serde(default)]
    pub rate_later: Vec<Later>,
    #[serde(default)]
    pub depth_later: Vec<Later>,
    #[serde(default)]
    pub phase_later: Vec<Later>,
}

impl LfoCtl {
    pub fn is_empty(&self) -> bool {
        self.rate.is_empty() && self.depth.is_empty() && self.phase.is_empty() && !self.has_later()
    }

    pub fn has_later(&self) -> bool {
        !(self.rate_later.is_empty() && self.depth_later.is_empty() && self.phase_later.is_empty())
    }

    /// Knob slots on one key, the ones inside a cell included.
    pub fn key_slots(knobs: &[KnobTerm], later: &[Later]) -> Vec<u32> {
        let v = Value { constant: Rational64::new(0, 1), knobs: knobs.to_vec(), later: later.to_vec() };
        v.knob_slots()
    }
}

/// Knobs on one wave's rate and phase.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct WaveCtl {
    pub rate: Vec<KnobTerm>,
    pub phase: Vec<KnobTerm>,
}

impl WaveCtl {
    pub fn is_empty(&self) -> bool {
        self.rate.is_empty() && self.phase.is_empty()
    }
}

/// Which clock a wave reads.
///
/// `Piece` is the absolute sample position: eight notes with eight start times
/// share one rotation, and a render is identical offline, live, at any block
/// size and across a seek. `Note` restarts at each note's first sample, for
/// envelopes and anything else that belongs to the note rather than the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum LfoClock {
    #[default]
    Piece,
    Note,
}

/// `Lfo { base: 3/4, rate: 1/4, depth: 1/16, shape: Tri, phase: 1/4 }`
///
/// `base` is the value being wobbled and belongs to the [`ModParam`], not
/// here — it is accepted as a key so that a modulated parameter looks like
/// every other block in the language rather than needing an operator of its
/// own.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Lfo {
    /// Cycles per `l` (the piece's base length), so a faster piece wobbles
    /// faster with it.
    pub rate: Rational64,
    /// Peak excursion, in the units of the parameter it rides.
    pub depth: Rational64,
    pub shape: LfoShape,
    /// Starting phase in cycles, 0..1.
    pub phase: Rational64,
    /// Piece clock or note clock. Bus effects have no note, so only a point's
    /// own parameters may read the note clock.
    pub clock: LfoClock,
    /// Knobs on `rate`, `depth`, `phase`. The numbers above are the
    /// constant parts.
    #[serde(default)]
    pub ctl: LfoCtl,
}

impl std::hash::Hash for Lfo {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.rate.hash(state);
        self.depth.hash(state);
        self.shape.hash(state);
        self.phase.hash(state);
        self.clock.hash(state);
        if !self.ctl.is_empty() {
            self.ctl.hash(state);
        }
    }
}

impl Lfo {
    /// See [`Value::steps_by_visit`]: a cell on `rate`, `depth` or `phase`.
    pub fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        laters_step_by_visit(&self.ctl.rate_later, env, 0)
            || laters_step_by_visit(&self.ctl.depth_later, env, 0)
            || laters_step_by_visit(&self.ctl.phase_later, env, 0)
    }

    /// The Lfo at this visit: a cell or draw on `rate`, `depth` or `phase`
    /// becomes its number (and its knobs).
    pub fn resolve(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Lfo, String> {
        let fn_shape = matches!(self.shape, LfoShape::Fn(_));
        if !self.ctl.has_later() && !fn_shape {
            return Ok(self.clone());
        }
        let key = |c: Rational64, k: &[KnobTerm], l: &[Later]| -> Result<(Rational64, Vec<KnobTerm>), String> {
            let v = Value { constant: c, knobs: k.to_vec(), later: l.to_vec() }.resolve(env, ctx, visit)?;
            Ok((v.constant, v.knobs))
        };
        let (rate, rate_k) = key(self.rate, &self.ctl.rate, &self.ctl.rate_later)?;
        let (depth, depth_k) = key(self.depth, &self.ctl.depth, &self.ctl.depth_later)?;
        let (phase, phase_k) = key(self.phase, &self.ctl.phase, &self.ctl.phase_later)?;
        // A `Fn` reads its values now: a cell's element at this visit, a
        // draw's roll, a knob as a live read.
        let shape = match &self.shape {
            LfoShape::Fn(src) => LfoShape::Fn(substitute_fn_names(src, env, ctx, visit)?),
            s => s.clone(),
        };
        Ok(Lfo {
            rate,
            depth,
            phase,
            shape,
            clock: self.clock,
            ctl: LfoCtl { rate: rate_k, depth: depth_k, phase: phase_k, ..Default::default() },
        })
    }
}

/// One factor of a modulation term: a wave, without a depth.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Wave {
    pub rate: Rational64,
    pub shape: LfoShape,
    pub phase: Rational64,
    pub clock: LfoClock,
    #[serde(default)]
    pub ctl: WaveCtl,
}

impl std::hash::Hash for Wave {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.rate.hash(state);
        self.shape.hash(state);
        self.phase.hash(state);
        self.clock.hash(state);
        if !self.ctl.is_empty() {
            self.ctl.hash(state);
        }
    }
}

impl Wave {
    /// A knob as a wave: `table[slot] − offset`. With `offset` the knob's
    /// init, the wave is zero until someone turns it.
    pub fn knob(slot: u32, offset: Rational64) -> Wave {
        Wave {
            rate: Rational64::new(0, 1),
            shape: LfoShape::Ctl { slot, offset },
            phase: Rational64::new(0, 1),
            clock: LfoClock::Piece,
            ctl: WaveCtl::default(),
        }
    }
}

/// One term of a modulated slot: a depth times a PRODUCT of waves.
///
/// A slot on the point is a constant plus a list of these, and that set is a
/// commutative ring. Adding two modulated values concatenates their terms;
/// multiplying by a constant scales the depths; multiplying two modulated values
/// distributes, and the cross term is a term whose wave list is the
/// concatenation of both. So `Fm Lfo{…} | Fm Lfo{…}` has an exact meaning, and
/// nothing is approximated or refused.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Term {
    pub target: ModTarget,
    pub depth: Rational64,
    pub waves: Vec<Wave>,
}

impl Term {
    /// The Lfo's own wave, with its rate and phase knobs on it.
    fn lfo_wave(lfo: &Lfo) -> Wave {
        Wave {
            rate: lfo.rate,
            shape: lfo.shape.clone(),
            phase: lfo.phase,
            clock: lfo.clock,
            ctl: WaveCtl { rate: lfo.ctl.rate.clone(), phase: lfo.ctl.phase.clone() },
        }
    }

    pub fn from_lfo(target: ModTarget, lfo: &Lfo) -> Self {
        Term { target, depth: lfo.depth, waves: vec![Term::lfo_wave(lfo)] }
    }

    /// Every term one written parameter contributes to its slot: the Lfo
    /// term, if any, and the knob terms.
    ///
    /// A knob is a wave. `Gm ^2` keeps the constant 2 and adds a term worth
    /// `table − 2`, so until the knob moves the term is zero and the sound
    /// is what it was, and `Gm ^2 | Gm 1/2` is `1 + (t − 2)/2 = t/2` by the
    /// ring's own laws. A value like `1 + 8 * speed` is the constant plus a
    /// term `8 × (table − 2)`. An Lfo's depth knobs multiply the Lfo's wave.
    pub fn terms_of(target: ModTarget, p: &ModParam) -> Vec<Term> {
        let mut out = Vec::new();
        if let Some(l) = &p.lfo {
            if *l.depth.numer() != 0 {
                out.push(Term::from_lfo(target, l));
            }
            for k in &l.ctl.depth {
                let mut waves = vec![Term::lfo_wave(l)];
                waves.extend(k.waves());
                out.push(Term { target, depth: k.coef, waves });
            }
        }
        for k in &p.knobs {
            out.push(Term { target, depth: k.coef, waves: k.waves() });
        }
        out
    }

    pub fn scaled(&self, k: Rational64) -> Self {
        Term { target: self.target, depth: rmul(self.depth, k), waves: self.waves.clone() }
    }

    /// The cross term of two terms on the same slot.
    pub fn times(&self, other: &Term) -> Self {
        let mut waves = self.waves.clone();
        waves.extend(other.waves.iter().cloned());
        Term { target: self.target, depth: rmul(self.depth, other.depth), waves }
    }
}

/// `(c_a + A) × (c_b + B)` for the terms of ONE multiplicative slot: returns
/// the term list of the product. The constant part, `c_a × c_b`, is the
/// caller's, because it lives in the rational slot and not here.
pub fn mul_terms(a: &[Term], c_a: Rational64, b: &[Term], c_b: Rational64) -> Vec<Term> {
    let mut out = Vec::with_capacity(a.len() + b.len() + a.len() * b.len());
    out.extend(a.iter().map(|t| t.scaled(c_b)));
    out.extend(b.iter().map(|t| t.scaled(c_a)));
    for x in a {
        for y in b {
            out.push(x.times(y));
        }
    }
    combine_like(&mut out);
    out.retain(|t| *t.depth.numer() != 0);
    out
}

/// Add up terms on the same slot with the same waves (in any order), so a
/// polynomial stays a polynomial: `(c + k)` compounded sixteen times by an
/// `Accum` is seventeen terms, not two to the sixteenth. A term with no
/// twin keeps its place and the order of its waves, so a piece that never
/// had like terms hashes as it did.
fn combine_like(terms: &mut Vec<Term>) {
    if terms.len() < 2 {
        return;
    }
    let key = |t: &Term| {
        let mut w = t.waves.clone();
        w.sort();
        (t.target, w)
    };
    let mut seen: std::collections::HashMap<(ModTarget, Vec<Wave>), usize> = std::collections::HashMap::new();
    let mut kept: Vec<Term> = Vec::with_capacity(terms.len());
    for t in terms.drain(..) {
        match seen.get(&key(&t)) {
            Some(&i) => kept[i].depth += t.depth,
            None => {
                seen.insert(key(&t), kept.len());
                kept.push(t);
            }
        }
    }
    *terms = kept;
}

/// A parameter as written: a value, optionally `~ Lfo { … }`.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ModParam {
    /// The constant part of the value (every knob at its written number).
    pub base: Rational64,
    pub lfo: Option<Lfo>,
    /// The knob part of the value: zero until a knob moves.
    #[serde(default)]
    pub knobs: Vec<KnobTerm>,
    /// A cell or a draw in the value: resolved when the piece is normalized.
    #[serde(default)]
    pub later: Vec<Later>,
}

impl std::hash::Hash for ModParam {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.base.hash(state);
        self.lfo.hash(state);
        if !self.knobs.is_empty() {
            self.knobs.hash(state);
        }
        if !self.later.is_empty() {
            self.later.hash(state);
        }
    }
}

impl ModParam {
    /// See [`Value::steps_by_visit`].
    pub fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        laters_step_by_visit(&self.later, env, 0) || self.lfo.as_ref().map_or(false, |l| l.steps_by_visit(env))
    }

    pub fn constant(base: Rational64) -> Self {
        Self { base, lfo: None, knobs: Vec::new(), later: Vec::new() }
    }

    pub fn from_value(v: &Value) -> Self {
        Self { base: v.constant, lfo: None, knobs: v.knobs.clone(), later: v.later.clone() }
    }

    /// The parameter at this visit: cells and draws become numbers (and
    /// knobs), on the value and on the Lfo's keys.
    pub fn resolve(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<ModParam, String> {
        let lfo_later = self.lfo.as_ref().is_some_and(|l| l.ctl.has_later() || matches!(l.shape, LfoShape::Fn(_)));
        if self.later.is_empty() && !lfo_later {
            return Ok(self.clone());
        }
        let v = Value { constant: self.base, knobs: self.knobs.clone(), later: self.later.clone() }.resolve(env, ctx, visit)?;
        let lfo = match &self.lfo {
            Some(l) => Some(l.resolve(env, ctx, visit)?),
            None => None,
        };
        Ok(ModParam { base: v.constant, knobs: v.knobs, later: Vec::new(), lfo })
    }

    pub fn rekey_draws(&mut self, next: &mut dyn FnMut() -> usize) {
        let mut v = Value { constant: self.base, knobs: Vec::new(), later: std::mem::take(&mut self.later) };
        v.rekey_draws(next);
        self.later = v.later;
        if let Some(l) = &mut self.lfo {
            for ls in [&mut l.ctl.rate_later, &mut l.ctl.depth_later, &mut l.ctl.phase_later] {
                let mut v = Value { constant: Rational64::new(0, 1), knobs: Vec::new(), later: std::mem::take(ls) };
                v.rekey_draws(next);
                *ls = v.later;
            }
        }
    }

    /// The names this parameter reads, with where each is written.
    pub fn names(&self) -> Vec<(String, usize)> {
        let mut out = Value { constant: self.base, knobs: Vec::new(), later: self.later.clone() }.names();
        if let Some(l) = &self.lfo {
            for ls in [&l.ctl.rate_later, &l.ctl.depth_later, &l.ctl.phase_later] {
                out.extend(Value { constant: Rational64::new(0, 1), knobs: Vec::new(), later: ls.clone() }.names());
            }
        }
        out
    }

    /// Every knob slot on the value, a cell's elements included.
    pub fn knob_slots(&self) -> Vec<u32> {
        Value { constant: self.base, knobs: self.knobs.clone(), later: self.later.clone() }.knob_slots()
    }

    /// Any knob on this parameter or its Lfo.
    pub fn has_ctl(&self) -> bool {
        !self.knobs.is_empty() || self.lfo.as_ref().is_some_and(|l| !l.ctl.is_empty())
    }
}

/// What a `Mod` moves. `Fm` and `Fa` both reach the note's frequency; the
/// difference is only whether depth was written as a ratio of `f` or in Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum ModTarget {
    #[default]
    Fm,
    Fa,
    Gm,
    Pa,
    /// Position offsets and the turn, all additive slots.
    Xa,
    Ya,
    Za,
    Ry,
    /// `FmOsc { index: … }`: the modulation index, additive, read by the
    /// oscillator per sample.
    Index,
    /// `Square <value>`: the pulse width, additive, read by the oscillator
    /// per sample — so a width can be a wave and a pulse can sweep.
    Width,
    /// A drum's macro (`drum_presets::MACROS[k]`), additive, read by the
    /// voice once at each hit's onset: `Snare pop { tone: wander }`.
    Macro(u8),
}

impl ModTarget {
    /// A position slot, rendered by the placement rather than the voice's
    /// frequency and gain path.
    pub fn is_position(self) -> bool {
        matches!(self, ModTarget::Xa | ModTarget::Ya | ModTarget::Za | ModTarget::Ry)
    }
}

pub const MOD_KEYS: &[&str] = &["on", "rate", "depth", "shape", "phase"];
pub const LFO_KEYS: &[&str] = &["base", "rate", "depth", "shape", "phase", "clock"];

#[cfg(test)]
mod control_tests {
    use super::*;
    use std::hash::{Hash, Hasher};

    fn r(n: i64, d: i64) -> Rational64 {
        Rational64::new(n, d)
    }

    fn h<T: Hash>(t: &T) -> u64 {
        let mut s = std::collections::hash_map::DefaultHasher::new();
        t.hash(&mut s);
        s.finish()
    }

    #[test]
    fn a_knobless_parameter_hashes_as_it_did_before_knobs_existed() {
        // The snapshot suite hashes the AST; a piece without knobs must hash
        // exactly as before the `ctl` fields were added — i.e. as the tuple
        // of its old fields, which is what `derive(Hash)` produced.
        let lfo = Lfo { rate: r(1, 4), depth: r(1, 8), shape: LfoShape::Triangle, phase: r(1, 4), clock: LfoClock::Note, ctl: LfoCtl::default() };
        assert_eq!(h(&lfo), h(&(lfo.rate, lfo.depth, lfo.shape.clone(), lfo.phase, lfo.clock)));
        let p = ModParam { base: r(3, 2), lfo: Some(lfo.clone()), knobs: vec![], later: vec![] };
        assert_eq!(h(&p), h(&(p.base, p.lfo.clone())));
        let w = Wave { rate: r(1, 1), shape: LfoShape::Saw, phase: r(0, 1), clock: LfoClock::Piece, ctl: WaveCtl::default() };
        assert_eq!(h(&w), h(&(w.rate, w.shape.clone(), w.phase, w.clock)));
        // And a knob does change the hash.
        assert_ne!(h(&p), h(&ModParam { knobs: vec![KnobTerm::one(0, r(3, 2))], ..p.clone() }));
    }

    #[test]
    fn a_knob_is_a_unit_term_worth_table_minus_its_number() {
        let p = ModParam::from_value(&Value::knob(7, r(2, 1)));
        assert_eq!(p.base, r(2, 1));
        let terms = Term::terms_of(ModTarget::Gm, &p);
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0].depth, r(1, 1));
        assert_eq!(terms[0].waves, vec![Wave::knob(7, r(2, 1))]);
        // A constant has no terms at all.
        assert!(Term::terms_of(ModTarget::Gm, &ModParam::constant(r(2, 1))).is_empty());
    }

    #[test]
    fn values_are_a_ring_over_knobs() {
        // 1 + 8 * speed, speed = ^2: constant 17, one term 8 × (table − 2).
        let speed = Value::knob(3, r(2, 1));
        let v = Value::constant(r(1, 1)).add(&Value::constant(r(8, 1)).mul(&speed));
        assert_eq!(v.constant, r(17, 1));
        assert_eq!(v.knobs, vec![KnobTerm { coef: r(8, 1), slots: vec![(3, r(2, 1))], waves: Vec::new() }]);
        // speed * speed: a product term of two knob waves.
        let sq = speed.mul(&speed);
        assert_eq!(sq.constant, r(4, 1));
        assert_eq!(sq.knobs.len(), 3, "2·(t−2) + 2·(t−2) + (t−2)²");
        assert_eq!(sq.knobs[2].slots.len(), 2);
        // speed / 4
        assert_eq!(speed.div(r(4, 1)).knobs[0].coef, r(1, 4));
        assert_eq!(speed.neg().knobs[0].coef, r(-1, 1));
    }

    #[test]
    fn lfo_knobs_ride_the_lfo_term() {
        let lfo = Lfo {
            rate: r(1, 4),
            depth: r(1, 8),
            shape: LfoShape::Sine,
            phase: r(0, 1),
            clock: LfoClock::Piece,
            ctl: LfoCtl { rate: vec![KnobTerm::one(1, r(1, 4))], depth: vec![KnobTerm::one(2, r(1, 8))], ..Default::default() },
        };
        let p = ModParam { base: r(3, 2), lfo: Some(lfo), knobs: vec![KnobTerm::one(0, r(3, 2))], later: vec![] };
        let terms = Term::terms_of(ModTarget::Fm, &p);
        assert_eq!(terms.len(), 3, "the lfo term, the depth knob's term, the base knob's term");
        assert_eq!(terms[0].depth, r(1, 8));
        assert_eq!(terms[0].waves[0].ctl.rate, vec![KnobTerm::one(1, r(1, 4))]);
        assert_eq!(terms[1].depth, r(1, 1), "a depth knob's coefficient");
        assert_eq!(terms[1].waves.len(), 2);
        assert_eq!(terms[1].waves[1], Wave::knob(2, r(1, 8)));
        assert_eq!(terms[2].waves, vec![Wave::knob(0, r(3, 2))]);
    }

    #[test]
    fn a_cell_and_a_draw_resolve_at_the_visit_and_keep_their_knobs() {
        use crate::rand_ctx::RandCtx;
        let ctx = RandCtx::from_u128(5);
        let globals = crate::operations::Values::new();
        let env = ValueEnv { globals: &globals, frames: &[] };
        let c = Value::later(10, LaterKind::Cycle(vec![Value::constant(r(1, 1)), Value::knob(0, r(3, 2)), Value::constant(r(2, 1))]));
        // 1 + 2 * c: constant 1, one cell scaled by 2.
        let v = Value::constant(r(1, 1)).add(&Value::constant(r(2, 1)).mul(&c));
        assert!(v.has_later() && !v.is_constant());
        assert_eq!(v.resolve(&env, &ctx, 0).unwrap(), Value::constant(r(3, 1)));
        let at1 = v.resolve(&env, &ctx, 1).unwrap();
        assert_eq!(at1.constant, r(4, 1), "1 + 2 * 3/2");
        assert_eq!(at1.knobs, vec![KnobTerm::one(0, r(3, 2)).scaled(r(2, 1))], "the element's knob, scaled");
        assert_eq!(v.resolve(&env, &ctx, 3).unwrap().constant, r(3, 1), "wraps");
        // A draw is fixed by (seed, position): the same twice, another position differs somewhere.
        let d = Value::later(20, LaterKind::Choice(vec![r(1, 1), r(2, 1), r(3, 1), r(4, 1)]));
        assert_eq!(d.resolve(&env, &ctx, 0).unwrap(), d.resolve(&env, &ctx, 0).unwrap());
        let picks: Vec<_> = (0..16u64).map(|k| d.resolve(&env, &ctx.child_ord(k), 0).unwrap().constant).collect();
        assert!(picks.iter().any(|p| *p != picks[0]), "{picks:?}");
        let rng = Value::later(30, LaterKind::Range(Value::constant(r(-1, 1)), Value::constant(r(1, 1)))).resolve(&env, &ctx, 0).unwrap().constant;
        assert!(rng >= r(-1, 1) && rng <= r(1, 1));
        // Knobs fold out of a cell's elements; the constant is what was written.
        let mut folded = v.clone();
        assert_eq!(folded.fold_knobs(), vec![0]);
        assert!(folded.knob_slots().is_empty());
        assert_eq!(folded.resolve(&env, &ctx, 1).unwrap(), Value::constant(r(4, 1)));
        // Const hashes a fixed number as the bare number.
        use std::hash::{Hash, Hasher};
        let h = |x: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| { let mut s = std::collections::hash_map::DefaultHasher::new(); x(&mut s); s.finish() };
        assert_eq!(h(&|s| Const::Fixed(r(3, 2)).hash(s)), h(&|s| r(3, 2).hash(s)));
    }

    /// A knob compounded by an `Accum` is `(c + k)^n`: n + 1 terms, one per
    /// power of the knob, not 2^n copies of the same products. (Drill's
    /// machine-gun snare, `Accum 16 [Fm ^33/32]`, went from a quarter of a
    /// second to render to eighty before like terms were added up.)
    #[test]
    fn like_terms_add_up_when_polynomials_multiply() {
        let k = Term { target: ModTarget::Fm, depth: r(1, 2), waves: vec![Wave::knob(0, r(3, 2))] };
        let mut acc: Vec<Term> = vec![k.clone()];
        let mut c = r(3, 2);
        for n in 2..=16 {
            acc = mul_terms(&acc, c, &[k.clone()], r(3, 2));
            c *= r(3, 2);
            assert_eq!(acc.len(), n, "{n} powers of the knob after {n} steps");
            let top = acc.iter().find(|t| t.waves.len() == n).expect("the highest power");
            assert_eq!(top.depth, r(1, 2).pow(n as i32), "its depth is the knob's depth to the {n}");
        }
        // Different waves stay apart, in the order they came.
        let w = Term { target: ModTarget::Fm, depth: r(1, 8), waves: vec![Wave { rate: r(1, 4), shape: LfoShape::Sine, phase: r(0, 1), clock: LfoClock::Piece, ctl: WaveCtl::default() }] };
        let both = mul_terms(&[k.clone()], r(1, 1), &[w.clone()], r(1, 1));
        assert_eq!(both.len(), 3, "k, w, k×w");
        assert_eq!(both[2].waves, vec![k.waves[0].clone(), w.waves[0].clone()]);
    }

    #[test]
    fn a_zero_depth_lfo_with_a_depth_knob_still_has_its_term() {
        let lfo = Lfo { rate: r(1, 1), depth: r(0, 1), shape: LfoShape::Sine, phase: r(0, 1), clock: LfoClock::Piece, ctl: LfoCtl { depth: vec![KnobTerm::one(3, r(0, 1))], ..Default::default() } };
        let p = ModParam { base: r(1, 1), lfo: Some(lfo), knobs: vec![], later: vec![] };
        assert_eq!(Term::terms_of(ModTarget::Gm, &p).len(), 1);
    }
}
