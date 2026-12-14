use crate::{Error, models::*};
use serde::{
    Deserialize, Deserializer,
    de::{self, DeserializeOwned, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::fmt;

pub(crate) struct Endpoint<T> {
    pub path: &'static str,
    pub mime: &'static str,
    pub method: &'static str,
    marker: std::marker::PhantomData<T>,
}
impl<T> Endpoint<T> {
    pub const fn new(path: &'static str, mime: &'static str, method: &'static str) -> Self {
        Self {
            path,
            mime,
            method,
            marker: std::marker::PhantomData,
        }
    }
}

pub(crate) fn country(raw: &str) -> Result<String, Error> {
    if raw.len() == 2 && raw.bytes().all(|c| c.is_ascii_alphabetic()) {
        Ok(raw.to_ascii_uppercase())
    } else {
        Err(Error::InvalidInput)
    }
}
impl WageringRequest {
    /// Use the API default wagering type. Amounts must use the same currency.
    pub fn new(
        deposit_amount: f64,
        bonus_amount: f64,
        wagering_multiplier: f64,
        slot_rtp_percent: f64,
    ) -> Self {
        Self {
            deposit_amount,
            bonus_amount,
            wagering_multiplier,
            slot_rtp_percent,
            wagering_type: WageringType::BonusOnly,
            extra: Object::new(),
        }
    }
    pub(crate) fn validate(&self) -> Result<(), Error> {
        let base = match self.wagering_type {
            WageringType::BonusOnly => self.bonus_amount,
            WageringType::DepositPlusBonus => self.deposit_amount + self.bonus_amount,
        };
        if ![
            self.deposit_amount,
            self.bonus_amount,
            self.wagering_multiplier,
            self.slot_rtp_percent,
        ]
        .into_iter()
        .all(f64::is_finite)
            || !base.is_finite()
            || !(base * self.wagering_multiplier).is_finite()
            || (self.deposit_amount == 0. && self.bonus_amount == 0.)
            || self.wagering_multiplier <= 0.
            || self.deposit_amount < 0.
            || self.bonus_amount < 0.
            || self.slot_rtp_percent <= 0.
            || self.slot_rtp_percent > 100.
            || self
                .extra
                .keys()
                .any(|k| REQUEST_FIELDS.contains(&k.as_str()))
        {
            return Err(Error::InvalidInput);
        }
        Ok(())
    }
}

pub(crate) fn ensure(valid: bool) -> Result<(), Error> {
    valid.then_some(()).ok_or(Error::Schema)
}
pub(crate) fn object(value: Value) -> Result<Object, Error> {
    if let Value::Object(m) = value {
        Ok(m)
    } else {
        Err(Error::Schema)
    }
}
pub(crate) fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|_| Error::Schema)
}
pub(crate) use crate::decimal::{bound, integer, number};
pub(crate) fn array<T>(
    v: Value,
    max: usize,
    convert: impl Fn(Value) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let Value::Array(items) = v else {
        return Err(Error::Schema);
    };
    ensure(items.len() <= max)?;
    items.into_iter().map(convert).collect()
}
pub(crate) fn uppercase(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|c| c.is_ascii_uppercase())
}
pub(crate) fn source_url(s: &str) -> bool {
    s.strip_prefix("https://").is_some_and(|tail| {
        !tail.is_empty()
            && !tail.starts_with(['/', '?', '#'])
            && !tail.contains(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
    })
}
pub(crate) fn date(s: &str) -> bool {
    if s.len() != 10
        || !s.is_ascii()
        || &s[4..5] != "-"
        || &s[7..8] != "-"
        || ![&s[..4], &s[5..7], &s[8..]]
            .iter()
            .all(|p| p.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        s[..4].parse::<u32>(),
        s[5..7].parse::<u32>(),
        s[8..].parse::<u32>(),
    ) else {
        return false;
    };
    let max = match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    (1..=max).contains(&d)
}

// serde_json's default recursion guard applies to every nested deserialize_any call.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(JsonVisitor).map(Unique)
    }
}
// serde_json's ordinary object keys visit Some, even when escaped. Its
// arbitrary_precision number adapter instead forwards deserialize_option
// to a string visitor. Never infer a number from a user-supplied key name.
enum Key {
    Field(String),
    Number,
}
impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct KeyVisitor;
        impl<'de> Visitor<'de> for KeyVisitor {
            type Value = Key;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON field or number")
            }
            fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Key, D::Error> {
                String::deserialize(d).map(Key::Field)
            }
            fn visit_str<E: de::Error>(self, key: &str) -> Result<Key, E> {
                if key == "$serde_json::private::Number" {
                    Ok(Key::Number)
                } else {
                    Err(E::custom("unexpected number adapter"))
                }
            }
        }
        d.deserialize_option(KeyVisitor)
    }
}
struct JsonVisitor;
impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON with unique object keys")
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        while let Some(Unique(v)) = a.next_element()? {
            out.push(v)
        }
        Ok(Value::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = Object::new();
        while let Some(key) = a.next_key::<Key>()? {
            let Key::Field(k) = key else {
                let literal = a.next_value::<String>()?;
                let n = literal
                    .parse::<serde_json::Number>()
                    .map_err(de::Error::custom)?;
                return Ok(Value::Number(n));
            };
            if out.contains_key(&k) {
                return Err(de::Error::custom("duplicate key"));
            }
            out.insert(k, a.next_value::<Unique>()?.0);
        }
        Ok(Value::Object(out))
    }
}
pub(crate) fn parse<T: TryFrom<Value, Error = Error>>(bytes: &[u8]) -> Result<T, Error> {
    let Unique(v) = serde_json::from_slice(bytes).map_err(|_| Error::InvalidJson)?;
    T::try_from(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar() {
        for valid in ["2024-02-29", "2000-02-29", "2026-04-30"] {
            assert!(date(valid))
        }
        for invalid in [
            "1900-02-29",
            "2026-04-31",
            "2026-00-00",
            "0000-13-01",
            "2026-+1-01",
            "invalid",
        ] {
            assert!(!date(invalid))
        }
    }
    #[test]
    fn patterns() {
        assert!(source_url("https://example.org/?a"));
        assert!(!source_url("https://example.org/a b"));
        assert!(uppercase("US"));
        assert!(!uppercase("Us"));
    }
    #[test]
    fn wagering_default() {
        let r:WageringRequest=parse(br#"{"deposit_amount":1,"bonus_amount":0,"wagering_multiplier":1,"slot_rtp_percent":100,"ext":true}"#).unwrap();
        assert_eq!(r.wagering_type, WageringType::BonusOnly);
        assert_eq!(r.extra["ext"], true);
    }
    #[test]
    fn malformed_utf8() {
        assert_eq!(
            parse::<ProviderItem>(b"{\"k\":\"\xff\"}").unwrap_err(),
            Error::InvalidJson
        );
    }
}
