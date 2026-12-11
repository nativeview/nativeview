//! Lazily built hash lookups over an [`ApiIndex`] (crates, items, and member owners by name), so
//! resolving one identifier costs O(matches) instead of a scan over every item.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use crate::api::ApiIndex;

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
}
