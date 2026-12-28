//! HTTP protocol helpers for persistent layout regions (`X-NV-Persist` / `data-nv-persist`).
//!
//! When the browser performs a progressive soft navigation, it advertises currently mounted
//! `[data-nv-persist="<key>"]` regions in the `X-NV-Persist` request header. Servers can detect
//! those keys via [`persisted_region_keys`] / [`has_persisted_region`], emit lightweight reuse
//! placeholders via [`persist_reuse_placeholder_html`], and protect intermediate HTTP caches by
//! calling [`append_vary_persist`].

use http::header::VARY;
use http::{HeaderMap, HeaderValue};

/// Lowercase HTTP request header name advertising active persisted region keys.
pub const X_NV_PERSIST_HEADER: &str = "x-nv-persist";

/// Canonical `Vary` token name for [`X_NV_PERSIST_HEADER`].
pub const X_NV_PERSIST_VARY: &str = "X-NV-Persist";

/// HTML attribute identifying a layout region preserved across progressive soft navigations.
pub const DATA_NV_PERSIST_ATTR: &str = "data-nv-persist";

/// HTML boolean attribute marking a server-emitted reuse stub for an already-mounted region.
pub const DATA_NV_PERSIST_REUSE_ATTR: &str = "data-nv-persist-reuse";

/// Optional HTML attribute on a persisted region stub naming the active navigation href.
pub const DATA_NV_ACTIVE_HREF_ATTR: &str = "data-nv-active-href";

/// Maximum number of deduplicated persisted region keys accepted per request.
pub const MAX_PERSISTED_REGION_KEYS: usize = 32;

/// Maximum byte length of a single persisted region key.
pub const MAX_PERSISTED_REGION_KEY_LEN: usize = 64;

#[inline]
fn is_valid_region_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_PERSISTED_REGION_KEY_LEN
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'))
}

/// Parses safe ASCII persisted region keys from all `X-NV-Persist` header values.
///
/// Comma-separated tokens are trimmed, filtered to `[A-Za-z0-9:_-]` of length `1..=64`,
/// deduplicated preserving first-seen order, and capped at [`MAX_PERSISTED_REGION_KEYS`] (`32`).
#[must_use]
pub fn persisted_region_keys(headers: &HeaderMap) -> Vec<String> {
    let mut keys = Vec::new();
    for raw in headers.get_all(X_NV_PERSIST_HEADER) {
        let Ok(value) = raw.to_str() else {
            continue;
        };
        for part in value.split(',') {
            let trimmed = part.trim();
            if !is_valid_region_key(trimmed) {
                continue;
            }
            if !keys.iter().any(|existing: &String| existing == trimmed) {
                keys.push(trimmed.to_owned());
                if keys.len() >= MAX_PERSISTED_REGION_KEYS {
                    return keys;
                }
            }
        }
    }
    keys
}

/// Returns `true` when `key` is a valid persisted region key present within the accepted
/// [`persisted_region_keys`] set on `headers`.
#[must_use]
pub fn has_persisted_region(headers: &HeaderMap, key: &str) -> bool {
    let trimmed = key.trim();
    if !is_valid_region_key(trimmed) {
        return false;
    }
    persisted_region_keys(headers)
        .iter()
        .any(|existing| existing == trimmed)
}

fn push_html_attr_escaped(val: &str, out: &mut String) {
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\0' => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
}

/// Emits an empty reuse placeholder `<div>` instructing the soft-navigation runtime to transplant
/// the already-mounted `[data-nv-persist="<key>"]` subtree from the outgoing document.
///
/// Both `key` and the optional `active_href` are HTML-attribute-escaped.
#[must_use]
pub fn persist_reuse_placeholder_html(key: &str, active_href: Option<&str>) -> String {
    let mut out = String::with_capacity(
        key.len() + active_href.map_or(0, |h| h.len() + 24) + 56,
    );
    out.push_str("<div ");
    out.push_str(DATA_NV_PERSIST_ATTR);
    out.push_str("=\"");
    push_html_attr_escaped(key, &mut out);
    out.push_str("\" ");
    out.push_str(DATA_NV_PERSIST_REUSE_ATTR);
    out.push_str("=\"\"");
    if let Some(href) = active_href {
        out.push(' ');
        out.push_str(DATA_NV_ACTIVE_HREF_ATTR);
        out.push_str("=\"");
        push_html_attr_escaped(href, &mut out);
        out.push('"');
    }
    out.push_str("></div>");
    out
}

/// Idempotently appends `X-NV-Persist` to the HTTP `Vary` header while preserving all existing
/// `Vary` tokens (such as `Accept-Encoding` or `Cookie`).
pub fn append_vary_persist(headers: &mut HeaderMap) {
    let mut tokens: Vec<String> = Vec::new();
    for raw in headers.get_all(VARY) {
        let Ok(value) = raw.to_str() else {
            continue;
        };
        for part in value.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == "*" {
                return;
            }
            if trimmed.eq_ignore_ascii_case(X_NV_PERSIST_VARY) {
                return;
            }
            if !tokens
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(trimmed))
            {
                tokens.push(trimmed.to_owned());
            }
        }
    }
    if tokens.is_empty() {
        headers.insert(VARY, HeaderValue::from_static(X_NV_PERSIST_VARY));
        return;
    }
    tokens.push(X_NV_PERSIST_VARY.to_owned());
    let combined = tokens.join(", ");
    if let Ok(val) = HeaderValue::from_str(&combined) {
        headers.insert(VARY, val);
    }
}

#[cfg(test)]
mod tests {
    use http::{HeaderMap, HeaderValue, header::VARY};

    use super::*;

    #[test]
    fn parses_sanitizes_deduplicates_and_caps_persisted_region_keys() {
        let mut headers = HeaderMap::new();
        headers.append(
            X_NV_PERSIST_HEADER,
            HeaderValue::from_static(" nav-rail , top_bar:v2 , , bad key , nav-rail , ../escape "),
        );
        headers.append(
            X_NV_PERSIST_HEADER,
            HeaderValue::from_static("footer-1, <script>, ok:1_2-3"),
        );

        let keys = persisted_region_keys(&headers);
        assert_eq!(keys, vec!["nav-rail", "top_bar:v2", "footer-1", "ok:1_2-3"]);
        assert!(has_persisted_region(&headers, "nav-rail"));
        assert!(has_persisted_region(&headers, "top_bar:v2"));
        assert!(!has_persisted_region(&headers, "bad key"));
        assert!(!has_persisted_region(&headers, "missing"));

        // Overlong key (> 64 bytes) is rejected; exact 64 bytes is accepted.
        let exact_64 = "a".repeat(64);
        let over_65 = "b".repeat(65);
        let mut len_headers = HeaderMap::new();
        len_headers.insert(
            X_NV_PERSIST_HEADER,
            HeaderValue::from_str(&format!("{exact_64},{over_65}")).expect("hdr"),
        );
        assert_eq!(persisted_region_keys(&len_headers), vec![exact_64]);

        // Cap at 32 unique keys.
        let many: Vec<String> = (0..40).map(|i| format!("region-{i}")).collect();
        let mut cap_headers = HeaderMap::new();
        cap_headers.insert(
            X_NV_PERSIST_HEADER,
            HeaderValue::from_str(&many.join(",")).expect("hdr"),
        );
        let capped = persisted_region_keys(&cap_headers);
        assert_eq!(capped.len(), 32);
        assert_eq!(capped[0], "region-0");
        assert_eq!(capped[31], "region-31");
        assert!(has_persisted_region(&cap_headers, "region-31"));
        assert!(!has_persisted_region(&cap_headers, "region-32"));
    }

    #[test]
    fn placeholder_html_escapes_key_and_active_href() {
        assert_eq!(
            persist_reuse_placeholder_html("nav-rail", None),
            r#"<div data-nv-persist="nav-rail" data-nv-persist-reuse=""></div>"#
        );
        assert_eq!(
            persist_reuse_placeholder_html("nav-rail", Some("/docs/getting-started?tab=1&v=2")),
            r#"<div data-nv-persist="nav-rail" data-nv-persist-reuse="" data-nv-active-href="/docs/getting-started?tab=1&amp;v=2"></div>"#
        );
        assert_eq!(
            persist_reuse_placeholder_html("x\"><script>", Some("/p?a=\"1\"&b='<x>'")),
            "<div data-nv-persist=\"x&quot;&gt;&lt;script&gt;\" data-nv-persist-reuse=\"\" data-nv-active-href=\"/p?a=&quot;1&quot;&amp;b=&#39;&lt;x&gt;&#39;\"></div>"
        );
    }

    #[test]
    fn append_vary_persist_is_idempotent_and_preserves_existing_tokens() {
        let mut empty = HeaderMap::new();
        append_vary_persist(&mut empty);
        assert_eq!(empty.get(VARY).unwrap(), "X-NV-Persist");
        append_vary_persist(&mut empty);
        assert_eq!(empty.get(VARY).unwrap(), "X-NV-Persist");

        let mut existing = HeaderMap::new();
        existing.insert(VARY, HeaderValue::from_static("Accept-Encoding, Cookie"));
        append_vary_persist(&mut existing);
        assert_eq!(
            existing.get(VARY).unwrap(),
            "Accept-Encoding, Cookie, X-NV-Persist"
        );
        append_vary_persist(&mut existing);
        assert_eq!(
            existing.get(VARY).unwrap(),
            "Accept-Encoding, Cookie, X-NV-Persist"
        );

        // Case-insensitive duplicate check.
        let mut lower = HeaderMap::new();
        lower.insert(VARY, HeaderValue::from_static("accept-encoding, x-nv-persist"));
        append_vary_persist(&mut lower);
        assert_eq!(lower.get(VARY).unwrap(), "accept-encoding, x-nv-persist");

        // Wildcard Vary stays `*`.
        let mut star = HeaderMap::new();
        star.insert(VARY, HeaderValue::from_static("*"));
        append_vary_persist(&mut star);
        assert_eq!(star.get(VARY).unwrap(), "*");
    }
}
