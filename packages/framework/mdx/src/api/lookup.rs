//! Lazily built hash lookups over an [`ApiIndex`] (crates, items, and member owners by name), so
//! resolving one identifier costs O(matches) instead of a scan over every item.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use crate::api::{ApiIndex, ApiItemKind, ApiLanguage, ApiMemberKind, ApiRouteMatch};

/// Lookup tables derived from [`ApiIndex::crates`] and [`ApiIndex::items`] on first use. Not
/// part of the index's value: ignored by equality and the codec, reset by `clone`.
#[derive(Default)]
pub(crate) struct ApiLookup(OnceLock<Tables>);

struct Tables {
    /// `(crates, items)` counts the tables were built from.
    built_from: (usize, usize),
    /// Package and library name → crate index (first crate wins).
    crates: HashMap<String, usize>,
    /// Item name → item indices, ascending.
    items: HashMap<String, Vec<usize>>,
    /// Member name → indices of the items owning such a member, ascending.
    member_owners: HashMap<String, Vec<usize>>,
}

impl Tables {
    fn build(index: &ApiIndex) -> Self {
        let mut crates = HashMap::with_capacity(index.crates.len() * 2);
        for (idx, c) in index.crates.iter().enumerate() {
            crates.entry(c.name.clone()).or_insert(idx);
            crates.entry(c.lib_name.clone()).or_insert(idx);
        }
        let mut items: HashMap<String, Vec<usize>> = HashMap::with_capacity(index.items.len());
        let mut member_owners: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, item) in index.items.iter().enumerate() {
            items.entry(item.name.clone()).or_default().push(idx);
            for m in &item.members {
                let owners = member_owners.entry(m.name.clone()).or_default();
                if owners.last() != Some(&idx) {
                    owners.push(idx);
                }
            }
        }
        Self {
            built_from: (index.crates.len(), index.items.len()),
            crates,
            items,
            member_owners,
        }
    }
}

impl Clone for ApiLookup {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for ApiLookup {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ApiLookup {}

impl fmt::Debug for ApiLookup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiLookup")
    }
}

impl ApiIndex {
    fn tables(&self) -> &Tables {
        let tables = self.lookup.0.get_or_init(|| Tables::build(self));
        debug_assert_eq!(
            tables.built_from,
            (self.crates.len(), self.items.len()),
            "ApiIndex mutated after its first query"
        );
        tables
    }

    /// Index of the crate with Cargo package or library name `name`.
    pub(crate) fn crate_idx(&self, name: &str) -> Option<usize> {
        self.tables().crates.get(name).copied()
    }

    /// Indices of every item named `name`, ascending.
    pub(crate) fn items_named(&self, name: &str) -> &[usize] {
        self.tables().items.get(name).map_or(&[], Vec::as_slice)
    }

    /// Indices of every item with a member named `name`, ascending.
    pub(crate) fn member_owners(&self, name: &str) -> &[usize] {
        self.tables()
            .member_owners
            .get(name)
            .map_or(&[], Vec::as_slice)
    }

    fn canonical_crate_segment<'a>(content_route: &'a str) -> Option<&'a str> {
        let trimmed = content_route.trim().trim_end_matches('/');
        let rest = trimmed.strip_prefix("/api/")?;
        Some(rest.split_once('/').map_or(rest, |(c, _)| c))
    }

    fn crate_has_start_section(&self, crate_idx: usize) -> bool {
        let krate = &self.crates[crate_idx];
        if krate.docs.trim().is_empty() {
            return false;
        }
        #[cfg(feature = "compile")]
        {
            let page = crate::compile_document(&krate.route(), "", &krate.docs);
            let scope = crate::api::ApiScope::for_crate(Some(&krate.name));
            self.referenced_items(&page.blocks, &scope)
                .into_iter()
                .any(|idx| usize::from(self.items[idx].crate_idx) == crate_idx)
        }
        #[cfg(not(feature = "compile"))]
        {
            self.crate_has_language(crate_idx, ApiLanguage::Rust)
        }
    }

    /// Returns `true` when `content_route` resolves to `/api`, an indexed crate (`/api/<crate>`),
    /// or an indexed item (`/api/<crate>/[mod/]<kind>.<Item>`) in any supported SDK language.
    ///
    /// Enforces canonical hyphenated package names (`krate.name`) and rejects empty segments (`//`)
    /// so static SSG routes never 404.
    #[must_use]
    pub fn has_route(&self, content_route: &str) -> bool {
        let trimmed = content_route.trim().trim_end_matches('/');
        if trimmed == "/api" {
            return true;
        }
        if !is_valid_api_route(content_route) {
            return false;
        }
        let Some(crate_seg) = Self::canonical_crate_segment(content_route) else {
            return false;
        };
        if let Some(matched) = self.lookup_route(content_route) {
            return match matched {
                ApiRouteMatch::Index => true,
                ApiRouteMatch::Crate { krate, .. } | ApiRouteMatch::Item { krate, .. } => {
                    krate.name == crate_seg
                }
            };
        }
        self.unavailable_route_context(content_route)
            .is_some_and(|(crate_idx, _, langs)| {
                !langs.is_empty() && self.crates[crate_idx].name == crate_seg
            })
    }

    /// Returns `true` when `anchor` (without leading `#`) is a valid heading anchor on the API
    /// route `content_route` (crate card on `/api`, populated section on `/api/<crate>`, or
    /// populated member/section on an item page).
    #[must_use]
    pub fn has_route_anchor(&self, content_route: &str, anchor: &str) -> bool {
        if !self.has_route(content_route) {
            return false;
        }
        if anchor.is_empty() {
            return true;
        }
        let crate_seg = Self::canonical_crate_segment(content_route);
        for lang in ApiLanguage::ALL {
            match self.lookup_route_in(content_route, lang) {
                Some(ApiRouteMatch::Index) => {
                    return anchor.strip_prefix("crate-").is_some_and(|c| {
                        self.crate_by_name(c).is_some_and(|(_, k)| k.name == c)
                    });
                }
                Some(ApiRouteMatch::Crate { crate_idx, krate }) => {
                    if crate_seg != Some(krate.name.as_str()) {
                        return false;
                    }
                    if anchor == "section-start" {
                        return self.crate_has_start_section(crate_idx);
                    }
                    let Some(kind) = anchor
                        .strip_prefix("section-")
                        .and_then(ApiItemKind::from_slug)
                    else {
                        return false;
                    };
                    return ApiLanguage::ALL.into_iter().any(|l| {
                        self.items_for_crate_in(crate_idx, l)
                            .any(|it| it.kind == kind)
                    });
                }
                Some(ApiRouteMatch::Item { krate, item, .. }) => {
                    if crate_seg != Some(krate.name.as_str()) {
                        return false;
                    }
                    let valid = anchor
                        .strip_prefix("section-")
                        .and_then(ApiMemberKind::from_anchor_prefix)
                        .is_some_and(|mkind| item.members.iter().any(|m| m.kind == mkind))
                        || item.members.iter().any(|m| m.anchor_id() == anchor);
                    if valid {
                        return true;
                    }
                }
                None => {}
            }
        }
        false
    }
}

fn is_api_crate_or_mod_segment(seg: &str) -> bool {
    let bytes = seg.as_bytes();
    matches!(bytes.first(), Some(b) if b.is_ascii_alphabetic() || *b == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_api_item_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    matches!(bytes.first(), Some(b) if b.is_ascii_alphabetic() || *b == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// Returns `true` when `route` matches the API reference sub-route grammar:
/// `/api/<crate>` or `/api/<crate>/[<mod>/...]<kind>.<Item>`, where `<kind>` is a known
/// [`ApiItemKind`] URL slug (such as `struct`, `enum`, `trait`, `fn`, `macro`, `type`, `const`).
#[must_use]
pub fn is_valid_api_route(route: &str) -> bool {
    let trimmed = route.trim().trim_end_matches('/');
    let Some(rest) = trimmed.strip_prefix("/api/") else {
        return false;
    };
    let (crate_seg, tail) = match rest.split_once('/') {
        Some((c, t)) => (c, Some(t)),
        None => (rest, None),
    };
    if !is_api_crate_or_mod_segment(crate_seg) {
        return false;
    }
    let Some(tail) = tail else {
        return true;
    };
    if tail.starts_with('/') {
        return false;
    }
    let (mod_slug, leaf) = match tail.rsplit_once('/') {
        Some((m, l)) => (m, l),
        None => ("", tail),
    };
    if !mod_slug.is_empty() && !mod_slug.split('/').all(is_api_crate_or_mod_segment) {
        return false;
    }
    let Some((kind_slug, item_name)) = leaf.split_once('.') else {
        return false;
    };
    ApiItemKind::from_slug(kind_slug).is_some() && is_api_item_name(item_name)
}
