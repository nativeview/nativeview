//! Zero-allocation scoped anchor lookup (`Responsive::anchor_name` + `anchor-scope: all` +
//! `DebugId::id` fallback) and anchored-fallback subtree rule inspection.

use nativeview_abi::hash::HashMap;
use nativeview_abi::xxh64;
use nativeview_store::{NodeId, NodeStore, NvTable, RowPatchView, TableStorage};
use nativeview_tables::container::ContainerRules;
use nativeview_tables::tables::{
    DebugId, GridItem, GridLayout, Layout as NvLayout, Responsive, Transform as TransformTable,
    Typography,
};

use crate::MAX_TREE_DEPTH;

/// Returns the nearest ancestor-or-self establishing `anchor-scope: all`, or `NodeId::ROOT`.
#[inline]
pub(crate) fn owner_anchor_scope(store: &NodeStore, id: NodeId) -> NodeId {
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

/// Returns the next enclosing `anchor-scope: all` ancestor strictly above `scope` (or `None`
/// once at `NodeId::ROOT`).
#[inline]
fn parent_anchor_scope(store: &NodeStore, scope: NodeId) -> Option<NodeId> {
    if scope == NodeId::ROOT {
        return None;
    }
    let parent = store.parent(scope).filter(|&p| p != scope)?;
    Some(owner_anchor_scope(store, parent))
}

/// Reusable zero-alloc index of named anchors (`(scope, xxh64(name)) -> NodeId`), `DebugId::id`
/// fallback anchors, and DFS/chain scratch buffers.
#[derive(Debug, Clone, Default)]
pub(crate) struct AnchorIndex {
    /// `(owning_scope, xxh64(Responsive::anchor_name)) -> anchor NodeId`.
    named: HashMap<(NodeId, u64), NodeId>,
    /// `xxh64(DebugId::id) -> anchor NodeId` fallback for `Overlay::anchor_id`.
    debug_ids: HashMap<u64, NodeId>,
    /// Reusable list of in-tree anchored nodes for the current layout pass.
    pub(crate) anchored_list: Vec<NodeId>,
    /// Per-slot resolve epoch mark (`resolve_epoch` = resolved, `resolve_epoch - 1` = in progress).
    pub(crate) resolved_marks: Vec<u32>,
    resolve_epoch: u32,
    /// Reusable DFS stack for subtree translation and fallback propagation.
    pub(crate) dfs_stack: Vec<NodeId>,
}

impl AnchorIndex {
    pub(crate) fn clear(&mut self) {
        self.named.clear();
        self.debug_ids.clear();
        self.anchored_list.clear();
        self.resolved_marks.clear();
        self.resolve_epoch = 0;
        self.dfs_stack.clear();
    }

    /// Rebuilds the scoped `Responsive::anchor_name` index (0 steady-state allocations).
    pub(crate) fn rebuild_named(&mut self, store: &NodeStore) {
        self.named.clear();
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
                self.named.entry((scope, hash)).or_insert(nid);
            }
        }
    }

    /// Rebuilds the `DebugId::id` index for overlay anchor fallback (0 steady-state allocations).
    pub(crate) fn rebuild_debug_ids(&mut self, store: &NodeStore) {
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
                let hash = xxh64(d.id().as_bytes(), 0);
                self.debug_ids.entry(hash).or_insert(nid);
            }
        }
    }

    /// Resolves `target_name` for `seeker` by walking enclosing `anchor-scope: all` scopes from
    /// innermost to `NodeId::ROOT` (excluding `seeker` itself). When `allow_debug_id` is `true`,
    /// falls back to `DebugId::id` lookup if no scoped `anchor_name` matches.
    pub(crate) fn lookup_scoped(
        &self,
        store: &NodeStore,
        seeker: NodeId,
        target_name: &str,
        allow_debug_id: bool,
    ) -> Option<NodeId> {
        if target_name.is_empty() {
            return None;
        }
        let hash = xxh64(target_name.as_bytes(), 0);
        if !self.named.is_empty() {
            let mut scope = Some(owner_anchor_scope(store, seeker));
            for _ in 0..MAX_TREE_DEPTH {
                let Some(s) = scope else {
                    break;
                };
                if let Some(&cand) = self.named.get(&(s, hash)) {
                    if cand != seeker
                        && store.is_connected(cand)
                        && store
                            .try_row::<Responsive>(cand)
                            .is_some_and(|r| r.anchor_name() == target_name)
                    {
                        return Some(cand);
                    }
                    if let Some(found) =
                        find_named_anchor_in_scope_linear(store, s, seeker, target_name)
                    {
                        return Some(found);
                    }
                }
                scope = parent_anchor_scope(store, s);
            }
        }
        if allow_debug_id && let Some(&cand) = self.debug_ids.get(&hash) {
            if cand != seeker
                && store.is_connected(cand)
                && store
                    .try_row::<DebugId>(cand)
                    .is_some_and(|d| d.id() == target_name)
            {
                return Some(cand);
            }
            return find_debug_id_anchor_linear(store, seeker, target_name);
        }
        None
    }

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
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || nid == seeker || !store.is_connected(nid) {
            continue;
        }
        if store
            .try_row::<Responsive>(nid)
            .is_some_and(|r| r.anchor_name() == target_name)
            && owner_anchor_scope(store, nid) == scope
        {
            return Some(nid);
        }
    }
    None
}

fn find_debug_id_anchor_linear(
    store: &NodeStore,
    seeker: NodeId,
    target_name: &str,
) -> Option<NodeId> {
    let TableStorage {
        owners, row_count, ..
    } = store.table_storage(DebugId::slot())?;
    for &nid in owners.iter().take(row_count) {
        if nid.is_null() || nid == seeker || !store.is_connected(nid) {
            continue;
        }
        if store
            .try_row::<DebugId>(nid)
            .is_some_and(|d| d.id() == target_name)
        {
            return Some(nid);
        }
    }
    None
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
/// anchored container) returning `(any_anchored_fallback_rule, any_layout_affecting_rule)`.
pub(crate) fn subtree_has_anchored_fallback_rules(
    store: &NodeStore,
    root: NodeId,
    stack: &mut Vec<NodeId>,
) -> (bool, bool) {
    stack.clear();
    if !store.is_live(root) {
        return (false, false);
    }
    stack.extend_from_slice(store.children(root));
    let mut any_rule = false;
    while let Some(nid) = stack.pop() {
        if !store.is_live(nid) {
            continue;
        }
        if let Some(resp) = store.try_row::<Responsive>(nid) {
            if !resp.container_rules().is_none()
                && let Some(rules) = store.resource::<ContainerRules>(resp.container_rules())
            {
                for (q, pv) in rules.iter() {
                    if q.has_anchored_fallback() {
                        any_rule = true;
                        if patch_touches_layout(pv) {
                            return (true, true);
                        }
                    }
                }
            }
            if resp.has_anchor_target() {
                continue;
            }
        }
        if store
            .try_row::<nativeview_tables::tables::Overlay>(nid)
            .is_some_and(|ov| !ov.anchor_id().is_empty())
        {
            continue;
        }
        stack.extend_from_slice(store.children(nid));
    }
    (any_rule, false)
}
