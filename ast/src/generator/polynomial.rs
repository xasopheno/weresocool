//! Coefficient list for generator `Coefs::Poly`.
//!
//! Replaces the `polynomials` crate, of which only `new`, `push` and `eval`
//! were used. Coefficients are stored lowest degree first, and `eval`
//! follows the same summation order as the crate did so results are
//! bit-identical for `Rational64`.

use std::ops::{AddAssign, Mul, MulAssign};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Polynomial<T>(Vec<T>);

impl<T> Polynomial<T> {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    /// Append the coefficient for the next higher power of `x`.
    pub fn push(&mut self, coefficient: T) {
        self.0.push(coefficient);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn coefficients(&self) -> &[T] {
        &self.0
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
}

impl<T> Polynomial<T>
where
    T: AddAssign + Copy,
{
    /// `c0 + c1*x + c2*x^2 + ...`; `None` when there are no coefficients.
    pub fn eval<X>(&self, x: X) -> Option<T>
    where
        X: MulAssign + Mul<T, Output = T> + Copy,
    {
        let mut coefficients = self.0.iter().copied();
        let mut result = coefficients.next()?;
        let mut power = x;
        for c in coefficients {
            result += power * c;
            power *= x;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_rational::Rational64;

    #[test]
    fn evaluates_lowest_degree_first() {
        let mut p = Polynomial::new();
        p.push(Rational64::new(1, 1));
        p.push(Rational64::new(2, 1));
        p.push(Rational64::new(3, 1));
        // 1 + 2x + 3x^2 at x = 1/2 = 1 + 1 + 3/4
        assert_eq!(p.eval(Rational64::new(1, 2)), Some(Rational64::new(11, 4)));
    }

    #[test]
    fn empty_polynomial_has_no_value() {
        let p: Polynomial<Rational64> = Polynomial::new();
        assert_eq!(p.eval(Rational64::new(1, 1)), None);
    }
}
