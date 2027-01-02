//! Pure, zero-allocation semantic role resolution, tree exclusion, modal inertness, and W3C
//! AccName 1.2 accessible-name computation directly over `&NodeStore`.
//!
//! Single source of truth consumed by `nativeview-accessibility`, `nativeview-engine`, `nativeview-backend-headless`,
//! `nativeview-backend-web`, and `nativeview-view` with zero `accesskit` or backend dependencies.

use nativeview_abi::NodeId;
use nativeview_store::{MAX_TREE_DEPTH, NodeStore, NvTable, TableStorage};

mod accname;
pub mod query;
mod role;
mod types;

pub use accname::{SemanticScratch, compute_accessible_name_into};
pub(crate) use accname::{
    append_normalized, compute_accessible_name_cached_into, has_non_ascii_whitespace,
};
pub use role::{
    NativeRole, ResolvedRole, effective_semantic_role, has_semantic_inline_descendant,
    has_semantic_inline_descendant_with_oracle, hidden_by, is_presentational_conflict_focusable,
    is_semantic_inline_node, node_matches_role, resolve_node_role, resolve_node_role_with_oracle,
    resolve_semantic_role, walk_inline_descendants, walk_inline_descendants_with_oracle,
};

use nativeview_tables::tables::{
    Accessibility, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, Visibility, Visual,
    is_display_contents, is_node_display_none, is_open_overlay,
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

/// Returns `true` when `id` or any ancestor has `Interaction::disabled == true`.
#[inline]
pub fn is_subtree_disabled(store: &NodeStore, id: NodeId) -> bool {
    any_ancestor_or_self(store, id, |nid| {
        store.try_row::<Interaction>(nid).is_some_and(|i| i.disabled())
    })
}

/// Returns `true` when `id` or any ancestor has author-set `Interaction::inert == true`.
#[inline]
pub fn is_subtree_inert(store: &NodeStore, id: NodeId) -> bool {
    any_ancestor_or_self(store, id, |nid| {
        store.try_row::<Interaction>(nid).is_some_and(|i| i.inert())
    })
}

/// Returns `true` when `id` or any ancestor has `Accessibility::until_found == true`.
#[inline]
pub fn is_subtree_until_found(store: &NodeStore, id: NodeId) -> bool {
    any_ancestor_or_self(store, id, |nid| {
        store
            .try_row::<Accessibility>(nid)
            .is_some_and(|a| a.until_found())
    })
}

/// Returns `true` when `node` equals `ancestor` or descends from `ancestor`.
#[inline]
pub fn is_within_subtree(store: &NodeStore, node: NodeId, ancestor: NodeId) -> bool {
    any_ancestor_or_self(store, node, |nid| nid == ancestor)
}

/// Writes the ancestor-or-self chain of `id` (self first, bounded by
/// [`MAX_TREE_DEPTH`]) into `chain` and returns its length.
fn ancestor_chain(store: &NodeStore, id: NodeId, chain: &mut [NodeId; MAX_TREE_DEPTH]) -> usize {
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

/// The one top-layer predicate (`[INV:top-layer-single-definition]`), shared by layout hoisting
/// (`nativeview_layout::TopLayerIndex`, with the engine's effective-display cascade as `oracle`), focus
/// management (`nativeview-engine`, `nativeview-backend-web`), semantic queries and accessibility.
///
/// `id` belongs to the top layer of `root` when it is live, not `root`, not inline, effectively
/// neither `display: none` nor `display: contents`, connected to `root`, and no ancestor (`root`
/// included) is effectively `display: none`. `nv.overlay` is `OUT_OF_FLOW`, so an overlay inside a
/// paragraph (e.g. a link's hover card) is never inline and hoists like any other root; its
/// inline ancestors have no box of their own. Whether its `Overlay` row is
/// open is the caller's check. `on_ancestor` sees every ancestor up to `root`, leaf first, while
/// the walk succeeds (the index records the chain to sort roots into document order).
/// `aria-hidden` deliberately does not matter: like a browser's top-layer `<dialog>`, an open
/// modal keeps the document inert even when it is hidden from the accessibility tree (which
/// hides an `aria-hidden` ancestor's modal scope instead).
pub fn walk_top_layer_chain<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    root: NodeId,
    id: NodeId,
    mut on_ancestor: impl FnMut(NodeId),
) -> bool {
    if id.is_null()
        || id == root
        || !store.is_live(id)
        || store.is_inline(id)
        || oracle.is_display_none(store, id)
        || oracle.is_display_contents(store, id)
    {
        return false;
    }
    let mut cur = id;
    for _ in 0..MAX_TREE_DEPTH {
        let Some(parent) = store.parent(cur).filter(|&p| p != cur) else {
            return false;
        };
        if !store.is_live(parent) || oracle.is_display_none(store, parent) {
            return false;
        }
        on_ancestor(parent);
        if parent == root {
            return true;
        }
        cur = parent;
    }
    false
}

/// Whether `id` is an open `Overlay` root in the document's top layer
/// ([`walk_top_layer_chain`] against `NodeId::ROOT`).
#[inline]
pub fn is_top_layer_root<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    is_open_overlay(store, id) && walk_top_layer_chain(store, oracle, NodeId::ROOT, id, |_| {})
}

/// Whether `id` is an open modal [`Overlay`] in the top layer ([`is_top_layer_root`]).
#[inline]
pub fn is_open_modal<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    id: NodeId,
) -> bool {
    is_open_modal_row(store, id) && is_top_layer_root(store, oracle, id)
}

/// Finds the topmost (last in document order) open modal [`Overlay`] in the top layer excluding
/// `ignore` (zero allocs on a warm `dfs_scratch`). Used both by [`topmost_open_modal`] and by
/// [`ClosingModalSemanticOracle`] during modal teardown before the closing `Overlay` row unmounts.
pub fn topmost_open_modal_excluding<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    ignore: Option<NodeId>,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(Overlay::slot())?;
    let mut candidate: Option<NodeId> = None;
    let mut count = 0usize;
    for &nid in owners.iter().take(row_count) {
        if Some(nid) != ignore && is_open_modal(store, oracle, nid) {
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
        if Some(cur) != ignore && is_open_modal(store, oracle, cur) {
            last_modal = Some(cur);
        }
        for &child in store.children(cur).iter().rev() {
            dfs_scratch.push(child);
        }
    }
    last_modal
}

/// Finds the topmost (last in document order) open modal [`Overlay`] in the top layer (zero
/// allocs on a warm `dfs_scratch`). The single definition (`[INV:top-layer-single-definition]`)
/// shared by focus management, semantic queries, and — through `TopLayerIndex`, which applies
/// [`walk_top_layer_chain`] with the same oracle and document order — layout, hit-testing,
/// scroll latching and accessibility.
#[inline]
pub fn topmost_open_modal<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    dfs_scratch: &mut Vec<NodeId>,
) -> Option<NodeId> {
    topmost_open_modal_excluding(store, oracle, None, dfs_scratch)
}

/// Style/visibility oracle letting backends with live `InteractionTracker` + `StateRules`
/// (`HeadlessBackend`) supply dynamic `Display` / `Visibility` / `disabled` overrides, while
/// pure-store callers (`ReactiveSurface`, focus management) use zero-cost static table reads via
/// [`StaticSemanticOracle`].
pub trait SemanticStyleOracle {
    /// Returns `true` when `id` is effectively excluded from layout and semantics (`display: none` or closed overlay).
    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_display_none(store, id)
    }

    /// Effectively `display: contents` (non-root).
    #[inline]
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        id != NodeId::ROOT && is_display_contents(store, id)
    }

    /// Returns the effective [`Visibility`] of `id`.
    #[inline]
    fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
        store
            .try_row::<Visual>(id)
            .map_or(Visibility::Inherit, |v| v.visibility())
    }

    /// Whether `id` is laid out as a part of a line of text (`display: inline`).
    #[inline]
    fn is_display_inline(&self, store: &NodeStore, id: NodeId) -> bool {
        Layout::DISPLAY.get(store.words(id, Layout::slot()).unwrap_or(Layout::DESC.defaults)) == Display::Inline
    }

    /// Returns the effective opacity of `id` itself, without that of its ancestors.
    #[inline]
    fn opacity(&self, store: &NodeStore, id: NodeId) -> f32 {
        Visual::OPACITY.get(store.words(id, Visual::slot()).unwrap_or(Visual::DESC.defaults))
    }

    /// Returns `true` when `id` is marked disabled in its [`Interaction`] row.
    #[inline]
    fn is_node_disabled(&self, store: &NodeStore, id: NodeId) -> bool {
        store
            .try_row::<Interaction>(id)
            .is_some_and(|i| i.disabled())
    }

    /// Inert under the topmost modal OR author-set `Interaction::inert` (HTML `inert`: neither
    /// focusable nor targetable nor exposed to assistive tech).
    #[inline]
    fn is_inert(&self, store: &NodeStore, id: NodeId) -> bool {
        is_subtree_inert(store, id)
    }

    /// Whether `id` or any ancestor is [`Self::is_display_none`].
    #[inline]
    fn is_subtree_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        let mut cur = Some(id);
        for _ in 0..nativeview_store::MAX_TREE_DEPTH {
            let Some(n) = cur else { break };
            if self.is_display_none(store, n) {
                return true;
            }
            cur = store.parent(n).filter(|&p| p != n);
        }
        false
    }
}

/// Zero-sized static [`SemanticStyleOracle`] reading directly from `&NodeStore` core tables.
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticSemanticOracle;

impl SemanticStyleOracle for StaticSemanticOracle {}

thread_local! {
    static MODAL_DFS_SCRATCH: std::cell::RefCell<Vec<NodeId>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[inline]
fn topmost_modal_cached(store: &NodeStore, ignore: Option<NodeId>) -> Option<NodeId> {
    MODAL_DFS_SCRATCH.with(|cell| {
        if let Ok(mut scratch) = cell.try_borrow_mut() {
            topmost_open_modal_excluding(store, &StaticSemanticOracle, ignore, &mut scratch)
        } else {
            let mut fallback = Vec::new();
            topmost_open_modal_excluding(store, &StaticSemanticOracle, ignore, &mut fallback)
        }
    })
}

/// Static [`SemanticStyleOracle`] that additionally enforces modal-overlay inertness via
/// [`topmost_open_modal`]: any node outside the active topmost open modal is treated as inert.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModalAwareSemanticOracle;

impl SemanticStyleOracle for ModalAwareSemanticOracle {
    #[inline]
    fn is_inert(&self, store: &NodeStore, id: NodeId) -> bool {
        if is_subtree_inert(store, id) {
            return true;
        }
        if let Some(modal) = topmost_modal_cached(store, None) {
            return !is_within_subtree(store, id, modal);
        }
        false
    }
}

/// Static [`SemanticStyleOracle`] like [`ModalAwareSemanticOracle`] that excludes a closing modal
/// `closing` so return-focus validation during teardown sees the post-close modal stack.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClosingModalSemanticOracle {
    /// Modal currently closing/unmounting whose `Overlay` row may still be open in `store`.
    pub closing: Option<NodeId>,
}

impl SemanticStyleOracle for ClosingModalSemanticOracle {
    #[inline]
    fn is_inert(&self, store: &NodeStore, id: NodeId) -> bool {
        if is_subtree_inert(store, id) {
            return true;
        }
        if let Some(modal) = topmost_modal_cached(store, self.closing) {
            return !is_within_subtree(store, id, modal);
        }
        false
    }
}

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
    if store.try_row::<Interaction>(id).is_some_and(|i| i.inert()) {
        return true;
    }
    store
        .try_row::<Accessibility>(id)
        .is_some_and(|a| a.hidden() || a.until_found())
}

/// Resolves CSS-inherited [`Visibility`] for `id` in O(depth) with zero allocations.
#[inline]
pub fn resolve_effective_visibility_hidden<O: SemanticStyleOracle + ?Sized>(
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
