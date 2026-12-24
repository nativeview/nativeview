//! Type-safe [`Routable`] trait and pattern matching/formatting runtime for [`crate::define_routes!`].

use std::fmt::Debug;

use nativeview_view::KeepAlive;

use crate::query::{percent_decode, percent_encode_into, split_uri, QueryParams};

/// Implemented by route enums to bidirectionally convert between typed Rust variants and URI paths.
pub trait Routable: Clone + PartialEq + Eq + Debug + 'static {
    /// Parses a normalized path (without `?query`/`#fragment`) and its [`QueryParams`] into a route.
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self>;

    /// Serializes this route back into its canonical path (including query/fragment if any).
    fn to_path(&self) -> String;

    /// Optional static human-readable title for accessibility and native navigation bars.
    fn title(&self) -> Option<&'static str> {
        None
    }

    /// Optional static route pattern (e.g. `"/issues/:id"`) for route parameter inspection.
    fn route_pattern(&self) -> Option<&'static str> {
        None
    }

    /// How the outlet retains this route when navigating away (defaults to
    /// [`KeepAlive::Inherit`]: the outlet's [`crate::RetentionPolicy`] decides).
    fn keep_alive(&self) -> KeepAlive {
        KeepAlive::Inherit
    }

    /// Optional WASM split chunk ID declared for this route variant via
    /// `#[route("...", split = "<chunk_id>")]` in [`crate::define_routes!`].
    ///
    /// Returns `None` for routes that stay in the Primary bundle.
    fn split_chunk_id(&self) -> Option<&'static str> {
        None
    }

    /// Number of nested views this route shows: `1`, plus the levels of a `#[nest]` field.
    fn levels(&self) -> usize {
        1
    }

    /// Number of leading levels at which `self` and `other` show the same view.
    ///
    /// The path identifies a view; query parameters and the fragment are its state. A level stays
    /// mounted while it is shared, so `/projects/7/a?sel=1` and `/projects/7/a?sel=2` share every
    /// level and only readers of `sel` update.
    fn shared_levels(&self, other: &Self) -> usize {
        __private::shares_path(self, other)
    }

    /// Convenience helper parsing a full relative URI (`"/issues/42?tab=comments#top"`).
    fn parse_uri(uri: &str) -> Option<Self> {
        let (path, query) = QueryParams::from_uri(uri).ok()?;
        Self::parse_path(path, &query)
    }
}

/// Normalizes a URI path: requires leading `'/'`, collapses a single trailing `'/'` (except `"/"`),
/// and rejects empty strings or empty interior segments (`"//"`).
///
/// # Examples
///
/// ```rust
/// use nativeview_router::normalize_path;
///
/// assert_eq!(normalize_path("/docs/guide/").as_deref(), Some("/docs/guide"));
/// assert_eq!(normalize_path("/docs//guide/"), None);
/// ```
pub fn normalize_path(path: &str) -> Option<String> {
    let trimmed = strip_normalized_bounds(path)?;
    if trimmed.is_empty() {
        return Some("/".to_owned());
    }
    if trimmed.split('/').any(str::is_empty) {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() + 1);
    out.push('/');
    out.push_str(trimmed);
    Some(out)
}

#[inline]
fn strip_normalized_bounds(path: &str) -> Option<&str> {
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() {
        return Some("");
    }
    let trimmed = rest.strip_suffix('/').unwrap_or(rest);
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed)
}

/// Internal runtime helpers used by [`crate::define_routes!`]. Not part of the semver-stable API.
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Captured dynamic path parameters from a matched pattern.
    #[derive(Debug, Default)]
    pub struct RouteMatch {
        params: Vec<(&'static str, String)>,
        rest: String,
    }

    impl RouteMatch {
        /// Undecoded path below the pattern's trailing `*wildcard`, for a nested route.
        #[inline]
        pub fn rest(&self) -> &str {
            &self.rest
        }

        #[inline]
        pub fn get(&self, name: &str) -> Option<&str> {
            self.params
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.as_str())
        }

        #[inline]
        pub fn params(&self) -> &[(&'static str, String)] {
            &self.params
        }
    }

    /// Matches `pattern` (supporting static segments, `:param`, and trailing `*wildcard`) against
    /// `path`, performing strict RFC 3986 percent-decoding on every segment. A wildcard with nothing
    /// left to match has no value.
    pub fn match_route_pattern(pattern: &'static str, path: &str) -> Option<RouteMatch> {
        let pat_body = strip_normalized_bounds(pattern)?;
        let path_body = strip_normalized_bounds(path)?;

        if !path_body.is_empty() && path_body.split('/').any(str::is_empty) {
            return None;
        }

        let mut pat_iter = (!pat_body.is_empty()).then(|| pat_body.split('/'));
        let mut path_iter = (!path_body.is_empty()).then(|| path_body.split('/'));
        let mut params = Vec::new();

        loop {
            match pat_iter.as_mut().and_then(Iterator::next) {
                None => {
                    if path_iter.as_mut().and_then(Iterator::next).is_some() {
                        return None;
                    }
                    return Some(RouteMatch { params, rest: String::new() });
                }
                Some(pseg) if pseg.starts_with('*') => {
                    if pat_iter.as_mut().and_then(Iterator::next).is_some() {
                        return None;
                    }
                    let name = &pseg[1..];
                    if name.is_empty() {
                        return None;
                    }
                    let mut rest = String::from("/");
                    let mut joined = String::new();
                    for seg in path_iter.into_iter().flatten() {
                        if rest.len() > 1 {
                            rest.push('/');
                            joined.push('/');
                        }
                        rest.push_str(seg);
                        joined.push_str(&percent_decode(seg).ok()?);
                    }
                    if !joined.is_empty() {
                        params.push((name, joined));
                    }
                    return Some(RouteMatch { params, rest });
                }
                Some(pseg) if pseg.starts_with(':') => {
                    let name = &pseg[1..];
                    if name.is_empty() {
                        return None;
                    }
                    let raw = path_iter.as_mut().and_then(Iterator::next)?;
                    let decoded = percent_decode(raw).ok()?.into_owned();
                    params.push((name, decoded));
                }
                Some(static_seg) => {
                    let raw = path_iter.as_mut().and_then(Iterator::next)?;
                    let decoded = percent_decode(raw).ok()?;
                    if decoded != static_seg {
                        return None;
                    }
                }
            }
        }
    }

    /// `1` when both routes have the same path, `0` otherwise.
    pub fn shares_path<R: Routable>(a: &R, b: &R) -> usize {
        usize::from(a == b || split_uri(&a.to_path()).path == split_uri(&b.to_path()).path)
    }

    /// Shared levels of two routes of the same variant with nested routes `an` and `bn`.
    pub fn shared_nested_levels<R: Routable, N: Routable>(a: &R, an: &N, b: &R, bn: &N) -> usize {
        fn own_path<'a>(full: &'a str, nested: &str) -> &'a str {
            let full = split_uri(full).path;
            let nested = split_uri(nested).path.trim_end_matches('/');
            full.strip_suffix(nested).unwrap_or(full).trim_end_matches('/')
        }
        if own_path(&a.to_path(), &an.to_path()) == own_path(&b.to_path(), &bn.to_path()) {
            1 + an.shared_levels(bn)
        } else {
            0
        }
    }

    /// Formats a route pattern with percent-encoded `:param` / `*wildcard` values and optional
    /// query parameters + `#fragment`. `rest` is the already encoded path of a nested route.
    pub fn format_route_pattern(
        pattern: &str,
        params: &[(&str, String)],
        rest: &str,
        query: &QueryParams,
    ) -> String {
        let pat_body = strip_normalized_bounds(pattern).unwrap_or("");
        let mut path = String::with_capacity(pattern.len() + 16);
        if pat_body.is_empty() {
            path.push('/');
        } else {
            for seg in pat_body.split('/') {
                if let Some(name) = seg.strip_prefix('*') {
                    if let Some((_, val)) = params.iter().find(|(k, _)| *k == name) {
                        for part in val.split('/').filter(|p| !p.is_empty()) {
                            path.push('/');
                            percent_encode_into(part, &mut path);
                        }
                    }
                    path.push_str(rest.trim_end_matches('/'));
                } else if let Some(name) = seg.strip_prefix(':') {
                    path.push('/');
                    if let Some((_, val)) = params.iter().find(|(k, _)| *k == name) {
                        percent_encode_into(val, &mut path);
                    }
                } else {
                    path.push('/');
                    path.push_str(seg);
                }
            }
            if path.is_empty() {
                path.push('/');
            }
        }
        query.append_to_path(&path)
    }
}
