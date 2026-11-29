//! Pure, zero-allocation semantic role resolution, tree exclusion, modal inertness, and W3C
//! AccName 1.2 accessible-name computation directly over `&NodeStore`.
//!
//! Single source of truth consumed by `nve-accessibility`, `nve-engine`, `nve-backend-headless`,
//! and `nve-dioxus` with zero `accesskit` or backend dependencies.

use nve_abi::NodeId;
use nve_store::{NodeStore, NveTable, TableStorage};

pub use crate::semantics_accname::{SemanticScratch, compute_accessible_name_into};
pub(crate) use crate::semantics_accname::{
    append_normalized, compute_accessible_name_cached_into, has_non_ascii_whitespace,
};
pub use crate::semantics_role::{
    NativeRole, ResolvedRole, has_semantic_inline_descendant, is_presentational_conflict_focusable,
    is_semantic_inline_node, node_matches_role, resolve_node_role, resolve_semantic_role,
    text_input_resolved_role, walk_inline_descendants,
};

use crate::tables::{
    Accessibility, Interaction, Overlay, OverlayFlags, OverlayLayer, Visibility, Visual,
    is_display_contents, is_node_display_none, is_subtree_display_none,
};

/// Maximum ancestor/tree traversal depth guarded against corrupted cycles.
pub const MAX_SEMANTIC_TREE_DEPTH: usize = 256;

/// Returns `true` when `id` or any ancestor owns a closed [`Overlay`] row.
#[inline]
pub fn is_subtree_closed_overlay(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_SEMANTIC_TREE_DEPTH {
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

/// Returns `true` when `node` equals `ancestor` or descends from `ancestor`.
#[inline]
pub fn is_within_subtree(store: &NodeStore, node: NodeId, ancestor: NodeId) -> bool {
    let mut cur = Some(node);
    for _ in 0..MAX_SEMANTIC_TREE_DEPTH {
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
pub fn is_open_modal(store: &NodeStore, id: NodeId) -> bool {
    !id.is_null()
        && store.is_live(id)
        && store.try_row::<Overlay>(id).is_some_and(|ov| {
            ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN)
        })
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
    dfs_scratch.clear();
    dfs_scratch.push(NodeId::ROOT);
    let mut last_modal = first_modal;
    while let Some(cur) = dfs_scratch.pop() {
        if !store.is_live(cur) || is_node_display_none(store, cur) {
            continue;
        }
        if store.try_row::<Overlay>(cur).is_some_and(|ov| {
            ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN)
        }) {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Finds the topmost open, non-pruned modal [`Overlay`] consulting `oracle` for dynamic
/// `StateRules` `display: none` and `aria-hidden` exclusion (zero allocs).
pub fn topmost_open_modal_with_oracle<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(Overlay::slot())?;
    let mut candidate: Option<NodeId> = None;
    let mut count = 0usize;
    for &nid in owners.iter().take(row_count) {
        if !nid.is_null()
            && store.is_live(nid)
            && store.try_row::<Overlay>(nid).is_some_and(|ov| {
                ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN)
            })
            && is_within_subtree(store, nid, NodeId::ROOT)
            && !is_ancestor_or_self_pruned(store, oracle, nid)
        {
            candidate = Some(nid);
            count += 1;
        }
    }
    if count <= 1 {
        return candidate;
    }
    dfs_scratch.clear();
    dfs_scratch.push(NodeId::ROOT);
    let mut last_modal = candidate;
    while let Some(cur) = dfs_scratch.pop() {
        if is_subtree_pruned(store, oracle, cur, false) {
            continue;
        }
        if store.try_row::<Overlay>(cur).is_some_and(|ov| {
            ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN)
        }) {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Style/visibility oracle allowing backends with live `InteractionTracker` + `StateRules`
/// (`HeadlessBackend`, `SkiaBackend`) to supply dynamic `Display` / `Visibility` / `disabled`
/// overrides while pure-store callers (`DioxusSurface`, `SemanticTree::new`) use zero-cost static
/// table reads via [`StaticSemanticOracle`].
pub trait SemanticStyleOracle {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_display_none(store, id)
    }

    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT && is_display_contents(store, id)
    }

    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        store
            .try_row::<Visual>(id)
            .map_or(Visibility::Inherit, |v| v.visibility())
    }

    #[inline]
    fn is_node_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        store
            .try_row::<Interaction>(id)
            .is_some_and(|i| i.disabled())
    }
}

/// Zero-sized static [`SemanticStyleOracle`] reading directly from `&NodeStore` core tables.
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticSemanticOracle;

impl SemanticStyleOracle for StaticSemanticOracle {}

/// Returns `true` when `id` and its entire subtree must be pruned from semantic traversal
/// (`!live`, `display: none`, `InputKind::Hidden`, closed `Overlay`, or `aria-hidden="true"` when
/// `!include_hidden`). Note that CSS `Visibility::Hidden` does **not** prune subtrees because a
/// descendant with explicit `Visibility::Visible` remains visible.
#[inline]
pub fn is_subtree_pruned<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    include_hidden: bool,
) -> bool {
    if !store.is_live(id) {
        return true;
    }
    if id == NodeId::ROOT || include_hidden {
        return false;
    }
    if oracle.is_display_none(store, id) {
        return true;
    }
    store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.hidden())
}

#[inline]
pub(crate) fn is_ancestor_or_self_pruned<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_SEMANTIC_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if is_subtree_pruned(store, oracle, nid, false) {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Resolves CSS-inherited [`Visibility`] for `id` in O(depth) with zero allocations.
#[inline]
pub fn resolve_effective_visibility_hidden<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_SEMANTIC_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        match oracle.visibility(store, nid) {
            Visibility::Hidden => return true,
            Visibility::Visible => return false,
            Visibility::Inherit => {}
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Resolves inherited disabled state (`id` or any ancestor disabled) in O(depth) with zero allocs.
#[inline]
pub fn resolve_effective_disabled<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_SEMANTIC_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if oracle.is_node_disabled(store, nid) {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` is semantically excluded from user-facing queries (pruned self or
/// ancestor, or CSS-resolved `Visibility::Hidden`, unless `include_hidden` is `true`).
#[inline]
pub fn is_semantically_excluded<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
    include_hidden: bool,
) -> bool {
    if !store.is_live(id) {
        return true;
    }
    if include_hidden {
        return false;
    }
    is_ancestor_or_self_pruned(store, oracle, id)
        || resolve_effective_visibility_hidden(store, oracle, id)
}
