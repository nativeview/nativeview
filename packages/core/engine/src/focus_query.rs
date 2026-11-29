//! Pure, zero-allocation focusability, modal-overlay, and subtree query helpers over `&NodeStore`.

use nve_abi::NodeId;
use nve_store::{NodeStore, NveTable, TableStorage};
use nve_tables::tables::{
    is_node_display_none, is_subtree_display_none, Accessibility, AriaRole, InputKind, Interaction,
    Link, Overlay, OverlayFlags, OverlayLayer, TextInput,
};

pub(crate) const MAX_TREE_DEPTH: usize = 256;

/// Returns `true` when `id` is a live editable text-entry control (`TextInput` with non-hidden kind).
#[inline]
pub fn is_text_entry_node(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store
            .try_row::<TextInput>(id)
            .is_some_and(|t| t.input_kind() != InputKind::Hidden)
}

/// Returns `true` when `id` or any ancestor owns a closed [`Overlay`] row.
#[inline]
pub fn is_subtree_closed_overlay(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Overlay>(nid)
            .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` or any ancestor has `Interaction::disabled == true`.
#[inline]
pub fn is_subtree_disabled(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Interaction>(nid)
            .is_some_and(|i| i.disabled())
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` is live, visible, enabled, inside no closed overlay, and focusable.
#[inline]
pub fn is_focusable_node(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id)
        || is_subtree_display_none(store, id)
        || is_subtree_closed_overlay(store, id)
        || is_subtree_disabled(store, id)
    {
        return false;
    }
    if is_text_entry_node(store, id) || store.has::<Link>(id) {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        let l = i.listeners();
        i.focusable()
            || i.tab_index().is_some()
            || l.contains(nve_abi::InteractionEvent::Focus)
            || l.contains(nve_abi::InteractionEvent::Blur)
    })
}

/// Returns `true` when `id` is a composite ARIA widget group using roving tabindex.
#[inline]
pub fn is_composite_aria_group(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Accessibility>(id)
        .and_then(|a| a.role())
        .is_some_and(|r| {
            matches!(
                r,
                AriaRole::TabList
                    | AriaRole::Menu
                    | AriaRole::RadioGroup
                    | AriaRole::ListBox
                    | AriaRole::Grid
            )
        })
}

/// Returns `true` when `node` equals `ancestor` or descends from `ancestor`.
#[inline]
pub fn is_within_subtree(store: &NodeStore, node: NodeId, ancestor: NodeId) -> bool {
    let mut cur = Some(node);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if nid == ancestor {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` is a live, visible, connected, currently-open modal [`Overlay`].
#[inline]
pub(crate) fn is_open_modal(store: &NodeStore, id: NodeId) -> bool {
    !id.is_null()
        && store.is_live(id)
        && store
            .try_row::<Overlay>(id)
            .is_some_and(|ov| ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN))
        && !is_subtree_display_none(store, id)
        && is_within_subtree(store, id, NodeId::ROOT)
}

/// Finds the topmost open modal [`Overlay`] node in deterministic document order (zero allocs).
pub fn topmost_open_modal(store: &NodeStore, dfs_scratch: &mut Vec<NodeId>) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(Overlay::slot())?;
    let mut first_modal: Option<NodeId> = None;
    let mut open_modal_count = 0usize;
    for &nid in owners.iter().take(row_count) {
        if is_open_modal(store, nid) {
            first_modal = Some(nid);
            open_modal_count += 1;
        }
    }
    if open_modal_count <= 1 {
        return first_modal;
    }
    // Multiple open modals: pick the last one in document pre-order. Top-down DFS checks each
    // node in O(1) via `is_node_display_none` (which also prunes closed non-modal overlays).
    dfs_scratch.clear();
    dfs_scratch.push(NodeId::ROOT);
    let mut last_modal = first_modal;
    while let Some(cur) = dfs_scratch.pop() {
        if !store.is_live(cur) || is_node_display_none(store, cur) {
            continue;
        }
        if store
            .try_row::<Overlay>(cur)
            .is_some_and(|ov| ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN))
        {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Finds the first focusable node inside `root`'s subtree matching `predicate` in document pre-order.
pub fn first_matching_in_subtree(
    store: &NodeStore,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
    mut predicate: impl FnMut(&NodeStore, NodeId) -> bool,
) -> Option<NodeId> {
    if !store.is_live(root)
        || is_subtree_display_none(store, root)
        || is_subtree_closed_overlay(store, root)
        || is_subtree_disabled(store, root)
    {
        return None;
    }
    dfs_scratch.clear();
    dfs_scratch.push(root);
    while let Some(cur) = dfs_scratch.pop() {
        if !store.is_live(cur) {
            continue;
        }
        if cur != root
            && (is_node_display_none(store, cur)
                || store
                    .try_row::<Overlay>(cur)
                    .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
                || store
                    .try_row::<Interaction>(cur)
                    .is_some_and(|i| i.disabled()))
        {
            continue;
        }
        if predicate(store, cur) {
            return Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    None
}

#[inline]
pub fn first_focusable_in_subtree(
    store: &NodeStore,
    root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    first_matching_in_subtree(store, root, dfs_scratch, is_focusable_node)
}

#[inline]
pub(crate) fn is_tabbable_node(store: &NodeStore, id: NodeId) -> bool {
    is_focusable_node(store, id)
        && store
            .try_row::<Interaction>(id)
            .and_then(|i| i.tab_index())
            .is_none_or(|ti| ti >= 0)
}

pub(crate) fn pick_modal_initial_focus(
    store: &NodeStore,
    modal_root: NodeId,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    first_matching_in_subtree(store, modal_root, dfs_scratch, |s, id| {
        is_focusable_node(s, id)
            && s.try_row::<Interaction>(id).is_some_and(|i| i.autofocus())
    })
    .or_else(|| first_matching_in_subtree(store, modal_root, dfs_scratch, is_tabbable_node))
    .or_else(|| first_focusable_in_subtree(store, modal_root, dfs_scratch))
}
