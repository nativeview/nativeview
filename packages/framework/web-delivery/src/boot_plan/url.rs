//! Canonical origin URL normalization shared by `PreconnectOrigin` and `early_start`.

use crate::manifest::{contains_header_control_chars, escape_attr};

pub(crate) fn escape_script_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn format_nonce_attr(script_nonce: Option<&str>) -> String {
    match script_nonce
        .filter(|s| !s.chars().any(char::is_control))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(nonce) => format!(" nonce=\"{}\"", escape_attr(nonce)),
        None => String::new(),
    }
}

pub(crate) fn normalize_origin_url(raw: &str) -> Option<String> {
    if contains_header_control_chars(raw) {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (scheme_raw, rest) = trimmed.split_once("://")?;
    let (scheme, default_port) = if scheme_raw.eq_ignore_ascii_case("http")
        || scheme_raw.eq_ignore_ascii_case("ws")
    {
        ("http", 80u16)
    } else if scheme_raw.eq_ignore_ascii_case("https") || scheme_raw.eq_ignore_ascii_case("wss") {
        ("https", 443u16)
    } else {
        return None;
    };

    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty()
        || authority.bytes().any(|b| {
            b <= 0x20
                || b >= 0x7f
                || matches!(b, b'@' | b'<' | b'>' | b'"' | b'\'' | b'\\' | b',' | b';')
        })
    {
        return None;
    }

    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let ipv6_inner = &after_open[..close];
        let addr = ipv6_inner.parse::<std::net::Ipv6Addr>().ok()?;
        let host = format!("[{addr}]");
        let rem = &after_open[close + 1..];
        let port = parse_optional_port(rem)?;
        (host, port)
    } else {
        let (host_raw, port_rem) = match authority.find(':') {
            Some(idx) => (&authority[..idx], &authority[idx..]),
            None => (authority, ""),
        };
        if host_raw.is_empty()
            || host_raw.starts_with('.')
            || host_raw.starts_with('-')
            || host_raw.ends_with('-')
            || host_raw.contains("..")
            || !host_raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        {
            return None;
        }
        let port = parse_optional_port(port_rem)?;
        #[expect(clippy::disallowed_methods, reason = "an origin is written in lower case")]
        let host = host_raw.to_ascii_lowercase();
        (host, port)
    };

    match port {
        Some(p) if p != default_port => Some(format!("{scheme}://{host}:{p}")),
        _ => Some(format!("{scheme}://{host}")),
    }
}

fn parse_optional_port(rem: &str) -> Option<Option<u16>> {
    if rem.is_empty() {
        return Some(None);
    }
    let digits = rem.strip_prefix(':')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = digits.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some(Some(port))
}
