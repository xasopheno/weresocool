//! Bus effects as the language sees them: rational parameters, times in
//! `l` units, an LFO clocked in cycles per `l`.
//!
//! `| Delay { time: 3/8, feedback: 1/2 } | Reverb { size: 3/4 }` pushes one
//! [`EffectDef`] per op onto every point it touches, in signal order. Points
//! that end up with the same chain suffix share one running instance of
//! each effect on it (see `weresocool_synth::effects`), so a named patch
//! applied to two lines is one delay fed by both — the modular-synth reading
//! of "one module, two cables in".
//!
//! Every parameter is optional in source; the defaults live in
//! [`DelayParams::resolved`] / [`ReverbParams::resolved`] so the formatter
//! can print exactly what was written.

use crate::rand_ctx::RandCtx;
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

/// One term of a value's knob part: `coef × Π (table[slot] − offset)`,
/// where each offset is that knob's written number. So `1 + 8 * speed`
/// with `speed = ^2` is the constant 17 and one term `8 × (table − 2)`:
/// zero until the knob moves.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct KnobTerm {
    pub coef: Rational64,
    pub slots: Vec<(u32, Rational64)>,
    /// Waves in the product too: a value may carry an `Lfo`, and then a
    /// term is `coef × Π (table − offset) × Π wave(t)`.
    #[serde(default)]
    pub waves: Vec<Wave>,
}

// A term without waves hashes as it did before waves existed.
impl std::hash::Hash for KnobTerm {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.coef.hash(state);
        self.slots.hash(state);
        if !self.waves.is_empty() {
            self.waves.hash(state);
        }
    }
}

impl KnobTerm {
    pub fn one(slot: u32, offset: Rational64) -> Self {
        KnobTerm { coef: Rational64::new(1, 1), slots: vec![(slot, offset)], waves: Vec::new() }
    }

    pub fn scaled(&self, k: Rational64) -> Self {
        KnobTerm { coef: rmul(self.coef, k), slots: self.slots.clone(), waves: self.waves.clone() }
    }

    pub fn times(&self, other: &KnobTerm) -> Self {
        let mut slots = self.slots.clone();
        slots.extend(other.slots.iter().cloned());
        let mut waves = self.waves.clone();
        waves.extend(other.waves.iter().cloned());
        KnobTerm { coef: rmul(self.coef, other.coef), slots, waves }
    }

    /// The knob waves of this term and the waves it carries, for a
    /// modulation term.
    pub fn waves(&self) -> Vec<Wave> {
        let mut out: Vec<Wave> = self.slots.iter().map(|(s, o)| Wave::knob(*s, *o)).collect();
        out.extend(self.waves.iter().cloned());
        out
    }

}

/// What a value cannot know until the piece is normalized: a cell steps
/// through its list by the visit (the `Repeat` iteration, the `Seq` child,
/// the `Accum` step), a draw rolls under the piece's seed, fresh per visit.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum LaterKind {
    /// `speed`: a named value, looked up when the piece is normalized, so
    /// a value may be defined below its use and a function may take one.
    Name(String),
    /// `[a, b, c]`: element `visit mod 3`.
    Cycle(Vec<Value>),
    /// `Rr(lo..hi)`: uniform in the range, to a millionth. The ends are
    /// values — `Rr(^-1..^1)` puts a knob on each, so the spread and the
    /// lean of the draw are turned live: the roll is where between them,
    /// and `lo + (hi − lo) × roll` rides the ring like any value.
    Range(Value, Value),
    /// `Rc(a, b, c)`: one of them.
    Choice(Vec<Rational64>),
}

/// As the derive would hash it, except that a range between two plain
/// numbers hashes as the two numbers, as it did before the ends were
/// values: the snapshot suite hashes the AST.
impl std::hash::Hash for LaterKind {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            LaterKind::Name(n) => n.hash(state),
            LaterKind::Cycle(v) => v.hash(state),
            LaterKind::Range(lo, hi) if lo.is_constant() && hi.is_constant() => {
                lo.constant.hash(state);
                hi.constant.hash(state);
            }
            LaterKind::Range(lo, hi) => {
                lo.hash(state);
                hi.hash(state);
            }
            LaterKind::Choice(c) => c.hash(state),
        }
    }
}

/// One unknown times a coefficient. `at` keys a draw: the grammar writes
/// the byte offset, and the labeling pass replaces it with the def's name
/// and the draw's place in the def, so a reformat or an edit elsewhere
/// does not re-roll it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Later {
    pub at: usize,
    pub kind: LaterKind,
    pub coef: Value,
}

/// Where names resolve: a function's value arguments, innermost first,
/// then the piece's value defs.
#[derive(Clone, Copy)]
pub struct ValueEnv<'a> {
    pub globals: &'a crate::operations::Values,
    pub frames: &'a [std::collections::HashMap<String, Value>],
}

impl<'a> ValueEnv<'a> {
    pub fn lookup(&self, name: &str) -> Option<&'a Value> {
        self.frames.iter().rev().find_map(|f| f.get(name)).or_else(|| self.globals.get(name))
    }

    /// Every name a lookup could find, for a did-you-mean.
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = self.frames.iter().flat_map(|f| f.keys().cloned()).collect();
        out.extend(self.globals.keys().cloned());
        out
    }
}

/// A float as a ratio to a millionth: what a random draw becomes.
pub fn approx_rational(x: f64) -> Rational64 {
    let d = 1_000_000i64;
    Rational64::new((x * d as f64).round() as i64, d)
}

/// A value as written: a constant, a polynomial in knobs, and what is not
/// known until the visit (`later`). Every number position in the language
/// is one of these; `2` is just a constant.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Value {
    pub constant: Rational64,
    pub knobs: Vec<KnobTerm>,
    #[serde(default)]
    pub later: Vec<Later>,
}

impl Value {
    pub fn constant(c: Rational64) -> Self {
        Value { constant: c, knobs: Vec::new(), later: Vec::new() }
    }

    pub fn knob(slot: u32, value: Rational64) -> Self {
        Value { constant: value, knobs: vec![KnobTerm::one(slot, value)], later: Vec::new() }
    }

    pub fn later(at: usize, kind: LaterKind) -> Self {
        Value { constant: Rational64::new(0, 1), knobs: Vec::new(), later: vec![Later { at, kind, coef: Value::constant(Rational64::new(1, 1)) }] }
    }

    /// `Lfo { base: 0, rate: 1/32, depth: 1 }` as a value: the base, its
    /// knobs, and the wave as a term — `depth × wave(t)`, with a knob on
    /// `depth` as a term of its own. Usable wherever a value is.
    pub fn lfo(base: Rational64, lfo: &Lfo, knobs: Vec<KnobTerm>, later: Vec<Later>) -> Self {
        let p = ModParam { base, lfo: Some(lfo.clone()), knobs: Vec::new(), later: Vec::new() };
        let mut all = knobs;
        for t in Term::terms_of(ModTarget::Fm, &p) {
            all.push(KnobTerm { coef: t.depth, slots: Vec::new(), waves: t.waves });
        }
        Value { constant: base, knobs: all, later }
    }

    pub fn has_waves(&self) -> bool {
        self.knobs.iter().any(|k| !k.waves.is_empty())
    }

    /// The part that is known now.
    fn plain(&self) -> Value {
        Value { constant: self.constant, knobs: self.knobs.clone(), later: Vec::new() }
    }

    pub fn add(&self, o: &Value) -> Value {
        let mut knobs = self.knobs.clone();
        knobs.extend(o.knobs.iter().cloned());
        let mut later = self.later.clone();
        later.extend(o.later.iter().cloned());
        Value { constant: self.constant + o.constant, knobs, later }
    }

    pub fn neg(&self) -> Value {
        let m1 = Rational64::new(-1, 1);
        Value {
            constant: -self.constant,
            knobs: self.knobs.iter().map(|k| k.scaled(m1)).collect(),
            later: self.later.iter().map(|l| Later { at: l.at, kind: l.kind.clone(), coef: l.coef.neg() }).collect(),
        }
    }

    fn mul_plain(&self, o: &Value) -> Value {
        let mut knobs: Vec<KnobTerm> = self.knobs.iter().map(|k| k.scaled(o.constant)).collect();
        knobs.extend(o.knobs.iter().map(|k| k.scaled(self.constant)));
        for a in &self.knobs {
            for b in &o.knobs {
                knobs.push(a.times(b));
            }
        }
        knobs.retain(|k| *k.coef.numer() != 0);
        Value { constant: rmul(self.constant, o.constant), knobs, later: Vec::new() }
    }

    pub fn mul(&self, o: &Value) -> Value {
        let (a, b) = (self.plain(), o.plain());
        let mut out = a.mul_plain(&b);
        for la in &self.later {
            out.later.push(Later { at: la.at, kind: la.kind.clone(), coef: la.coef.mul(&b) });
        }
        for lb in &o.later {
            out.later.push(Later { at: lb.at, kind: lb.kind.clone(), coef: lb.coef.mul(&a) });
        }
        for la in &self.later {
            for lb in &o.later {
                let rhs = Value { constant: Rational64::new(0, 1), knobs: Vec::new(), later: vec![lb.clone()] };
                out.later.push(Later { at: la.at, kind: la.kind.clone(), coef: la.coef.mul(&rhs) });
            }
        }
        out
    }

    /// Division by a plain number only.
    pub fn div(&self, d: Rational64) -> Value {
        let inv = Rational64::new(*d.denom(), *d.numer());
        self.mul(&Value::constant(inv))
    }

    pub fn is_constant(&self) -> bool {
        self.knobs.is_empty() && self.later.is_empty()
    }

    pub fn has_later(&self) -> bool {
        !self.later.is_empty()
    }

    /// Does the value change with the visit: a cell, written here or
    /// behind a name, however deep? A draw does not — it rolls under the
    /// seed, not the visit. What `Seq` and `Overlay` ask of the ops before
    /// them in a pipe, to know which to take inside and apply per child.
    pub fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        laters_step_by_visit(&self.later, env, 0)
    }

    /// The value at this visit under this seed: names are looked up, cells
    /// pick their element, draws roll, knobs stay knobs.
    pub fn resolve(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Value, String> {
        self.resolve_depth(env, ctx, visit, 0)
    }

    fn resolve_depth(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64, depth: u32) -> Result<Value, String> {
        if self.later.is_empty() {
            return Ok(self.clone());
        }
        if depth > 64 {
            return Err("a value refers to itself".to_string());
        }
        let mut out = self.plain();
        for l in &self.later {
            let k = match &l.kind {
                LaterKind::Name(name) => match env.lookup(name) {
                    Some(v) => v.resolve_depth(env, ctx, visit, depth + 1)?,
                    None => {
                        let near = weresocool_error::nearest_names(name, env.names().iter());
                        let hint = if near.is_empty() { String::new() } else { format!(" — did you mean {}?", near.join(", ")) };
                        return Err(format!("`{name}` is not a value{hint}"));
                    }
                },
                LaterKind::Cycle(elems) => elems[visit as usize % elems.len()].resolve_depth(env, ctx, visit, depth + 1)?,
                LaterKind::Range(lo, hi) => {
                    // The roll is where between the ends, so knobs on the
                    // ends stay knobs: `lo + (hi − lo) × roll`.
                    let (lo, hi) = (lo.resolve_depth(env, ctx, visit, depth + 1)?, hi.resolve_depth(env, ctx, visit, depth + 1)?);
                    let (lo, hi) = if lo.is_constant() && hi.is_constant() && lo.constant > hi.constant { (hi, lo) } else { (lo, hi) };
                    let roll = approx_rational(ctx.with_key("value").uniform_f64(0.0, 1.0, l.at as u64));
                    lo.add(&hi.add(&lo.neg()).mul(&Value::constant(roll)))
                }
                LaterKind::Choice(cs) => {
                    let n = std::num::NonZeroUsize::new(cs.len()).expect("a choice has choices");
                    Value::constant(cs[ctx.with_key("value").index(n, l.at as u64)])
                }
            };
            out = out.add(&l.coef.resolve_depth(env, ctx, visit, depth + 1)?.mul(&k));
        }
        Ok(out)
    }

    /// Rename every name this value reads, however deep, where `f` says:
    /// how an imported file's values keep reading each other once they
    /// are `kit.swing` rather than `swing`.
    pub fn rename(&mut self, f: &dyn Fn(&str) -> Option<String>) {
        for l in &mut self.later {
            match &mut l.kind {
                LaterKind::Name(n) => {
                    if let Some(r) = f(n) {
                        *n = r;
                    }
                }
                LaterKind::Cycle(elems) => {
                    for e in elems {
                        e.rename(f);
                    }
                }
                LaterKind::Range(lo, hi) => {
                    lo.rename(f);
                    hi.rename(f);
                }
                _ => {}
            }
            l.coef.rename(f);
        }
    }

    /// The names this value refers to, however deep, with where each is written.
    pub fn names(&self) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        for l in &self.later {
            match &l.kind {
                LaterKind::Name(n) => out.push((n.clone(), l.at)),
                LaterKind::Cycle(elems) => {
                    for e in elems {
                        out.extend(e.names());
                    }
                }
                LaterKind::Range(lo, hi) => {
                    out.extend(lo.names());
                    out.extend(hi.names());
                }
                _ => {}
            }
            out.extend(l.coef.names());
        }
        out
    }

    /// Every knob slot in the value, however deep.
    pub fn knob_slots(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self.knobs.iter().flat_map(|k| k.slots.iter().map(|(s, _)| *s)).collect();
        for l in &self.later {
            out.extend(l.coef.knob_slots());
            match &l.kind {
                LaterKind::Cycle(elems) => {
                    for e in elems {
                        out.extend(e.knob_slots());
                    }
                }
                LaterKind::Range(lo, hi) => {
                    out.extend(lo.knob_slots());
                    out.extend(hi.knob_slots());
                }
                _ => {}
            }
        }
        out
    }

    /// Give every draw in the value its key, in source order.
    pub fn rekey_draws(&mut self, next: &mut dyn FnMut() -> usize) {
        for l in &mut self.later {
            match &mut l.kind {
                LaterKind::Range(lo, hi) => {
                    l.at = next();
                    lo.rekey_draws(next);
                    hi.rekey_draws(next);
                }
                LaterKind::Choice(_) => l.at = next(),
                LaterKind::Cycle(elems) => {
                    for e in elems {
                        e.rekey_draws(next);
                    }
                }
                LaterKind::Name(_) => {}
            }
            l.coef.rekey_draws(next);
        }
    }

    /// Drop every knob term, however deep, returning their slots. A knob
    /// term is zero at its written number, so the value is unchanged.
    pub fn fold_knobs(&mut self) -> Vec<u32> {
        let slots = self.knob_slots();
        self.knobs.clear();
        for l in &mut self.later {
            l.coef.fold_knobs();
            match &mut l.kind {
                LaterKind::Cycle(elems) => {
                    for e in elems {
                        e.fold_knobs();
                    }
                }
                LaterKind::Range(lo, hi) => {
                    lo.fold_knobs();
                    hi.fold_knobs();
                }
                _ => {}
            }
        }
        slots
    }
}

/// A number that cannot vary in time — a length, a scale — but may not be
/// known until the visit: `Lm [1, 1/2]`, `Silence Rc(1, 2)`.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Const {
    Fixed(Rational64),
    Later(Value),
}

// A fixed number hashes as the bare number did, so the snapshot corpus
// keeps its hashes.
impl std::hash::Hash for Const {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Const::Fixed(r) => r.hash(state),
            Const::Later(v) => v.hash(state),
        }
    }
}

impl From<Rational64> for Const {
    fn from(r: Rational64) -> Self {
        Const::Fixed(r)
    }
}

impl Const {
    /// See [`Value::steps_by_visit`].
    pub fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        match self {
            Const::Fixed(_) => false,
            Const::Later(v) => v.steps_by_visit(env),
        }
    }

    pub fn from_value(v: Value) -> Self {
        if v.later.is_empty() { Const::Fixed(v.constant) } else { Const::Later(v) }
    }

    /// The number, and the slots of any knobs that were folded to reach it
    /// (a named value's knob used as a constant: structural).
    pub fn resolve(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<(Rational64, Vec<u32>), String> {
        match self {
            Const::Fixed(r) => Ok((*r, Vec::new())),
            Const::Later(v) => {
                let r = v.resolve(env, ctx, visit)?;
                Ok((r.constant, r.knob_slots()))
            }
        }
    }

    pub fn as_fixed(&self) -> Option<Rational64> {
        match self {
            Const::Fixed(r) => Some(*r),
            Const::Later(_) => None,
        }
    }
}

/// See [`Value::steps_by_visit`].
pub fn laters_step_by_visit(laters: &[Later], env: &ValueEnv, depth: u32) -> bool {
    if depth > 64 {
        return false;
    }
    laters.iter().any(|l| {
        let kind = match &l.kind {
            LaterKind::Cycle(_) => true,
            LaterKind::Name(name) => env.lookup(name).map_or(false, |v| laters_step_by_visit(&v.later, env, depth + 1)),
            LaterKind::Range(lo, hi) => laters_step_by_visit(&lo.later, env, depth + 1) || laters_step_by_visit(&hi.later, env, depth + 1),
            LaterKind::Choice(_) => false,
        };
        kind || laters_step_by_visit(&l.coef.later, env, depth + 1)
    })
}

/// Parameters with a value in them that resolves at the visit.
pub trait ResolveLater: Sized {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String>;
    /// Does any value in here step with the visit? See [`Value::steps_by_visit`].
    fn steps_by_visit(&self, env: &ValueEnv) -> bool;
}

macro_rules! resolve_opt_fields {
    ($t:ty, [$($f:ident),*]) => {
        impl ResolveLater for $t {
            fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
                let mut out = self.clone();
                $( if let Some(p) = &self.$f { out.$f = Some(p.resolve(env, ctx, visit)?); } )*
                Ok(out)
            }
            fn steps_by_visit(&self, env: &ValueEnv) -> bool {
                false $( || self.$f.as_ref().map_or(false, |p| p.steps_by_visit(env)) )*
            }
        }
    };
}

resolve_opt_fields!(DelayParams, [time, feedback, mix, damp, cross, drive]);
resolve_opt_fields!(ReverbParams, [size, damp, mix, decay, predelay, low, high, width, freeze, shimmer]);
resolve_opt_fields!(RoomParams, [size, damp]);
resolve_opt_fields!(FilterParams, [cutoff, res, drive, gain]);
resolve_opt_fields!(DriveParams, [gain, out]);
resolve_opt_fields!(RingParams, [fm, depth]);
resolve_opt_fields!(CombParams, [fm, feedback, damp, mix, drive]);
resolve_opt_fields!(ResonatorParams, [fm, modes, decay, bright, spread, mix, drive, strike]);
resolve_opt_fields!(CrushParams, [bits, rate, mix]);
resolve_opt_fields!(GrainParams, [size, density, pitch, spray, freeze, mix]);
resolve_opt_fields!(LimitParams, [gain, ceiling, release, lookahead]);
impl ResolveLater for PluginParams {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        let mut out = self.clone();
        if let Some(p) = &self.key { out.key = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.bend { out.bend = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.level { out.level = Some(p.resolve(env, ctx, visit)?); }
        for (i, (_, p)) in self.params.iter().enumerate() {
            out.params[i].1 = p.resolve(env, ctx, visit)?;
        }
        Ok(out)
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.key, &self.bend, &self.level].iter().any(|p| p.as_ref().is_some_and(|p| p.steps_by_visit(env)))
            || self.params.iter().any(|(_, p)| p.steps_by_visit(env))
    }
}

/// A name that lives as long as the program: a plugin's parameter keys are
/// only known when the piece is read, and a knob's site holds a `&'static str`.
pub fn intern(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<std::collections::BTreeSet<&'static str>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    match names.get(name) {
        Some(known) => known,
        None => {
            let kept: &'static str = Box::leak(name.to_string().into_boxed_str());
            names.insert(kept);
            kept
        }
    }
}
impl ResolveLater for Placement {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        let mut out = self.clone();
        if let Some(p) = &self.x { out.x = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.y { out.y = Some(p.resolve(env, ctx, visit)?); }
        if let Some(p) = &self.z { out.z = Some(p.resolve(env, ctx, visit)?); }
        Ok(out)
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.x, &self.y, &self.z].iter().any(|p| p.as_ref().map_or(false, |p| p.steps_by_visit(env)))
    }
}

impl ResolveLater for VoiceBody {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        Ok(VoiceBody {
            fm: self.fm.resolve(env, ctx, visit)?,
            modes: self.modes.resolve(env, ctx, visit)?,
            decay: self.decay.resolve(env, ctx, visit)?,
            bright: self.bright.resolve(env, ctx, visit)?,
            spread: self.spread.resolve(env, ctx, visit)?,
            mix: self.mix.resolve(env, ctx, visit)?,
            drive: self.drive.resolve(env, ctx, visit)?,
            shape: self.shape,
            ratios: self.ratios,
            strike: self.strike.resolve(env, ctx, visit)?,
        })
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.fm, &self.modes, &self.decay, &self.bright, &self.spread, &self.mix, &self.drive, &self.strike].iter().any(|p| p.steps_by_visit(env))
    }
}

impl ResolveLater for VoiceFilter {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        Ok(VoiceFilter { mode: self.mode, cutoff: self.cutoff.resolve(env, ctx, visit)?, q: self.q.resolve(env, ctx, visit)?, gain: self.gain.resolve(env, ctx, visit)? })
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.cutoff, &self.q, &self.gain].iter().any(|p| p.steps_by_visit(env))
    }
}

/// The names a `Fn` source reads that are not its own variables or a
/// function call: each is a value the piece must define.
pub fn fn_value_names(src: &str) -> Vec<String> {
    const KEEP: &[&str] = &["x", "t", "k", "pi", "tau", "e"];
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &src[start..i];
            let is_call = src[i..].trim_start().starts_with('(');
            if !KEEP.contains(&name) && !is_call {
                out.push(name.to_string());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Names of values inside a `Fn` become what they are at this visit: a
/// number, a cell's element, a draw, and a knob as `(@slot - offset)`
/// leaves the function reads live from the table.
pub fn substitute_fn_names(src: &str, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<String, String> {
    const KEEP: &[&str] = &["x", "t", "k", "pi", "tau", "e"];
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &src[start..i];
            let is_call = src[i..].trim_start().starts_with('(');
            match env.lookup(name) {
                Some(v) if !KEEP.contains(&name) && !is_call => {
                    let v = v.resolve(env, ctx, visit)?;
                    let f = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
                    let mut text = format!("({}", f(v.constant));
                    for k in &v.knobs {
                        text.push_str(&format!(" + {}", f(k.coef)));
                        for (slot, off) in &k.slots {
                            text.push_str(&format!(" * (@{} - {})", slot, f(*off)));
                        }
                    }
                    text.push(')');
                    out.push_str(&text);
                }
                _ => out.push_str(name),
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    Ok(out)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum FilterMode {
    #[default]
    Lowpass,
    Bandpass,
    Highpass,
    /// A notch at the cutoff, `q` its width.
    Notch,
    /// A bell at the cutoff: `gain` up or down, `q` its width.
    Peak,
    /// Everything below the cutoff by `gain`.
    Lowshelf,
    /// Everything above the cutoff by `gain`.
    Highshelf,
    /// The transistor ladder: four one-poles with a saturator at every
    /// stage and the output fed back. Bus only; lowpass only.
    Ladder,
}

impl FilterMode {
    pub fn name(&self) -> &'static str {
        match self {
            FilterMode::Lowpass => "Lowpass",
            FilterMode::Bandpass => "Bandpass",
            FilterMode::Highpass => "Highpass",
            FilterMode::Notch => "Notch",
            FilterMode::Peak => "Peak",
            FilterMode::Lowshelf => "Lowshelf",
            FilterMode::Highshelf => "Highshelf",
            FilterMode::Ladder => "Ladder",
        }
    }

    pub fn from_name(w: &str) -> Option<Self> {
        Some(match w {
            "Lowpass" => FilterMode::Lowpass,
            "Bandpass" => FilterMode::Bandpass,
            "Highpass" => FilterMode::Highpass,
            "Notch" => FilterMode::Notch,
            "Peak" => FilterMode::Peak,
            "Lowshelf" => FilterMode::Lowshelf,
            "Highshelf" => FilterMode::Highshelf,
            "Ladder" => FilterMode::Ladder,
            _ => return None,
        })
    }

    pub const NAMES: &'static [&'static str] = &["Lowpass", "Bandpass", "Highpass", "Notch", "Peak", "Lowshelf", "Highshelf", "Ladder"];
}

/// Where a body's modes sit: `Free` is `k^spread`; the rest are measured
/// tables, stretched by `spread`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum ModeSet {
    #[default]
    Free,
    Bar,
    Marimba,
    Bell,
    Drum,
}

impl ModeSet {
    pub const NAMES: &'static [&'static str] = &["Free", "Bar", "Marimba", "Bell", "Drum"];
    pub fn name(&self) -> &'static str {
        match self {
            ModeSet::Free => "Free",
            ModeSet::Bar => "Bar",
            ModeSet::Marimba => "Marimba",
            ModeSet::Bell => "Bell",
            ModeSet::Drum => "Drum",
        }
    }
    pub fn from_name(w: &str) -> Option<Self> {
        Some(match w {
            "Free" => ModeSet::Free,
            "Bar" => ModeSet::Bar,
            "Marimba" => ModeSet::Marimba,
            "Bell" => ModeSet::Bell,
            "Drum" => ModeSet::Drum,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub enum DriveShape {
    #[default]
    Tanh,
    Fold,
    Clip,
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

fn rmul(a: Rational64, b: Rational64) -> Rational64 {
    // Multiply in i128 so the product cannot overflow on the way to being
    // reduced; fall back to f64 only if even the reduced result will not fit,
    // the way the rest of the algebra does.
    let n = *a.numer() as i128 * *b.numer() as i128;
    let d = *a.denom() as i128 * *b.denom() as i128;
    let g = gcd(n.abs(), d);
    let (n, d) = (n / g, d / g);
    if n.abs() <= i64::MAX as i128 && d <= i64::MAX as i128 {
        Rational64::new(n as i64, d as i64)
    } else {
        let x = (*a.numer() as f64 / *a.denom() as f64) * (*b.numer() as f64 / *b.denom() as f64);
        num_rational::Ratio::approximate_float(x).unwrap_or_else(|| Rational64::new(0, 1))
    }
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 { 1 } else { a }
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

/// A filter inside the voice: `Lowpass { cutoff: 30, q: 1 }`. A processor in
/// the fixed order oscillator → distortion → filters → placement. `cutoff` is
/// a ratio of the point's `f`, `q` is the resonance; both take an `Lfo`, and
/// as the point's own parameters they take every shape and either clock.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct VoiceFilter {
    pub mode: FilterMode,
    pub cutoff: ModParam,
    pub q: ModParam,
    /// `Peak` and the shelves: an amplitude ratio, 2 is +6 dB. 1 elsewhere.
    #[serde(default = "unit_gain")]
    pub gain: ModParam,
}

fn unit_gain() -> ModParam {
    ModParam::constant(Rational64::new(1, 1))
}

// A filter without a written gain hashes as it did before `gain` existed.
impl std::hash::Hash for VoiceFilter {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.mode.hash(state);
        self.cutoff.hash(state);
        self.q.hash(state);
        if self.gain != unit_gain() {
            self.gain.hash(state);
        }
    }
}

pub const VOICE_FILTER_KEYS: &[&str] = &["cutoff", "q", "gain"];

/// A body inside the voice: `Body { modes: 12, decay: 3/2, spread: 3/2 }`.
/// A modal bank the note strikes, whose modes sit at the NOTE's frequency
/// times `fm` and follow it as it glides; when the note changes the old
/// bank keeps ringing while a fresh one takes the new pitch. Every key is
/// filled at parse, so the struct is always whole.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct VoiceBody {
    /// The first mode as a ratio of the note's frequency.
    pub fm: ModParam,
    pub modes: ModParam,
    /// 60 dB time of the first mode, in `l` units.
    pub decay: ModParam,
    pub bright: ModParam,
    pub spread: ModParam,
    pub mix: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    /// Where the modes sit; `spread` stretches a table.
    #[serde(default)]
    pub ratios: ModeSet,
    /// Where the note strikes it, 0..1 along the thing; 0 weights nothing.
    #[serde(default = "zero_param")]
    pub strike: ModParam,
}

fn zero_param() -> ModParam {
    ModParam::constant(r(0, 1))
}

impl Default for VoiceBody {
    /// `fm 1, modes 12, decay 1, bright 3/4, spread 1, mix 1/2, drive 1, Tanh`.
    fn default() -> Self {
        VoiceBody {
            fm: ModParam::constant(r(1, 1)),
            modes: ModParam::constant(r(12, 1)),
            decay: ModParam::constant(r(1, 1)),
            bright: ModParam::constant(r(3, 4)),
            spread: ModParam::constant(r(1, 1)),
            mix: ModParam::constant(r(1, 2)),
            drive: ModParam::constant(r(1, 1)),
            shape: DriveShape::Tanh,
            ratios: ModeSet::Free,
            strike: zero_param(),
        }
    }
}

pub const VOICE_BODY_KEYS: &[&str] = &["fm", "modes", "decay", "bright", "spread", "mix", "drive", "shape", "ratios", "strike"];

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

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct DelayParams {
    /// Delay time in `l` units.
    pub time: Option<ModParam>,
    /// Feedback ratio 0..1.
    pub feedback: Option<ModParam>,
    /// Wet/dry 0..1.
    pub mix: Option<ModParam>,
    /// Feedback-path darkening 0..1.
    pub damp: Option<ModParam>,
    /// Stereo cross-feed 0 (straight) .. 1 (ping-pong).
    pub cross: Option<ModParam>,
    /// A `tanh` in the feedback path; 0 (unwritten) bypasses it. Driven,
    /// `feedback` may pass 1.
    #[serde(default)]
    pub drive: Option<ModParam>,
    /// What the drive saturates with.
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for DelayParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.time.hash(state);
        self.feedback.hash(state);
        self.mix.hash(state);
        self.damp.hash(state);
        self.cross.hash(state);
        if self.drive.is_some() {
            self.drive.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct ReverbParams {
    /// The room 0..1: where the walls are.
    pub size: Option<ModParam>,
    /// Tail darkening 0..1.
    pub damp: Option<ModParam>,
    /// Wet/dry 0..1.
    pub mix: Option<ModParam>,
    /// Tail feedback 0..1, 1 forever. Unwritten, it follows `size`.
    #[serde(default)]
    pub decay: Option<ModParam>,
    /// Predelay in `l`. Unwritten, it follows `size`.
    #[serde(default)]
    pub predelay: Option<ModParam>,
    /// Cut the lows out of the tail, 0..1.
    #[serde(default)]
    pub low: Option<ModParam>,
    /// Dull the tail, 0..1, beyond `damp`.
    #[serde(default)]
    pub high: Option<ModParam>,
    /// Stereo width of the tail, 0 mono .. 1 as the plate makes it.
    #[serde(default)]
    pub width: Option<ModParam>,
    /// Above 1/2 the tank holds what it has.
    #[serde(default)]
    pub freeze: Option<ModParam>,
    /// Octave-up feedback into the tank, 0..1.
    #[serde(default)]
    pub shimmer: Option<ModParam>,
}

// The three original keys hash as they always did; the rest only when written.
impl std::hash::Hash for ReverbParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.size.hash(state);
        self.damp.hash(state);
        self.mix.hash(state);
        for k in [&self.decay, &self.predelay, &self.low, &self.high, &self.width, &self.freeze, &self.shimmer] {
            if k.is_some() {
                k.hash(state);
            }
        }
    }
}

/// `Filter { cutoff: 4 ~ Lfo { … }, res: 3/4, drive: 2, mode: Lowpass }`
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct FilterParams {
    /// Cutoff as a ratio of `f`, like `Lowpass`.
    pub cutoff: Option<ModParam>,
    /// Resonance 0..1; past 1 it rings on its own.
    pub res: Option<ModParam>,
    /// Input drive; 0 bypasses the saturator.
    pub drive: Option<ModParam>,
    pub mode: Option<FilterMode>,
    /// `Peak` and the shelves: an amplitude ratio.
    #[serde(default)]
    pub gain: Option<ModParam>,
    /// What `drive` saturates with.
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for FilterParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.cutoff.hash(state);
        self.res.hash(state);
        self.drive.hash(state);
        self.mode.hash(state);
        if self.gain.is_some() {
            self.gain.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
}

/// `Drive { gain: 4, out: 1/2, shape: Fold }`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct DriveParams {
    pub gain: Option<ModParam>,
    pub out: Option<ModParam>,
    pub shape: Option<DriveShape>,
}

/// `Ring { fm: 3/2, depth: 1 }` — the modulator is `fm × f` Hz.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct RingParams {
    pub fm: Option<ModParam>,
    pub depth: Option<ModParam>,
}

/// `Comb { fm: 1, feedback: 19/20, damp: 1/2, mix: 1/2, drive: 1 }` — a
/// resonator tuned to `fm × f`. Driven, `feedback` may pass 1 and the
/// string sustains.
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CombParams {
    pub fm: Option<ModParam>,
    pub feedback: Option<ModParam>,
    pub damp: Option<ModParam>,
    pub mix: Option<ModParam>,
    #[serde(default)]
    pub drive: Option<ModParam>,
    #[serde(default)]
    pub shape: Option<DriveShape>,
}

impl std::hash::Hash for CombParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.fm.hash(state);
        self.feedback.hash(state);
        self.damp.hash(state);
        self.mix.hash(state);
        if self.drive.is_some() {
            self.drive.hash(state);
        }
        if self.shape.is_some() {
            self.shape.hash(state);
        }
    }
}

/// `Crush { bits: 6, rate: 8, mix: 1 }` — `rate` is a sample-hold rate as a ratio of `f`; 0 is off.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct CrushParams {
    pub bits: Option<ModParam>,
    pub rate: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// `Grain { size: 1/8, density: 8, pitch: 2, spray: 1/2, freeze: 0, mix: 1/2 }`
/// — `size` and `spray` in `l` units, `density` in grains per `l`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct GrainParams {
    pub size: Option<ModParam>,
    pub density: Option<ModParam>,
    pub pitch: Option<ModParam>,
    pub spray: Option<ModParam>,
    pub freeze: Option<ModParam>,
    pub mix: Option<ModParam>,
}

/// `Resonator { fm: 1, modes: 12, decay: 1, bright: 3/4, spread: 1, mix: 1/2 }`
/// — a modal resonator: `modes` two-pole resonators at `fm × f × k^spread`,
/// the first falling 60 dB in `decay` (in `l` units), each `bright` as loud
/// as the one below it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct ResonatorParams {
    pub fm: Option<ModParam>,
    pub modes: Option<ModParam>,
    pub decay: Option<ModParam>,
    pub bright: Option<ModParam>,
    pub spread: Option<ModParam>,
    pub mix: Option<ModParam>,
    pub drive: Option<ModParam>,
    pub shape: Option<DriveShape>,
    pub ratios: Option<ModeSet>,
    pub strike: Option<ModParam>,
}

/// `Loop [Filter { … }, Drive { … }] { fm: 1, gain: 1, damp: 1/3 }` — a loop
/// around a chain, run a sample at a time. `time` in `l` units or `fm` a
/// pitch (one period; wins). `chain` holds the stages inside, already
/// normalized.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct LoopParams {
    pub chain: Vec<EffectDef>,
    pub time: Option<ModParam>,
    pub fm: Option<ModParam>,
    pub gain: Option<ModParam>,
    pub damp: Option<ModParam>,
    pub drive: Option<ModParam>,
    pub shape: Option<DriveShape>,
    pub mix: Option<ModParam>,
}

impl LoopParams {
    /// `gain 1/2, damp 1/3, drive 1, mix 1`; `time`/`fm` stay unwritten (a
    /// one-sample loop) unless given.
    pub fn resolved(&self) -> ResolvedLoop {
        ResolvedLoop {
            chain: self.chain.clone(),
            time: self.time.clone(),
            fm: self.fm.clone(),
            gain: or_default(&self.gain, 1, 2),
            damp: or_default(&self.damp, 1, 3),
            drive: or_default(&self.drive, 1, 1),
            shape: self.shape.unwrap_or_default(),
            mix: or_default(&self.mix, 1, 1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedLoop {
    pub chain: Vec<EffectDef>,
    pub time: Option<ModParam>,
    pub fm: Option<ModParam>,
    pub gain: ModParam,
    pub damp: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    pub mix: ModParam,
}

impl ResolveLater for LoopParams {
    fn resolve_later(&self, env: &ValueEnv, ctx: &RandCtx, visit: u64) -> Result<Self, String> {
        let mut out = self.clone();
        for k in [&mut out.time, &mut out.fm, &mut out.gain, &mut out.damp, &mut out.drive, &mut out.mix] {
            if let Some(p) = k.as_ref() {
                *k = Some(p.resolve(env, ctx, visit)?);
            }
        }
        Ok(out)
    }
    fn steps_by_visit(&self, env: &ValueEnv) -> bool {
        [&self.time, &self.fm, &self.gain, &self.damp, &self.drive, &self.mix].iter().any(|p| p.as_ref().map_or(false, |p| p.steps_by_visit(env)))
    }
}

pub const LOOP_KEYS: &[&str] = &["time", "fm", "gain", "damp", "drive", "shape", "mix"];

/// `Limit { gain: 2, ceiling: 49/50, release: 1/16, lookahead: 1/64 }` — a
/// brick wall. `release` and `lookahead` are in `l` units; `ceiling` is a
/// fraction of full scale; `gain` is how hard you drive into it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct LimitParams {
    pub gain: Option<ModParam>,
    pub ceiling: Option<ModParam>,
    pub release: Option<ModParam>,
    pub lookahead: Option<ModParam>,
}

/// `Plugin { name: "Neutone Terra", state: "kit", key: 36 }` — somebody
/// else's instrument or effect on the bus: an Audio Unit, found by `name`.
///
/// An instrument plays the notes routed into it (their own sound is
/// replaced); an effect processes their audio. `state` is a saved setting
/// beside the piece (`kit.aupreset`), made with `kintaro plugin`. `key` pins
/// the notes written here to one MIDI key (a drum pad); without it a note is
/// the nearest key bent to its exact pitch, `bend` being the unit's bend
/// range in semitones (2 unless told; 0 sends none). `gain` scales what
/// comes back.
///
/// Any other key is one of the unit's OWN parameters, by its name in lower
/// case with `_` for everything that is not a letter or a digit (`Pad 1 X`
/// is `pad_1_x`), in the unit's own range; `kintaro plugin "name"` lists
/// them. They take what any bus key takes: a knob, an Lfo.
///
/// One unit per `name` and `state`: places in the piece that differ only in
/// `key` or in the parameters they set play the same unit.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct PluginParams {
    pub name: String,
    pub state: Option<String>,
    pub key: Option<ModParam>,
    pub bend: Option<ModParam>,
    /// The stage's own output level. Not `gain`: units have one of their own.
    pub level: Option<ModParam>,
    /// The unit's own parameters, as written, in the order written.
    #[serde(default)]
    pub params: Vec<(String, ModParam)>,
}

/// `Sample("take.wav")`: a recording as the note's sound. The file is read
/// from beside the piece.
///
/// The note becomes as long as the recording, so on its own it plays
/// through once at the pitch it was recorded at. From there length and
/// pitch are the note's, and independent: `Lm 2` plays it twice as slowly
/// at the same pitch, `Fm 2` an octave up at the same length, `FitLength
/// bar` fits it to a bar. `from` and `to`, in seconds, take a part of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct SampleParams {
    pub file: String,
    pub from: Option<Rational64>,
    pub to: Option<Rational64>,
    /// The share of that this note plays, when the note was cut out of a
    /// longer one (`ModBy` cuts a note at each of its steps): from 0 to 1.
    /// Not written in a piece.
    #[serde(default)]
    pub part: Option<(Rational64, Rational64)>,
    /// `fine: 1`: stretch with Rubber Band's finer engine, when it is
    /// installed, in place of the built-in one.
    #[serde(default)]
    pub fine: bool,
    /// `formant: 1`: a shift in pitch leaves the formants where they were,
    /// so a voice moved up or down is still that voice.
    #[serde(default)]
    pub formant: bool,
    /// `hit: 1`: a sound struck by the note, as a drum is. The note keeps
    /// its own length, the recording plays at its own speed from where the
    /// note starts and rings to its end, and `Fm` tunes it as tape does,
    /// higher being shorter.
    #[serde(default)]
    pub hit: bool,
}

impl SampleParams {
    /// The note this is on was cut: it keeps `from..to` of what it played.
    pub fn keep(&mut self, from: Rational64, to: Rational64) {
        let (a, b) = self.part.unwrap_or((Rational64::from_integer(0), Rational64::from_integer(1)));
        self.part = Some((a + (b - a) * from, a + (b - a) * to));
    }
}

/// How long a recording is, in seconds, by the path written in the piece.
/// The synth, which reads audio files, gives this to the language.
pub type SecondsOf = fn(&str) -> Result<f64, String>;

static SECONDS_OF: std::sync::RwLock<Option<SecondsOf>> = std::sync::RwLock::new(None);

pub fn set_sample_seconds(read: SecondsOf) {
    if let Ok(mut slot) = SECONDS_OF.write() {
        *slot = Some(read);
    }
}

impl SampleParams {
    /// The seconds of the recording this plays: `from` to `to`, or all of
    /// it. `None` when nothing here can read audio files.
    pub fn seconds(&self) -> Result<Option<f64>, String> {
        if self.hit {
            return Ok(None);
        }
        let Some(read) = SECONDS_OF.read().ok().and_then(|slot| *slot) else { return Ok(None) };
        let whole = read(&self.file).map_err(|why| format!("Sample(\"{}\"): {why}", self.file))?;
        let f = |r: Rational64| *r.numer() as f64 / *r.denom() as f64;
        let from = self.from.map(f).unwrap_or(0.0).clamp(0.0, whole);
        let to = self.to.map(f).unwrap_or(whole).clamp(0.0, whole);
        if to <= from {
            return Err(format!("Sample(\"{}\"): nothing between {from} and {to} seconds; the recording is {whole:.3} seconds long", self.file));
        }
        Ok(Some(to - from))
    }
}

static FILM_SECONDS_OF: std::sync::RwLock<Option<SecondsOf>> = std::sync::RwLock::new(None);

/// How long a film is, in seconds, by the path written in the piece. The
/// host that shows films gives this to the language.
pub fn set_film_seconds(read: SecondsOf) {
    if let Ok(mut slot) = FILM_SECONDS_OF.write() {
        *slot = Some(read);
    }
}

/// The length of the film a piece names, or `None` when nothing here can
/// read films.
pub fn film_seconds(file: &str) -> Result<Option<f64>, String> {
    let Some(read) = FILM_SECONDS_OF.read().ok().and_then(|slot| *slot) else { return Ok(None) };
    read(file).map(Some).map_err(|why| format!("Video(\"{file}\"): {why}"))
}

pub const PLUGIN_KEYS: &[&str] = &["name", "state", "key", "bend", "level"];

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
pub const LIMIT_KEYS: &[&str] = &["gain", "ceiling", "release", "lookahead"];
pub const COMB_KEYS: &[&str] = &["fm", "feedback", "damp", "mix", "drive", "shape"];
pub const CRUSH_KEYS: &[&str] = &["bits", "rate", "mix"];
pub const GRAIN_KEYS: &[&str] = &["size", "density", "pitch", "spray", "freeze", "mix"];
pub const DELAY_KEYS: &[&str] = &["time", "feedback", "mix", "damp", "cross", "drive", "shape"];
pub const RESONATOR_KEYS: &[&str] = &["fm", "modes", "decay", "bright", "spread", "mix", "drive", "shape", "ratios", "strike"];
pub const REVERB_KEYS: &[&str] = &["size", "damp", "mix", "decay", "predelay", "low", "high", "width", "freeze", "shimmer"];
pub const FILTER_KEYS: &[&str] = &["cutoff", "res", "drive", "mode", "gain", "shape"];
pub const DRIVE_KEYS: &[&str] = &["gain", "out", "shape"];
pub const RING_KEYS: &[&str] = &["fm", "depth"];
pub const LFO_KEYS: &[&str] = &["base", "rate", "depth", "shape", "phase", "clock"];

fn r(n: i64, d: i64) -> Rational64 {
    Rational64::new(n, d)
}

fn or_default(p: &Option<ModParam>, n: i64, d: i64) -> ModParam {
    p.clone().unwrap_or_else(|| ModParam::constant(r(n, d)))
}

impl DelayParams {
    /// Every parameter filled in: `time 1/4, feedback 1/2, mix 1/3, damp 1/2, cross 0`.
    pub fn resolved(&self) -> ResolvedDelay {
        ResolvedDelay {
            time: or_default(&self.time, 1, 4),
            feedback: or_default(&self.feedback, 1, 2),
            mix: or_default(&self.mix, 1, 3),
            damp: or_default(&self.damp, 1, 2),
            cross: or_default(&self.cross, 0, 1),
            drive: or_default(&self.drive, 0, 1),
            shape: self.shape.unwrap_or_default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl ReverbParams {
    /// Every parameter filled in: `size 1/2, damp 1/2, mix 1/4`.
    pub fn resolved(&self) -> ResolvedReverb {
        ResolvedReverb {
            size: or_default(&self.size, 1, 2),
            damp: or_default(&self.damp, 1, 2),
            mix: or_default(&self.mix, 1, 4),
            decay: self.decay.clone(),
            predelay: self.predelay.clone(),
            low: or_default(&self.low, 0, 1),
            high: or_default(&self.high, 0, 1),
            width: or_default(&self.width, 1, 1),
            freeze: or_default(&self.freeze, 0, 1),
            shimmer: or_default(&self.shimmer, 0, 1),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl FilterParams {
    /// `cutoff 4, res 1/2, drive 1, mode Lowpass`.
    pub fn resolved(&self) -> ResolvedFilter {
        ResolvedFilter {
            cutoff: or_default(&self.cutoff, 4, 1),
            res: or_default(&self.res, 1, 2),
            drive: or_default(&self.drive, 1, 1),
            mode: self.mode.unwrap_or_default(),
            gain: or_default(&self.gain, 1, 1),
            shape: self.shape.unwrap_or_default(),
        }
    }
}

impl DriveParams {
    /// `gain 2, out 1/2, shape Tanh`.
    pub fn resolved(&self) -> ResolvedDrive {
        ResolvedDrive {
            gain: or_default(&self.gain, 2, 1),
            out: or_default(&self.out, 1, 2),
            shape: self.shape.unwrap_or_default(),
        }
    }
}

impl RingParams {
    /// `fm 3/2, depth 1`.
    pub fn resolved(&self) -> ResolvedRing {
        ResolvedRing {
            fm: or_default(&self.fm, 3, 2),
            depth: or_default(&self.depth, 1, 1),
        }
    }
}

impl CombParams {
    /// `fm 1, feedback 9/10, damp 1/2, mix 1/2`.
    pub fn resolved(&self) -> ResolvedComb {
        ResolvedComb {
            fm: or_default(&self.fm, 1, 1),
            feedback: or_default(&self.feedback, 9, 10),
            damp: or_default(&self.damp, 1, 2),
            mix: or_default(&self.mix, 1, 2),
            drive: or_default(&self.drive, 0, 1),
            shape: self.shape.unwrap_or_default(),
        }
    }
}

impl ResonatorParams {
    /// `fm 1, modes 12, decay 1, bright 3/4, spread 1, mix 1/2`.
    pub fn resolved(&self) -> ResolvedResonator {
        ResolvedResonator {
            fm: or_default(&self.fm, 1, 1),
            modes: or_default(&self.modes, 12, 1),
            decay: or_default(&self.decay, 1, 1),
            bright: or_default(&self.bright, 3, 4),
            spread: or_default(&self.spread, 1, 1),
            mix: or_default(&self.mix, 1, 2),
            drive: or_default(&self.drive, 1, 1),
            shape: self.shape.unwrap_or_default(),
            ratios: self.ratios.unwrap_or_default(),
            strike: or_default(&self.strike, 0, 1),
        }
    }
}

impl CrushParams {
    /// `bits 8, rate 0 (off), mix 1`.
    pub fn resolved(&self) -> ResolvedCrush {
        ResolvedCrush {
            bits: or_default(&self.bits, 8, 1),
            rate: or_default(&self.rate, 0, 1),
            mix: or_default(&self.mix, 1, 1),
        }
    }
}

impl GrainParams {
    /// `size 1/8, density 8, pitch 1, spray 0, freeze 0, mix 1/2`.
    pub fn resolved(&self) -> ResolvedGrain {
        ResolvedGrain {
            size: or_default(&self.size, 1, 8),
            density: or_default(&self.density, 8, 1),
            pitch: or_default(&self.pitch, 1, 1),
            spray: or_default(&self.spray, 0, 1),
            freeze: or_default(&self.freeze, 0, 1),
            mix: or_default(&self.mix, 1, 2),
        }
    }
}

impl LimitParams {
    /// `gain 1, ceiling 49/50, release 1/16, lookahead 1/64`.
    pub fn resolved(&self) -> ResolvedLimit {
        ResolvedLimit {
            gain: or_default(&self.gain, 1, 1),
            ceiling: or_default(&self.ceiling, 49, 50),
            release: or_default(&self.release, 1, 16),
            lookahead: or_default(&self.lookahead, 1, 64),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedLimit {
    pub gain: ModParam,
    pub ceiling: ModParam,
    pub release: ModParam,
    pub lookahead: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedComb {
    pub fm: ModParam,
    pub feedback: ModParam,
    pub damp: ModParam,
    pub mix: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedResonator {
    pub fm: ModParam,
    pub modes: ModParam,
    pub decay: ModParam,
    pub bright: ModParam,
    pub spread: ModParam,
    pub mix: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
    pub ratios: ModeSet,
    pub strike: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedCrush {
    pub bits: ModParam,
    pub rate: ModParam,
    pub mix: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedGrain {
    pub size: ModParam,
    pub density: ModParam,
    pub pitch: ModParam,
    pub spray: ModParam,
    pub freeze: ModParam,
    pub mix: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedFilter {
    pub cutoff: ModParam,
    pub res: ModParam,
    pub drive: ModParam,
    pub mode: FilterMode,
    pub gain: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedDrive {
    pub gain: ModParam,
    pub out: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedRing {
    pub fm: ModParam,
    pub depth: ModParam,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedDelay {
    pub time: ModParam,
    pub feedback: ModParam,
    pub mix: ModParam,
    pub damp: ModParam,
    pub cross: ModParam,
    pub drive: ModParam,
    pub shape: DriveShape,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct ResolvedReverb {
    pub size: ModParam,
    pub damp: ModParam,
    pub mix: ModParam,
    pub decay: Option<ModParam>,
    pub predelay: Option<ModParam>,
    pub low: ModParam,
    pub high: ModParam,
    pub width: ModParam,
    pub freeze: ModParam,
    pub shimmer: ModParam,
}

/// One effect on a point's chain, as written.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum EffectDef {
    Delay(DelayParams),
    Reverb(ReverbParams),
    Filter(FilterParams),
    Drive(DriveParams),
    Ring(RingParams),
    Comb(CombParams),
    Crush(CrushParams),
    Grain(GrainParams),
    Limit(LimitParams),
    /// The room the listener is in. See [`RoomParams`].
    Room(RoomParams),
    Resonator(ResonatorParams),
    Loop(LoopParams),
    Plugin(PluginParams),
    Sample(SampleParams),
}

/// LEGACY. `At { x: 1/2, y: 0, z: 2 }` is `Xa 1/2 | Ya 0 | Za 1 | Binaural`:
/// position is three slots on the point with the offset law, and `Binaural`
/// is the marker that renders them for a head. `z` here is ABSOLUTE, as it
/// always was, so it becomes an offset from the reference distance of 1.
/// Still parses; nothing prints it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct Placement {
    pub x: Option<ModParam>,
    pub y: Option<ModParam>,
    pub z: Option<ModParam>,
}

pub const AT_KEYS: &[&str] = &["x", "y", "z"];

/// `Room { size: 3/4, damp: 1/2 }` — a stage on the bus: the reverberant field
/// of the space the listener is in.
///
/// It is a `Reverb` with one line of difference: its input is the signal with
/// the DISTANCE LAW taken back out, because a room's reverberant field does not
/// fall with source distance while an effect on the sound does. That is the
/// only way the ratio of direct to reverberant can become the distance cue. It
/// is fully wet, and a send is a parallel copy at a gain, which the language
/// already has:
///
/// ```text
/// hall = { Overlay [Gm 1, Gm 1/2 | Room { size: 3/4, damp: 1/2 }] }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct RoomParams {
    pub size: Option<ModParam>,
    pub damp: Option<ModParam>,
}

pub const ROOM_KEYS: &[&str] = &["size", "damp"];

impl RoomParams {
    pub fn resolved(&self) -> (ModParam, ModParam) {
        let half = || ModParam::constant(Rational64::new(1, 2));
        (
            self.size.clone().unwrap_or_else(|| ModParam::constant(Rational64::new(3, 4))),
            self.damp.clone().unwrap_or_else(half),
        )
    }
}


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
