//! Pure URL, `base_path`, origin, and `#anchor` helpers backing [`super::WebHistoryAdapter`].

use crate::query::{percent_decode, percent_encode_into, split_uri};
use crate::route::normalize_path;

/// Normalizes a deployment `base_path` into `""` (root) or `"/seg1/seg2"` (no trailing slash).
pub fn normalize_base_path(raw: &str) -> String {
    let mut out = String::new();
    for seg in raw.trim().split('/').filter(|s| !s.is_empty()) {
        out.push('/');
        out.push_str(seg);
    }
    out
}

pub(super) fn extract_relative_part(href: &str) -> &str {
    if let Some(scheme) = leading_scheme(href)
        && let Some(after) = href[scheme.len()..].strip_prefix("://")
    {
        return after.find(['/', '?', '#']).map_or("/", |idx| &after[idx..]);
    }
    href
}

pub(super) fn reassemble_uri(
    path: &str,
    raw_query: Option<&str>,
    raw_fragment: Option<&str>,
) -> String {
    let mut out = String::with_capacity(
        path.len()
            + raw_query.map_or(0, |q| q.len() + 1)
            + raw_fragment.map_or(0, |f| f.len() + 1),
    );
    out.push_str(path);
    if let Some(q) = raw_query {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = raw_fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

pub(super) fn strip_base_from_relative(base_path: &str, relative: &str) -> Option<String> {
    let parts = split_uri(relative);
    let normalized = normalize_path(if parts.path.is_empty() { "/" } else { parts.path })?;
    let app_path: &str = if base_path.is_empty() {
        &normalized
    } else if normalized == base_path {
        "/"
    } else if let Some(rest) = normalized.strip_prefix(base_path)
        && rest.starts_with('/')
    {
        rest
    } else {
        return None;
    };
    Some(reassemble_uri(app_path, parts.raw_query, parts.raw_fragment))
}

pub(super) fn decode_anchor_from_href(href: &str) -> Option<String> {
    let raw = split_uri(extract_relative_part(href)).raw_fragment?;
    if raw.is_empty() {
        return None;
    }
    let decoded = percent_decode(raw).ok()?;
    (!decoded.is_empty()).then(|| decoded.into_owned())
}

pub(super) fn append_or_replace_anchor(mut url: String, anchor: Option<&str>) -> String {
    if let Some(hash_idx) = url.find('#') {
        if anchor.is_some() {
            url.truncate(hash_idx);
        } else {
            return url;
        }
    }
    if let Some(clean) = anchor
        .map(|a| a.strip_prefix('#').unwrap_or(a))
        .filter(|a| !a.is_empty())
    {
        url.push('#');
        percent_encode_into(clean, &mut url);
    }
    url
}

pub(super) fn leading_scheme(input: &str) -> Option<&str> {
    let colon = input.find(':')?;
    if input[..colon].contains(['/', '?', '#']) {
        return None;
    }
    let scheme = &input[..colon];
    let mut bytes = scheme.bytes();
    if !bytes.next()?.is_ascii_alphabetic() {
        return None;
    }
    bytes
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        .then_some(scheme)
}

pub(super) fn parse_origin(url: &str) -> Option<(&str, &str, u16)> {
    let scheme_raw = leading_scheme(url)?;
    let after = url[scheme_raw.len()..].strip_prefix("://")?;
    let (scheme, default_port) = if scheme_raw.eq_ignore_ascii_case("http") {
        ("http", 80u16)
    } else if scheme_raw.eq_ignore_ascii_case("https") {
        ("https", 443u16)
    } else {
        return None;
    };
    let authority = &after[..after.find(['/', '?', '#']).unwrap_or(after.len())];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(end) = authority.rfind(']') {
        if !authority.starts_with('[') {
            return None;
        }
        let rest = &authority[end + 1..];
        let port = if rest.is_empty() {
            default_port
        } else {
            rest.strip_prefix(':')?.parse().ok()?
        };
        (&authority[..=end], port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.is_empty() {
            return None;
        }
        (h, p.parse().ok()?)
    } else {
        (authority, default_port)
    };
    Some((scheme, host, port))
}

pub(super) fn extract_same_origin_relative(href: &str, active_origin: &str) -> Option<String> {
    let (hs, hh, hp) = parse_origin(href)?;
    let (as_, ah, ap) = parse_origin(active_origin)?;
    if hs != as_ || hp != ap || !hh.eq_ignore_ascii_case(ah) {
        return None;
    }
    let rel = extract_relative_part(href);
    Some(if rel.starts_with('/') {
        rel.to_owned()
    } else {
        format!("/{rel}")
    })
}

pub(super) fn resolve_relative_reference(current_path: &str, relative: &str) -> String {
    let parts = split_uri(relative);
    let base_dir = current_path
        .rfind('/')
        .map_or("/", |idx| &current_path[..=idx]);
    let combined = format!("{base_dir}{}", parts.path);
    let mut stack: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            s => stack.push(s),
        }
    }
    let path = if stack.is_empty() {
        "/".to_owned()
    } else {
        format!("/{}", stack.join("/"))
    };
    reassemble_uri(&path, parts.raw_query, parts.raw_fragment)
}
