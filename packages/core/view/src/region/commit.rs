//! Atomic pre-commit validation ([`ChildGroupTree::try_commit_dirty_parents`]) and resilient
//! production flushing ([`ChildGroupTree::commit_dirty_parents`]) for [`ChildGroupTree`].

use core::fmt;

use nativeview_store::{NodeId, NodeStore, Transaction};

use super::{ChildGroupTree, RegionChild, RegionEntry, RegionId, RegionSlot};

/// Error returned by [`ChildGroupTree::try_commit_dirty_parents`] on pre-commit validation failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitError {
    /// Flattened child node is no longer live in `NodeStore`.
    DeadNode(NodeId),
    /// `NodeId::ROOT` cannot be attached as a child of any parent.
    RootAsChild,
    /// Concrete `NodeId` appeared more than once across the dirty commit batch.
    DuplicateChild(NodeId),
    /// Committing the batch would introduce a parent/child cycle involving this node.
    Cycle(NodeId),
    /// `Transaction::try_set_children` rejected the child list for this parent.
    StoreRejected(NodeId),
}

impl fmt::Display for CommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadNode(id) => write!(f, "dead node {id:?} in region commit"),
            Self::RootAsChild => f.write_str("NodeId::ROOT cannot be committed as a child"),
            Self::DuplicateChild(id) => write!(f, "duplicate child {id:?} in region commit"),
            Self::Cycle(id) => write!(f, "parent/child cycle detected at {id:?} in region commit"),
            Self::StoreRejected(id) => write!(f, "NodeStore rejected set_children for {id:?}"),
        }
    }
}

impl std::error::Error for CommitError {}

impl ChildGroupTree {
    /// Appends the live `NodeId`s `region` currently contributes to its parent (active branches
    /// only, in order) to `out`.
    pub fn collect_nodes(&self, store: &NodeStore, region: RegionId, out: &mut Vec<NodeId>) {
        let _ = flatten_region(&self.slots, store, region, out, false);
    }

    /// Atomically validates every dirty parent's flattened child list (rejecting dead nodes,
    /// `NodeId::ROOT`, duplicates, and cycles BEFORE mutating `NodeStore`) and commits via
    /// `tx.try_set_children` in topological order with zero speculative detaches. Zero heap
    /// allocations in steady state.
    pub fn try_commit_dirty_parents(
        &mut self,
        tx: &mut Transaction<'_>,
    ) -> Result<u64, CommitError> {
        let prepared = self.prepare_pending_parents(tx.store(), true)?;
        if prepared == 0 {
            return Ok(0);
        }
        if let Err(err) = self.validate_pending_batch(tx.store()) {
            self.clear_pending_lookup();
            return Err(err);
        }
        let result = self.commit_validated_batch(tx);
        self.clear_pending_lookup();
        result
    }

    /// Flattens every dirty parent once and commits via `tx.try_set_children`.
    ///
    /// Uses the zero-allocation atomic batch fast path when every dirty parent is valid; if any
    /// parent introduces a cycle, duplicate child, or `NodeId::ROOT`, falls back to committing
    /// each valid sibling parent independently so one bad parent never drops an entire frame.
    pub fn commit_dirty_parents(&mut self, tx: &mut Transaction<'_>) -> u64 {
        let Ok(prepared) = self.prepare_pending_parents(tx.store(), false) else {
            return 0;
        };
        if prepared == 0 {
            return 0;
        }
        let commits = if self.validate_pending_batch(tx.store()).is_ok() {
            self.commit_validated_batch(tx).unwrap_or(0)
        } else {
            self.commit_resilient_per_parent(tx)
        };
        self.clear_pending_lookup();
        commits
    }

    fn clear_pending_lookup(&mut self) {
        for &(parent, _, _) in &self.pending_parents {
            let _ = self.pending_parent_idx.remove(parent);
        }
        self.pending_parents.clear();
    }

    fn prepare_pending_parents(
        &mut self,
        store: &NodeStore,
        strict_dead: bool,
    ) -> Result<usize, CommitError> {
        if self.dirty_parents.is_empty() {
            return Ok(0);
        }
        self.pending_parents.clear();
        self.child_scratch.clear();
        for idx in 0..self.dirty_parents.len() {
            let parent = self.dirty_parents[idx];
            let _ = self.dirty_flags.remove(parent);
            let Some(&root_region) = self.parent_roots.get(parent) else {
                continue;
            };
            if !store.is_live(parent) {
                continue;
            }
            let start = self.child_scratch.len();
            if let Err(dead) = flatten_region(
                &self.slots,
                store,
                root_region,
                &mut self.child_scratch,
                strict_dead,
            ) {
                for &rem in &self.dirty_parents[idx + 1..] {
                    let _ = self.dirty_flags.remove(rem);
                }
                self.dirty_parents.clear();
                self.clear_pending_lookup();
                return Err(CommitError::DeadNode(dead));
            }
            let end = self.child_scratch.len();
            let p_idx = u32::try_from(self.pending_parents.len()).unwrap_or(u32::MAX);
            self.pending_parents.push((parent, start, end));
            self.pending_parent_idx.insert(parent, p_idx);
        }
        self.dirty_parents.clear();
        Ok(self.pending_parents.len())
    }

    fn validate_pending_batch(&mut self, store: &NodeStore) -> Result<(), CommitError> {
        self.commit_epoch = self.commit_epoch.wrapping_add(1);
        if self.commit_epoch == 0 {
            self.seen_child_parent.reset();
            self.commit_epoch = 1;
        }
        let epoch = self.commit_epoch;
        for &(parent, start, end) in &self.pending_parents {
            for &child in &self.child_scratch[start..end] {
                if child == NodeId::ROOT {
                    return Err(CommitError::RootAsChild);
                }
                if child == parent {
                    return Err(CommitError::Cycle(parent));
                }
                if self
                    .seen_child_parent
                    .get(child)
                    .is_some_and(|&(ep, _)| ep == epoch)
                {
                    return Err(CommitError::DuplicateChild(child));
                }
                self.seen_child_parent.insert(child, (epoch, parent));
            }
        }
        let store_limit = store.live_count();
        for &(parent, _, _) in &self.pending_parents {
            let mut cur = parent;
            for hops in 1..=store_limit + 1 {
                let next_parent = match self.seen_child_parent.get(cur) {
                    Some(&(ep, new_p)) if ep == epoch => Some(new_p),
                    _ => store
                        .parent(cur)
                        .filter(|&old_p| self.pending_parent_idx.get(old_p).is_none()),
                };
                let Some(p) = next_parent else {
                    break;
                };
                if p == parent || hops > store_limit {
                    return Err(CommitError::Cycle(parent));
                }
                cur = p;
            }
        }
        Ok(())
    }

    /// Commits a pre-validated acyclic batch in topological passes. If remaining dirty parents
    /// are mutually blocked by old ancestor edges (e.g. `U -> B -> A` with non-dirty `U` and
    /// target `A -> [B], B -> [U]`), clearing the remaining dirty parents' old children leaves
    /// only non-dirty and already-committed target edges (all members of the validated acyclic
    /// target graph), so the following pass always completes with zero partial rejections.
    fn commit_validated_batch(&mut self, tx: &mut Transaction<'_>) -> Result<u64, CommitError> {
        let count = self.pending_parents.len();
        self.pending_done.clear();
        self.pending_done.resize(count, false);
        let (mut remaining, mut commits) = (count, 0u64);
        let mut detached_remaining = false;
        while remaining > 0 {
            let mut progress = false;
            for i in 0..count {
                if !self.pending_done[i] {
                    let (parent, start, end) = self.pending_parents[i];
                    if tx.try_set_children(parent, &self.child_scratch[start..end]) {
                        self.pending_done[i] = true;
                        remaining -= 1;
                        commits += 1;
                        progress = true;
                    }
                }
            }
            if !progress {
                if !detached_remaining {
                    detached_remaining = true;
                    let mut detached_any = false;
                    for i in 0..count {
                        if !self.pending_done[i] {
                            let (parent, _, _) = self.pending_parents[i];
                            if tx.try_set_children(parent, &[]) {
                                detached_any = true;
                            }
                        }
                    }
                    if detached_any {
                        continue;
                    }
                }
                let failed = (0..count)
                    .find(|&i| !self.pending_done[i])
                    .map_or(NodeId::NULL, |i| self.pending_parents[i].0);
                return Err(CommitError::StoreRejected(failed));
            }
        }
        Ok(commits)
    }

    /// Resilient fallback used only by [`Self::commit_dirty_parents`] when whole-batch validation
    /// detects an invalid parent: commits every individually valid dirty parent so sibling updates
    /// on the same frame are never lost.
    fn commit_resilient_per_parent(&mut self, tx: &mut Transaction<'_>) -> u64 {
        let count = self.pending_parents.len();
        self.pending_done.clear();
        self.pending_done.resize(count, false);
        let mut commits = 0u64;
        loop {
            let mut progress = false;
            for i in 0..count {
                if !self.pending_done[i] {
                    let (parent, start, end) = self.pending_parents[i];
                    if tx.try_set_children(parent, &self.child_scratch[start..end]) {
                        self.pending_done[i] = true;
                        commits += 1;
                        progress = true;
                    }
                }
            }
            if !progress {
                break;
            }
        }
        commits
    }
}

fn flatten_region(
    slots: &[RegionEntry],
    store: &NodeStore,
    region: RegionId,
    out: &mut Vec<NodeId>,
    strict_dead: bool,
) -> Result<(), NodeId> {
    let Some(entry) = slots.get(region.index()) else {
        return Ok(());
    };
    if entry.generation != region.generation() {
        return Ok(());
    }
    match &entry.slot {
        RegionSlot::Group { children, .. } => {
            for &child in children {
                match child {
                    RegionChild::Node(nid) if store.is_live(nid) => out.push(nid),
                    RegionChild::Node(nid) if strict_dead => return Err(nid),
                    RegionChild::Node(_) => {}
                    RegionChild::Group(sub) => {
                        flatten_region(slots, store, sub, out, strict_dead)?;
                    }
                }
            }
        }
        RegionSlot::Switch {
            active, branches, ..
        } => {
            flatten_region(
                slots,
                store,
                branches[(*active as usize).min(1)],
                out,
                strict_dead,
            )?;
        }
        RegionSlot::Free => {}
    }
    Ok(())
}
