//! Zero-allocation scoped anchor lookup (`Responsive::anchor_name` + `anchor-scope: all` +
//! `DebugId::id` fallback) and anchored-fallback subtree rule inspection.

use std::collections::hash_map::Entry;

use nativeview_abi::hash::HashMap;
use nativeview_abi::xxh64;
use nativeview_store::{NodeId, NodeStore, NvTable, RowPatchView, TableStorage};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    AnchorPlacement, DebugId, GridItem, GridLayout, Layout as NvLayout, Overflow, Overlay, Responsive, Scroll,
    Transform as TransformTable, Typography, Visual,
};

use crate::MAX_TREE_DEPTH;

/// Returns `true` when `id` establishes a scroll container (`Scroll` row or `overflow: scroll|auto`).
#[inline]
pub fn is_scroll_container(store: &NodeStore, id: NodeId) -> bool {
    store.has::<Scroll>(id)
        || store.try_row::<Visual>(id).is_some_and(|v| {
            matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto)
                || matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto)
        })
}

/// Returns the nearest ancestor-or-self establishing `anchor-scope: all`, or `NodeId::ROOT`.
#[inline]
pub fn owner_anchor_scope(store: &NodeStore, id: NodeId) -> NodeId {
    let mut cur = Some(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Responsive>(nid)
            .is_some_and(|r| r.is_anchor_scope_all())
        {
            return nid;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    NodeId::ROOT
}

/// Returns `true` when `ancestor` is a strict DOM ancestor of `node` (0 allocations, O(depth)).
#[inline]
pub fn is_ancestor_of(store: &NodeStore, ancestor: NodeId, mut node: NodeId) -> bool {
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = store.parent(node).filter(|&p| p != node) else {
            return false;
        };
        if p == ancestor {
            return true;
        }
        node = p;
    }
    false
}

/// Computes the depth of `id` from `NodeId::ROOT` (0 allocations, O(depth)).
#[inline]
fn node_depth(store: &NodeStore, mut id: NodeId) -> usize {
    let mut depth = 0usize;
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = store.parent(id).filter(|&p| p != id) else {
            break;
        };
        depth += 1;
        id = p;
    }
    depth
}

/// Returns `true` iff `a` comes strictly AFTER `b` in document pre-order (0 heap allocations,
/// 0 stack arrays, O(depth) time). Used to resolve duplicate anchor names deterministically per
/// W3C `css-anchor-position-1` (last in tree order wins), independent of `TableStorage` order.
pub fn is_after_in_tree_order(store: &NodeStore, mut a: NodeId, mut b: NodeId) -> bool {
    if a == b {
        return false;
    }
    let mut da = node_depth(store, a);
    let mut db = node_depth(store, b);
    let orig_da = da;
    let orig_db = db;

    while da > db {
        match store.parent(a).filter(|&p| p != a) {
            Some(p) => {
                a = p;
                da -= 1;
            }
            None => break,
        }
    }
    while db > da {
        match store.parent(b).filter(|&p| p != b) {
            Some(p) => {
                b = p;
                db -= 1;
            }
            None => break,
        }
    }
    if a == b {
        // One is an ancestor of the other: in pre-order, the deeper descendant comes after.
        return orig_da > orig_db;
    }
    for _ in 0..MAX_TREE_DEPTH {
        let pa = store.parent(a).filter(|&p| p != a);
        let pb = store.parent(b).filter(|&p| p != b);
        if pa == pb {
            let Some(lca) = pa else {
                return a.raw() > b.raw();
            };
            for &c in store.children(lca) {
                if c == a {
                    return false;
                }
                if c == b {
                    return true;
                }
            }
            return a.raw() > b.raw();
        }
        match (pa, pb) {
            (Some(x), Some(y)) => {
                a = x;
                b = y;
            }
            _ => return a.raw() > b.raw(),
        }
    }
    a.raw() > b.raw()
}

/// Summary of `@container anchored(fallback: ...)` rules found inside an anchored element's
/// subtree (stopping at nested anchored elements).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnchoredFallbackSubtreeRules {
    /// At least one descendant queries a collision tactic (`None`, `Any`, `FlipBlock`,
    /// `FlipInline`, `FlipBoth`), natively representable via CSS `@container anchored(fallback: ...)`.
    pub has_tactic_rules: bool,
    /// At least one descendant queries a resolved placement side (`SideTop`, `SideBottom`,
    /// `SideLeft`, `SideRight`), which requires JS fallback attributes on Web.
    pub has_side_rules: bool,
    /// At least one anchored-fallback rule patches a layout-affecting table (`Layout`,
    /// `GridLayout`, `GridItem`, `Typography`, `Transform`).
    pub has_layout_rules: bool,
}

impl AnchoredFallbackSubtreeRules {
    /// Returns `true` when any descendant queries either a fallback tactic or a resolved side.
    #[inline]
    pub const fn any(self) -> bool {
        self.has_tactic_rules || self.has_side_rules
    }
}

/// Reusable zero-alloc index of scoped named anchors (`(scope, xxh64(name)) -> NodeId`), lazy
/// `DebugId::id` fallback anchors, and DFS/chain scratch buffers.
#[derive(Debug, Clone, Default)]
pub struct AnchorIndex {
    /// `(owning_scope, xxh64(Responsive::anchor_name)) -> last-in-tree-order anchor NodeId`.
    named: HashMap<(NodeId, u64), NodeId>,
    /// `(owning_scope, xxh64(DebugId::id)) -> last-in-tree-order anchor NodeId` (built lazily).
    debug_ids: HashMap<(NodeId, u64), NodeId>,
    debug_ids_built: bool,
    /// The stacked sibling before each node with [`AnchorPlacement::Stack`].
    above: HashMap<NodeId, NodeId>,
    /// Reusable list of one stack in document order.
    order: Vec<NodeId>,
    /// Reusable list of in-tree anchored nodes for the current layout pass.
    #[cfg(feature = "taffy")]
    pub(crate) anchored_list: Vec<NodeId>,
    /// Nested anchored descendants invalidated by a parent subtree relayout, queued for re-resolve.
    #[cfg(feature = "taffy")]
    pub(crate) re_resolve_list: Vec<NodeId>,
    /// Per-slot resolve epoch mark (`resolve_epoch` = resolved, `resolve_epoch - 1` = in progress).
    #[cfg(feature = "taffy")]
    pub(crate) resolved_marks: Vec<u32>,
    #[cfg(feature = "taffy")]
    resolve_epoch: u32,
    /// Reusable DFS stack for subtree translation and fallback propagation.
    #[cfg(feature = "taffy")]
    pub(crate) dfs_stack: Vec<NodeId>,
}

impl AnchorIndex {
    /// Creates an empty reusable [`AnchorIndex`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all indexed anchors and scratch buffers while retaining allocated capacities.
    pub fn clear(&mut self) {
        self.named.clear();
        self.debug_ids.clear();
        self.debug_ids_built = false;
        self.above.clear();
        #[cfg(feature = "taffy")]
        {
            self.anchored_list.clear();
            self.re_resolve_list.clear();
            self.resolved_marks.clear();
            self.resolve_epoch = 0;
            self.dfs_stack.clear();
        }
    }

    /// Rebuilds the scoped `Responsive::anchor_name` index (0 steady-state allocations).
    ///
    /// Duplicate names inside the same scope deterministically keep the last element in document
    /// tree order (matching W3C `css-anchor-position-1`). Marks `debug_ids` stale so they are
    /// built lazily only on a `named` lookup miss.
    pub fn rebuild_named(&mut self, store: &NodeStore) {
        self.named.clear();
        self.debug_ids_built = false;
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        else {
            return;
        };
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_connected(nid) {
                continue;
            }
            if let Some(r) = store.try_row::<Responsive>(nid)
                && !r.anchor_name().is_empty()
            {
                let scope = owner_anchor_scope(store, nid);
                let hash = xxh64(r.anchor_name().as_bytes(), 0);
                match self.named.entry((scope, hash)) {
                    Entry::Vacant(e) => {
                        e.insert(nid);
                    }
                    Entry::Occupied(mut e) => {
                        if is_after_in_tree_order(store, nid, *e.get()) {
                            e.insert(nid);
                        }
                    }
                }
            }
        }
    }

    /// Puts the nodes of `anchored` with [`AnchorPlacement::Stack`] last, each after the stacked sibling before it, so that
    /// one pass in this order places every stack from its top. O(n log n), 0 steady-state allocations.
    pub fn order_stacks(&mut self, store: &NodeStore, anchored: &mut [NodeId]) {
        self.above.clear();
        let is_stacked = |id: NodeId| {
            store.try_row::<Responsive>(id).is_some_and(|r| r.anchor_placement() == AnchorPlacement::Stack)
        };
        anchored.sort_unstable_by_key(|&id| is_stacked(id));
        let first = anchored.partition_point(|&id| !is_stacked(id));
        let stacked = &mut anchored[first..];
        stacked.sort_unstable_by_key(|&id| store.parent(id));
        let mut rest = stacked;
        while let Some(&head) = rest.first() {
            let parent = store.parent(head);
            let (stack, after) = rest.split_at_mut(rest.partition_point(|&id| store.parent(id) <= parent));
            rest = after;
            // `children` is the order of the document; the sorted ids tell which of them belong to the stack.
            stack.sort_unstable();
            let children = parent.map_or(&[][..], |parent| store.children(parent));
            let mut above = None;
            self.order.clear();
            for &child in children.iter().filter(|child| stack.binary_search(child).is_ok()) {
                if let Some(above) = above.replace(child) {
                    self.above.insert(child, above);
                }
                self.order.push(child);
            }
            stack.copy_from_slice(&self.order);
        }
    }

    /// What `id` is placed by: the node with the name `target`. One with [`AnchorPlacement::Stack`] falls back to the top of its
    /// parent when that node has no place, and then stands below the sibling before it, as if nothing had the name.
    pub fn anchor_of(
        &mut self, store: &NodeStore, id: NodeId, target: &str, is_stacked: bool, has_place: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let named = self.lookup_scoped(store, id, target, true);
        if !is_stacked {
            return named;
        }
        named.filter(|&anchor| has_place(anchor)).or_else(|| store.parent(id).filter(|&parent| has_place(parent)))
    }

    /// The stacked sibling before `id`, of the last [`Self::order_stacks`].
    #[inline]
    pub fn above(&self, id: NodeId) -> Option<NodeId> {
        self.above.get(&id).copied()
    }

    /// Lazily rebuilds the scoped `DebugId::id` index only when needed (0 steady-state allocs).
    fn ensure_debug_ids(&mut self, store: &NodeStore) {
        if self.debug_ids_built {
            return;
        }
        self.debug_ids_built = true;
        self.debug_ids.clear();
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(DebugId::slot())
        else {
            return;
        };
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_connected(nid) {
                continue;
            }
            if let Some(d) = store.try_row::<DebugId>(nid)
                && !d.id().is_empty()
            {
                let scope = owner_anchor_scope(store, nid);
                let hash = xxh64(d.id().as_bytes(), 0);
                match self.debug_ids.entry((scope, hash)) {
                    Entry::Vacant(e) => {
                        e.insert(nid);
                    }
                    Entry::Occupied(mut e) => {
                        if is_after_in_tree_order(store, nid, *e.get()) {
                            e.insert(nid);
                        }
                    }
                }
            }
        }
    }

    /// Resolves `target_name` for `seeker` within `seeker`'s enclosing `anchor-scope: all`
    /// boundary (stopping at the scope boundary per W3C `css-anchor-position-1`, excluding
    /// `seeker` itself, with last-in-tree-order winning on duplicate names).
    ///
    /// When `allow_debug_id` is `true` and no scoped `Responsive::anchor_name` matches, lazily
    /// indexes `DebugId::id` within the same scope boundary.
    pub fn lookup_scoped(
        &mut self,
        store: &NodeStore,
        seeker: NodeId,
        target_name: &str,
        allow_debug_id: bool,
    ) -> Option<NodeId> {
        if target_name.is_empty() {
            return None;
        }
        let hash = xxh64(target_name.as_bytes(), 0);
        let scope = owner_anchor_scope(store, seeker);
        if let Some(&cand) = self.named.get(&(scope, hash)) {
            if cand != seeker
                && store.is_connected(cand)
                && store
                    .try_row::<Responsive>(cand)
                    .is_some_and(|r| r.anchor_name() == target_name)
            {
                return Some(cand);
            }
            if let Some(found) = find_named_anchor_in_scope_linear(store, scope, seeker, target_name)
            {
                return Some(found);
            }
        }
        if allow_debug_id {
            self.ensure_debug_ids(store);
            if let Some(&cand) = self.debug_ids.get(&(scope, hash)) {
                if cand != seeker
                    && store.is_connected(cand)
                    && store
                        .try_row::<DebugId>(cand)
                        .is_some_and(|d| d.id() == target_name)
                {
                    return Some(cand);
                }
                return find_debug_id_anchor_in_scope_linear(store, scope, seeker, target_name);
            }
        }
        None
    }

    #[cfg(feature = "taffy")]
    #[inline]
    pub(crate) fn begin_resolve_pass(&mut self, cap: usize) -> (u32, u32) {
        if self.resolved_marks.len() < cap {
            self.resolved_marks.resize(cap, 0);
        }
        self.resolve_epoch = self.resolve_epoch.wrapping_add(2);
        if self.resolve_epoch < 2 {
            self.resolved_marks.fill(0);
            self.resolve_epoch = 2;
        }
        (self.resolve_epoch - 1, self.resolve_epoch)
    }
}

fn find_named_anchor_in_scope_linear(
    store: &NodeStore,
    scope: NodeId,
    seeker: NodeId,
    target_name: &str,
) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(Responsive::slot())?;
    let mut best: Option<NodeId> = None;
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || nid == seeker || !store.is_connected(nid) {
            continue;
        }
        if store
            .try_row::<Responsive>(nid)
            .is_some_and(|r| r.anchor_name() == target_name)
            && owner_anchor_scope(store, nid) == scope
            && best.is_none_or(|prev| is_after_in_tree_order(store, nid, prev))
        {
            best = Some(nid);
        }
    }
    best
}

fn find_debug_id_anchor_in_scope_linear(
    store: &NodeStore,
    scope: NodeId,
    seeker: NodeId,
    target_name: &str,
) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(DebugId::slot())?;
    let mut best: Option<NodeId> = None;
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || nid == seeker || !store.is_connected(nid) {
            continue;
        }
        if store
            .try_row::<DebugId>(nid)
            .is_some_and(|d| d.id() == target_name)
            && owner_anchor_scope(store, nid) == scope
            && best.is_none_or(|prev| is_after_in_tree_order(store, nid, prev))
        {
            best = Some(nid);
        }
    }
    best
}

#[inline]
fn patch_touches_layout(pv: RowPatchView<'_>) -> bool {
    pv.has_table::<NvLayout>()
        || pv.has_table::<GridLayout>()
        || pv.has_table::<GridItem>()
        || pv.has_table::<Typography>()
        || pv.has_table::<TransformTable>()
}

/// Inspects `root`'s descendants (stopping at nested anchored elements that establish their own
/// anchored container), returning [`AnchoredFallbackSubtreeRules`] (splitting tactic queries vs
/// `Side*` queries and layout-affecting patches).
pub fn subtree_has_anchored_fallback_rules(
    store: &NodeStore,
    root: NodeId,
    stack: &mut Vec<NodeId>,
) -> AnchoredFallbackSubtreeRules {
    stack.clear();
    let mut out = AnchoredFallbackSubtreeRules::default();
    if !store.is_live(root) {
        return out;
    }
    stack.extend_from_slice(store.children(root));
    while let Some(nid) = stack.pop() {
        if !store.is_live(nid) {
            continue;
        }
        if let Some(resp) = store.try_row::<Responsive>(nid) {
            if let Some(rules) = style_rules_of(store, nid)
                && rules.has_any(RuleSummaryMask::HAS_CONTAINER)
            {
                for rv in rules.iter() {
                    for catom in rv.predicate.containers.iter().flatten() {
                        if let Some(fbq) = catom.query.anchored_fallback_opt() {
                            if fbq.is_side_query() {
                                out.has_side_rules = true;
                            } else {
                                out.has_tactic_rules = true;
                            }
                            if !out.has_layout_rules && patch_touches_layout(rv.patch) {
                                out.has_layout_rules = true;
                            }
                            if out.has_tactic_rules && out.has_side_rules && out.has_layout_rules {
                                return out;
                            }
                        }
                    }
                }
            }
            if resp.has_anchor_target() {
                continue;
            }
        }
        if store
            .try_row::<Overlay>(nid)
            .is_some_and(|ov| !ov.anchor_id().is_empty())
        {
            continue;
        }
        stack.extend_from_slice(store.children(nid));
    }
    out
}
