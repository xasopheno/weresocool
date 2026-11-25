pub mod helpers {
    use num_rational::{Ratio, Rational64};
    use std::str::FromStr;

    /// The most decimal digits a power of ten can have and still fit in an `i64`.
    const MAX_POWER_OF_TEN: u32 = 18;

    fn too_long(written: &str) -> String {
        format!(
            "`{}` has more digits than a number here can hold (it must fit in 64 bits)",
            written
        )
    }

    fn power_of_ten(exponent: u32, written: &str) -> Result<i64, String> {
        if exponent > MAX_POWER_OF_TEN {
            return Err(too_long(written));
        }
        Ok(i64::pow(10, exponent))
    }

    /// A grammar action's answer: the number, or a user error at `location`
    /// in the `location:param:message` shape the parser reports with a line
    /// and a column.
    pub fn number_at<T, V>(
        location: usize,
        number: Result<V, String>,
    ) -> Result<V, lalrpop_util::ParseError<usize, T, String>> {
        number.map_err(|msg| lalrpop_util::ParseError::User {
            error: format!("{}:param:{}", location, msg),
        })
    }

    /// `12`, `-3`.
    pub fn int_from_str(written: &str) -> Result<i64, String> {
        i64::from_str(written).map_err(|_| too_long(written))
    }

    /// `3/2` written as one token.
    pub fn fraction_to_rational(written: &str) -> Result<Rational64, String> {
        let (n, d) = written
            .split_once('/')
            .ok_or_else(|| format!("`{}` is not a fraction", written))?;
        let n = i64::from_str(n).map_err(|_| too_long(written))?;
        let d = i64::from_str(d).map_err(|_| too_long(written))?;
        if d == 0 {
            return Err(format!("`{}` divides by zero", written));
        }
        Ok(Ratio::new(n, d))
    }

    /// `112.999` is 112999/1000.
    pub fn f32_to_rational(float_string: &str) -> Result<Rational64, String> {
        let (_, decimal) = float_string
            .split_once('.')
            .ok_or_else(|| format!("`{}` is not a decimal", float_string))?;
        let den = power_of_ten(decimal.len() as u32, float_string)?;
        let num = i64::from_str(&float_string.replace('.', ""))
            .map_err(|_| too_long(float_string))?;

        Ok(Ratio::new(num, den))
    }

    /// `1.5e3` is 1500, `1.5e-3` is 3/2000.
    pub fn exponential_to_rational(float_string: &str) -> Result<Rational64, String> {
        let (mantissa, exponent) = float_string
            .split_once(['e', 'E'])
            .ok_or_else(|| format!("`{}` has no exponent", float_string))?;
        let mantissa = f32_to_rational(mantissa).map_err(|_| too_long(float_string))?;
        let e = i64::from_str(exponent).map_err(|_| too_long(float_string))?;
        let magnitude = u32::try_from(e.unsigned_abs()).map_err(|_| too_long(float_string))?;
        let scale = power_of_ten(magnitude, float_string)?;

        let (num, den) = if e < 0 {
            (Some(*mantissa.numer()), mantissa.denom().checked_mul(scale))
        } else {
            (mantissa.numer().checked_mul(scale), Some(*mantissa.denom()))
        };
        match (num, den) {
            (Some(num), Some(den)) => Ok(Ratio::new(num, den)),
            _ => Err(too_long(float_string)),
        }
    }

    #[cfg(test)]
    pub mod tests {
        use super::*;

        #[test]
        fn test_float_to_rational() {
            let result = f32_to_rational("112.999").unwrap();
            let expected = Ratio::new(112999, 1000);
            assert_eq!(result, expected);
            assert_eq!(f32_to_rational("-0.5").unwrap(), Ratio::new(-1, 2));
        }

        #[test]
        fn test_exponential_to_rational() {
            assert_eq!(exponential_to_rational("1.5e3").unwrap(), Ratio::new(1500, 1));
            assert_eq!(exponential_to_rational("1.5E+3").unwrap(), Ratio::new(1500, 1));
            assert_eq!(exponential_to_rational("1.5e-3").unwrap(), Ratio::new(3, 2000));
            assert!(exponential_to_rational("1.5e40").is_err());
            assert!(exponential_to_rational("1.5e-40").is_err());
        }

        #[test]
        fn numbers_too_long_to_hold_are_errors() {
            assert!(int_from_str("1234567890123456789012345").is_err());
            assert!(f32_to_rational("0.1234567890123456789012345678901234567890").is_err());
            assert!(fraction_to_rational("3/0").unwrap_err().contains("divides by zero"));
            assert!(fraction_to_rational("1/1234567890123456789012345").is_err());
        }
    }
}
