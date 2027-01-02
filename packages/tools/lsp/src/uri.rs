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
        match part.as_ref() {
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
                part.to_mut().make_ascii_uppercase();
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
        key.push_str(part.as_ref());
    }
    key.push_str(suffix);
    Some(Cow::Owned(key))
}

fn segment(raw: &str) -> Option<Cow<'_, str>> {
    let decoded = nativeview_abi::codec::percent::decode_utf8_no_nul(raw).ok()?;
    if !decoded.contains(['/', '?', '#', '%']) {
        return Some(decoded);
    }
    // Keep escaped separators separate from structural ones, including literal percent.
    let mut output = String::with_capacity(decoded.len() + 4);
    for ch in decoded.chars() {
        match ch {
            '/' => output.push_str("%2F"),
            '?' => output.push_str("%3F"),
            '#' => output.push_str("%23"),
            '%' => output.push_str("%25"),
            _ => output.push(ch),
        }
    }
    Some(Cow::Owned(output))
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn file_uri_keys_normalize_escapes_and_reject_malformed_or_nul() {
        assert_eq!(key("file:///tmp/a%20b/caf%C3%A9.rs").as_deref(), Some("file:///tmp/a b/caf\u{e9}.rs"));
        assert_eq!(key("file:///tmp/a%2Fb%3Fc%23d%25e.rs").as_deref(), Some("file:///tmp/a%2Fb%3Fc%23d%25e.rs"));
        assert_eq!(key("file:///tmp/a+b.rs").as_deref(), Some("file:///tmp/a+b.rs"));
        for bad in [
            "file:///tmp/bad%2",
            "file:///tmp/bad%ZZ.rs",
            "file:///tmp/bad%00.rs",
            "file:///tmp/bad%FF.rs",
        ] {
            assert_eq!(key(bad), None, "{bad:?}");
        }
    }
}
