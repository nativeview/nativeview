//! The one text reader for tests over a `NodeStore`: the `TextContent` of a subtree (or of every
//! live node), filtered by a [`TextScope`]. `nativeview-ui`'s `UiHarness::text_of` /
//! `accessible_text_of` and every crate's headless tests read text through it.

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, Display, Layout, TextContent};
use nativeview_tables::TestIdExt;

/// Which subtrees a text read includes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextScope {
    /// Every node.
    All,
    /// What assistive technology reads: skips `aria-hidden` subtrees.
    Accessible,
    /// What is painted: skips `display: none` subtrees.
    Visible,
}

impl TextScope {
    /// Whether `id` (and so its whole subtree) is outside this scope.
    fn excludes(self, store: &NodeStore, id: NodeId) -> bool {
        match self {
            Self::All => false,
            Self::Accessible => store.try_row::<Accessibility>(id).is_some_and(|a| a.hidden()),
            Self::Visible => store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::None),
        }
    }
}

/// Calls `f` with each `TextContent` string of `id` and its descendants in tree order, within
/// `scope`.
pub fn for_each_subtree_text<'s>(
    store: &'s NodeStore,
    id: NodeId,
    scope: TextScope,
    f: &mut impl FnMut(&'s str),
) {
    if scope.excludes(store, id) {
        return;
    }
    if let Some(text) = store.try_row::<TextContent>(id) {
        f(text.text());
    }
    for &child in store.children(id) {
        for_each_subtree_text(store, child, scope, f);
    }
}

/// Concatenated `TextContent` of `id` and its descendants in tree order, within `scope`.
pub fn subtree_text(store: &NodeStore, id: NodeId, scope: TextScope) -> String {
    let mut out = String::new();
    for_each_subtree_text(store, id, scope, &mut |t| out.push_str(t));
    out
}

/// [`subtree_text`] of the first live node whose `test_id` is `test_id`.
///
/// # Panics
/// When no live node carries `test_id`.
#[expect(clippy::panic, reason = "test helper: a missing `test_id` is the calling test's failure")]
pub fn test_id_text(store: &NodeStore, test_id: &str, scope: TextScope) -> String {
    let id = store
        .find_by_test_id(test_id)
        .unwrap_or_else(|| panic!("no live node with test_id `{test_id}`"));
    subtree_text(store, id, scope)
}

/// Each `TextContent` string of `id` and its descendants in tree order, within `scope`, empty
/// runs included.
pub fn subtree_texts(store: &NodeStore, id: NodeId, scope: TextScope) -> Vec<String> {
    let mut out = Vec::new();
    for_each_subtree_text(store, id, scope, &mut |t| out.push(t.to_owned()));
    out
}

/// The `TextContent` string of every live node in slot order, empty runs included, whether or
/// not the node is attached under a root.
pub fn live_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

/// Whether some live node's `TextContent` is exactly `expected`.
pub fn has_live_text(store: &NodeStore, expected: &str) -> bool {
    store
        .live_nodes()
        .any(|id| store.try_row::<TextContent>(id).is_some_and(|t| t.text() == expected))
}
