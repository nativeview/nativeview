//! A crate's authoritative rustdoc (`//!` summary + public items grouped by kind) read from the
//! embedded API index (`api.nv-api`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiScope, CompiledPage,
    compile_document,
};

use crate::state::DocsState;

/// One public item of a [`CrateDoc`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateItemDoc {
    /// Item kind.
    pub kind: ApiItemKind,
    /// Name relative to the crate root (`module::Item`, `view!`).
    pub name: String,
    /// Formatted Rust signature.
    pub signature: String,
    /// First sentence of the item's `///` docs.
    pub summary: String,
    /// Content route of the item's API page (`/api/<crate>/<kind>.<Item>`).
    pub route: String,
}

impl CrateItemDoc {
    /// Row data of `item` in crate `crate_name` (package name).
    pub fn new(item: &ApiItem, crate_name: &str) -> Self {
        Self {
            kind: item.kind,
            name: if item.module_path.is_empty() {
                item.display_name()
            } else {
                format!(
                    "{}{}{}",
                    item.module_path,
                    item.language.path_sep(),
                    item.display_name()
                )
            },
            signature: item.signature.clone(),
            summary: item.summary.clone(),
            route: item.route(crate_name),
        }
    }
}

/// Most items a crate's "Start here" section lists.
const KEY_ITEM_LIMIT: usize = 8;

thread_local! {
    /// Crate docs compiled last: `(route, docs markdown, page)`. The crate page body, its
    /// "Start here" list, and its table of contents share one compile.
    static CRATE_DOCS: RefCell<Option<(String, String, Rc<CompiledPage>)>> =
        const { RefCell::new(None) };
}

/// Crate-level `//!` docs of `krate` compiled as a docs page (`None` when empty).
pub(crate) fn compiled_crate_docs(krate: &ApiCrate) -> Option<Rc<CompiledPage>> {
    if krate.docs.trim().is_empty() {
        return None;
    }
    let route = krate.route();
    CRATE_DOCS.with(|cell| {
        if let Some((r, docs, page)) = cell.borrow().as_ref()
            && *r == route
            && *docs == krate.docs
        {
            return Some(Rc::clone(page));
        }
        let page = Rc::new(compile_document(
            &route,
            "",
            &crate::api_view::normalize_rustdoc_markdown(&krate.docs),
        ));
        *cell.borrow_mut() = Some((route, krate.docs.clone(), Rc::clone(&page)));
        Some(page)
    })
}

/// Indices of a crate's entry points: its items its own crate docs reference most (at most
/// [`KEY_ITEM_LIMIT`]), shared by the crate page's "Start here" section and its table of contents.
pub(crate) fn crate_key_items(index: &ApiIndex, crate_idx: usize) -> Vec<usize> {
    let krate = &index.crates[crate_idx];
    let Some(page) = compiled_crate_docs(krate) else {
        return Vec::new();
    };
    index
        .referenced_items(&page.blocks, &ApiScope::for_crate(Some(&krate.name)))
        .into_iter()
        .filter(|&idx| usize::from(index.items[idx].crate_idx) == crate_idx)
        .take(KEY_ITEM_LIMIT)
        .collect()
}

/// Public items of one [`ApiItemKind`], sorted by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateItemGroup {
    /// Shared kind of every item.
    pub kind: ApiItemKind,
    /// Items sorted by [`CrateItemDoc::name`].
    pub items: Vec<CrateItemDoc>,
}

/// A crate's rustdoc as indexed in `api.nv-api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDoc {
    /// Cargo package name (`nativeview-camera`).
    pub name: String,
    /// Rust library name (`nativeview_camera`).
    pub lib_name: String,
    /// Package version.
    pub version: String,
    /// First sentence of the crate-level `//!` docs.
    pub summary: String,
    /// Full crate-level `//!` markdown.
    pub docs: String,
    /// Whether the crate is published on docs.rs.
    pub published: bool,
    /// Non-empty item groups in [`ApiItemKind::ALL`] order (the API page's section order).
    pub groups: Vec<CrateItemGroup>,
}

impl CrateDoc {
    /// Total number of public items across all groups.
    pub fn item_count(&self) -> usize {
        self.groups.iter().map(|g| g.items.len()).sum()
    }
}

/// Queries crate documentation from an [`ApiIndex`].
pub struct CrateDocSource;

impl CrateDocSource {
    /// The [`CrateDoc`] of `crate_name` in Rust, or `None` when the index does not contain it.
    pub fn query(index: &ApiIndex, crate_name: &str) -> Option<CrateDoc> {
        Self::query_in(index, crate_name, ApiLanguage::Rust)
    }

    /// The [`CrateDoc`] of `crate_name` in `language`, or `None` when the index does not contain it.
    pub fn query_in(index: &ApiIndex, crate_name: &str, language: ApiLanguage) -> Option<CrateDoc> {
        let (crate_idx, krate) = index.crate_by_name(crate_name)?;
        let groups = ApiItemKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let mut items: Vec<CrateItemDoc> = index
                    .items_for_crate_in(crate_idx, language)
                    .filter(|it| it.kind == kind)
                    .map(|it| CrateItemDoc::new(it, &krate.name))
                    .collect();
                items.sort_by(|a, b| a.name.cmp(&b.name));
                (!items.is_empty()).then_some(CrateItemGroup { kind, items })
            })
            .collect();
        Some(CrateDoc {
            name: krate.name.clone(),
            lib_name: krate.lib_name.clone(),
            version: krate.version.clone(),
            summary: krate.summary.clone(),
            docs: krate.docs.clone(),
            published: krate.published,
            groups,
        })
    }

    /// Reactive [`Self::query_in`] against the mounted docs app's index and active SDK language.
    pub fn from_state(state: DocsState, crate_name: &str) -> Option<CrateDoc> {
        Self::query_in(&state.api_index(), crate_name, state.language().to_api())
    }
}
