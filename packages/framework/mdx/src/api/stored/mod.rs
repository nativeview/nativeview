//! Build-time analysis results stored with the data a page already loads.
//!
//! The browser ships no Markdown parser, highlighter grammar, or Tree-sitter analyzer. Whatever
//! the static HTML shows from them is stored here, so hydration renders the same tree:
//!
//! - [`StoredCodeRefs`] travels in each docs page (`*.nv-page`): the links of its code blocks.
//! - [`StoredCrate`] travels in each API crate shard: links and highlighting of its signatures,
//!   and its doc comments compiled to blocks.

mod codec;
#[cfg(all(feature = "compile", not(target_arch = "wasm32")))]
mod compile;
#[cfg(all(test, feature = "compile", not(target_arch = "wasm32")))]
mod tests;

use std::collections::{BTreeMap, HashSet};
use std::hash::Hasher;
use std::sync::Arc;

use nativeview_hash::Xxh64Hasher;

use crate::api::code_refs::{CodeRef, CodeRefTarget};
use crate::api::{ApiCrate, ApiIndex, ApiItem, ApiLanguage, ApiMemberKind, ApiRouteMatch, ResolvedApiLink};
use crate::highlight::HighlightedCode;

/// Index-independent target of a stored link.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum StoredTarget {
    /// Item route and optional member anchor in one SDK language.
    Api(ApiLanguage, String, Option<String>),
    /// Cargo package name.
    Crate(String),
    /// Standard-library docs URL.
    Std(String),
}

impl StoredTarget {
    fn resolve<'a>(&'a self, index: &'a ApiIndex) -> Option<CodeRefTarget<'a>> {
        match self {
            Self::Api(language, route, anchor) => index
                .link_to(*language, route, anchor.as_deref())
                .map(CodeRefTarget::Api),
            Self::Crate(name) => index
                .crate_by_name(name)
                .map(|(_, krate)| CodeRefTarget::Crate(krate)),
            Self::Std(url) => Some(CodeRefTarget::Std(url)),
        }
    }
}

/// One linked byte range of a snippet; `target` indexes [`StoredCodeRefs::targets`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StoredSpan {
    start: u32,
    end: u32,
    target: u32,
}

/// Resolved links of a set of snippets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredCodeRefs {
    targets: Vec<StoredTarget>,
    /// Links per snippet key ([`snippet_key`]); snippets without links are absent.
    snippets: BTreeMap<u64, Vec<StoredSpan>>,
    /// Inline code whose link needs the analyzer: its target, or `None` when it must stay plain.
    inline: BTreeMap<u64, Option<u32>>,
}

/// Key of `source` in a `domain` (language or route).
fn snippet_key(domain: &str, source: &str) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.write(domain.as_bytes());
    h.write(&[0]);
    h.write(source.as_bytes());
    h.finish()
}

impl StoredCodeRefs {
    /// Links of the code block `source`, against `index`.
    #[must_use]
    pub fn code_refs<'a>(
        &'a self,
        index: &'a ApiIndex,
        language: ApiLanguage,
        source: &str,
    ) -> Vec<CodeRef<'a>> {
        let Some(spans) = self.snippets.get(&snippet_key(language.as_str(), source)) else {
            return Vec::new();
        };
        spans
            .iter()
            .filter_map(|span| {
                let range = span.start as usize..span.end as usize;
                source.get(range.clone())?;
                let target = self.targets.get(span.target as usize)?.resolve(index)?;
                Some(CodeRef { range, target })
            })
            .collect()
    }

    /// Stored decision for the inline code `code`: `None` when resolving it live is enough,
    /// `Some(None)` when it must stay plain.
    #[must_use]
    pub fn inline_code<'a>(
        &'a self,
        index: &'a ApiIndex,
        language: ApiLanguage,
        code: &str,
    ) -> Option<Option<ResolvedApiLink<'a>>> {
        let target = self.inline.get(&snippet_key(language.as_str(), code))?;
        Some(
            target
                .and_then(|t| self.targets.get(t as usize)?.resolve(index))
                .and_then(CodeRefTarget::into_api),
        )
    }
}

/// Analysis results of one `(crate, language)` API shard.
///
/// Highlighting and docs stay encoded until a page asks for them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StoredCrate {
    refs: StoredCodeRefs,
    /// Token spans per signature.
    highlights: BTreeMap<u64, Vec<u8>>,
    /// Compiled headings and blocks per `(route, doc comment)`.
    docs: BTreeMap<u64, Vec<u8>>,
}

/// Keys of everything a crate's API pages analyze, in index order without repeats.
///
/// Both ends derive them from the items, so shards store results in this order instead of
/// repeating one incompressible hash per signature.
#[derive(Default)]
pub(crate) struct CrateKeys {
    signatures: Vec<u64>,
    docs: Vec<u64>,
}

/// Every text the API pages of `krate` pass to the highlighter and analyzer (`signature`) or the
/// Markdown parser (`docs`, with its route).
fn for_each_api_text<'a>(
    krate: &'a ApiCrate,
    items: impl Iterator<Item = &'a ApiItem>,
    signature: &mut dyn FnMut(ApiLanguage, &str),
    docs: &mut dyn FnMut(&str, &str),
) {
    docs(&krate.route(), &krate.docs);
    for item in items {
        let language = item.language;
        let route = item.route(&krate.name);
        signature(language, &item.signature);
        docs(&route, &item.docs);
        for member in &item.members {
            signature(language, member.declaration(language));
            if let Some(rest) = member.declaration_after_name(language) {
                signature(language, rest);
            }
            for ex in &member.examples {
                let ex_lang = ex
                    .language
                    .as_deref()
                    .and_then(ApiLanguage::parse)
                    .unwrap_or(language);
                signature(ex_lang, &ex.code);
            }
            let prose = crate::api::member_prose_for_display(&member.docs, !member.examples.is_empty());
            docs(&route, prose.as_ref());
        }
    }
}

/// Stored analysis of an index's crates, by Cargo package name.
pub(crate) type StoredCrates = BTreeMap<String, Vec<Arc<StoredCrate>>>;

impl ApiIndex {
    /// Keys of the crate named `name`.
    pub(crate) fn stored_keys(&self, name: &str) -> CrateKeys {
        let mut keys = CrateKeys::default();
        let Some(crate_idx) = self.crates.iter().position(|c| c.name == name) else {
            return keys;
        };
        let items = self
            .items
            .iter()
            .filter(|it| usize::from(it.crate_idx) == crate_idx);
        let (mut signatures, mut docs) = (HashSet::new(), HashSet::new());
        for_each_api_text(
            &self.crates[crate_idx],
            items,
            &mut |language, text| {
                let key = snippet_key(language.as_str(), text);
                if signatures.insert(key) {
                    keys.signatures.push(key);
                }
            },
            &mut |route, text| {
                let key = snippet_key(route, text);
                if docs.insert(key) {
                    keys.docs.push(key);
                }
            },
        );
        keys
    }

    /// Link to the item at `route` (or its member at `anchor`) in `language`.
    fn link_to(
        &self,
        language: ApiLanguage,
        route: &str,
        anchor: Option<&str>,
    ) -> Option<ResolvedApiLink<'_>> {
        let Some(ApiRouteMatch::Item { item, .. }) = self.lookup_route_in(route, language) else {
            return None;
        };
        let item_idx = self
            .items_named(&item.name)
            .iter()
            .copied()
            .find(|&i| std::ptr::eq(&self.items[i], item))?;
        let member = match anchor {
            Some(anchor) => {
                let (prefix, name) = anchor.split_once('.')?;
                let kind = ApiMemberKind::from_anchor_prefix(prefix)?;
                let mut members = item.members.iter();
                Some(members.position(|m| m.kind == kind && m.name == name)?)
            }
            None => None,
        };
        Some(self.build_link(item_idx, member))
    }

    /// Stored links of `source` in the crate `scope` prefers.
    #[cfg(not(all(feature = "compile", not(target_arch = "wasm32"))))]
    pub(crate) fn stored_code_refs(
        &self,
        source: &str,
        scope: &crate::api::ApiScope,
    ) -> Vec<CodeRef<'_>> {
        scope
            .preferred_crate
            .as_ref()
            .and_then(|name| self.stored.get(name))
            .into_iter()
            .flatten()
            .map(|c| c.refs.code_refs(self, scope.language, source))
            .find(|refs| !refs.is_empty())
            .unwrap_or_default()
    }

    /// Stored highlighting of an API signature, when its crate's shard is loaded.
    #[must_use]
    pub fn stored_highlight(
        &self,
        language: ApiLanguage,
        code: &str,
    ) -> Option<HighlightedCode> {
        let key = snippet_key(language.as_str(), code);
        let bytes = self
            .stored
            .values()
            .flatten()
            .find_map(|c| c.highlights.get(&key))?;
        codec::decode_highlight(bytes, code).ok()
    }

    /// Stored compiled form of the doc comment `docs` at `route`.
    #[cfg(any(test, not(feature = "compile")))]
    pub(crate) fn stored_docs(
        &self,
        route: &str,
        docs: &str,
    ) -> Option<(Vec<crate::ast::TocHeading>, Vec<crate::ast::Block>)> {
        let key = snippet_key(route, docs);
        let bytes = self
            .stored
            .values()
            .flatten()
            .find_map(|c| c.docs.get(&key))?;
        codec::decode_docs(bytes).ok()
    }
}
