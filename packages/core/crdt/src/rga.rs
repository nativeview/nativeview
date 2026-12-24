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

use super::hlc::{OpId, VersionVector};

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
}

impl<T> Default for RgaDelta<T> {
    fn default() -> Self {
        Self {
            inserts: Vec::new(),
            deletes: Vec::new(),
        }
    }
}

impl<T> RgaDelta<T> {
    /// Returns `true` when this delta contains neither inserts nor deletes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inserts.is_empty() && self.deletes.is_empty()
    }
}

/// Reusable flat-index scratch buffers for [`RgaList::rebuild_order`] (zero heap allocations on
/// warm rebuilds; stays empty until a rebuild is actually required).
#[derive(Debug, Clone, Default)]
struct RgaRebuildScratch {
    keys: Vec<OpId>,
    deleted_flags: Vec<bool>,
    after_ids: Vec<Option<OpId>>,
    first_child: Vec<usize>,
    next_sibling: Vec<usize>,
    is_root: Vec<bool>,
    visited: Vec<bool>,
    stack: Vec<usize>,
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

    fn try_find_fast_insert_pos(
        &self,
        after_id: Option<OpId>,
        id: OpId,
        parent_exists: bool,
    ) -> Option<usize> {
        match after_id {
            None => {
                if self
                    .all_order
                    .first()
                    .is_none_or(|&first_root| id > first_root || self.cycle_nodes.contains(&first_root))
                {
                    Some(0)
                } else {
                    None
                }
            }
            Some(parent) => {
                if !parent_exists {
                    return None;
                }
                let parent_idx = if self.all_order.last() == Some(&parent) {
                    self.all_order.len() - 1
                } else {
                    self.all_order.iter().rposition(|&x| x == parent)?
                };
                let pos = parent_idx + 1;
                if pos == self.all_order.len() {
                    return Some(pos);
                }
                let next_id = self.all_order[pos];
                let next_after = self.nodes.get(&next_id)?.after_id;
                if next_after != Some(parent) || id > next_id {
                    Some(pos)
                } else {
                    None
                }
            }
        }
    }

    fn insert_into_cached_orders(&mut self, insert_pos: usize, id: OpId, deleted: bool) {
        if !deleted {
            if insert_pos == self.all_order.len() {
                self.visible_order.push(id);
            } else if insert_pos == 0 {
                self.visible_order.insert(0, id);
            } else {
                let prev_visible = self.all_order[..insert_pos]
                    .iter()
                    .rev()
                    .copied()
                    .find(|prev_id| self.nodes.get(prev_id).is_some_and(|n| !n.deleted));
                match prev_visible {
                    None => self.visible_order.insert(0, id),
                    Some(prev_id) => {
                        if self.visible_order.last() == Some(&prev_id) {
                            self.visible_order.push(id);
                        } else if let Some(vis_idx) =
                            self.visible_order.iter().rposition(|&x| x == prev_id)
                        {
                            self.visible_order.insert(vis_idx + 1, id);
                        } else {
                            self.visible_order.push(id);
                        }
                    }
                }
            }
        }

        if insert_pos == self.all_order.len() {
            self.all_order.push(id);
        } else {
            self.all_order.insert(insert_pos, id);
        }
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

    /// Flat-index iterative pre-order DFS over the anchor forest with descending `OpId`
    /// sibling order. Reuses `all_order`, `visible_order`, and `scratch` buffers in place and
    /// guarantees termination even when out-of-order orphan nodes or malformed anchor cycles exist.
    fn rebuild_order(&mut self) {
        self.all_order.clear();
        self.visible_order.clear();
        self.orphan_parents.clear();
        self.cycle_nodes.clear();

        let n = self.nodes.len();
        if n == 0 {
            return;
        }

        const NONE: usize = usize::MAX;
        let sc = self
            .scratch
            .get_or_insert_with(|| Box::new(RgaRebuildScratch::default()));
        sc.keys.clear();
        sc.deleted_flags.clear();
        sc.after_ids.clear();
        sc.keys.reserve(n);
        sc.deleted_flags.reserve(n);
        sc.after_ids.reserve(n);
        for (&id, node) in &self.nodes {
            sc.keys.push(id);
            sc.deleted_flags.push(node.deleted);
            sc.after_ids.push(node.after_id);
        }

        sc.first_child.clear();
        sc.first_child.resize(n, NONE);
        sc.next_sibling.clear();
        sc.next_sibling.resize(n, NONE);
        sc.is_root.clear();
        sc.is_root.resize(n, false);
        sc.visited.clear();
        sc.visited.resize(n, false);
        sc.stack.clear();

        // Iterate descending so prepending to each parent's child list stores children in
        // ascending OpId order; pushing onto the LIFO stack pops highest OpId first.
        for i in (0..n).rev() {
            match sc.after_ids[i] {
                Some(parent) => match sc.keys.binary_search(&parent) {
                    Ok(p_idx) => {
                        sc.next_sibling[i] = sc.first_child[p_idx];
                        sc.first_child[p_idx] = i;
                    }
                    Err(_) => {
                        self.orphan_parents.insert(parent);
                        sc.is_root[i] = true;
                    }
                },
                None => {
                    sc.is_root[i] = true;
                }
            }
        }

        let mut visited_count = 0usize;
        for (i, &root) in sc.is_root.iter().enumerate() {
            if root {
                sc.stack.push(i);
            }
        }

        self.all_order.reserve(n);
        let keys = &sc.keys;
        let deleted_flags = &sc.deleted_flags;
        let first_child = &sc.first_child;
        let next_sibling = &sc.next_sibling;
        let stack = &mut sc.stack;
        let visited = &mut sc.visited;

        let drain_stack = |stack: &mut Vec<usize>,
                           visited: &mut [bool],
                           visited_count: &mut usize,
                           all_order: &mut Vec<OpId>,
                           visible_order: &mut Vec<OpId>,
                           mut cycle_sink: Option<&mut BTreeSet<OpId>>| {
            while let Some(idx) = stack.pop() {
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                *visited_count += 1;
                let id = keys[idx];
                if let Some(sink) = cycle_sink.as_deref_mut() {
                    sink.insert(id);
                }
                all_order.push(id);
                if !deleted_flags[idx] {
                    visible_order.push(id);
                }
                let mut child = first_child[idx];
                while child != NONE {
                    stack.push(child);
                    child = next_sibling[child];
                }
            }
        };

        drain_stack(
            stack,
            visited,
            &mut visited_count,
            &mut self.all_order,
            &mut self.visible_order,
            None,
        );

        // Defensive fallback: if any cyclic component had no external root, visit remaining
        // nodes deterministically from highest OpId downward.
        if visited_count < n {
            for i in (0..n).rev() {
                if visited[i] {
                    continue;
                }
                stack.push(i);
                drain_stack(
                    stack,
                    visited,
                    &mut visited_count,
                    &mut self.all_order,
                    &mut self.visible_order,
                    Some(&mut self.cycle_nodes),
                );
            }
        }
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
            if !since.contains(id)
                && let Some(node) = self.nodes.get(&id)
            {
                delta.inserts.push((id, node.after_id, node.value.clone()));
            }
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
        if delta.deletes.is_empty() && delta.inserts.len() == 1 {
            let (id, after_id, value) = &delta.inserts[0];
            return self.insert_after(*after_id, *id, value.clone());
        }
        if delta.inserts.is_empty() && delta.deletes.len() == 1 {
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
                if batch.insert_after(node.after_id, id, node.value.clone()) {
                    changed = true;
                }
            }
            changed
        })
    }
}
