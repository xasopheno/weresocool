use crate::modulation::{Lfo, ModParam, ModTarget, Term, Wave};
use crate::rand_ctx::RandCtx;
use num_rational::Rational64;
use serde::{Deserialize, Serialize};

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

pub(crate) fn rmul(a: Rational64, b: Rational64) -> Rational64 {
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
