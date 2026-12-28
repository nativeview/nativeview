//! Deferred batched `ChildGroup` region tree with zero dummy nodes in `NodeStore`, zero overhead
//! on static containers, generational [`RegionId`] handles preventing ABA dangling owners,
//! root-only `parent: NodeId` storage for O(1) reparenting, and isolated inactive
//! [`Region::Switch`] branches.

mod commit;
mod types;

use nativeview_store::{NodeId, NodeSlotTable};
use smallvec::SmallVec;

pub use commit::CommitError;
pub use types::{Region, RegionChild, RegionId, ReparentError};
pub(crate) use types::{RegionEntry, RegionOwner, RegionSlot, next_generation};

/// Per-surface region forest mapping dynamic containers (`Show`, `Match`, `For`, `ForKeyed`,
/// `KeyedRemount`, `SuspenseBoundary`, `ErrorBoundary`) onto batched `tx.try_set_children` calls.
#[derive(Default)]
pub struct ChildGroupTree {
    pub(crate) slots: Vec<RegionEntry>,
    free_list: Vec<u32>,
    pub(crate) parent_roots: NodeSlotTable<RegionId>,
    pub(crate) dirty_flags: NodeSlotTable<bool>,
    pub(crate) dirty_parents: Vec<NodeId>,
    pub(crate) child_scratch: Vec<NodeId>,
    pub(crate) pending_parents: Vec<(NodeId, usize, usize)>,
    pub(crate) pending_parent_idx: NodeSlotTable<u32>,
    pub(crate) seen_child_parent: NodeSlotTable<(u32, NodeId)>,
    pub(crate) commit_epoch: u32,
    pub(crate) pending_done: Vec<bool>,
    child_filter_scratch: Vec<RegionChild>,
}

impl ChildGroupTree {
    /// Creates an empty [`ChildGroupTree`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets all region state while retaining scratch capacities.
    pub fn reset(&mut self) {
        self.slots.clear();
        self.free_list.clear();
        self.parent_roots.reset();
        self.dirty_flags.reset();
        self.dirty_parents.clear();
        self.child_scratch.clear();
        self.pending_parents.clear();
        self.pending_parent_idx.reset();
        self.seen_child_parent.reset();
        self.pending_done.clear();
        self.child_filter_scratch.clear();
        self.commit_epoch = 0;
    }

    #[inline]
    pub(crate) fn slot(&self, id: RegionId) -> Option<&RegionSlot> {
        let entry = self.slots.get(id.index())?;
        (entry.generation == id.generation()).then_some(&entry.slot)
    }

    #[inline]
    fn slot_mut(&mut self, id: RegionId) -> Option<&mut RegionSlot> {
        let entry = self.slots.get_mut(id.index())?;
        (entry.generation == id.generation()).then_some(&mut entry.slot)
    }

    fn alloc_slot(&mut self, slot: RegionSlot) -> RegionId {
        if let Some(idx) = self.free_list.pop() {
            let entry = &mut self.slots[idx as usize];
            entry.slot = slot;
            return RegionId::new(idx, entry.generation);
        }
        let idx = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
        self.slots.push(RegionEntry {
            generation: 1,
            slot,
        });
        RegionId::new(idx, 1)
    }

    #[inline]
    fn alloc_group(&mut self, owner: RegionOwner) -> RegionId {
        self.alloc_slot(RegionSlot::Group {
            owner,
            children: SmallVec::new(),
        })
    }

    #[inline]
    fn mark_active_dirty(&mut self, region: RegionId) {
        if let Some(parent) = self.active_parent(region) {
            self.mark_parent_dirty(parent);
        }
    }

    fn attach_child(&mut self, owner: RegionId, child: RegionId) {
        if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(owner) {
            children.push(RegionChild::Group(child));
        }
        self.mark_active_dirty(owner);
    }

    /// Returns the root [`RegionId`] bound to `parent`, if `parent` has been promoted.
    #[inline]
    pub fn root_of(&self, parent: NodeId) -> Option<RegionId> {
        self.parent_roots.get(parent).copied()
    }

    /// Creates and binds the root [`RegionId`] for `parent`. If `parent` is already backed by a
    /// root region (e.g. via [`Self::ensure_root_from_store`]), returns the existing root instead
    /// of overwriting it and marks `parent` dirty.
    pub fn create_root_group(&mut self, parent: NodeId) -> RegionId {
        if let Some(&existing) = self.parent_roots.get(parent)
            && self.slot(existing).is_some()
        {
            self.mark_parent_dirty(parent);
            return existing;
        }
        let rid = self.alloc_group(RegionOwner::Root(parent));
        self.parent_roots.insert(parent, rid);
        self.mark_parent_dirty(parent);
        rid
    }

    /// Promotes a `Direct`-mode container `parent` with pre-existing `NodeStore` children into a
    /// root region preserving child order. Returns the existing root untouched if already promoted.
    pub fn ensure_root_from_store(
        &mut self,
        parent: NodeId,
        existing_children: &[NodeId],
    ) -> RegionId {
        if let Some(&rid) = self.parent_roots.get(parent)
            && self.slot(rid).is_some()
        {
            return rid;
        }
        let children = existing_children
            .iter()
            .copied()
            .map(RegionChild::Node)
            .collect();
        let rid = self.alloc_slot(RegionSlot::Group {
            owner: RegionOwner::Root(parent),
            children,
        });
        self.parent_roots.insert(parent, rid);
        rid
    }

    /// Allocates a nested group attached to `owner`.
    pub fn create_child_group(&mut self, owner: RegionId) -> RegionId {
        let rid = self.alloc_group(RegionOwner::Group(owner));
        self.attach_child(owner, rid);
        rid
    }

    /// Allocates a detached child group (recording `owner` for active checks) without appending it
    /// to `owner` yet — used by `For` / `ForKeyed` row reconciliation.
    pub fn create_detached_group(&mut self, owner: RegionId) -> RegionId {
        self.alloc_group(RegionOwner::Group(owner))
    }

    /// Allocates a two-branch `Switch` (`branches[0]`, `branches[1]`) attached to `owner`.
    pub fn create_child_switch(
        &mut self,
        owner: RegionId,
        initial_active: u8,
    ) -> (RegionId, [RegionId; 2]) {
        let placeholder = RegionId::new(0, 0);
        let switch_id = self.alloc_slot(RegionSlot::Switch {
            owner: RegionOwner::Group(owner),
            active: initial_active.min(1),
            branches: [placeholder, placeholder],
        });
        let b0 = self.alloc_group(RegionOwner::Switch {
            switch: switch_id,
            branch: 0,
        });
        let b1 = self.alloc_group(RegionOwner::Switch {
            switch: switch_id,
            branch: 1,
        });
        if let Some(RegionSlot::Switch { branches, .. }) = self.slot_mut(switch_id) {
            *branches = [b0, b1];
        }
        self.attach_child(owner, switch_id);
        (switch_id, [b0, b1])
    }

    fn resolve_parent(&self, mut region: RegionId, require_active: bool) -> Option<NodeId> {
        for _ in 0..=self.slots.len() {
            match self.slot(region)?.owner()? {
                RegionOwner::Root(parent) => return Some(parent),
                RegionOwner::Detached => return None,
                RegionOwner::Group(parent_reg) => region = parent_reg,
                RegionOwner::Switch { switch, branch } => {
                    if require_active
                        && !matches!(
                            self.slot(switch),
                            Some(RegionSlot::Switch { active, .. }) if *active == branch
                        )
                    {
                        return None;
                    }
                    region = switch;
                }
            }
        }
        None
    }

    /// Resolves the active `NodeStore` parent for `region` (`None` if invalid, stale, detached, or
    /// inside an inactive `Switch` branch).
    #[inline]
    pub fn active_parent(&self, region: RegionId) -> Option<NodeId> {
        self.resolve_parent(region, true)
    }

    /// Resolves the owning root `NodeStore` parent regardless of `Switch` branch activity.
    #[inline]
    pub fn root_parent(&self, region: RegionId) -> Option<NodeId> {
        self.resolve_parent(region, false)
    }

    /// Returns `true` iff `region` lies strictly on active branches up to its root region.
    #[inline]
    pub fn is_region_active(&self, region: RegionId) -> bool {
        self.active_parent(region).is_some()
    }

    /// Returns `true` if `candidate_ancestor` equals `descendant` or appears on `descendant`'s
    /// owner chain.
    fn is_ancestor(&self, candidate_ancestor: RegionId, mut descendant: RegionId) -> bool {
        if candidate_ancestor == descendant {
            return true;
        }
        for _ in 0..=self.slots.len() {
            let next = match self.slot(descendant).and_then(RegionSlot::owner) {
                Some(RegionOwner::Group(p)) => p,
                Some(RegionOwner::Switch { switch, .. }) => switch,
                _ => return false,
            };
            if next == candidate_ancestor {
                return true;
            }
            descendant = next;
        }
        false
    }

    fn movable_owner(&self, group: RegionId) -> Result<Option<RegionId>, ReparentError> {
        match self.slot(group).and_then(RegionSlot::owner) {
            None => Err(ReparentError::InvalidRegion),
            Some(RegionOwner::Root(_)) => Err(ReparentError::CannotReparentRoot),
            Some(RegionOwner::Switch { .. }) => Err(ReparentError::CannotReparentSwitchBranch),
            Some(RegionOwner::Group(owner)) => Ok(Some(owner)),
            Some(RegionOwner::Detached) => Ok(None),
        }
    }

    /// Detaches a child group or switch from its owner without freeing it, preserving survivors
    /// before `remove_parent_root` destroys the old parent.
    pub fn detach_group(&mut self, group: RegionId) -> Result<(), ReparentError> {
        let Some(old_owner) = self.movable_owner(group)? else {
            return Ok(());
        };
        let old_active_parent = self.active_parent(old_owner);
        let removed = self.unlink_from_group(old_owner, group);
        if let Some(owner) = self.slot_mut(group).and_then(RegionSlot::owner_mut) {
            *owner = RegionOwner::Detached;
        }
        if removed && let Some(parent) = old_active_parent {
            self.mark_parent_dirty(parent);
        }
        Ok(())
    }

    /// Reparents `group` to `new_owner` in O(1) without touching descendants, inserting at
    /// `insert_at` (clamped after detaching) or at the end when `None`. Rejects invalid/stale IDs,
    /// roots, switch branches, self-parenting, and cycles without mutating state. Marks parents
    /// dirty only when their owners are active.
    pub fn reparent_group(
        &mut self,
        group: RegionId,
        new_owner: RegionId,
        insert_at: Option<usize>,
    ) -> Result<(), ReparentError> {
        let old_owner = self.movable_owner(group)?;
        if !matches!(self.slot(new_owner), Some(RegionSlot::Group { .. })) {
            return Err(ReparentError::InvalidOwner);
        }
        if self.is_ancestor(group, new_owner) {
            return Err(ReparentError::Cycle);
        }
        let old_active_parent = old_owner.and_then(|o| self.active_parent(o));
        let new_active_parent = self.active_parent(new_owner);
        let removed = old_owner.is_some_and(|old_reg| self.unlink_from_group(old_reg, group));
        if let Some(owner) = self.slot_mut(group).and_then(RegionSlot::owner_mut) {
            *owner = RegionOwner::Group(new_owner);
        }
        if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(new_owner) {
            let pos = insert_at.map_or(children.len(), |i| i.min(children.len()));
            children.insert(pos, RegionChild::Group(group));
        }
        if removed && let Some(old_p) = old_active_parent {
            self.mark_parent_dirty(old_p);
        }
        if let Some(new_p) = new_active_parent {
            self.mark_parent_dirty(new_p);
        }
        Ok(())
    }

    /// Convenience wrapper appending `group` to the end of `new_owner`.
    #[inline]
    pub fn reparent_group_to_end(
        &mut self,
        group: RegionId,
        new_owner: RegionId,
    ) -> Result<(), ReparentError> {
        self.reparent_group(group, new_owner, None)
    }

    fn unlink_from_group(&mut self, owner: RegionId, group: RegionId) -> bool {
        if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(owner)
            && let Some(pos) = children
                .iter()
                .position(|&c| c == RegionChild::Group(group))
        {
            children.remove(pos);
            return true;
        }
        false
    }

    /// Appends one `NodeId` leaf to `region`.
    pub fn push_node(&mut self, region: RegionId, node: NodeId) {
        let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) else {
            return;
        };
        children.push(RegionChild::Node(node));
        self.mark_active_dirty(region);
    }

    /// Clears all children of `region` and frees any nested sub-regions it owned.
    pub fn clear_region(&mut self, region: RegionId) {
        let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) else {
            return;
        };
        for child in core::mem::take(children) {
            if let RegionChild::Group(sub) = child {
                self.free_region_subtree(sub);
            }
        }
        self.mark_active_dirty(region);
    }

    #[inline]
    fn child_group_allowed(&self, region: RegionId, sub: RegionId) -> bool {
        match self.slot(sub).and_then(RegionSlot::owner) {
            Some(RegionOwner::Group(_) | RegionOwner::Detached) => !self.is_ancestor(sub, region),
            _ => false,
        }
    }

    fn sync_child_owners(&mut self, region: RegionId, children: &[RegionChild]) {
        for &child in children {
            if let RegionChild::Group(sub) = child
                && let Some(owner) = self.slot_mut(sub).and_then(RegionSlot::owner_mut)
                && matches!(*owner, RegionOwner::Group(_) | RegionOwner::Detached)
            {
                *owner = RegionOwner::Group(region);
            }
        }
    }

    #[inline]
    fn all_children_allowed(&self, region: RegionId, list: &[RegionChild]) -> bool {
        list.iter().all(|&child| match child {
            RegionChild::Node(_) => true,
            RegionChild::Group(sub) => self.child_group_allowed(region, sub),
        })
    }

    fn filter_allowed_into_scratch(&mut self, region: RegionId, list: &[RegionChild]) {
        self.child_filter_scratch.clear();
        for &child in list {
            match child {
                RegionChild::Node(_) => self.child_filter_scratch.push(child),
                RegionChild::Group(sub) if self.child_group_allowed(region, sub) => {
                    self.child_filter_scratch.push(child);
                }
                RegionChild::Group(_) => {}
            }
        }
    }

    /// Appends `extra_children` to a `Group` region in O(added) time, rejecting any child group
    /// that is invalid, a root/switch branch, or would form an ancestor cycle. Zero allocations in
    /// steady state.
    pub fn append_group_children(&mut self, region: RegionId, extra_children: &[RegionChild]) {
        if extra_children.is_empty() || !matches!(self.slot(region), Some(RegionSlot::Group { .. }))
        {
            return;
        }
        if self.all_children_allowed(region, extra_children) {
            if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) {
                children.extend_from_slice(extra_children);
            }
            self.sync_child_owners(region, extra_children);
            self.mark_active_dirty(region);
            return;
        }
        self.filter_allowed_into_scratch(region, extra_children);
        if self.child_filter_scratch.is_empty() {
            return;
        }
        let filtered = core::mem::take(&mut self.child_filter_scratch);
        if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) {
            children.extend_from_slice(&filtered);
        }
        self.sync_child_owners(region, &filtered);
        self.child_filter_scratch = filtered;
        self.mark_active_dirty(region);
    }

    /// Replaces the ordered child list of a `Group` region without freeing retained sub-regions,
    /// rejecting any child group that is invalid, a root/switch branch, or would form a cycle.
    /// Zero allocations in steady state.
    pub fn replace_group_children(&mut self, region: RegionId, new_children: &[RegionChild]) {
        if !matches!(self.slot(region), Some(RegionSlot::Group { .. })) {
            return;
        }
        if self.all_children_allowed(region, new_children) {
            let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) else {
                return;
            };
            if children.as_slice() == new_children {
                return;
            }
            children.clear();
            children.extend_from_slice(new_children);
            self.sync_child_owners(region, new_children);
            self.mark_active_dirty(region);
            return;
        }
        self.filter_allowed_into_scratch(region, new_children);
        let filtered = core::mem::take(&mut self.child_filter_scratch);
        let changed = if let Some(RegionSlot::Group { children, .. }) = self.slot_mut(region) {
            if children.as_slice() == filtered.as_slice() {
                false
            } else {
                children.clear();
                children.extend_from_slice(&filtered);
                true
            }
        } else {
            false
        };
        if changed {
            self.sync_child_owners(region, &filtered);
            self.mark_active_dirty(region);
        }
        self.child_filter_scratch = filtered;
    }

    /// Toggles the active branch (`0` or `1`) of a `Switch` region.
    pub fn set_switch_active(&mut self, switch: RegionId, next_active: u8) {
        let next = next_active.min(1);
        let Some(RegionSlot::Switch { active, .. }) = self.slot_mut(switch) else {
            return;
        };
        if *active == next {
            return;
        }
        *active = next;
        self.mark_active_dirty(switch);
    }

    /// Returns the active branch index (`0` or `1`) of a `Switch` region.
    #[inline]
    pub fn switch_active(&self, switch: RegionId) -> Option<u8> {
        match self.slot(switch) {
            Some(RegionSlot::Switch { active, .. }) => Some(*active),
            _ => None,
        }
    }

    /// Recursively frees `region` and all nested sub-regions into the recycle list, bumping each
    /// slot's generation so any dangling [`RegionId`] fails validation cleanly.
    pub fn free_region_subtree(&mut self, region: RegionId) {
        let mut stack: SmallVec<[RegionId; 8]> = SmallVec::new();
        stack.push(region);
        while let Some(rid) = stack.pop() {
            let Some(entry) = self.slots.get_mut(rid.index()) else {
                continue;
            };
            if entry.generation != rid.generation() {
                continue;
            }
            match core::mem::replace(&mut entry.slot, RegionSlot::Free) {
                RegionSlot::Free => continue,
                RegionSlot::Group { children, .. } => {
                    for child in children {
                        if let RegionChild::Group(sub) = child {
                            stack.push(sub);
                        }
                    }
                }
                RegionSlot::Switch { branches, .. } => {
                    stack.push(branches[0]);
                    stack.push(branches[1]);
                }
            }
            entry.generation = next_generation(entry.generation);
            self.free_list.push(rid.raw_index());
        }
    }

    /// Removes and recycles the root region bound to `parent` when `parent` is destroyed.
    pub fn remove_parent_root(&mut self, parent: NodeId) {
        let _ = self.dirty_flags.remove(parent);
        if let Some(root) = self.parent_roots.remove(parent) {
            self.free_region_subtree(root);
        }
    }

    /// Marks `parent` dirty (deduplicated per wave).
    #[inline]
    pub fn mark_parent_dirty(&mut self, parent: NodeId) {
        if parent.is_null() || self.dirty_flags.get(parent).copied().unwrap_or(false) {
            return;
        }
        self.dirty_flags.insert(parent, true);
        self.dirty_parents.push(parent);
    }

    /// Returns `true` if any parent has pending child-list commits.
    #[inline]
    pub fn has_dirty_parents(&self) -> bool {
        !self.dirty_parents.is_empty()
    }

    /// Returns the number of parent nodes currently backed by dynamic `ChildGroup` roots.
    #[inline]
    pub fn dynamic_parent_count(&self) -> usize {
        self.parent_roots.len()
    }
}
