//! Replicated Growable Array (`RgaList<T>`) for convergent ordered sequences.
//!
//! Each element is uniquely identified by an [`OpId`] and anchored to `after_id: Option<OpId>`.
//! Concurrent insertions at the same anchor are ordered by descending [`OpId`]. Linear order
//! is maintained eagerly in dense `all_order` / `visible_order` vectors (O(1) fast path for
//! sequential appends and head/leaf inserts; flat-index iterative pre-order DFS rebuild with
//! reusable scratch buffers on out-of-order parent resolution, concurrent lower-`OpId` sibling
//! inserts, or cyclic attachments), guaranteeing strict commutativity, associativity,
//! idempotence, and **0 heap allocations** on steady-state reads (`visible_ids`, `all_ids`,
//! `iter_visible`).

use std::collections::{BTreeMap, BTreeSet};

mod order;

use crate::hlc::{OpId, VersionVector};
use order::RgaRebuildScratch;

/// One element in an [`RgaList`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgaNode<T> {
    /// Globally unique operation ID identifying this element.
    pub id: OpId,
    /// Anchor element immediately preceding this element (`None` = list head).
    pub after_id: Option<OpId>,
    /// Payload stored in this list node.
    pub value: T,
    /// Whether this node has been tombstoned (hidden from visible iteration).
    pub deleted: bool,
}

/// Causal delta extracted from an [`RgaList`] relative to a remote [`VersionVector`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgaDelta<T> {
    /// `(id, after_id, value)` insertions not yet observed by the remote peer.
    pub inserts: Vec<(OpId, Option<OpId>, T)>,
    /// `(target_id, remove_op)` tombstones not yet observed by the remote peer.
    pub deletes: Vec<(OpId, OpId)>,
    /// `(id, after_id, value)` of refused elements whose place is kept, always all of them: a version
    /// vector counts them as seen whether or not their place is known.
    pub refused: Vec<(OpId, Option<OpId>, T)>,
}

impl<T> Default for RgaDelta<T> {
    fn default() -> Self {
        Self {
            inserts: Vec::new(),
            deletes: Vec::new(),
            refused: Vec::new(),
        }
    }
}

impl<T> RgaDelta<T> {
    /// Returns `true` when this delta contains nothing.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inserts.is_empty() && self.deletes.is_empty() && self.refused.is_empty()
    }
}

/// Scoped batch mutator for [`RgaList`] that defers order linearization until the batch completes
/// (at most one `rebuild_order()` across any number of inserts/deletes).
pub struct RgaBatch<'a, T> {
    list: &'a mut RgaList<T>,
    needs_rebuild: bool,
}

impl<T> RgaBatch<'_, T> {
    /// Queues one idempotent insert into the batch; returns `true` if the node was newly added.
    #[inline]
    pub fn insert_after(&mut self, after_id: Option<OpId>, id: OpId, value: T) -> bool {
        let added = self.list.insert_node_only(after_id, id, value);
        if added {
            self.needs_rebuild = true;
        }
        added
    }

    /// Queues the place of a refused element ([`RgaList::insert_refused`]).
    #[inline]
    pub fn insert_refused(&mut self, after_id: Option<OpId>, id: OpId, value: T) -> bool {
        let added = !self.list.nodes.contains_key(&id);
        if added {
            self.list.note_refused(id);
        }
        self.insert_after(after_id, id, value)
    }

    /// Queues one idempotent tombstone delete into the batch; returns `true` if newly tombstoned.
    #[inline]
    pub fn delete_with_op(&mut self, target_id: OpId, remove_op: OpId) -> bool {
        let (newly, became_hidden) = self.list.record_delete(target_id, remove_op);
        if became_hidden {
            self.needs_rebuild = true;
        }
        newly
    }
}

/// Replicated Growable Array with tombstoned deletes, descending `OpId` tie-breaking,
/// and eagerly cached zero-allocation read linearization.
#[derive(Debug, Clone)]
pub struct RgaList<T> {
    nodes: BTreeMap<OpId, RgaNode<T>>,
    tombstones: BTreeSet<OpId>,
    /// `remove_op` that tombstoned the node here. A later delete of the same node changes nothing
    /// and is not passed on, so deltas must keep naming the one that was.
    tombstone_ops: BTreeMap<OpId, OpId>,
    /// Elements nobody ever saw. Only their place counts, for what hangs below them.
    refused: BTreeSet<OpId>,
    /// Eagerly maintained complete pre-order linearization (including tombstones).
    all_order: Vec<OpId>,
    /// Eagerly maintained visible-only pre-order linearization (`!node.deleted`).
    visible_order: Vec<OpId>,
    /// Exact awaited missing parent `OpId`s referenced by currently orphaned nodes.
    orphan_parents: BTreeSet<OpId>,
    /// Node `OpId`s belonging to cyclic fallback components (empty in normal acyclic usage).
    cycle_nodes: BTreeSet<OpId>,
    /// Lazily allocated reusable flat-index scratch buffers (0 bytes until first rebuild;
    /// keeps `RgaList` compact in cache and avoids per-rebuild heap allocations once warm).
    scratch: Option<Box<RgaRebuildScratch>>,
}

impl<T> Default for RgaList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: PartialEq> PartialEq for RgaList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.tombstones == other.tombstones
    }
}

impl<T: Eq> Eq for RgaList<T> {}

impl<T> RgaList<T> {
    /// Creates an empty [`RgaList`].
    #[inline]
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            tombstones: BTreeSet::new(),
            tombstone_ops: BTreeMap::new(),
            refused: BTreeSet::new(),
            all_order: Vec::new(),
            visible_order: Vec::new(),
            orphan_parents: BTreeSet::new(),
            cycle_nodes: BTreeSet::new(),
            scratch: None,
        }
    }

    /// Inserts `value` with unique `id` immediately after `after_id` (`None` = list head).
    /// Idempotent if `id` already exists; respects prior tombstones if delete arrived first.
    /// Rejects self-anchoring cycles by clamping `after_id == Some(id)` to `None`.
    pub fn insert_after(&mut self, after_id: Option<OpId>, id: OpId, value: T) -> bool {
        if self.nodes.contains_key(&id) {
            return false;
        }
        let sanitized_after = if after_id == Some(id) { None } else { after_id };
        let deleted = self.tombstones.contains(&id);
        let parent_exists = sanitized_after.is_some_and(|p| self.nodes.contains_key(&p));

        // Unrelated orphans or cycles elsewhere in the list must not disable the O(1) fast path:
        // only fall back to `rebuild_order()` when `id` resolves an awaited orphan parent or
        // attaches directly onto an existing cyclic component.
        let resolves_orphan = self.orphan_parents.contains(&id);
        let attaches_to_cycle = sanitized_after.is_some_and(|p| self.cycle_nodes.contains(&p));
        let fast_pos = if !resolves_orphan && !attaches_to_cycle {
            self.try_find_fast_insert_pos(sanitized_after, id, parent_exists)
        } else {
            None
        };

        self.nodes.insert(
            id,
            RgaNode {
                id,
                after_id: sanitized_after,
                value,
                deleted,
            },
        );

        if let Some(insert_pos) = fast_pos {
            self.insert_into_cached_orders(insert_pos, id, deleted);
        } else {
            self.rebuild_order();
        }
        true
    }

    /// Keeps the place of an element whose insert was refused, so that accepted ones below it stay
    /// where their authors put them. It is never visible; `value` is only stored. Returns `false`
    /// when `id` is known.
    pub fn insert_refused(&mut self, after_id: Option<OpId>, id: OpId, value: T) -> bool {
        self.apply_batch(|batch| batch.insert_refused(after_id, id, value))
    }

    fn note_refused(&mut self, id: OpId) {
        self.refused.insert(id);
        self.tombstones.insert(id);
    }

    /// Whether an element hangs below `id`, which has not arrived.
    #[inline]
    pub fn is_awaited(&self, id: OpId) -> bool {
        self.orphan_parents.contains(&id)
    }

    /// Applies multiple insertions and deletes in a scoped batch, running at most one
    /// internal `rebuild_order` pass when the closure returns.
    pub fn apply_batch<R>(&mut self, f: impl FnOnce(&mut RgaBatch<'_, T>) -> R) -> R {
        let mut batch = RgaBatch {
            list: self,
            needs_rebuild: false,
        };
        let out = f(&mut batch);
        if batch.needs_rebuild {
            batch.list.rebuild_order();
        }
        out
    }

    /// Inserts `value` at visible position `index` (clamped to the current visible length).
    /// Returns the resolved `after_id` anchor used for the insertion.
    pub fn insert_at_index(&mut self, index: usize, id: OpId, value: T) -> Option<OpId> {
        let after_id = if index == 0 || self.visible_order.is_empty() {
            None
        } else {
            let anchor_idx = (index - 1).min(self.visible_order.len() - 1);
            self.visible_order.get(anchor_idx).copied()
        };
        self.insert_after(after_id, id, value);
        after_id
    }

    /// Appends `value` after the last currently visible element (or head if empty).
    /// Returns the resolved `after_id` anchor.
    pub fn push_back(&mut self, id: OpId, value: T) -> Option<OpId> {
        let after_id = self.visible_order.last().copied();
        self.insert_after(after_id, id, value);
        after_id
    }

    /// Removes causally stable tombstones from the list once all peers have observed `stable`.
    ///
    /// Preserves exact `visible_order` by only removing deleted nodes (not in `refused`) that are
    /// causally covered by `stable` and either have no children or have a single chain of children
    /// that can be reparented without violating RGA descending-`OpId` sibling ordering.
    /// Returns the number of compacted tombstones.
    pub fn compact(&mut self, stable: &VersionVector) -> usize {
        if self.tombstones.is_empty() {
            return 0;
        }
        let mut children_of: BTreeMap<Option<OpId>, Vec<OpId>> = BTreeMap::new();
        for (&id, node) in &self.nodes {
            children_of.entry(node.after_id).or_default().push(id);
        }

        let mut removed = 0usize;
        let mut changed = true;
        while changed {
            changed = false;
            let candidates: Vec<OpId> = self
                .tombstones
                .iter()
                .copied()
                .filter(|&id| {
                    if self.refused.contains(&id) || !stable.contains(id) {
                        return false;
                    }
                    let del_ok = self
                        .tombstone_ops
                        .get(&id)
                        .copied()
                        .is_none_or(|op| op == OpId::ZERO || stable.contains(op));
                    del_ok && self.nodes.contains_key(&id)
                })
                .collect();

            for id in candidates {
                let Some(node_after) = self.nodes.get(&id).map(|n| n.after_id) else {
                    continue;
                };
                let kids = children_of.get(&Some(id)).cloned().unwrap_or_default();
                if !kids.is_empty() {
                    // Only reparent when no sibling on `node_after` lies between `id` and any
                    // child's `OpId` (preserving RGA descending-OpId order).
                    let (Some(&min_kid), Some(&max_kid)) = (kids.iter().min(), kids.iter().max())
                    else {
                        continue;
                    };
                    let lo = id.min(min_kid);
                    let hi = id.max(max_kid);
                    let siblings = children_of.get(&node_after).map_or(&[][..], Vec::as_slice);
                    if siblings.iter().any(|&s| s != id && s >= lo && s <= hi) {
                        continue;
                    }
                    for &kid in &kids {
                        if let Some(knode) = self.nodes.get_mut(&kid) {
                            knode.after_id = node_after;
                        }
                    }
                    if let Some(parent_kids) = children_of.get_mut(&node_after) {
                        parent_kids.extend(kids);
                    }
                    children_of.remove(&Some(id));
                }
                if let Some(parent_kids) = children_of.get_mut(&node_after) {
                    parent_kids.retain(|&x| x != id);
                }
                self.nodes.remove(&id);
                self.tombstones.remove(&id);
                self.tombstone_ops.remove(&id);
                removed += 1;
                changed = true;
            }
        }

        if removed > 0 {
            self.rebuild_order();
        }
        removed
    }

    /// Marks `target_id` as tombstoned (supports delete-before-insert arrival).
    /// Returns `true` if `target_id` was not already tombstoned.
    pub fn delete(&mut self, target_id: OpId) -> bool {
        self.delete_with_op(target_id, OpId::ZERO)
    }

    /// Marks `target_id` as tombstoned, associating `remove_op` for causal delta pruning.
    pub fn delete_with_op(&mut self, target_id: OpId, remove_op: OpId) -> bool {
        let (newly, became_hidden) = self.record_delete(target_id, remove_op);
        if became_hidden
            && let Some(pos) = self.visible_order.iter().rposition(|&id| id == target_id)
        {
            self.visible_order.remove(pos);
        }
        newly
    }

    /// Borrows the [`RgaNode`] stored under `id` (including tombstoned nodes), if present.
    #[inline]
    pub fn get(&self, id: OpId) -> Option<&RgaNode<T>> {
        self.nodes.get(&id)
    }

    /// Returns `true` if `id` has been tombstoned.
    #[inline]
    pub fn is_deleted(&self, id: OpId) -> bool {
        self.tombstones.contains(&id)
    }

    /// Returns the total number of stored nodes, including tombstones.
    #[inline]
    pub fn total_nodes(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the number of currently visible (non-deleted) elements.
    #[inline]
    pub fn visible_len(&self) -> usize {
        self.visible_order.len()
    }

    /// Returns `true` when no visible elements remain in the list.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.visible_order.is_empty()
    }

    /// Returns the eagerly cached visible node IDs in deterministic RGA order (0 heap allocs).
    #[inline]
    pub fn visible_ids(&self) -> &[OpId] {
        &self.visible_order
    }

    /// Returns all cached node IDs (including tombstones) in deterministic RGA order (0 allocs).
    #[inline]
    pub fn all_ids(&self) -> &[OpId] {
        &self.all_order
    }

    /// Zero-allocation iterator over visible nodes in deterministic RGA order.
    #[inline]
    pub fn iter_visible(&self) -> impl Iterator<Item = &RgaNode<T>> {
        self.visible_order
            .iter()
            .filter_map(|id| self.nodes.get(id))
    }

    /// Returns all visible nodes in deterministic RGA order.
    pub fn visible_nodes(&self) -> Vec<&RgaNode<T>> {
        let mut out = Vec::with_capacity(self.visible_order.len());
        out.extend(self.iter_visible());
        out
    }

    /// Returns all nodes (including tombstones) in deterministic RGA order.
    pub fn all_nodes_ordered(&self) -> Vec<&RgaNode<T>> {
        let mut out = Vec::with_capacity(self.all_order.len());
        out.extend(self.all_order.iter().filter_map(|id| self.nodes.get(id)));
        out
    }

    fn record_delete(&mut self, target_id: OpId, remove_op: OpId) -> (bool, bool) {
        let newly = self.tombstones.insert(target_id);
        if remove_op.seq > 0 {
            self.tombstone_ops
                .entry(target_id)
                .and_modify(|existing| {
                    if existing.seq == 0 {
                        *existing = remove_op;
                    }
                })
                .or_insert(remove_op);
        }
        let mut became_hidden = false;
        if let Some(node) = self.nodes.get_mut(&target_id)
            && !node.deleted
        {
            node.deleted = true;
            became_hidden = true;
        }
        (newly, became_hidden)
    }

    fn insert_node_only(&mut self, after_id: Option<OpId>, id: OpId, value: T) -> bool {
        if self.nodes.contains_key(&id) {
            return false;
        }
        let sanitized_after = if after_id == Some(id) { None } else { after_id };
        let deleted = self.tombstones.contains(&id);
        self.nodes.insert(
            id,
            RgaNode {
                id,
                after_id: sanitized_after,
                value,
                deleted,
            },
        );
        true
    }
}

impl<T: Clone> RgaList<T> {
    /// Materializes the current visible sequence in deterministic RGA order.
    pub fn to_vec(&self) -> Vec<T> {
        let mut out = Vec::with_capacity(self.visible_order.len());
        out.extend(self.iter_visible().map(|n| n.value.clone()));
        out
    }

    /// Extracts all insertions (in topological `all_order` so parents precede descendants) and
    /// deletes not yet covered by `since`.
    pub fn delta_since(&self, since: &VersionVector) -> RgaDelta<T> {
        let mut delta = RgaDelta::default();
        for &id in &self.all_order {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let out = if self.refused.contains(&id) {
                &mut delta.refused
            } else if since.contains(id) {
                continue;
            } else {
                &mut delta.inserts
            };
            out.push((id, node.after_id, node.value.clone()));
        }
        for &target_id in &self.tombstones {
            let remove_op = self
                .tombstone_ops
                .get(&target_id)
                .copied()
                .unwrap_or(OpId::ZERO);
            if !since.contains(remove_op) {
                delta.deletes.push((target_id, remove_op));
            }
        }
        delta
    }

    /// Applies an [`RgaDelta`] idempotently. Returns `true` if logical state changed.
    pub fn merge_delta(&mut self, delta: &RgaDelta<T>) -> bool {
        if delta.deletes.is_empty() && delta.refused.is_empty() && delta.inserts.len() == 1 {
            let (id, after_id, value) = &delta.inserts[0];
            return self.insert_after(*after_id, *id, value.clone());
        }
        if delta.inserts.is_empty() && delta.refused.is_empty() && delta.deletes.len() == 1 {
            let (target_id, remove_op) = delta.deletes[0];
            return self.delete_with_op(target_id, remove_op);
        }

        self.apply_batch(|batch| {
            let mut changed = false;
            for &(target_id, remove_op) in &delta.deletes {
                if batch.delete_with_op(target_id, remove_op) {
                    changed = true;
                }
            }
            for (id, after_id, value) in &delta.refused {
                changed |= batch.insert_refused(*after_id, *id, value.clone());
            }
            for (id, after_id, value) in &delta.inserts {
                if batch.insert_after(*after_id, *id, value.clone()) {
                    changed = true;
                }
            }
            changed
        })
    }

    /// Full join-semilattice merge with another [`RgaList`].
    /// Commutative, associative, and idempotent.
    pub fn merge(&mut self, other: &Self) -> bool {
        self.apply_batch(|batch| {
            let mut changed = false;
            for &target_id in &other.tombstones {
                let remove_op = other
                    .tombstone_ops
                    .get(&target_id)
                    .copied()
                    .unwrap_or(OpId::ZERO);
                if batch.delete_with_op(target_id, remove_op) {
                    changed = true;
                }
            }
            for (&id, node) in &other.nodes {
                if other.refused.contains(&id) {
                    changed |= batch.insert_refused(node.after_id, id, node.value.clone());
                } else if batch.insert_after(node.after_id, id, node.value.clone()) {
                    changed = true;
                }
            }
            changed
        })
    }
}
