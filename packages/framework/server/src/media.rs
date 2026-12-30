//! Shared RFC 9110 media parameters, list grammar and preference ordering.

pub(crate) fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

// A quoted-pair only consumes the following character inside a quoted-string.
fn split_unquoted(input: &str, delimiter: char) -> impl Iterator<Item = &str> {
    let (mut quoted, mut escaped) = (false, false);
    input.split(move |c| {
        if escaped {
            escaped = false;
        } else if c == '\\' && quoted {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if !quoted && c == delimiter {
            return true;
        }
        false
    })
}

fn quoted_string(value: &str) -> bool {
    let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
        return false;
    };
    let mut escaped = false;
    for b in inner.bytes() {
        if b.is_ascii_control() && b != b'\t' {
            return false;
        }
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            return false;
        }
    }
    !escaped
}

// RFC 9110 §5.6.6 permits an empty parameter after a semicolon but no OWS around '='.
fn parameter(raw: &str) -> Option<(&str, &str)> {
    let (key, value) = raw.split_once('=')?;
    (token(key) && (token(value) || quoted_string(value))).then_some((key, value))
}

const OWS: [char; 2] = [' ', '\t'];

#[inline]
fn has_disallowed_control(value: &str) -> bool {
    value.bytes().any(|b| b.is_ascii_control() && b != b'\t')
}

pub(crate) fn is_valid_media_type(value: &str) -> bool {
    if has_disallowed_control(value) {
        return false;
    }
    let mut parts = split_unquoted(value, ';').map(|s| s.trim_matches(OWS));
    let Some(essence) = parts.next() else {
        return false;
    };
    let Some((ty, subtype)) = essence.split_once('/') else {
        return false;
    };
    token(ty) && token(subtype) && parts.all(|s| s.is_empty() || parameter(s).is_some())
}

pub(crate) fn matches_content_type(value: &str, expected: &str) -> bool {
    if has_disallowed_control(value) {
        return false;
    }
    let mut parts = split_unquoted(value, ';').map(|s| s.trim_matches(OWS));
    parts
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case(expected))
        && parts.all(|s| s.is_empty() || parameter(s).is_some())
}

pub(crate) fn accept_ranges(line: &str) -> impl Iterator<Item = (&str, u16)> {
    let valid = !has_disallowed_control(line);
    split_unquoted(if valid { line } else { "" }, ',').filter_map(|range| {
        let mut parts = split_unquoted(range, ';').map(|s| s.trim_matches(OWS));
        let media = parts.next()?;
        if media.is_empty() {
            return None;
        }
        let mut quality = None;
        for param in parts.filter(|s| !s.is_empty()) {
            let (key, value) = parameter(param)?;
            if key.eq_ignore_ascii_case("q") {
                if quality.is_some() {
                    return None;
                }
                quality = Some(parse_rfc9110_qvalue(value)?);
            }
        }
        Some((media, quality.unwrap_or(1000)))
    })
}

#[inline]
pub(crate) fn record_score(slot: &mut Option<(u16, u8)>, q: u16, spec: u8) {
    match *slot {
        None => *slot = Some((q, spec)),
        Some((prev_q, prev_spec)) => {
            if spec > prev_spec || (spec == prev_spec && q > prev_q) {
                *slot = Some((q, spec));
            }
        }
    }
}

pub(crate) fn parse_rfc9110_qvalue(raw: &str) -> Option<u16> {
    let b = raw.as_bytes();
    match b {
        [b'0'] => Some(0),
        [b'1'] => Some(1000),
        [b'0', b'.', frac @ ..] if frac.len() <= 3 && frac.iter().all(u8::is_ascii_digit) => {
            let mut val = 0u16;
            let mut scale = 100u16;
            for &d in frac {
                val += u16::from(d - b'0') * scale;
                scale /= 10;
            }
            Some(val)
        }
        [b'1', b'.', frac @ ..] if frac.len() <= 3 && frac.iter().all(|&d| d == b'0') => Some(1000),
        _ => None,
    }
}
