// Canonical decimal digits and decimal point position. No powers of ten
// are materialized. Saturated exponents exceed all supported nonzero ranges.
use crate::Error;
use serde_json::Value;
use std::cmp::Ordering;

struct Decimal<'a> {
    sign: i8,
    digits: &'a str,
    point: i64,
}

impl<'a> Decimal<'a> {
    fn new(text: &'a str) -> Self {
        let unsigned = text.trim_start_matches('-');
        let (mantissa, exponent) = unsigned.split_once(['E', 'e']).unwrap_or((unsigned, "0"));
        let magnitude = exponent
            .trim_start_matches(['+', '-'])
            .bytes()
            .fold(0i64, |n, b| {
                n.saturating_mul(10)
                    .saturating_add(i64::from(b.saturating_sub(b'0')))
            });
        let exp = if exponent.starts_with('-') {
            -magnitude
        } else {
            magnitude
        };
        let digits = mantissa.trim_matches(['0', '.']);
        let sign = if digits.is_empty() {
            0
        } else if text.starts_with('-') {
            -1
        } else {
            1
        };
        let before = mantissa.find('.').unwrap_or(mantissa.len());
        let leading = mantissa
            .bytes()
            .take_while(|&b| b == b'0' || b == b'.')
            .filter(|&b| b == b'0')
            .count();
        let point = exp.saturating_add(before as i64 - leading as i64);
        Self {
            sign,
            digits,
            point,
        }
    }
    fn significant(&self) -> impl Iterator<Item = u8> + '_ {
        self.digits.bytes().filter(|&b| b != b'.')
    }
    fn compare(&self, other: &Self) -> Ordering {
        match self.sign.cmp(&other.sign) {
            Ordering::Equal if self.sign != 0 => {
                let order = self
                    .point
                    .cmp(&other.point)
                    .then_with(|| self.significant().cmp(other.significant()));
                if self.sign < 0 {
                    order.reverse()
                } else {
                    order
                }
            }
            order => order,
        }
    }
}
fn literal(value: &Value) -> Result<&str, Error> {
    value
        .as_number()
        .map(serde_json::Number::as_str)
        .ok_or(Error::Schema)
}
pub(crate) fn bound(value: &Value, limit: &str, allowed: &[Ordering]) -> Result<(), Error> {
    let order = Decimal::new(literal(value)?).compare(&Decimal::new(limit));
    allowed.contains(&order).then_some(()).ok_or(Error::Schema)
}
pub(crate) fn integer(value: Value) -> Result<i64, Error> {
    let d = Decimal::new(literal(&value)?);
    if d.sign == 0 {
        return Ok(0);
    }
    if !(1..=19).contains(&d.point) {
        return Err(Error::Schema);
    }
    let mut digits = d.significant();
    let mut n = 0i64;
    for _ in 0..d.point {
        let digit = digits.next().unwrap_or(b'0') - b'0';
        n = n
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(d.sign) * i64::from(digit)))
            .ok_or(Error::Schema)?;
    }
    if digits.next().is_some() {
        return Err(Error::Schema);
    }
    Ok(n)
}
pub(crate) fn number(value: Value) -> Result<f64, Error> {
    let text = literal(&value)?;
    let d = Decimal::new(text);
    if d.sign == 0 {
        return Ok(0.);
    }
    if !(-323..=309).contains(&d.point) {
        return Err(Error::Schema);
    }
    let n = text.parse::<f64>().map_err(|_| Error::Schema)?;
    if n.is_finite() && n != 0. {
        Ok(n)
    } else {
        Err(Error::Schema)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Ordering::*;
    #[test]
    fn fractional_bounds_before_rounding() {
        for (orders, expected) in [
            (&[Greater, Equal][..], [false, true, true]),
            (&[Less, Equal][..], [true, true, false]),
            (&[Greater][..], [false, false, true]),
            (&[Less][..], [true, false, false]),
        ] {
            for (text, ok) in [
                "0.49999999999999999999999",
                "50e-2",
                "0.50000000000000000000001",
            ]
            .into_iter()
            .zip(expected)
            {
                let value = serde_json::from_str(text).unwrap();
                assert_eq!(bound(&value, "0.5", orders).is_ok(), ok);
            }
        }
        for (n, cmp) in [("-2", Less), ("-1.00", Equal), ("0", Greater)] {
            let v = serde_json::from_str(n).unwrap();
            bound(&v, "-1", &[cmp]).unwrap();
            integer(v).unwrap();
        }
    }
}
