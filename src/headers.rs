use crate::Error;
use reqwest::header::{CONTENT_ENCODING, CONTENT_TYPE, HeaderMap};
use std::collections::BTreeSet;

pub(crate) fn validate(headers: &HeaderMap, expected: &str) -> Result<(), Error> {
    let bad = Error::UnexpectedContentType;
    let mut types = headers.get_all(CONTENT_TYPE).iter();
    let raw = types.next().ok_or(bad)?.to_str().map_err(|_| bad)?;
    if types.next().is_some() || !media_type(raw, expected) {
        return Err(bad);
    }
    let mut codes = headers.get_all(CONTENT_ENCODING).iter();
    if let Some(code) = codes.next() {
        if !code.as_bytes().eq_ignore_ascii_case(b"identity") || codes.next().is_some() {
            return Err(bad);
        }
    }
    Ok(())
}

fn token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_|~".contains(&b) || b == 96
}
fn take_token(s: &str) -> (&str, &str) {
    s.split_at(s.bytes().take_while(|&b| token(b)).count())
}

// Parse ASCII token / quoted-string parameters, including quoted separators.
fn media_type(raw: &str, expected: &str) -> bool {
    let (essence, mut rest) = raw.split_at(raw.find(';').unwrap_or(raw.len()));
    if !essence.trim().eq_ignore_ascii_case(expected) {
        return false;
    }
    let mut names = BTreeSet::new();
    while let Some(tail) = rest.strip_prefix(';') {
        let (name, tail) = take_token(tail.trim_start());
        if name.is_empty() || !names.insert(name.to_ascii_lowercase()) {
            return false;
        }
        let Some(tail) = tail.strip_prefix('=') else {
            return false;
        };
        let value;
        if let Some(quoted) = tail.strip_prefix('"') {
            let mut data = String::new();
            let mut chars = quoted.chars();
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => {
                        if let Some(c) = chars.next() {
                            data.push(c)
                        } else {
                            return false;
                        }
                    }
                    Some(c) => data.push(c),
                    None => return false,
                }
            }
            value = data;
            rest = chars.as_str();
        } else {
            let (v, next) = take_token(tail);
            if v.is_empty() {
                return false;
            }
            value = v.to_owned();
            rest = next;
        }
        if name.eq_ignore_ascii_case("charset") && !value.eq_ignore_ascii_case("utf-8") {
            return false;
        }
        rest = rest.trim_start();
    }
    rest.is_empty()
}
