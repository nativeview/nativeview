//! Document identity only. Never resolve a client URI against the server's filesystem.
use std::borrow::Cow;

pub fn key(uri: &str) -> Option<Cow<'_, str>> {
    let (scheme, rest) = uri.split_once(':')?;
    if scheme.is_empty() || rest.is_empty() || uri.chars().any(char::is_control) {
        return None;
    }
    if !scheme.eq_ignore_ascii_case("file") {
        return Some(Cow::Borrowed(uri));
    }
    let (location, suffix) = rest.split_at(rest.find(['?', '#']).unwrap_or(rest.len()));
    let (host, path) = match location.strip_prefix("//") {
        Some(s) => s.split_at(s.find('/')?),
        None => ("", location),
    };
    let host = if host.eq_ignore_ascii_case("localhost") {
        ""
    } else {
        host
    };
    let path = path.strip_prefix('/')?;
    let drive = path
        .get(..1)
        .is_some_and(|s| s.as_bytes()[0].is_ascii_alphabetic())
        && (path[1..].starts_with(':')
            || path
                .get(1..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("%3a")));
    let windows = drive || !host.is_empty();
    let mut parts = Vec::new();
    let mut root = 0;
    for raw in path.split(|c| c == '/' || (windows && c == '\\')) {
        let mut part = segment(raw)?;
        match part.as_str() {
            "" | "." => continue,
            ".." => {
                if parts.len() > root {
                    parts.pop();
                }
                continue;
            }
            _ => {}
        }
        if parts.is_empty() {
            if !host.is_empty() {
                root = 1;
            } else if matches!(part.as_bytes(), [drive, b':'] if drive.is_ascii_alphabetic()) {
                part.make_ascii_uppercase();
                root = 1;
            }
        }
        parts.push(part);
    }
    let mut key = String::with_capacity(uri.len());
    key.push_str("file://");
    key.push_str(host);
    key.make_ascii_lowercase();
    key.push('/');
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            key.push('/');
        }
        key.push_str(part);
    }
    key.push_str(suffix);
    Some(Cow::Owned(key))
}

fn segment(raw: &str) -> Option<String> {
    let mut bytes = raw.bytes();
    let mut output = Vec::with_capacity(raw.len());
    while let Some(mut byte) = bytes.next() {
        if byte == b'%' {
            let hi = char::from(bytes.next()?).to_digit(16)?;
            let lo = char::from(bytes.next()?).to_digit(16)?;
            byte = u8::try_from(hi * 16 + lo).ok()?;
        }
        // Keep escaped separators separate from structural ones, including literal percent.
        match byte {
            0 => return None,
            b'/' => output.extend(b"%2F"),
            b'?' => output.extend(b"%3F"),
            b'#' => output.extend(b"%23"),
            b'%' => output.extend(b"%25"),
            _ => output.push(byte),
        }
    }
    String::from_utf8(output).ok()
}
