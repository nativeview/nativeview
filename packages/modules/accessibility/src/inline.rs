//! Inline attributed paragraph helpers for [`crate::AccessKitTreeBridge`]: semantic inline node
//! classification, O(1) paragraph-root lifting, inline bounds lookup, and fallback text collection.

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
pub(crate) use nativeview_engine::semantics::{is_semantic_inline_node, walk_inline_descendants};
use nativeview_tables::tables::{Accessibility, Interaction, TextContent};
use nativeview_text_input::TextInput;

use crate::geometry::{is_node_excluded, is_node_visibility_hidden, A11yGeometryProvider};
use crate::role::resolve_node_role;

const MAX_INLINE_WALK_DEPTH: usize = 512;

/// Returns `true` when `id` derives its accessible value or label from descendant inline text
/// (skipping non-accessible containers, `AriaRole::Presentation`, `TextInput`, and nodes that
/// already carry an explicit label or `value_text`).
#[inline]
pub(crate) fn node_derives_inline_text(store: &NodeStore, id: NodeId) -> bool {
    if store.has::<TextInput>(id) {
        return false;
    }
    let a11y = store.try_row::<Accessibility>(id);
    if a11y.is_some_and(|a| !a.value_text().is_empty()) {
        return false;
    }
    let role = resolve_node_role(store, id);
    if role == accesskit::Role::Label || role == accesskit::Role::Paragraph {
        return true;
    }
    role != accesskit::Role::GenericContainer
        && !a11y.is_some_and(|a| !a.label().is_empty())
}

/// Returns `true` if paragraph root `id` has any `Accessibility::hidden` (`aria-hidden="true"`),
/// `Accessibility::until_found`, or `Interaction::inert` inline descendant whose text must be
/// omitted from the paragraph's accessible name.
pub(crate) fn has_a11y_hidden_inline_descendant(store: &NodeStore, id: NodeId) -> bool {
    walk_inline_descendants(store, id, false, |cur| {
        store
            .try_row::<Accessibility>(cur)
            .is_some_and(|a| a.hidden() || a.until_found())
            || store.try_row::<Interaction>(cur).is_some_and(|i| i.inert())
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

/// Concatenates non-excluded inline `TextContent` under `id` in pre-order into `out` using
/// caller-owned reusable `stack` and `out` scratch buffers (0 heap allocations once warm).
pub(crate) fn collect_inline_text_into(
    store: &NodeStore,
    geo: &dyn A11yGeometryProvider,
    id: NodeId,
    stack: &mut Vec<(NodeId, usize)>,
    out: &mut String,
) {
    out.clear();
    if is_node_excluded(store, geo, id) {
        return;
    }
    stack.clear();
    stack.push((id, 0));
    while let Some((cur, depth)) = stack.pop() {
        if depth > MAX_INLINE_WALK_DEPTH || (cur != id && is_node_excluded(store, geo, cur)) {
            continue;
        }
        if !is_node_visibility_hidden(store, geo, cur)
            && let Some(tc) = store.try_row::<TextContent>(cur)
        {
            let txt = tc.text();
            if !txt.is_empty() {
                out.push_str(txt);
            }
        }
        for &c in store.children(cur).iter().rev() {
            stack.push((c, depth + 1));
        }
    }
}

/// Appends accessible text from a hidden/excluded `aria-labelledby`/`aria-describedby` target
/// (`display: none`, `aria-hidden`, or `visibility: hidden`) per W3C AccName 1.2 Step 2B.
pub(crate) fn append_hidden_ref_text_into(
    store: &NodeStore,
    id: NodeId,
    stack: &mut Vec<(NodeId, usize)>,
    out: &mut String,
) {
    if !store.is_live(id) {
        return;
    }
    if let Some(a11y) = store.try_row::<Accessibility>(id) {
        let lbl = a11y.label();
        if !lbl.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(lbl);
            return;
        }
    }
    let before = out.len();
    stack.clear();
    stack.push((id, 0));
    while let Some((cur, depth)) = stack.pop() {
        if depth > MAX_INLINE_WALK_DEPTH || !store.is_live(cur) {
            continue;
        }
        if let Some(tc) = store.try_row::<TextContent>(cur) {
            let txt = tc.text();
            if !txt.is_empty() {
                if out.len() == before && !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(txt);
            }
        }
        for &c in store.children(cur).iter().rev() {
            stack.push((c, depth + 1));
        }
    }
}

#[inline]
fn borrowed_inline_or_paragraph_text<'a>(
    store: &'a NodeStore,
    geo: &'a dyn A11yGeometryProvider,
    id: NodeId,
) -> Option<&'a str> {
    if store.is_inline_context_root(id) {
        if !has_a11y_hidden_inline_descendant(store, id)
            && !walk_inline_descendants(store, id, true, |c| is_node_visibility_hidden(store, geo, c))
            && let Some(txt) = geo.paragraph_text(id)
            && !txt.is_empty()
        {
            return Some(txt);
        }
        if store.children(id).is_empty() {
            return store
                .try_row::<TextContent>(id)
                .map(|t| t.text())
                .filter(|t| !t.is_empty());
        }
        return None;
    }
    if store.is_inline(id) {
        if store.children(id).is_empty() {
            return store
                .try_row::<TextContent>(id)
                .map(|t| t.text())
                .filter(|t| !t.is_empty());
        }
        return None;
    }
    store
        .try_row::<TextContent>(id)
        .map(|t| t.text())
        .filter(|t| !t.is_empty())
}

/// Resolves accessible text for `id` (compiled paragraph text, inline `TextContent`, or W3C
/// AccName 1.2 computed name via `compute_accessible_name_into` when `compute_name == true`),
/// reusing caller-owned `scratch` with zero allocations once warm.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_accessible_text_into<'a>(
    store: &'a NodeStore,
    geo: &'a dyn A11yGeometryProvider,
    id: NodeId,
    compute_name: bool,
    stack: &mut Vec<(NodeId, usize)>,
    scratch: &mut nativeview_engine::semantics::SemanticScratch,
    out: &'a mut String,
) -> Option<&'a str> {
    out.clear();
    if !is_node_excluded(store, geo, id) && !is_node_visibility_hidden(store, geo, id) {
        if let Some(txt) = borrowed_inline_or_paragraph_text(store, geo, id) {
            return Some(txt);
        }
        if (store.is_inline_context_root(id) || store.is_inline(id))
            && !store.children(id).is_empty()
        {
            collect_inline_text_into(store, geo, id, stack, out);
        }
    }
    if out.is_empty() && compute_name {
        nativeview_engine::semantics::compute_accessible_name_into(
            store,
            &nativeview_engine::semantics::StaticSemanticOracle,
            id,
            scratch,
            out,
        );
    }
    (!out.is_empty()).then_some(out.as_str())
}

/// Resolves space-separated IDREFs against `hidden_id_map` and concatenates their accessible text
/// into `out`, returning `Some(out.as_str())` when non-empty.
pub(crate) fn collect_hidden_idrefs_text_into<'a>(
    store: &NodeStore,
    idrefs: &str,
    hidden_id_map: &std::collections::HashMap<String, NodeId>,
    stack: &mut Vec<(NodeId, usize)>,
    out: &'a mut String,
) -> Option<&'a str> {
    if hidden_id_map.is_empty() {
        return None;
    }
    out.clear();
    for tok in idrefs.split_ascii_whitespace() {
        if let Some(&target) = hidden_id_map.get(tok) {
            append_hidden_ref_text_into(store, target, stack, out);
        }
    }
    (!out.is_empty()).then_some(out.as_str())
}
