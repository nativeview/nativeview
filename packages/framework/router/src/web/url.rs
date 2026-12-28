//! Pure URL, `base_path`, origin, and `#anchor` helpers backing [`super::WebHistoryAdapter`].

use std::borrow::Cow;

use crate::query::{percent_decode, split_uri};
use crate::route::{normalize_path, Routable};

use super::{HistoryBackend, WebHistoryAdapter};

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

/// Writes every percent escape of `href` that does not decode as the literal text it is read as
/// (`100%` becomes `100%25`).
pub(super) fn repair_escapes(href: &str) -> Cow<'_, str> {
    if !href.contains('%') || percent_decode(href).is_ok() {
        return Cow::Borrowed(href);
    }
    let bytes = href.as_bytes();
    let is_escape = |i: usize| {
        bytes[i] == b'%'
            && bytes.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
    };
    let mut out = String::with_capacity(href.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let end = href[i..].find('%').map_or(href.len(), |n| i + n);
            out.push_str(&href[i..end]);
            i = end;
        } else if is_escape(i) {
            // Escapes of one character stand together, so a whole run decodes or none of it does.
            let mut end = i;
            while end < bytes.len() && is_escape(end) {
                end += 3;
            }
            let run = &href[i..end];
            if percent_decode(run).is_ok() {
                out.push_str(run);
            } else {
                out.push_str(&run.replace('%', "%25"));
            }
            i = end;
        } else {
            out.push_str("%25");
            i += 1;
        }
    }
    Cow::Owned(out)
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

#[inline]
fn has_forbidden_url_chars(input: &str) -> bool {
    input
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
}

#[inline]
fn is_valid_ipv6_literal(inner: &str) -> bool {
    !inner.is_empty()
        && inner.contains(':')
        && inner
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
}

#[inline]
fn is_valid_reg_name_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('.')
        && !host.starts_with('-')
        && !host.ends_with('-')
        && !host.contains("..")
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

pub(super) fn parse_origin(url: &str) -> Option<(&str, &str, u16)> {
    if has_forbidden_url_chars(url) {
        return None;
    }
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
    let parse_port = |raw: &str| -> Option<u16> {
        (!raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()))
            .then(|| raw.parse::<u16>().ok())
            .flatten()
    };
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']')?;
        let inner = &authority[1..end];
        if !is_valid_ipv6_literal(inner) {
            return None;
        }
        let rest = &authority[end + 1..];
        let port = if rest.is_empty() {
            default_port
        } else {
            parse_port(rest.strip_prefix(':')?)?
        };
        (&authority[..=end], port)
    } else if authority.contains(['[', ']']) {
        return None;
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if !is_valid_reg_name_host(h) {
            return None;
        }
        (h, parse_port(p)?)
    } else {
        if !is_valid_reg_name_host(authority) {
            return None;
        }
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

/// Returns `true` if `href` is a safe absolute `http://` or `https://` URL without embedded
/// credentials, whitespace (ASCII or Unicode), backslashes, or control characters.
///
/// Explicitly rejects dangerous schemes (`javascript:`, `vbscript:`, `data:`, `blob:`, `file:`)
/// and relative paths.
pub fn is_safe_external_url(href: &str) -> bool {
    !href.is_empty() && !has_forbidden_url_chars(href) && parse_origin(href).is_some()
}

/// Returns `true` if `href` targets the same origin as `active_origin`.
///
/// Relative paths (without a scheme and not protocol-relative `//`) are same-origin once checked
/// free of control characters, whitespace, and backslashes. Protocol-relative (`//host/...`) and
/// absolute `http(s)://` URLs are compared by scheme, case-insensitive host, and effective port.
/// Dangerous schemes (`javascript:`, `vbscript:`, `data:`, etc.) and credentialed URLs always
/// return `false`.
pub fn is_same_origin(href: &str, active_origin: &str) -> bool {
    if href.is_empty() || has_forbidden_url_chars(href) {
        return false;
    }
    let Some((scheme, _, _)) = parse_origin(active_origin) else {
        return false;
    };
    if let Some(after_slashes) = href.strip_prefix("//") {
        return extract_same_origin_relative(&format!("{scheme}://{after_slashes}"), active_origin)
            .is_some();
    }
    if leading_scheme(href).is_some() {
        return extract_same_origin_relative(href, active_origin).is_some();
    }
    true
}

/// Validates `href` as a safe external HTTP(S) URL, optionally resolving protocol-relative URLs
/// (`//host/...`) against `active_origin` and rejecting same-origin targets when `active_origin`
/// is supplied.
pub fn sanitize_external_url(href: &str, active_origin: Option<&str>) -> Option<String> {
    if href.is_empty() || has_forbidden_url_chars(href) {
        return None;
    }
    let url = if href.starts_with("//") {
        let origin = active_origin?;
        let (scheme, _, _) = parse_origin(origin)?;
        format!("{scheme}:{href}")
    } else {
        href.to_owned()
    };
    if !is_safe_external_url(&url) {
        return None;
    }
    if let Some(origin) = active_origin
        && extract_same_origin_relative(&url, origin).is_some()
    {
        return None;
    }
    Some(url)
}

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Returns `true` when `href` resolves to the same origin as the active backend origin.
    pub fn is_same_origin(&self, href: &str) -> bool {
        self.backend
            .origin()
            .is_some_and(|origin| is_same_origin(href, &origin))
    }

    /// A complete HTTP(S) address outside the current origin. Relative links,
    /// credentials and non-web schemes are never handed off.
    pub fn cross_origin_url(&self, href: &str) -> Option<String> {
        let origin = self.backend.origin()?;
        sanitize_external_url(href, Some(&origin))
    }

    /// Opens an external HTTP(S) address through the host's linking service.
    pub fn open_cross_origin(
        &self,
        href: &str,
        host: &impl nativeview_linking::LinkingBackend,
    ) -> bool {
        self.cross_origin_url(href)
            .is_some_and(|url| host.open_url(&url).is_ok())
    }

    /// Navigates to a validated cross-origin HTTP(S) URL via [`HistoryBackend::navigate_external`].
    /// Rejects same-origin links, relative paths, credentials, and dangerous schemes
    /// (`javascript:`, `vbscript:`, `data:`, etc.).
    pub fn navigate_external(&mut self, href: &str) -> bool {
        let Some(url) = self.cross_origin_url(href) else {
            return false;
        };
        self.backend.navigate_external(&url)
    }
}
