//! `Fn` — a wave written as a function.
//!
//! An LFO shape is any pure function of its clock, and the ring of modulated
//! values never looks inside a wave, so a function written in the piece is as
//! good a wave as `Sine`. This is the small language for writing one:
//!
//! ```text
//! shape: Fn `sin(tau * x) * exp(-3 * x)`
//! ```
//!
//! `x` is the phase within the cycle, 0 up to 1. `t` is seconds on the wave's
//! clock. `k` is the unwrapped cycle count, `x + floor(k)`. Arithmetic is
//! `+ - * / ^`, with unary minus; `pi` and `tau` are constants; the functions
//! are `sin cos tan abs floor ceil sqrt exp ln min max pow wrap step clamp mix
//! smoothstep`, the same set the visual DSL has. The result is in whatever
//! units the writer chose — `depth` multiplies it like any other wave.
//!
//! Pure in time, by construction: there is no state and nothing to read but
//! the clock, so a render is identical offline, live, at any block size and
//! across a seek, exactly as for the built-in shapes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Abs,
    Floor,
    Ceil,
    Sqrt,
    Exp,
    Ln,
    Min,
    Max,
    Pow,
    Wrap,
    Step,
    Clamp,
    Mix,
    Smoothstep,
    /// `sh(a)`: a random level in [0, 1) held for each whole unit of `a` —
    /// `sh(k)` is one draw per cycle. Deterministic: the level is a hash
    /// of the integer part.
    Sh,
}

impl Func {
    fn by_name(name: &str) -> Option<(Func, usize)> {
        Some(match name {
            "sin" => (Func::Sin, 1),
            "cos" => (Func::Cos, 1),
            "tan" => (Func::Tan, 1),
            "abs" => (Func::Abs, 1),
            "floor" => (Func::Floor, 1),
            "ceil" => (Func::Ceil, 1),
            "sqrt" => (Func::Sqrt, 1),
            "exp" => (Func::Exp, 1),
            "ln" => (Func::Ln, 1),
            "min" => (Func::Min, 2),
            "max" => (Func::Max, 2),
            "pow" => (Func::Pow, 2),
            "wrap" => (Func::Wrap, 2),
            "step" => (Func::Step, 2),
            "clamp" => (Func::Clamp, 3),
            "mix" => (Func::Mix, 3),
            "smoothstep" => (Func::Smoothstep, 3),
            "sh" => (Func::Sh, 1),
            _ => return None,
        })
    }
}

/// The parsed function. Evaluate with [`FnExpr::eval`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FnExpr {
    Num(f64),
    /// A knob, read live from the control table: `@3` is slot 3. Written
    /// by the parser when a value name appears in the function, never by
    /// hand.
    Slot(u32),
    /// Phase within the cycle, 0..1.
    X,
    /// Seconds on the clock.
    T,
    /// Unwrapped cycles.
    K,
    Neg(Box<FnExpr>),
    Bin(Op, Box<FnExpr>, Box<FnExpr>),
    Call(Func, Vec<FnExpr>),
}

impl FnExpr {
    #[inline]
    pub fn eval(&self, x: f64, t: f64, k: f64) -> f64 {
        match self {
            FnExpr::Num(v) => *v,
            FnExpr::Slot(slot) => weresocool_shared::ParamTable::global().get(*slot),
            FnExpr::X => x,
            FnExpr::T => t,
            FnExpr::K => k,
            FnExpr::Neg(e) => -e.eval(x, t, k),
            FnExpr::Bin(op, a, b) => {
                let (a, b) = (a.eval(x, t, k), b.eval(x, t, k));
                match op {
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => {
                        if b == 0.0 {
                            0.0
                        } else {
                            a / b
                        }
                    }
                    Op::Pow => a.powf(b),
                }
            }
            FnExpr::Call(f, args) => {
                let a = |i: usize| args[i].eval(x, t, k);
                match f {
                    Func::Sin => a(0).sin(),
                    Func::Cos => a(0).cos(),
                    Func::Tan => a(0).tan(),
                    Func::Abs => a(0).abs(),
                    Func::Floor => a(0).floor(),
                    Func::Ceil => a(0).ceil(),
                    Func::Sqrt => a(0).max(0.0).sqrt(),
                    Func::Exp => a(0).exp(),
                    Func::Ln => a(0).max(f64::MIN_POSITIVE).ln(),
                    Func::Min => a(0).min(a(1)),
                    Func::Max => a(0).max(a(1)),
                    Func::Pow => a(0).powf(a(1)),
                    Func::Wrap => {
                        let p = a(1);
                        if p == 0.0 {
                            0.0
                        } else {
                            a(0).rem_euclid(p)
                        }
                    }
                    Func::Step => {
                        if a(1) >= a(0) {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Func::Clamp => a(0).clamp(a(1).min(a(2)), a(2).max(a(1))),
                    Func::Mix => {
                        let (p, q, w) = (a(0), a(1), a(2));
                        p + (q - p) * w
                    }
                    Func::Sh => sample_hold(a(0)),
                    Func::Smoothstep => {
                        let (e0, e1, v) = (a(0), a(1), a(2));
                        if e1 == e0 {
                            return if v >= e1 { 1.0 } else { 0.0 };
                        }
                        let u = ((v - e0) / (e1 - e0)).clamp(0.0, 1.0);
                        u * u * (3.0 - 2.0 * u)
                    }
                }
            }
        }
    }
}

/// A level in [0, 1) held for each whole unit of `a`: a hash of the
/// integer part, so it is the same offline, live and across a seek.
fn sample_hold(a: f64) -> f64 {
    let i = a.floor() as i64 as u64;
    let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// Parse a function. Errors carry a byte offset into `src` and a message.
pub fn parse(src: &str) -> Result<FnExpr, (usize, String)> {
    let mut p = Parser { src, pos: 0 };
    let e = p.expr()?;
    p.skip_ws();
    if p.pos < src.len() {
        return Err((p.pos, format!("unexpected `{}`", p.rest_head())));
    }
    Ok(e)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }
    fn rest_head(&self) -> String {
        self.rest().chars().take(8).collect()
    }
    fn skip_ws(&mut self) {
        while self.rest().starts_with(|c: char| c.is_whitespace()) {
            self.pos += 1;
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        self.skip_ws();
        if self.rest().starts_with(s) {
            self.pos += s.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), (usize, String)> {
        if self.eat(s) {
            Ok(())
        } else {
            Err((self.pos, format!("expected `{}`, found `{}`", s, self.rest_head())))
        }
    }

    fn expr(&mut self) -> Result<FnExpr, (usize, String)> {
        let mut lhs = self.term()?;
        loop {
            if self.eat("+") {
                lhs = FnExpr::Bin(Op::Add, Box::new(lhs), Box::new(self.term()?));
            } else if self.eat("-") {
                lhs = FnExpr::Bin(Op::Sub, Box::new(lhs), Box::new(self.term()?));
            } else {
                return Ok(lhs);
            }
        }
    }

    fn term(&mut self) -> Result<FnExpr, (usize, String)> {
        let mut lhs = self.unary()?;
        loop {
            if self.eat("*") {
                lhs = FnExpr::Bin(Op::Mul, Box::new(lhs), Box::new(self.unary()?));
            } else if self.eat("/") {
                lhs = FnExpr::Bin(Op::Div, Box::new(lhs), Box::new(self.unary()?));
            } else {
                return Ok(lhs);
            }
        }
    }

    fn unary(&mut self) -> Result<FnExpr, (usize, String)> {
        if self.eat("-") {
            return Ok(FnExpr::Neg(Box::new(self.unary()?)));
        }
        self.power()
    }

    fn power(&mut self) -> Result<FnExpr, (usize, String)> {
        let base = self.atom()?;
        if self.eat("^") {
            // Right-associative: `x ^ 2 ^ 3` is `x ^ (2 ^ 3)`.
            let exp = self.unary()?;
            return Ok(FnExpr::Bin(Op::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<FnExpr, (usize, String)> {
        self.skip_ws();
        let start = self.pos;
        let rest = self.rest();
        if rest.starts_with('(') {
            self.pos += 1;
            let e = self.expr()?;
            self.expect(")")?;
            return Ok(e);
        }
        if let Some(after) = rest.strip_prefix('@') {
            let len = after.chars().take_while(|c| c.is_ascii_digit()).count();
            if len == 0 {
                return Err((start, "`@` wants a slot number".to_string()));
            }
            let slot: u32 = after[..len].parse().map_err(|_| (start, "bad slot".to_string()))?;
            self.pos += 1 + len;
            return Ok(FnExpr::Slot(slot));
        }
        if rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let len = rest
                .char_indices()
                .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let text = &rest[..len];
            self.pos += len;
            return text
                .parse::<f64>()
                .map(FnExpr::Num)
                .map_err(|_| (start, format!("bad number `{}`", text)));
        }
        if rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            let len = rest
                .char_indices()
                .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let name = &rest[..len];
            self.pos += len;
            return match name {
                "x" => Ok(FnExpr::X),
                "t" => Ok(FnExpr::T),
                "k" => Ok(FnExpr::K),
                "pi" => Ok(FnExpr::Num(std::f64::consts::PI)),
                "tau" => Ok(FnExpr::Num(std::f64::consts::TAU)),
                "e" => Ok(FnExpr::Num(std::f64::consts::E)),
                _ => {
                    let Some((f, arity)) = Func::by_name(name) else {
                        return Err((start, format!("unknown name `{}` — x, t, k, pi, tau, e, or a function", name)));
                    };
                    self.expect("(")?;
                    let mut args = vec![self.expr()?];
                    while self.eat(",") {
                        args.push(self.expr()?);
                    }
                    self.expect(")")?;
                    if args.len() != arity {
                        return Err((start, format!("`{}` takes {} argument{}", name, arity, if arity == 1 { "" } else { "s" })));
                    }
                    Ok(FnExpr::Call(f, args))
                }
            };
        }
        Err((start, format!("expected a number, a name or `(`, found `{}`", self.rest_head())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(src: &str, x: f64) -> f64 {
        parse(src).unwrap().eval(x, x * 2.0, x)
    }

    #[test]
    fn arithmetic_has_the_usual_precedence() {
        assert_eq!(ev("1 + 2 * 3", 0.0), 7.0);
        assert_eq!(ev("(1 + 2) * 3", 0.0), 9.0);
        assert_eq!(ev("2 ^ 3 ^ 2", 0.0), 512.0);
        assert_eq!(ev("-x ^ 2", 3.0), -9.0);
        assert_eq!(ev("1 - 2 - 3", 0.0), -4.0);
    }

    #[test]
    fn variables_and_functions() {
        assert!((ev("sin(tau * x)", 0.25) - 1.0).abs() < 1e-12);
        assert_eq!(ev("t", 0.5), 1.0);
        assert_eq!(ev("clamp(x, 0, 0.5)", 0.9), 0.5);
        assert_eq!(ev("mix(0, 10, x)", 0.3), 3.0);
        assert_eq!(ev("step(0.5, x)", 0.7), 1.0);
        assert_eq!(ev("wrap(x * 3, 1)", 0.5), 0.5);
        assert_eq!(ev("smoothstep(0, 1, x)", 0.5), 0.5);
    }

    #[test]
    fn errors_say_where() {
        assert_eq!(parse("sin(x").unwrap_err().1, "expected `)`, found ``");
        assert!(parse("foo(x)").unwrap_err().1.starts_with("unknown name `foo`"));
        assert!(parse("min(x)").unwrap_err().1.starts_with("`min` takes 2"));
        assert_eq!(parse("x y").unwrap_err().0, 2);
    }

    #[test]
    fn a_slot_reads_the_table_and_sh_holds_a_level_per_unit() {
        let slot = weresocool_shared::TEST_SLOT_BASE + 9;
        weresocool_shared::ParamTable::global().set(slot, 0.25);
        assert_eq!(ev(&format!("@{slot} * 4"), 0.0), 1.0);
        let a = ev("sh(k)", 3.2);
        let b = ev("sh(k)", 3.9);
        let c = ev("sh(k)", 4.1);
        assert_eq!(a, b, "held across the unit");
        assert_ne!(a, c, "a new level each unit");
        assert!((0.0..1.0).contains(&a));
        // A probability gate: sounds when the draw clears 1 − density.
        assert_eq!(ev("step(1 - 1, sh(k))", 7.0), 1.0, "density 1: always");
        assert_eq!(ev("step(1 - 0, sh(k))", 7.0), 0.0, "density 0: never");
    }

    #[test]
    fn division_by_zero_is_zero_not_a_nan_in_the_audio() {
        assert_eq!(ev("1 / x", 0.0), 0.0);
        assert_eq!(ev("wrap(x, 0)", 0.5), 0.0);
    }
}
