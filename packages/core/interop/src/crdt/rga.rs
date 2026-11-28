//! Replicated Growable Array (`RgaList<T>`) for convergent ordered sequences.
//!
//! Each element is uniquely identified by an [`OpId`] and anchored to `after_id: Option<OpId>`.
//! Concurrent insertions at the same anchor are ordered by descending [`OpId`]. Linear order
//! is maintained eagerly in dense `all_order` / `visible_order` vectors (O(1) fast path for
//! sequential appends and head/leaf inserts; flat-index iterative pre-order DFS rebuild on
//! out-of-order parent resolution, concurrent lower-`OpId` sibling inserts, or malformed cycles),
//! guaranteeing strict commutativity, associativity, idempotence, and **0 heap allocations** on
//! steady-state reads (`visible_ids`, `visible_ids_slice`, `all_ids`, `iter_visible`).

use std::collections::{BTreeMap, BTreeSet};

use super::hlc::{OpId, VersionVector};

/// One element in an [`RgaList`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgaNode<T> {
    pub id: OpId,
    pub after_id: Option<OpId>,
    pub value: T,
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
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inserts.is_empty() && self.deletes.is_empty()
    }
}

/// Replicated Growable Array with tombstoned deletes, descending `OpId` tie-breaking,
/// and eagerly cached zero-allocation read linearization.
#[derive(Debug, Clone)]
pub struct RgaList<T> {
    nodes: BTreeMap<OpId, RgaNode<T>>,
    tombstones: BTreeSet<OpId>,
    /// Earliest known `remove_op` per tombstoned node for minimal causal deltas.
    tombstone_ops: BTreeMap<OpId, OpId>,
    /// Eagerly maintained complete pre-order linearization (including tombstones).
    all_order: Vec<OpId>,
    /// Eagerly maintained visible-only pre-order linearization (`!node.deleted`).
    visible_order: Vec<OpId>,
    /// Number of nodes whose `after_id` points to a parent not yet present in `nodes`.
    orphan_count: usize,
    /// True if any cyclic anchor component required fallback ordering.
    has_cycle: bool,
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
    #[inline]
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::new(),
            tombstones: BTreeSet::new(),
            tombstone_ops: BTreeMap::new(),
            all_order: Vec::new(),
            visible_order: Vec::new(),
            orphan_count: 0,
            has_cycle: false,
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

        // Attempt O(1) / exact incremental linearization when there are no pending orphans
        // or cycles (so `id` cannot be an awaited parent of any existing node).
        let fast_pos = if self.orphan_count == 0 && !self.has_cycle {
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

    #[inline]
    pub fn get(&self, id: OpId) -> Option<&RgaNode<T>> {
        self.nodes.get(&id)
    }

    #[inline]
    pub fn is_deleted(&self, id: OpId) -> bool {
        self.tombstones.contains(&id)
    }

    #[inline]
    pub fn total_nodes(&self) -> usize {
        self.nodes.len()
    }

    #[inline]
    pub fn visible_len(&self) -> usize {
        self.visible_order.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.visible_order.is_empty()
    }

    /// Returns the eagerly cached visible node IDs in deterministic RGA order (0 heap allocs).
    #[inline]
    pub fn visible_ids(&self) -> &[OpId] {
        &self.visible_order
    }

    /// Returns the cached visible node IDs in deterministic RGA order (0 heap allocs).
    #[inline]
    pub fn visible_ids_slice(&mut self) -> &[OpId] {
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
                if self.all_order.first().is_none_or(|&first_root| id > first_root) {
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
                    if existing.seq == 0 || remove_op < *existing {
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
    /// sibling order. Reuses `all_order` and `visible_order` buffers in place and guarantees
    /// termination even when out-of-order orphan nodes or malformed anchor cycles exist.
    fn rebuild_order(&mut self) {
        self.all_order.clear();
        self.visible_order.clear();
        self.orphan_count = 0;
        self.has_cycle = false;

        let n = self.nodes.len();
        if n == 0 {
            return;
        }

        let mut keys: Vec<OpId> = Vec::with_capacity(n);
        let mut deleted_flags: Vec<bool> = Vec::with_capacity(n);
        let mut after_ids: Vec<Option<OpId>> = Vec::with_capacity(n);
        for (&id, node) in &self.nodes {
            keys.push(id);
            deleted_flags.push(node.deleted);
            after_ids.push(node.after_id);
        }

        const NONE: usize = usize::MAX;
        let mut first_child = vec![NONE; n];
        let mut next_sibling = vec![NONE; n];
        let mut is_root = vec![false; n];

        // Iterate descending so prepending to each parent's child list stores children in
        // ascending OpId order; pushing onto the LIFO stack pops highest OpId first.
        for i in (0..n).rev() {
            match after_ids[i] {
                Some(parent) => match keys.binary_search(&parent) {
                    Ok(p_idx) => {
                        next_sibling[i] = first_child[p_idx];
                        first_child[p_idx] = i;
                    }
                    Err(_) => {
                        self.orphan_count += 1;
                        is_root[i] = true;
                    }
                },
                None => {
                    is_root[i] = true;
                }
            }
        }

        let mut visited = vec![false; n];
        let mut visited_count = 0usize;
        let mut stack: Vec<usize> = Vec::with_capacity(n);

        for (i, &root) in is_root.iter().enumerate() {
            if root {
                stack.push(i);
            }
        }

        self.all_order.reserve(n);
        let drain_stack = |stack: &mut Vec<usize>,
                           visited: &mut [bool],
                           visited_count: &mut usize,
                           all_order: &mut Vec<OpId>,
                           visible_order: &mut Vec<OpId>| {
            while let Some(idx) = stack.pop() {
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                *visited_count += 1;
                let id = keys[idx];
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
            &mut stack,
            &mut visited,
            &mut visited_count,
            &mut self.all_order,
            &mut self.visible_order,
        );

        // Defensive fallback: if any cyclic component had no external root, visit remaining
        // nodes deterministically from highest OpId downward.
        if visited_count < n {
            self.has_cycle = true;
            for i in (0..n).rev() {
                if visited[i] {
                    continue;
                }
                stack.push(i);
                drain_stack(
                    &mut stack,
                    &mut visited,
                    &mut visited_count,
                    &mut self.all_order,
                    &mut self.visible_order,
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

    /// Extracts all insertions and deletes not yet covered by `since`.
    pub fn delta_since(&self, since: &VersionVector) -> RgaDelta<T> {
        let mut delta = RgaDelta::default();
        for (&id, node) in &self.nodes {
            if !since.contains(id) {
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

        let mut changed = false;
        let mut needs_rebuild = false;
        for &(target_id, remove_op) in &delta.deletes {
            let (newly, became_hidden) = self.record_delete(target_id, remove_op);
            if newly {
                changed = true;
            }
            if became_hidden {
                needs_rebuild = true;
            }
        }
        for (id, after_id, value) in &delta.inserts {
            if self.insert_node_only(*after_id, *id, value.clone()) {
                changed = true;
                needs_rebuild = true;
            }
        }
        if needs_rebuild {
            self.rebuild_order();
        }
        changed
    }

    /// Full join-semilattice merge with another [`RgaList`].
    /// Commutative, associative, and idempotent.
    pub fn merge(&mut self, other: &Self) -> bool {
        let mut changed = false;
        let mut needs_rebuild = false;
        for &target_id in &other.tombstones {
            let remove_op = other
                .tombstone_ops
                .get(&target_id)
                .copied()
                .unwrap_or(OpId::ZERO);
            let (newly, became_hidden) = self.record_delete(target_id, remove_op);
            if newly {
                changed = true;
            }
            if became_hidden {
                needs_rebuild = true;
            }
        }
        for (&id, node) in &other.nodes {
            if self.insert_node_only(node.after_id, id, node.value.clone()) {
                changed = true;
                needs_rebuild = true;
            }
        }
        if needs_rebuild {
            self.rebuild_order();
        }
        changed
    }
}
