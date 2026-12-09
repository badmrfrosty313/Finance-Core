//! Exact monetary arithmetic.
//!
//! Policy (see DECISIONS.md, ADR-004):
//! * A [`Money`] value is an `i64` count of the currency's minor units (cents for
//!   USD) plus its [`Currency`]. Binary floating point is never used.
//! * Addition, subtraction and negation are checked; overflow is an error, never a wrap.
//! * Values in different currencies are never combined: every binary operation
//!   returns [`MoneyError::CurrencyMismatch`] instead.
//! * Parsing is exact. Input with more precision than the currency allows is
//!   rejected rather than silently rounded.
//! * Rounding happens only where a caller asks for it, with an explicit
//!   [`RoundingPolicy`]. The default for reporting is half away from zero.
//! * Across the IPC boundary money is serialized as a decimal string with the
//!   currency's exact scale, e.g. `{"amount":"-1234.50","currency":"USD"}`.

use std::fmt;
use std::str::FromStr;

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Serialize, Serializer};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoneyError {
    #[error("unsupported currency code '{0}'")]
    UnsupportedCurrency(String),
    #[error("cannot combine {left} and {right} amounts")]
    CurrencyMismatch { left: Currency, right: Currency },
    #[error("monetary arithmetic overflow")]
    Overflow,
    #[error("invalid monetary amount '{0}'")]
    InvalidAmount(String),
    #[error("amount '{amount}' has more than {scale} decimal places allowed for {currency}")]
    ExcessPrecision {
        amount: String,
        scale: u32,
        currency: Currency,
    },
    #[error("division by zero")]
    DivisionByZero,
    #[error("allocation weights must contain at least one positive weight")]
    InvalidWeights,
}

/// An ISO 4217 currency with its number of minor-unit decimal places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Currency {
    code: [u8; 3],
    minor_units: u32,
}

/// Currencies FinanceCore currently recognizes. Extending this table is a
/// deliberate, reviewed change (ISO 4217 minor units must be correct).
const SUPPORTED: &[(&str, u32)] = &[
    ("USD", 2),
    ("CAD", 2),
    ("EUR", 2),
    ("GBP", 2),
    ("AUD", 2),
    ("CHF", 2),
    ("JPY", 0),
];

impl Currency {
    pub const USD: Currency = Currency {
        code: *b"USD",
        minor_units: 2,
    };

    pub fn from_code(code: &str) -> Result<Currency, MoneyError> {
        SUPPORTED
            .iter()
            .find(|(c, _)| *c == code)
            .map(|(c, units)| {
                let bytes = c.as_bytes();
                Currency {
                    code: [bytes[0], bytes[1], bytes[2]],
                    minor_units: *units,
                }
            })
            .ok_or_else(|| MoneyError::UnsupportedCurrency(code.to_owned()))
    }

    pub fn code(&self) -> &str {
        // Codes come only from the ASCII table above.
        std::str::from_utf8(&self.code).unwrap_or("???")
    }

    pub fn minor_units(&self) -> u32 {
        self.minor_units
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// How to resolve a value that falls between two representable amounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoundingPolicy {
    /// 0.005 -> 0.01, -0.005 -> -0.01. Default for financial reporting.
    #[default]
    HalfAwayFromZero,
    /// Banker's rounding: 0.005 -> 0.00, 0.015 -> 0.02.
    HalfEven,
}

impl RoundingPolicy {
    fn strategy(self) -> RoundingStrategy {
        match self {
            RoundingPolicy::HalfAwayFromZero => RoundingStrategy::MidpointAwayFromZero,
            RoundingPolicy::HalfEven => RoundingStrategy::MidpointNearestEven,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Money {
    minor: i64,
    currency: Currency,
}

impl Money {
    pub fn from_minor(minor: i64, currency: Currency) -> Money {
        Money { minor, currency }
    }

    pub fn zero(currency: Currency) -> Money {
        Money::from_minor(0, currency)
    }

    pub fn minor(&self) -> i64 {
        self.minor
    }

    pub fn currency(&self) -> Currency {
        self.currency
    }

    pub fn is_zero(&self) -> bool {
        self.minor == 0
    }

    pub fn is_negative(&self) -> bool {
        self.minor < 0
    }

    pub fn is_positive(&self) -> bool {
        self.minor > 0
    }

    /// Parse a plain decimal string such as `"-1234.5"` exactly.
    ///
    /// Accepted: optional leading `-`, ASCII digits, optional `.` and digits.
    /// Rejected: grouping separators, currency symbols, exponents, whitespace,
    /// and any value with more precision than the currency allows.
    pub fn parse(text: &str, currency: Currency) -> Result<Money, MoneyError> {
        let invalid = || MoneyError::InvalidAmount(text.to_owned());
        let digits = text.strip_prefix('-').unwrap_or(text);
        let (whole, frac) = match digits.split_once('.') {
            Some((w, f)) => (w, Some(f)),
            None => (digits, None),
        };
        let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !all_digits(whole) || frac.is_some_and(|f| !all_digits(f)) || text.len() > 40 {
            return Err(invalid());
        }
        let value = Decimal::from_str_exact(text).map_err(|_| invalid())?;
        Money::from_decimal_exact(value, currency).map_err(|err| match err {
            MoneyError::ExcessPrecision {
                scale, currency, ..
            } => MoneyError::ExcessPrecision {
                amount: text.to_owned(),
                scale,
                currency,
            },
            other => other,
        })
    }

    /// Convert a decimal that must be exactly representable in minor units.
    pub fn from_decimal_exact(value: Decimal, currency: Currency) -> Result<Money, MoneyError> {
        if value.normalize().scale() > currency.minor_units {
            return Err(MoneyError::ExcessPrecision {
                amount: value.to_string(),
                scale: currency.minor_units,
                currency,
            });
        }
        Money::decimal_to_minor(value, currency)
    }

    /// Convert a decimal to money, rounding to the currency's scale by `policy`.
    pub fn from_decimal_rounded(
        value: Decimal,
        currency: Currency,
        policy: RoundingPolicy,
    ) -> Result<Money, MoneyError> {
        let rounded = value.round_dp_with_strategy(currency.minor_units, policy.strategy());
        Money::decimal_to_minor(rounded, currency)
    }

    fn decimal_to_minor(value: Decimal, currency: Currency) -> Result<Money, MoneyError> {
        let factor = Decimal::from(10_i64.pow(currency.minor_units));
        let minor = value
            .checked_mul(factor)
            .ok_or(MoneyError::Overflow)?
            .to_i64()
            .ok_or(MoneyError::Overflow)?;
        Ok(Money { minor, currency })
    }

    /// Exact decimal value with the currency's scale (e.g. 1050 USD minor -> 10.50).
    pub fn to_decimal(&self) -> Decimal {
        Decimal::new(self.minor, self.currency.minor_units)
    }

    fn same_currency(&self, other: &Money) -> Result<(), MoneyError> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(MoneyError::CurrencyMismatch {
                left: self.currency,
                right: other.currency,
            })
        }
    }

    pub fn checked_add(self, other: Money) -> Result<Money, MoneyError> {
        self.same_currency(&other)?;
        let minor = self
            .minor
            .checked_add(other.minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Money { minor, ..self })
    }

    pub fn checked_sub(self, other: Money) -> Result<Money, MoneyError> {
        self.same_currency(&other)?;
        let minor = self
            .minor
            .checked_sub(other.minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Money { minor, ..self })
    }

    pub fn checked_neg(self) -> Result<Money, MoneyError> {
        let minor = self.minor.checked_neg().ok_or(MoneyError::Overflow)?;
        Ok(Money { minor, ..self })
    }

    pub fn checked_abs(self) -> Result<Money, MoneyError> {
        let minor = self.minor.checked_abs().ok_or(MoneyError::Overflow)?;
        Ok(Money { minor, ..self })
    }

    /// Multiply by an exact decimal factor (e.g. a 24% benefit rate) and round.
    pub fn mul_decimal(self, factor: Decimal, policy: RoundingPolicy) -> Result<Money, MoneyError> {
        let product = self
            .to_decimal()
            .checked_mul(factor)
            .ok_or(MoneyError::Overflow)?;
        Money::from_decimal_rounded(product, self.currency, policy)
    }

    /// Sum amounts that must all be in `currency`. An empty iterator yields zero.
    pub fn sum<I>(currency: Currency, amounts: I) -> Result<Money, MoneyError>
    where
        I: IntoIterator<Item = Money>,
    {
        amounts
            .into_iter()
            .try_fold(Money::zero(currency), |acc, m| acc.checked_add(m))
    }

    /// Split this amount in proportion to `weights` so the parts sum exactly
    /// to the original (largest-remainder method; ties go to earlier weights).
    pub fn allocate(self, weights: &[u64]) -> Result<Vec<Money>, MoneyError> {
        let total_weight: u128 = weights.iter().map(|w| u128::from(*w)).sum();
        if total_weight == 0 {
            return Err(MoneyError::InvalidWeights);
        }
        let amount = i128::from(self.minor);
        let magnitude = amount.unsigned_abs();
        let sign: i128 = if amount < 0 { -1 } else { 1 };
        let mut parts: Vec<u128> = Vec::with_capacity(weights.len());
        let mut remainders: Vec<(usize, u128)> = Vec::with_capacity(weights.len());
        for (index, weight) in weights.iter().enumerate() {
            let product = magnitude
                .checked_mul(u128::from(*weight))
                .ok_or(MoneyError::Overflow)?;
            parts.push(product / total_weight);
            remainders.push((index, product % total_weight));
        }
        let allocated: u128 = parts.iter().sum();
        let mut leftover = magnitude - allocated;
        remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (index, _) in remainders {
            if leftover == 0 {
                break;
            }
            if let Some(part) = parts.get_mut(index) {
                *part += 1;
                leftover -= 1;
            }
        }
        parts
            .into_iter()
            .map(|part| {
                let signed = i128::try_from(part).map_err(|_| MoneyError::Overflow)? * sign;
                let minor = i64::try_from(signed).map_err(|_| MoneyError::Overflow)?;
                Ok(Money::from_minor(minor, self.currency))
            })
            .collect()
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_decimal())
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            amount: String,
            currency: &'a str,
        }
        Wire {
            amount: self.to_string(),
            currency: self.currency.code(),
        }
        .serialize(serializer)
    }
}

/// `numerator / denominator * 100`, rounded to `decimal_places`.
/// Returns `Ok(None)` when the denominator is zero (a percentage is undefined).
pub fn percent_of(
    numerator: Money,
    denominator: Money,
    decimal_places: u32,
    policy: RoundingPolicy,
) -> Result<Option<Decimal>, MoneyError> {
    numerator.same_currency(&denominator)?;
    if denominator.is_zero() {
        return Ok(None);
    }
    let ratio = Decimal::from(numerator.minor)
        .checked_div(Decimal::from(denominator.minor))
        .ok_or(MoneyError::DivisionByZero)?;
    let percent = ratio
        .checked_mul(Decimal::ONE_HUNDRED)
        .ok_or(MoneyError::Overflow)?;
    Ok(Some(
        percent.round_dp_with_strategy(decimal_places, policy.strategy()),
    ))
}

/// Parse a decimal factor such as `"0.24"` from trusted, compile-time inputs.
pub fn decimal(text: &str) -> Result<Decimal, MoneyError> {
    Decimal::from_str(text).map_err(|_| MoneyError::InvalidAmount(text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(text: &str) -> Money {
        Money::parse(text, Currency::USD).expect("valid amount")
    }

    #[test]
    fn parses_exact_amounts() {
        assert_eq!(usd("1234.56").minor(), 123_456);
        assert_eq!(usd("-0.01").minor(), -1);
        assert_eq!(usd("0").minor(), 0);
        assert_eq!(usd("10.5").minor(), 1_050);
        assert_eq!(usd("10.500").minor(), 1_050, "trailing zeros are exact");
    }

    #[test]
    fn rejects_excess_precision_instead_of_rounding() {
        let err = Money::parse("10.005", Currency::USD).unwrap_err();
        assert!(matches!(err, MoneyError::ExcessPrecision { scale: 2, .. }));
        let jpy = Currency::from_code("JPY").unwrap();
        assert!(Money::parse("100.5", jpy).is_err());
        assert_eq!(Money::parse("100", jpy).unwrap().minor(), 100);
    }

    #[test]
    fn rejects_malformed_input() {
        for bad in [
            "", "-", ".", "1.", ".5", "1,000.00", "$5", "1e3", " 5", "5 ", "--1", "1_000", "NaN",
            "+5",
        ] {
            assert!(
                Money::parse(bad, Currency::USD).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn display_preserves_scale_and_sign() {
        assert_eq!(Money::from_minor(5, Currency::USD).to_string(), "0.05");
        assert_eq!(Money::from_minor(-5, Currency::USD).to_string(), "-0.05");
        assert_eq!(
            Money::from_minor(-123_456, Currency::USD).to_string(),
            "-1234.56"
        );
        assert_eq!(Money::from_minor(100, Currency::USD).to_string(), "1.00");
    }

    #[test]
    fn serializes_as_decimal_string() {
        let json = serde_json::to_string(&Money::from_minor(-123_450, Currency::USD)).unwrap();
        assert_eq!(json, r#"{"amount":"-1234.50","currency":"USD"}"#);
    }

    #[test]
    fn negative_value_arithmetic() {
        let a = usd("-100.25");
        let b = usd("40.30");
        assert_eq!(a.checked_add(b).unwrap(), usd("-59.95"));
        assert_eq!(a.checked_sub(b).unwrap(), usd("-140.55"));
        assert_eq!(a.checked_neg().unwrap(), usd("100.25"));
        assert_eq!(a.checked_abs().unwrap(), usd("100.25"));
    }

    #[test]
    fn rounding_boundaries_half_away_from_zero() {
        let p = RoundingPolicy::HalfAwayFromZero;
        let c = Currency::USD;
        let r = |s: &str| Money::from_decimal_rounded(decimal(s).unwrap(), c, p).unwrap();
        assert_eq!(r("0.005").minor(), 1);
        assert_eq!(r("0.0049999").minor(), 0);
        assert_eq!(r("-0.005").minor(), -1);
        assert_eq!(r("2.675").minor(), 268);
        assert_eq!(r("-2.675").minor(), -268);
    }

    #[test]
    fn rounding_boundaries_half_even() {
        let p = RoundingPolicy::HalfEven;
        let c = Currency::USD;
        let r = |s: &str| Money::from_decimal_rounded(decimal(s).unwrap(), c, p).unwrap();
        assert_eq!(r("0.005").minor(), 0);
        assert_eq!(r("0.015").minor(), 2);
        assert_eq!(r("0.025").minor(), 2);
        assert_eq!(r("-0.015").minor(), -2);
    }

    #[test]
    fn large_values_and_overflow() {
        let max = Money::from_minor(i64::MAX, Currency::USD);
        assert_eq!(max.to_string(), "92233720368547758.07");
        assert_eq!(
            max.checked_add(Money::from_minor(1, Currency::USD)),
            Err(MoneyError::Overflow)
        );
        let min = Money::from_minor(i64::MIN, Currency::USD);
        assert_eq!(min.checked_neg(), Err(MoneyError::Overflow));
        assert_eq!(
            min.checked_sub(Money::from_minor(1, Currency::USD)),
            Err(MoneyError::Overflow)
        );
        assert_eq!(usd("92233720368547758.07"), max);
        assert_eq!(
            Money::parse("92233720368547758.08", Currency::USD),
            Err(MoneyError::Overflow)
        );
        // One trillion dollars round-trips exactly.
        let trillion = usd("1000000000000.00");
        assert_eq!(trillion.minor(), 100_000_000_000_000);
        assert_eq!(trillion.to_string(), "1000000000000.00");
    }

    #[test]
    fn never_combines_currencies() {
        let eur = Money::parse("1.00", Currency::from_code("EUR").unwrap()).unwrap();
        let err = usd("1.00").checked_add(eur).unwrap_err();
        assert!(matches!(err, MoneyError::CurrencyMismatch { .. }));
        assert!(usd("1.00").checked_sub(eur).is_err());
        assert!(Money::sum(Currency::USD, [usd("1.00"), eur]).is_err());
        assert!(percent_of(usd("1.00"), eur, 2, RoundingPolicy::default()).is_err());
        assert!(Currency::from_code("usd").is_err());
        assert!(Currency::from_code("XYZ").is_err());
    }

    #[test]
    fn arithmetic_consistency() {
        // Classic float failure: 0.1 + 0.2 must equal 0.3 exactly.
        assert_eq!(usd("0.10").checked_add(usd("0.20")).unwrap(), usd("0.30"));
        // Adding a cent one million times is exact.
        let total = Money::sum(Currency::USD, std::iter::repeat_n(usd("0.01"), 1_000_000)).unwrap();
        assert_eq!(total, usd("10000.00"));
        // (a + b) - b == a, and addition commutes.
        let a = usd("-98765.43");
        let b = usd("12345.67");
        assert_eq!(a.checked_add(b).unwrap().checked_sub(b).unwrap(), a);
        assert_eq!(a.checked_add(b).unwrap(), b.checked_add(a).unwrap());
    }

    #[test]
    fn allocation_sums_exactly() {
        let parts = usd("100.00").allocate(&[1, 1, 1]).unwrap();
        assert_eq!(parts, vec![usd("33.34"), usd("33.33"), usd("33.33")]);
        let parts = usd("-100.00").allocate(&[1, 1, 1]).unwrap();
        assert_eq!(parts, vec![usd("-33.34"), usd("-33.33"), usd("-33.33")]);
        let parts = usd("0.05").allocate(&[30, 70]).unwrap();
        assert_eq!(
            Money::sum(Currency::USD, parts.clone()).unwrap(),
            usd("0.05")
        );
        // 1.5 and 3.5 cents: equal remainders, so the tie goes to the first weight.
        assert_eq!(parts, vec![usd("0.02"), usd("0.03")]);
        assert_eq!(
            usd("1.00").allocate(&[0, 0]),
            Err(MoneyError::InvalidWeights)
        );
        let big = Money::from_minor(i64::MAX, Currency::USD)
            .allocate(&[1, 2])
            .unwrap();
        assert_eq!(Money::sum(Currency::USD, big).unwrap().minor(), i64::MAX);
    }

    #[test]
    fn multiply_by_rate_rounds_explicitly() {
        let salary = usd("18333.33");
        let benefits = salary
            .mul_decimal(decimal("0.24").unwrap(), RoundingPolicy::HalfAwayFromZero)
            .unwrap();
        assert_eq!(benefits, usd("4400.00")); // 4399.9992 -> 4400.00
    }

    #[test]
    fn percent_of_handles_zero_and_negative() {
        let p = RoundingPolicy::HalfAwayFromZero;
        assert_eq!(percent_of(usd("5.00"), usd("0.00"), 2, p).unwrap(), None);
        assert_eq!(
            percent_of(usd("1.00"), usd("3.00"), 2, p).unwrap(),
            Some(decimal("33.33").unwrap())
        );
        assert_eq!(
            percent_of(usd("-2.00"), usd("3.00"), 1, p).unwrap(),
            Some(decimal("-66.7").unwrap())
        );
    }
}
