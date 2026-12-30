// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Exact fractions, so positions and sizes never go through floating point.
//!
//! Always held in lowest terms; the bottom number is 1 to 2^32. In JSON a
//! value is text: `"1920"` or `"2973/2"`. Decimals, a leading `+`, spaces and
//! a missing bottom number (`"1/"`) are refused.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

/// Largest allowed bottom number.
pub const MAX_DENOMINATOR: u64 = 1 << 32;

/// Why a fraction was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RationalError {
    /// Not of the form `-?digits` or `-?digits/digits`.
    #[error("not a whole number or a fraction written as \"n/d\": {0:?}")]
    Syntax(String),
    /// The bottom number was 0.
    #[error("the bottom number of a fraction cannot be 0")]
    ZeroDenominator,
    /// The bottom number was above 2^32.
    #[error("the bottom number of a fraction is at most 2^32")]
    DenominatorTooLarge,
    /// The top number does not fit a signed 64-bit number.
    #[error("the top number of a fraction does not fit 64 bits")]
    NumeratorOutOfRange,
}

/// An exact fraction in lowest terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rational {
    num: i64,
    den: u64,
}

pub(crate) fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rational {
    /// Builds `num/den`, reduced to lowest terms. `den` must be 1 to 2^32.
    pub fn new(num: i64, den: u64) -> Result<Self, RationalError> {
        if den == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        if den > MAX_DENOMINATOR {
            return Err(RationalError::DenominatorTooLarge);
        }
        let g = gcd(u128::from(num.unsigned_abs()), u128::from(den)).max(1);
        // `g` divides `den`, which fits u64, and divides |num|, so both
        // quotients fit; the signed one fits because |num| <= 2^63 and, when
        // it is exactly 2^63, `num` was i64::MIN so the quotient re-negates.
        let den = (u128::from(den) / g) as u64;
        let mag = u128::from(num.unsigned_abs()) / g;
        let num = if num < 0 {
            // mag <= 2^63; i128 holds it, and it fits i64 after negation.
            (-(mag as i128)) as i64
        } else {
            mag as i64
        };
        Ok(Self { num, den })
    }

    /// A whole number.
    pub fn from_integer(value: i64) -> Self {
        Self { num: value, den: 1 }
    }

    /// Top number (lowest terms).
    pub fn numerator(&self) -> i64 {
        self.num
    }

    /// Bottom number (lowest terms), 1 to 2^32.
    pub fn denominator(&self) -> u64 {
        self.den
    }

    /// True when above zero.
    pub fn is_positive(&self) -> bool {
        self.num > 0
    }

    /// True when the magnitude is at most `limit` (which must not be negative).
    pub fn abs_at_most(&self, limit: i64) -> bool {
        i128::from(self.num).abs() <= i128::from(limit) * i128::from(self.den)
    }

    /// True when at most the whole number `limit`.
    pub fn at_most(&self, limit: i64) -> bool {
        i128::from(self.num) <= i128::from(limit) * i128::from(self.den)
    }

    /// Compares `self + other` with `rhs`, or `None` if the sum cannot be
    /// worked out without overflow (never for validated documents).
    pub(crate) fn cmp_sum(&self, other: &Rational, rhs: &Rational) -> Option<Ordering> {
        let a = i128::from(self.num).checked_mul(i128::from(other.den))?;
        let b = i128::from(other.num).checked_mul(i128::from(self.den))?;
        let top = a.checked_add(b)?;
        let left = top.checked_mul(i128::from(rhs.den))?;
        let right = i128::from(rhs.num)
            .checked_mul(i128::from(self.den))?
            .checked_mul(i128::from(other.den))?;
        Some(left.cmp(&right))
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        // Cross-multiplication in i128: |num| <= 2^63 and den <= 2^32, so
        // each product is below 2^96 and cannot overflow.
        let l = i128::from(self.num) * i128::from(other.den);
        let r = i128::from(other.num) * i128::from(self.den);
        l.cmp(&r)
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

impl FromStr for Rational {
    type Err = RationalError;

    fn from_str(s: &str) -> Result<Self, RationalError> {
        let syntax = || RationalError::Syntax(s.chars().take(64).collect());
        let (top, bottom) = match s.split_once('/') {
            Some((t, b)) => (t, Some(b)),
            None => (s, None),
        };
        let top_digits = top.strip_prefix('-').unwrap_or(top);
        if !digits(top_digits) {
            return Err(syntax());
        }
        let num: i64 = top
            .parse()
            .map_err(|_| RationalError::NumeratorOutOfRange)?;
        let den: u64 = match bottom {
            None => 1,
            Some(b) => {
                if !digits(b) {
                    return Err(syntax());
                }
                // Too many digits for u64 is certainly above 2^32.
                b.parse().map_err(|_| RationalError::DenominatorTooLarge)?
            }
        };
        Rational::new(num, den)
    }
}

impl TryFrom<String> for Rational {
    type Error = RationalError;
    fn try_from(value: String) -> Result<Self, RationalError> {
        value.parse()
    }
}

impl From<Rational> for String {
    fn from(r: Rational) -> String {
        r.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduces_and_prints() {
        let r = Rational::new(6, 4).unwrap();
        assert_eq!((r.numerator(), r.denominator()), (3, 2));
        assert_eq!(r.to_string(), "3/2");
        assert_eq!(Rational::new(0, 7).unwrap(), Rational::from_integer(0));
        assert_eq!(Rational::new(-4, 2).unwrap().to_string(), "-2");
        assert_eq!(
            Rational::new(i64::MIN, 2).unwrap().numerator(),
            i64::MIN / 2
        );
        assert_eq!(Rational::new(i64::MIN, 1).unwrap().numerator(), i64::MIN);
    }

    #[test]
    fn refuses_bad_bottoms() {
        assert_eq!(Rational::new(1, 0), Err(RationalError::ZeroDenominator));
        assert_eq!(
            Rational::new(1, MAX_DENOMINATOR + 1),
            Err(RationalError::DenominatorTooLarge)
        );
        assert!(Rational::new(1, MAX_DENOMINATOR).is_ok());
        assert!("1/0".parse::<Rational>().is_err());
        assert!("1/-2".parse::<Rational>().is_err());
        assert!("1/4294967297".parse::<Rational>().is_err());
        assert!("1/99999999999999999999999".parse::<Rational>().is_err());
    }

    #[test]
    fn orders_extremes_without_overflow() {
        let min = Rational::from_integer(i64::MIN);
        let max = Rational::from_integer(i64::MAX);
        assert!(min < max);
        assert!(max > min);
        let tiny = Rational::new(i64::MAX, MAX_DENOMINATOR).unwrap();
        assert!(tiny < max);
        assert!(Rational::new(1, 3).unwrap() < Rational::new(1, 2).unwrap());
        assert_eq!(
            Rational::new(2, 4)
                .unwrap()
                .cmp(&Rational::new(1, 2).unwrap()),
            Ordering::Equal
        );
    }

    #[test]
    fn text_there_and_back() {
        for t in [
            "1920",
            "2973/2",
            "-5",
            "-1/3",
            "0",
            "9223372036854775807",
            "-9223372036854775808",
        ] {
            let r: Rational = t.parse().unwrap();
            assert_eq!(r.to_string(), t);
            let j = serde_json::to_string(&r).unwrap();
            assert_eq!(serde_json::from_str::<Rational>(&j).unwrap(), r);
        }
        assert_eq!("2/4".parse::<Rational>().unwrap().to_string(), "1/2");
    }

    #[test]
    fn refuses_other_spellings() {
        for t in [
            "1.5",
            "+1",
            " 1",
            "1 ",
            "1/",
            "/2",
            "",
            "-",
            "1/2/3",
            "1e3",
            "0x10",
            "--1",
            "9223372036854775808",
        ] {
            assert!(t.parse::<Rational>().is_err(), "{t:?} should be refused");
        }
        assert!(serde_json::from_str::<Rational>("1920").is_err());
    }

    #[test]
    fn helpers() {
        assert!(Rational::new(1, 2).unwrap().is_positive());
        assert!(!Rational::from_integer(0).is_positive());
        assert!(Rational::new(-3, 2).unwrap().abs_at_most(2));
        assert!(!Rational::new(-5, 2).unwrap().abs_at_most(2));
        assert!(Rational::from_integer(5).at_most(5));
        assert!(!Rational::new(11, 2).unwrap().at_most(5));
    }
}
