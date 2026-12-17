//! The one text reader of the UI test harness: concatenated `TextContent` of a subtree, so
//! tests that drive a raw `ReactiveSurface` read text exactly as [`super::UiHarness::text_of`].

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, Display, Layout, TextContent};

/// Which subtrees [`subtree_text`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum TextScope {
    /// Every node.
    All,
    /// What assistive technology reads: skips `aria-hidden` subtrees.
    Accessible,
    /// What is painted: skips `display: none` subtrees.
    Visible,
}

/// Concatenated `TextContent` of `id` and its descendants in tree order, within `scope`.
pub fn subtree_text(store: &NodeStore, id: NodeId, scope: TextScope) -> String {
    let mut out = String::new();
    push_subtree_text(store, id, scope, &mut out);
    out
}

fn push_subtree_text(store: &NodeStore, id: NodeId, scope: TextScope, out: &mut String) {
    let skipped = match scope {
        TextScope::All => false,
        TextScope::Accessible => store.try_row::<Accessibility>(id).is_some_and(|a| a.hidden()),
        TextScope::Visible => store.try_row::<Layout>(id).is_some_and(|l| l.display() == Display::None),
    };
    if skipped {
        return;
    }
    if let Some(text) = store.try_row::<TextContent>(id) {
        out.push_str(text.text());
    }
    for &child in store.children(id) {
        push_subtree_text(store, child, scope, out);
    }
}
