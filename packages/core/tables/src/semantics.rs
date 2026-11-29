//! Pure, zero-allocation semantic role resolution, tree exclusion, modal inertness, and W3C
//! AccName 1.2 accessible-name computation directly over `&NodeStore`.
//!
//! Single source of truth consumed by `nve-accessibility`, `nve-engine`, `nve-backend-headless`,
//! `nve-backend-web`, and `nve-dioxus` with zero `accesskit` or backend dependencies.

use nve_abi::NodeId;
use nve_store::{MAX_TREE_DEPTH, NodeStore, NveTable, TableStorage};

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
    is_node_display_none,
};

/// Iterates `id` and its ancestors (bounded by [`MAX_TREE_DEPTH`], cycle-safe) and
/// returns `true` as soon as `pred` holds for one of them.
#[inline]
pub(crate) fn any_ancestor_or_self(
    store: &NodeStore,
    id: NodeId,
    mut pred: impl FnMut(NodeId) -> bool,
) -> bool {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if pred(nid) {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Returns `true` when `id` or any ancestor owns a closed [`Overlay`] row.
#[inline]
pub fn is_subtree_closed_overlay(store: &NodeStore, id: NodeId) -> bool {
    any_ancestor_or_self(store, id, |nid| {
        store
            .try_row::<Overlay>(nid)
            .is_some_and(|ov| !ov.options().contains(OverlayFlags::OPEN))
    })
}

/// Returns `true` when `node` equals `ancestor` or descends from `ancestor`.
#[inline]
pub fn is_within_subtree(store: &NodeStore, node: NodeId, ancestor: NodeId) -> bool {
    any_ancestor_or_self(store, node, |nid| nid == ancestor)
}

/// Writes the ancestor-or-self chain of `id` (self first, bounded by
/// [`MAX_TREE_DEPTH`]) into `chain` and returns its length.
fn ancestor_chain(
    store: &NodeStore,
    id: NodeId,
    chain: &mut [NodeId; MAX_TREE_DEPTH],
) -> usize {
    let mut len = 0;
    any_ancestor_or_self(store, id, |nid| {
        chain[len] = nid;
        len += 1;
        false
    });
    len
}

/// Returns `true` when connected node `a` comes strictly before `b` in document pre-order:
/// O(depth + siblings of the divergence parent), zero heap allocations (two
/// `MAX_TREE_DEPTH` ancestor arrays, 2 KiB of stack). Nodes deeper than the bound
/// compare by their bounded chains.
pub(crate) fn precedes_in_document(store: &NodeStore, a: NodeId, b: NodeId) -> bool {
    let mut chain_a = [NodeId::NULL; MAX_TREE_DEPTH];
    let mut chain_b = [NodeId::NULL; MAX_TREE_DEPTH];
    let len_a = ancestor_chain(store, a, &mut chain_a);
    let len_b = ancestor_chain(store, b, &mut chain_b);
    // Walk both chains from the root side until they diverge.
    let mut shared = 0;
    while shared < len_a.min(len_b) && chain_a[len_a - 1 - shared] == chain_b[len_b - 1 - shared] {
        shared += 1;
    }
    if shared == len_a || shared == len_b {
        // One is an ancestor-or-self of the other: the ancestor comes first.
        return len_a < len_b;
    }
    if shared == 0 {
        return false;
    }
    let (branch_a, branch_b) = (chain_a[len_a - 1 - shared], chain_b[len_b - 1 - shared]);
    let siblings = store.children(chain_a[len_a - shared]);
    siblings.iter().position(|&c| c == branch_a) < siblings.iter().position(|&c| c == branch_b)
}

#[inline]
fn is_open_modal_row(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Overlay>(id).is_some_and(|ov| {
        ov.layer() == OverlayLayer::Modal && ov.options().contains(OverlayFlags::OPEN)
    })
}

/// Returns `true` when `id` is a live, connected, currently-open modal [`Overlay`] that `oracle`
/// does not render `display: none` (itself or an ancestor).
///
/// `aria-hidden` deliberately does not matter: like a browser's top-layer `<dialog>`, an open
/// modal keeps the rest of the document inert even when it is hidden from the accessibility tree.
#[inline]
pub fn is_open_modal<O: SemanticStyleOracle>(store: &NodeStore, oracle: &O, id: NodeId) -> bool {
    if id.is_null() || !store.is_live(id) || !is_open_modal_row(store, id) {
        return false;
    }
    // One ancestor walk: stop on a display-none ancestor-or-self, else require reaching ROOT.
    let mut connected = false;
    let display_none = any_ancestor_or_self(store, id, |nid| {
        connected = nid == NodeId::ROOT;
        oracle.is_display_none(store, nid)
    });
    connected && !display_none
}

/// Finds the topmost (last in document order) open modal [`Overlay`] (zero allocs on a warm
/// `dfs_scratch`). The single definition shared by focus management (`nve-engine`,
/// `nve-backend-web`) with [`StaticSemanticOracle`] and by semantic queries with live oracles.
pub fn topmost_open_modal<O: SemanticStyleOracle>(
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
        if is_open_modal(store, oracle, nid) {
            candidate = Some(nid);
            count += 1;
        }
    }
    if count <= 1 {
        return candidate;
    }
    // Several open modals: the last one in document pre-order wins. Top-down DFS prunes
    // display-none subtrees in O(1) per node.
    dfs_scratch.clear();
    dfs_scratch.push(NodeId::ROOT);
    let mut last_modal = candidate;
    while let Some(cur) = dfs_scratch.pop() {
        if !store.is_live(cur) || oracle.is_display_none(store, cur) {
            continue;
        }
        if is_open_modal_row(store, cur) {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Style/visibility oracle letting backends with live `InteractionTracker` + `StateRules`
/// (`HeadlessBackend`) supply dynamic `Display` / `Visibility` / `disabled` overrides, while
/// pure-store callers (`DioxusSurface`, focus management) use zero-cost static table reads via
/// [`StaticSemanticOracle`].
pub trait SemanticStyleOracle {
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_display_none(store, id)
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
/// (`!live`, `display: none` incl. hidden inputs and closed overlays, or `aria-hidden="true"`
/// when `!include_hidden`). CSS `Visibility::Hidden` does **not** prune subtrees because a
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

/// Resolves CSS-inherited [`Visibility`] for `id` in O(depth) with zero allocations.
#[inline]
pub fn resolve_effective_visibility_hidden<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    let mut hidden = false;
    any_ancestor_or_self(store, id, |nid| match oracle.visibility(store, nid) {
        Visibility::Hidden => {
            hidden = true;
            true
        }
        Visibility::Visible => true,
        Visibility::Inherit => false,
    });
    hidden
}

/// Resolves inherited disabled state (`id` or any ancestor disabled) in O(depth) with zero allocs.
#[inline]
pub fn resolve_effective_disabled<O: SemanticStyleOracle>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    any_ancestor_or_self(store, id, |nid| oracle.is_node_disabled(store, nid))
}
