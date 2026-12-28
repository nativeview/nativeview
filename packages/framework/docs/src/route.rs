//! Normalized, query/anchor-safe documentation route type implementing `nativeview_router::Routable`.

use std::fmt;

use nativeview_mdx::normalize_route;
use nativeview_router::{QueryParams, Routable};

use crate::config::normalize_base_path;

/// Canonical documentation page route (e.g. `"/"`, `"/getting-started/quickstart"`).
///
/// Paths are normalized via [`nativeview_mdx::normalize_route`], stripping query parameters,
/// `#fragment` anchors, and trailing slashes while guaranteeing a leading `'/'`.
///
/// # Examples
///
/// ```rust
/// use nativeview_docs::DocsRoute;
///
/// let route = DocsRoute::new("/guides/routing/#anchors");
/// assert_eq!(route.as_str(), "/guides/routing");
/// assert_eq!(route.href("/docs"), "/docs/guides/routing");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DocsRoute(pub String);

impl Default for DocsRoute {
    fn default() -> Self {
        Self::root()
    }
}

impl DocsRoute {
    /// Root documentation route `"/"`.
    pub fn root() -> Self {
        Self("/".to_string())
    }

    /// Construct a normalized `DocsRoute` from any raw path or URI string.
    pub fn new(raw: impl AsRef<str>) -> Self {
        Self(normalize_route(raw.as_ref()))
    }

    /// Borrow the normalized route path (always starts with `'/'`).
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Format a full `href` with optional deployment `base_path` (e.g. `"/docs/quickstart"`).
    pub fn href(&self, base_path: &str) -> String {
        let norm = normalize_route(&self.0);
        let base = normalize_base_path(base_path);
        if base.is_empty() {
            norm
        } else if norm == "/" {
            base
        } else {
            format!("{base}{norm}")
        }
    }

    /// Parse a link target into an optional internal route and optional heading anchor.
    ///
    /// Returns `None` for external links (`http://`, `https://`, `mailto:`, `tel:`, `data:`).
    pub fn parse_link_target(raw: &str) -> Option<(Option<DocsRoute>, Option<String>)> {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("mailto:")
            || trimmed.starts_with("tel:")
            || trimmed.starts_with("data:")
        {
            return None;
        }
        if let Some(anchor) = trimmed.strip_prefix('#') {
            let clean_anchor = (!anchor.is_empty()).then(|| anchor.to_string());
            return Some((None, clean_anchor));
        }
        if trimmed.starts_with('/') {
            let (path_part, anchor_part) = match trimmed.split_once('#') {
                Some((p, a)) => (p, (!a.is_empty()).then(|| a.to_string())),
                None => (trimmed, None),
            };
            return Some((Some(DocsRoute::new(path_part)), anchor_part));
        }
        None
    }

    /// Parses an `nv://open?route=<percent-encoded-route>` deep link (or plain `/route#anchor`)
    /// into a normalized [`DocsRoute`] and optional heading anchor.
    ///
    /// Returns `None` for unrecognized schemes, missing `route=` parameters, colon-prefixed
    /// pseudo-schemes (such as `javascript:`), or traversal/unsafe paths.
    #[must_use]
    pub fn from_deep_link(raw: &str) -> Option<(Self, Option<String>)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control() || b == b'\\') {
            return None;
        }
        if trimmed.starts_with('/') && !trimmed.starts_with("//") {
            let (path_part, anchor_part) = match trimmed.split_once('#') {
                Some((p, a)) => (p, (!a.is_empty()).then(|| a.to_owned())),
                None => (trimmed, None),
            };
            if has_traversal_segment(path_part) {
                return None;
            }
            return Some((Self::new(path_part), anchor_part));
        }
        let rest = if trimmed.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("nv://")) {
            trimmed.get(5..)?
        } else {
            return None;
        };
        let (host, query_and_frag) = rest.split_once('?')?;
        if !host.trim_end_matches('/').eq_ignore_ascii_case("open") {
            return None;
        }
        let (query, outer_frag) = match query_and_frag.split_once('#') {
            Some((q, f)) => (q, (!f.is_empty()).then(|| f.to_owned())),
            None => (query_and_frag, None),
        };
        let mut route_raw: Option<String> = None;
        let mut anchor_param: Option<String> = None;
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k.eq_ignore_ascii_case("route") && !v.is_empty() {
                    route_raw = percent_decode_str(v);
                } else if k.eq_ignore_ascii_case("anchor") && !v.is_empty() {
                    anchor_param = percent_decode_str(v);
                }
            }
        }
        let decoded = route_raw?;
        let trimmed_route = decoded.trim();
        if !is_safe_internal_route(trimmed_route) {
            return None;
        }
        let (path_part, inner_frag) = match trimmed_route.split_once('#') {
            Some((p, f)) => (p, (!f.is_empty()).then(|| f.to_owned())),
            None => (trimmed_route, None),
        };
        if has_traversal_segment(path_part) {
            return None;
        }
        let anchor = anchor_param.or(inner_frag).or(outer_frag);
        Some((Self::new(path_part), anchor))
    }
}

fn is_safe_internal_route(s: &str) -> bool {
    if s.is_empty()
        || s.starts_with("//")
        || s.contains("://")
        || s.bytes().any(|b| b.is_ascii_control() || b == b'\\')
    {
        return false;
    }
    // Reject pseudo-schemes like `javascript:alert(1)` or `data:text/html,...` (colon before `/`, `?`, `#`).
    let first_sep = s.find(['/', '?', '#']).unwrap_or(s.len());
    !s[..first_sep].contains(':')
}

fn has_traversal_segment(path: &str) -> bool {
    path.split('/').any(|seg| seg == "..")
}

fn percent_decode_str(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)? as u8;
            let lo = (bytes[i + 2] as char).to_digit(16)? as u8;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl fmt::Display for DocsRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for DocsRoute {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for DocsRoute {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl Routable for DocsRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        Some(Self::new(path))
    }

    fn to_path(&self) -> String {
        normalize_route(&self.0)
    }
}
