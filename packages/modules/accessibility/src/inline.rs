//! Inline attributed paragraph helpers for [`crate::AccessKitTreeBridge`]: semantic inline node
//! classification, O(1) paragraph-root lifting, inline bounds lookup, and fallback text collection.

use std::borrow::Cow;

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
pub(crate) use nativeview_tables::semantics::{is_semantic_inline_node, walk_inline_descendants};
use nativeview_tables::tables::{Accessibility, TextContent};

use crate::geometry::{is_node_excluded, A11yGeometryProvider};

const MAX_INLINE_WALK_DEPTH: usize = 512;

/// Returns `true` if paragraph root `id` has any `Accessibility::hidden` (`aria-hidden="true"`)
/// inline descendant whose text must be omitted from the paragraph's accessible name.
pub(crate) fn has_a11y_hidden_inline_descendant(store: &NodeStore, id: NodeId) -> bool {
    walk_inline_descendants(store, id, false, |cur| {
        store
            .try_row::<Accessibility>(cur)
            .is_some_and(|a| a.hidden())
    })
}

/// Visits every live semantic inline descendant under paragraph root `id` (used by targeted dirty
/// updates so sibling inline `Link` bounds refresh even when the paragraph box rect is unchanged).
pub(crate) fn for_each_semantic_inline_descendant(
    store: &NodeStore,
    id: NodeId,
    mut on_node: impl FnMut(NodeId),
) {
    let _ = walk_inline_descendants(store, id, true, |cur| {
        if is_semantic_inline_node(store, cur) {
            on_node(cur);
        }
        false
    });
}

/// Resolves an inline node `id` to its owning paragraph root (`None` for box nodes).
#[inline]
pub(crate) fn resolve_owner_paragraph(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> Option<NodeId> {
    if !store.is_inline(id) {
        return None;
    }
    if let Some(owner) = geo.owner_paragraph(id) {
        return Some(owner);
    }
    let mut cur = store.parent(id);
    for _ in 0..MAX_INLINE_WALK_DEPTH {
        let nid = cur?;
        if !store.is_inline(nid) {
            return Some(nid);
        }
        cur = store.parent(nid);
    }
    None
}

/// Resolves layout bounds for `id`: box nodes use `geo.layout_rect(id)`, while inline semantic
/// nodes resolve via `geo.inline_node_bounds(owner, id)` with fallback to `geo.layout_rect(owner)`.
#[inline]
pub(crate) fn resolve_a11y_rect(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> Option<LayoutRect> {
    if store.is_inline(id) {
        let owner = resolve_owner_paragraph(store, geo, id)?;
        geo.inline_node_bounds(owner, id)
            .or_else(|| geo.layout_rect(owner))
    } else {
        geo.layout_rect(id)
    }
}

/// Concatenates non-excluded inline `TextContent` under `id` in pre-order (fallback when
/// `geo.paragraph_text(id)` is unavailable, or for semantic inline wrappers like `a { b { "hi" } }`).
pub(crate) fn collect_inline_text_fallback(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
) -> String {
    let mut out = String::new();
    let mut stack: Vec<(NodeId, usize)> = vec![(id, 0)];
    while let Some((cur, depth)) = stack.pop() {
        if depth > MAX_INLINE_WALK_DEPTH || (cur != id && is_node_excluded(store, geo, cur)) {
            continue;
        }
        if let Some(tc) = store.try_row::<TextContent>(cur) {
            let txt = tc.text();
            if !txt.is_empty() {
                out.push_str(txt);
            }
        }
        for &c in store.children(cur).iter().rev() {
            stack.push((c, depth + 1));
        }
    }
    out
}

/// Resolves the text content for a paragraph root or semantic inline node.
pub(crate) fn resolve_inline_or_paragraph_text<'a>(
    store: &'a NodeStore,
    geo: &'a dyn A11yGeometryProvider,
    id: NodeId,
) -> Option<Cow<'a, str>> {
    if store.is_inline_context_root(id) {
        if !has_a11y_hidden_inline_descendant(store, id)
            && let Some(txt) = geo.paragraph_text(id)
        {
            return (!txt.is_empty()).then_some(Cow::Borrowed(txt));
        }
        if store.children(id).is_empty() {
            let txt = store.try_row::<TextContent>(id)?.text();
            return (!txt.is_empty()).then_some(Cow::Borrowed(txt));
        }
        let collected = collect_inline_text_fallback(store, geo, id);
        return (!collected.is_empty()).then_some(Cow::Owned(collected));
    }
    if store.is_inline(id) {
        if store.children(id).is_empty() {
            let txt = store.try_row::<TextContent>(id)?.text();
            return (!txt.is_empty()).then_some(Cow::Borrowed(txt));
        }
        let collected = collect_inline_text_fallback(store, geo, id);
        return (!collected.is_empty()).then_some(Cow::Owned(collected));
    }
    let txt = store.try_row::<TextContent>(id)?.text();
    (!txt.is_empty()).then_some(Cow::Borrowed(txt))
}
