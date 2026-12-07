//! Inline-code symbol auto-linking and full-text API search over [`ApiIndex`].

use crate::api::{ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember};

/// Resolved inline-code API link pointing at a documented item (or specific member anchor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApiLink<'a> {
    /// Owning crate metadata.
    pub krate: &'a ApiCrate,
    /// Target top-level API item.
    pub item: &'a ApiItem,
    /// Optional member when the code span named `Type::member` (e.g. `CameraResizeMode::Cover`).
    pub member: Option<&'a ApiMember>,
    /// Canonical content route (e.g. `"/api/nativeview-view/macro.view"`).
    pub route: String,
    /// Optional heading anchor inside `route` (e.g. `"method.take_photo"`).
    pub anchor: Option<String>,
    /// Formatted Rust signature to display in quick-doc hover cards.
    pub signature: &'a str,
    /// Concise doc summary to display in quick-doc hover cards.
    pub summary: &'a str,
    /// Qualified Rust path shown in the hover card header.
    pub display_path: String,
}

/// Ranked API hit returned by [`ApiIndex::search`] for unified `⌘K` search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSearchHit<'a> {
    /// Owning crate metadata.
    pub krate: &'a ApiCrate,
    /// Matching API item.
    pub item: &'a ApiItem,
    /// Optional matching member.
    pub member: Option<&'a ApiMember>,
    /// Canonical content route.
    pub route: String,
    /// Optional member anchor.
    pub anchor: Option<String>,
    /// Display title shown in the search modal.
    pub title: String,
    /// Subtitle / summary snippet.
    pub summary: &'a str,
    /// Relevance score (higher is better).
    pub score: u32,
}

/// Canonical crate priority when multiple workspace crates re-export the same unqualified symbol.
const CANONICAL_CRATE_PRIORITY: &[&str] = &[
    "nativeview-view",
    "nativeview-app",
    "nativeview-ui",
    "nativeview-reactive",
    "nativeview-style",
    "nativeview-store",
    "nativeview-tables",
    "nativeview-abi",
    "nativeview",
];

/// Generic Rust keywords, stdlib types, and feature flags that must never be auto-linked.
const IGNORED_IDENTIFIERS: &[&str] = &[
    "true", "false", "self", "Self", "crate", "super", "pub", "fn", "let", "mut", "ref", "impl",
    "trait", "struct", "enum", "mod", "use", "type", "const", "static", "async", "await", "move",
    "where", "match", "if", "else", "for", "in", "loop", "while", "return", "break", "continue",
    "Option", "Result", "Some", "None", "Ok", "Err", "Vec", "String", "Box", "Arc", "Rc", "str",
    "bool", "usize", "isize", "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "f32",
    "f64", "char", "spec", "native", "serde", "default", "main", "lib", "docs", "test", "tests",
    "build", "check", "dev", "index", "mod", "src", "out", "id", "name", "fit", "width", "height",
];

impl ApiIndex {
    /// Resolve an inline code span (such as `"view!"`, `"use_direct_host()"`,
    /// `"CameraPreviewTable"`, `"DirectCameraClient::take_photo"`, or
    /// `"nativeview_camera::CameraResizeMode"`) to its documented API target.
    ///
    /// Pass `preferred_crate` (for example `Some("nativeview-camera")` on `/modules/camera/*`)
    /// so unqualified symbols resolve to the current module first.
    #[must_use]
    pub fn resolve_inline_code(
        &self,
        raw_code: &str,
        preferred_crate: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        if self.is_empty() {
            return None;
        }
        let trimmed = raw_code.trim();
        if trimmed.is_empty() || trimmed.len() > 120 {
            return None;
        }
        // Reject expressions, paths with slashes, attributes, or generics.
        if trimmed.bytes().any(|b| {
            matches!(
                b,
                b' ' | b'\t' | b'\n' | b'"' | b'\'' | b'/' | b'\\' | b'<' | b'>' | b'{' | b'}'
                    | b'[' | b']' | b';' | b'=' | b',' | b'.' | b'#' | b'@' | b'&' | b'*' | b'-'
            )
        }) {
            return None;
        }

        let (without_bang, require_macro) = match trimmed.strip_suffix('!') {
            Some(s) => (s, true),
            None => (trimmed, false),
        };
        let (clean, prefer_fn) = match without_bang.strip_suffix("()") {
            Some(s) if !require_macro => (s, true),
            _ => (without_bang, false),
        };
        if clean.is_empty() || clean.contains('(') || clean.contains(')') || clean.contains('!') {
            return None;
        }

        let segments: Vec<&str> = clean.split("::").collect();
        if segments.iter().any(|s| !is_rust_ident(s)) {
            return None;
        }

        match segments.as_slice() {
            [ident] => {
                if IGNORED_IDENTIFIERS.contains(ident) {
                    return None;
                }
                if !require_macro && !prefer_fn && ident.len() < 3 {
                    return None;
                }
                self.resolve_unqualified(ident, require_macro, prefer_fn, preferred_crate)
            }
            [first, second] => {
                // Case 1: `crate_name::Item` (e.g. `nativeview_camera::CameraPreviewTable`)
                if let Some((cidx, _)) = self.crate_by_name(first) {
                    return self.resolve_in_crate(cidx, second, require_macro, prefer_fn, None);
                }
                // Case 2: `Type::member` (e.g. `CameraResizeMode::Cover` or `DirectCameraClient::take_photo`)
                if let Some(link) =
                    self.resolve_type_member(first, second, prefer_fn, preferred_crate)
                {
                    return Some(link);
                }
                None
            }
            [first, second, third] => {
                // `crate_name::Type::member` or `crate_name::module::Item`
                if let Some((cidx, _)) = self.crate_by_name(first) {
                    if let Some(link) = self.resolve_in_crate(
                        cidx,
                        second,
                        false,
                        false,
                        Some((third, prefer_fn)),
                    ) {
                        return Some(link);
                    }
                    // Try `crate::module::Item`
                    let item = self.items.iter().find(|it| {
                        usize::from(it.crate_idx) == cidx
                            && it.module_path == *second
                            && it.name == *third
                            && (!require_macro || it.kind == ApiItemKind::Macro)
                    })?;
                    return Some(self.build_link(item, None));
                }
                None
            }
            _ => None,
        }
    }

    /// Resolve an unqualified Rust type or trait identifier inside a rendered signature (strictly
    /// `Struct`, `Enum`, `Trait`, or `TypeAlias`, scoped to `preferred_crate` first).
    #[must_use]
    pub fn resolve_type_reference(
        &self,
        ident: &str,
        preferred_crate: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        if self.is_empty()
            || ident.len() < 2
            || !ident.as_bytes()[0].is_ascii_uppercase()
            || !is_rust_ident(ident)
            || IGNORED_IDENTIFIERS.contains(&ident)
        {
            return None;
        }
        let is_type = |kind: ApiItemKind| {
            matches!(
                kind,
                ApiItemKind::Struct
                    | ApiItemKind::Enum
                    | ApiItemKind::Trait
                    | ApiItemKind::TypeAlias
            )
        };
        if let Some(pref) = preferred_crate
            && let Some((cidx, _)) = self.crate_by_name(pref)
        {
            let mut local: Vec<&ApiItem> = self
                .items
                .iter()
                .filter(|it| {
                    usize::from(it.crate_idx) == cidx && it.name == ident && is_type(it.kind)
                })
                .collect();
            if !local.is_empty() {
                local.sort_by_key(|it| item_rank(it, false));
                return Some(self.build_link(local[0], None));
            }
        }
        let mut matches: Vec<&ApiItem> = self
            .items
            .iter()
            .filter(|it| it.name == ident && is_type(it.kind))
            .collect();
        if matches.is_empty() {
            return None;
        }
        if matches.len() == 1 {
            return Some(self.build_link(matches[0], None));
        }
        matches.sort_by_key(|it| {
            let cname = self.crates[usize::from(it.crate_idx)].name.as_str();
            let prio = CANONICAL_CRATE_PRIORITY
                .iter()
                .position(|&p| p == cname)
                .unwrap_or(usize::MAX);
            (prio, item_rank(it, false))
        });
        let top_cname = self.crates[usize::from(matches[0].crate_idx)].name.as_str();
        let first_cidx = matches[0].crate_idx;
        if CANONICAL_CRATE_PRIORITY.contains(&top_cname)
            || matches.iter().all(|it| it.crate_idx == first_cidx)
        {
            return Some(self.build_link(matches[0], None));
        }
        None
    }

    /// Infer the preferred crate Cargo name from a docs content route (e.g.
    /// `"/modules/camera/getting-started"` -> `Some("nativeview-camera")`).
    #[must_use]
    pub fn preferred_crate_for_route<'a>(&'a self, content_route: &str) -> Option<&'a str> {
        let trimmed = content_route.trim().trim_start_matches('/');
        if let Some(rest) = trimmed.strip_prefix("modules/") {
            let slug = rest.split('/').next().unwrap_or("");
            if !slug.is_empty() {
                let candidate = format!("nativeview-{slug}");
                if let Some((_, krate)) = self.crate_by_name(&candidate) {
                    return Some(krate.name.as_str());
                }
            }
        }
        if let Some(rest) = trimmed.strip_prefix("api/") {
            let slug = rest.split('/').next().unwrap_or("");
            if let Some((_, krate)) = self.crate_by_name(slug) {
                return Some(krate.name.as_str());
            }
        }
        None
    }

    /// Search indexed API items and methods by case-insensitive substring/prefix match.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<ApiSearchHit<'_>> {
        let q = query.trim().trim_end_matches("()").trim_end_matches('!');
        if q.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut hits: Vec<ApiSearchHit<'_>> = Vec::new();
        let qualified_q = q.split_once("::");

        for item in &self.items {
            let krate = &self.crates[usize::from(item.crate_idx)];
            let full_exact = qualified_q.is_some_and(|(lhs, rhs)| {
                krate.lib_name.eq_ignore_ascii_case(lhs) && item.name.eq_ignore_ascii_case(rhs)
            });
            let full_contains = qualified_q.is_some_and(|(lhs, rhs)| {
                ends_with_ascii_ci(&krate.lib_name, lhs)
                    && matches!(match_ascii_ci(&item.name, rhs), AsciiMatch::Exact | AsciiMatch::Prefix)
            }) || match_ascii_ci(&krate.lib_name, q) != AsciiMatch::None;

            let mut score = if full_exact {
                1000
            } else {
                match match_ascii_ci(&item.name, q) {
                    AsciiMatch::Exact => 1000,
                    AsciiMatch::Prefix => 700,
                    AsciiMatch::Contains => 450,
                    AsciiMatch::None if full_contains => 300,
                    AsciiMatch::None if match_ascii_ci(&item.summary, q) != AsciiMatch::None => 120,
                    AsciiMatch::None => 0,
                }
            };

            if score > 0 {
                if item.module_path.is_empty() {
                    score += 40;
                }
                hits.push(ApiSearchHit {
                    krate,
                    item,
                    member: None,
                    route: item.route(&krate.name),
                    anchor: None,
                    title: item.display_name(),
                    summary: if item.summary.is_empty() {
                        &item.signature
                    } else {
                        &item.summary
                    },
                    score,
                });
            }

            if q.len() >= 3 {
                for member in &item.members {
                    let m_score = match match_ascii_ci(&member.name, q) {
                        AsciiMatch::Exact => 650,
                        AsciiMatch::Prefix => 420,
                        AsciiMatch::Contains => 220,
                        AsciiMatch::None => 0,
                    };
                    if m_score > 0 {
                        hits.push(ApiSearchHit {
                            krate,
                            item,
                            member: Some(member),
                            route: item.route(&krate.name),
                            anchor: Some(member.anchor_id()),
                            title: format!("{}::{}", item.name, member.name),
                            summary: if member.summary.is_empty() {
                                &member.signature
                            } else {
                                &member.summary
                            },
                            score: m_score,
                        });
                    }
                }
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.len().cmp(&b.title.len()))
                .then_with(|| a.title.cmp(&b.title))
        });
        hits.truncate(limit);
        hits
    }

    fn resolve_in_crate(
        &self,
        crate_idx: usize,
        name: &str,
        require_macro: bool,
        prefer_fn: bool,
        member_filter: Option<(&str, bool)>,
    ) -> Option<ResolvedApiLink<'_>> {
        let mut matches: Vec<&ApiItem> = self
            .items
            .iter()
            .filter(|it| {
                usize::from(it.crate_idx) == crate_idx
                    && it.name == name
                    && (!require_macro || it.kind == ApiItemKind::Macro)
            })
            .collect();
        if matches.is_empty() {
            return None;
        }
        matches.sort_by_key(|it| item_rank(it, prefer_fn));
        let item = matches[0];
        if let Some((mname, _)) = member_filter {
            let member = item.members.iter().find(|m| m.name == mname)?;
            return Some(self.build_link(item, Some(member)));
        }
        Some(self.build_link(item, None))
    }

    fn resolve_unqualified(
        &self,
        name: &str,
        require_macro: bool,
        prefer_fn: bool,
        preferred_crate: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        if let Some(pref) = preferred_crate
            && let Some((cidx, _)) = self.crate_by_name(pref)
            && let Some(link) = self.resolve_in_crate(cidx, name, require_macro, prefer_fn, None)
        {
            return Some(link);
        }

        let mut matches: Vec<&ApiItem> = self
            .items
            .iter()
            .filter(|it| it.name == name && (!require_macro || it.kind == ApiItemKind::Macro))
            .collect();
        if matches.is_empty() {
            return None;
        }
        // Only link unambiguous matches, or pick the canonical defining crate if re-exported.
        if matches.len() == 1 {
            return Some(self.build_link(matches[0], None));
        }
        matches.sort_by_key(|it| {
            let cname = self.crates[usize::from(it.crate_idx)].name.as_str();
            let prio = CANONICAL_CRATE_PRIORITY
                .iter()
                .position(|&p| p == cname)
                .unwrap_or(usize::MAX);
            (prio, item_rank(it, prefer_fn))
        });
        let top_cname = self.crates[usize::from(matches[0].crate_idx)].name.as_str();
        if CANONICAL_CRATE_PRIORITY.contains(&top_cname) {
            return Some(self.build_link(matches[0], None));
        }
        // If every match is in the same crate (e.g. root re-export + submodule), take root.
        let first_cidx = matches[0].crate_idx;
        if matches.iter().all(|it| it.crate_idx == first_cidx) {
            return Some(self.build_link(matches[0], None));
        }
        None
    }

    fn resolve_type_member(
        &self,
        type_name: &str,
        member_name: &str,
        prefer_fn: bool,
        preferred_crate: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        let link = self.resolve_unqualified(type_name, false, false, preferred_crate)?;
        let member = link
            .item
            .members
            .iter()
            .find(|m| m.name == member_name && (!prefer_fn || m.kind == crate::api::ApiMemberKind::Method))
            .or_else(|| link.item.members.iter().find(|m| m.name == member_name))?;
        Some(self.build_link(link.item, Some(member)))
    }

    fn build_link<'a>(
        &'a self,
        item: &'a ApiItem,
        member: Option<&'a ApiMember>,
    ) -> ResolvedApiLink<'a> {
        let krate = &self.crates[usize::from(item.crate_idx)];
        let route = item.route(&krate.name);
        match member {
            Some(m) => ResolvedApiLink {
                krate,
                item,
                member: Some(m),
                route,
                anchor: Some(m.anchor_id()),
                signature: &m.signature,
                summary: if m.summary.is_empty() {
                    &item.summary
                } else {
                    &m.summary
                },
                display_path: format!("{}::{}", item.display_path(&krate.lib_name), m.name),
            },
            None => ResolvedApiLink {
                krate,
                item,
                member: None,
                route,
                anchor: None,
                signature: &item.signature,
                summary: &item.summary,
                display_path: item.display_path(&krate.lib_name),
            },
        }
    }
}

fn item_rank(item: &ApiItem, prefer_fn: bool) -> (u8, u8, usize) {
    let root_prio = u8::from(!item.module_path.is_empty());
    let kind_prio = if prefer_fn {
        match item.kind {
            ApiItemKind::Function => 0,
            ApiItemKind::Macro => 1,
            _ => 2,
        }
    } else {
        match item.kind {
            ApiItemKind::Struct | ApiItemKind::Enum | ApiItemKind::Trait => 0,
            ApiItemKind::Function | ApiItemKind::Macro => 1,
            _ => 2,
        }
    };
    (root_prio, kind_prio, item.module_path.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AsciiMatch {
    Exact,
    Prefix,
    Contains,
    None,
}

#[inline]
fn match_ascii_ci(haystack: &str, needle: &str) -> AsciiMatch {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return AsciiMatch::None;
    }
    if hb[..nb.len()].eq_ignore_ascii_case(nb) {
        return if hb.len() == nb.len() {
            AsciiMatch::Exact
        } else {
            AsciiMatch::Prefix
        };
    }
    if hb[1..].windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb)) {
        AsciiMatch::Contains
    } else {
        AsciiMatch::None
    }
}

#[inline]
fn ends_with_ascii_ci(haystack: &str, suffix: &str) -> bool {
    haystack
        .len()
        .checked_sub(suffix.len())
        .and_then(|start| haystack.as_bytes().get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

fn is_rust_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ApiMemberKind;

    fn sample_index() -> ApiIndex {
        ApiIndex {
            crates: vec![
                ApiCrate {
                    name: "nativeview-view".into(),
                    lib_name: "nativeview_view".into(),
                    version: "0.1.0-rc.1".into(),
                    summary: "Declarative views".into(),
                    docs: String::new(),
                    published: true,
                },
                ApiCrate {
                    name: "nativeview-camera".into(),
                    lib_name: "nativeview_camera".into(),
                    version: "0.1.0-rc.1".into(),
                    summary: "Camera capture".into(),
                    docs: String::new(),
                    published: false,
                },
            ],
            items: vec![
                ApiItem {
                    crate_idx: 0,
                    kind: ApiItemKind::Macro,
                    name: "view".into(),
                    module_path: String::new(),
                    signature: "macro_rules! view".into(),
                    summary: "Declarative UI macro.".into(),
                    docs: String::new(),
                    source_file: "packages/core/view/src/lib.rs".into(),
                    source_line: 10,
                    members: vec![],
                },
                ApiItem {
                    crate_idx: 1,
                    kind: ApiItemKind::Struct,
                    name: "DirectCameraClient".into(),
                    module_path: String::new(),
                    signature: "pub struct DirectCameraClient".into(),
                    summary: "Camera host client.".into(),
                    docs: String::new(),
                    source_file: "packages/modules/camera/src/spec.rs".into(),
                    source_line: 1,
                    members: vec![ApiMember {
                        kind: ApiMemberKind::Method,
                        name: "take_photo".into(),
                        signature: "pub fn take_photo(&self, session_id: u32) -> Option<u64>".into(),
                        summary: "Captures a still photo.".into(),
                        docs: String::new(),
                    }],
                },
            ],
        }
    }

    #[test]
    fn resolves_macros_types_members_and_ignores_keywords() {
        let idx = sample_index();
        let v = idx.resolve_inline_code("view!", None).expect("resolve view!");
        assert_eq!(v.route, "/api/nativeview-view/macro.view");
        assert_eq!(v.display_path, "nativeview_view::view!");

        let m = idx
            .resolve_inline_code("DirectCameraClient::take_photo()", Some("nativeview-camera"))
            .expect("resolve method");
        assert_eq!(m.route, "/api/nativeview-camera/struct.DirectCameraClient");
        assert_eq!(m.anchor.as_deref(), Some("method.take_photo"));
        assert_eq!(m.summary, "Captures a still photo.");

        assert!(idx.resolve_inline_code("true", None).is_none());
        assert!(idx.resolve_inline_code("client.take_photo", None).is_none());

        let ty = idx
            .resolve_type_reference("DirectCameraClient", Some("nativeview-camera"))
            .expect("resolve struct type ref");
        assert_eq!(ty.route, "/api/nativeview-camera/struct.DirectCameraClient");
        assert!(idx.resolve_type_reference("Option", None).is_none());
        assert!(idx.resolve_type_reference("view", None).is_none());
    }
}
