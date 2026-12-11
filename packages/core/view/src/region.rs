//! Deferred batched `ChildGroup` region tree with zero dummy nodes in `NodeStore`, zero overhead
//! on static containers, and isolated inactive [`Region::Switch`] branches.

use nativeview_store::{NodeId, NodeSlotTable, Transaction};
use smallvec::SmallVec;

/// Opaque handle into [`ChildGroupTree`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionId(u32);

/// Element stored inside a [`Region::Group`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionChild {
    /// Concrete `NodeStore` child node.
    Node(NodeId),
    /// Nested dynamic child group or switch region.
    Group(RegionId),
}

/// Public representation of a region entry in [`ChildGroupTree`].
#[derive(Debug)]
pub enum Region {
    /// Single concrete `NodeStore` node.
    Node(NodeId),
    /// Ordered sequence of nodes and nested regions.
    Group {
        /// Direct child entries belonging to this group.
        children: SmallVec<[RegionChild; 4]>,
        /// Cached count of flattened concrete `NodeId`s under this group.
        total_nodes: u32,
    },
    /// Two-branch switch toggling visibility without unmounting the inactive branch.
    Switch {
        /// Index (`0` or `1`) of the currently active branch.
        active: u8,
        /// Branch region handles `[branch0, branch1]`.
        branches: [RegionId; 2],
    },
}

const NO_BRANCH: u8 = u8::MAX;

enum RegionSlot {
    Free,
    Group {
        parent: NodeId,
        owner: Option<RegionId>,
        branch_slot: u8,
        children: SmallVec<[RegionChild; 4]>,
        total_nodes: u32,
    },
    Switch {
        parent: NodeId,
        owner: Option<RegionId>,
        branch_slot: u8,
        active: u8,
        branches: [RegionId; 2],
    },
}

/// Per-surface region forest mapping dynamic containers (`Show`, `Match`, `For`, `ForKeyed`,
/// `KeyedRemount`, `SuspenseBoundary`, `ErrorBoundary`) onto batched `tx.set_children` calls
/// with zero dummy nodes in `NodeStore`.
#[derive(Default)]
pub struct ChildGroupTree {
    slots: Vec<RegionSlot>,
    free_list: Vec<u32>,
    parent_roots: NodeSlotTable<RegionId>,
    dirty_flags: NodeSlotTable<bool>,
    dirty_parents: Vec<NodeId>,
    child_scratch: Vec<NodeId>,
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
    }

    fn alloc_slot(&mut self, slot: RegionSlot) -> RegionId {
        if let Some(idx) = self.free_list.pop() {
            self.slots[idx as usize] = slot;
            RegionId(idx)
        } else {
            let idx = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
            self.slots.push(slot);
            RegionId(idx)
        }
    }

    /// Creates and binds the root [`RegionId`] for `parent`.
    pub fn create_root_group(&mut self, parent: NodeId) -> RegionId {
        let rid = self.alloc_slot(RegionSlot::Group {
            parent,
            owner: None,
            branch_slot: NO_BRANCH,
            children: SmallVec::new(),
            total_nodes: 0,
        });
        self.parent_roots.insert(parent, rid);
        self.mark_parent_dirty(parent);
        rid
    }

    /// Allocates a nested group attached to `owner`.
    pub fn create_child_group(&mut self, parent: NodeId, owner: RegionId) -> RegionId {
        let rid = self.alloc_slot(RegionSlot::Group {
            parent,
            owner: Some(owner),
            branch_slot: NO_BRANCH,
            children: SmallVec::new(),
            total_nodes: 0,
        });
        if let Some(RegionSlot::Group { children, .. }) = self.slots.get_mut(owner.0 as usize) {
            children.push(RegionChild::Group(rid));
        }
        if self.is_region_active(owner) {
            self.mark_parent_dirty(parent);
        }
        rid
    }

    /// Allocates a detached child group (with `owner` recorded for active-branch checks) without
    /// appending it to `owner` yet — used by `For` / `ForKeyed` row reconciliation.
    pub fn create_detached_group(&mut self, parent: NodeId, owner: RegionId) -> RegionId {
        self.alloc_slot(RegionSlot::Group {
            parent,
            owner: Some(owner),
            branch_slot: NO_BRANCH,
            children: SmallVec::new(),
            total_nodes: 0,
        })
    }

    /// Allocates a two-branch `Switch` (`branches[0]`, `branches[1]`) attached to `owner`.
    pub fn create_child_switch(
        &mut self,
        parent: NodeId,
        owner: RegionId,
        initial_active: u8,
    ) -> (RegionId, [RegionId; 2]) {
        let active = initial_active.min(1);
        let switch_id = self.alloc_slot(RegionSlot::Switch {
            parent,
            owner: Some(owner),
            branch_slot: NO_BRANCH,
            active,
            branches: [RegionId(0), RegionId(0)],
        });
        let b0 = self.alloc_slot(RegionSlot::Group {
            parent,
            owner: Some(switch_id),
            branch_slot: 0,
            children: SmallVec::new(),
            total_nodes: 0,
        });
        let b1 = self.alloc_slot(RegionSlot::Group {
            parent,
            owner: Some(switch_id),
            branch_slot: 1,
            children: SmallVec::new(),
            total_nodes: 0,
        });
        if let Some(RegionSlot::Switch { branches, .. }) = self.slots.get_mut(switch_id.0 as usize) {
            *branches = [b0, b1];
        }
        if let Some(RegionSlot::Group { children, .. }) = self.slots.get_mut(owner.0 as usize) {
            children.push(RegionChild::Group(switch_id));
        }
        if self.is_region_active(owner) {
            self.mark_parent_dirty(parent);
        }
        (switch_id, [b0, b1])
    }

    /// Returns `true` iff `region` lies strictly on active branches up to its root region.
    ///
    /// Mutations inside an inactive `Switch` branch return `false` and therefore never mark the
    /// owning `parent` dirty or trigger a `NodeStore::set_children` flatten.
    pub fn is_region_active(&self, mut region: RegionId) -> bool {
        let mut hops = 0usize;
        let limit = self.slots.len();
        while hops <= limit {
            hops += 1;
            let Some(slot) = self.slots.get(region.0 as usize) else {
                return false;
            };
            let (owner, branch_slot) = match slot {
                RegionSlot::Free => return false,
                RegionSlot::Group {
                    owner, branch_slot, ..
                }
                | RegionSlot::Switch {
                    owner, branch_slot, ..
                } => (*owner, *branch_slot),
            };
            let Some(parent_reg) = owner else {
                return true;
            };
            if branch_slot != NO_BRANCH
                && let Some(RegionSlot::Switch { active, .. }) =
                    self.slots.get(parent_reg.0 as usize)
                && *active != branch_slot
            {
                return false;
            }
            region = parent_reg;
        }
        false
    }

    /// Appends one `NodeId` leaf to `region`.
    pub fn push_node(&mut self, region: RegionId, node: NodeId) {
        let parent = match self.slots.get_mut(region.0 as usize) {
            Some(RegionSlot::Group {
                parent,
                children,
                total_nodes,
                ..
            }) => {
                children.push(RegionChild::Node(node));
                *total_nodes = total_nodes.saturating_add(1);
                *parent
            }
            _ => return,
        };
        if self.is_region_active(region) {
            self.mark_parent_dirty(parent);
        }
    }

    /// Clears all children of `region` and frees any nested sub-regions it owned.
    pub fn clear_region(&mut self, region: RegionId) {
        let (parent, old_children) = match self.slots.get_mut(region.0 as usize) {
            Some(RegionSlot::Group {
                parent,
                children,
                total_nodes,
                ..
            }) => {
                *total_nodes = 0;
                (*parent, core::mem::take(children))
            }
            _ => return,
        };
        for child in old_children {
            if let RegionChild::Group(sub) = child {
                self.free_region_subtree(sub);
            }
        }
        if self.is_region_active(region) {
            self.mark_parent_dirty(parent);
        }
    }

    /// Appends `extra_children` to the end of a `Group` region in O(added) time without replacing
    /// existing entries (pure-append fast path for `For` / `ForKeyed`).
    pub fn append_group_children(&mut self, region: RegionId, extra_children: &[RegionChild]) {
        if extra_children.is_empty() {
            return;
        }
        let parent = match self.slots.get_mut(region.0 as usize) {
            Some(RegionSlot::Group {
                parent,
                children,
                total_nodes,
                ..
            }) => {
                children.extend_from_slice(extra_children);
                *total_nodes = u32::try_from(children.len()).unwrap_or(u32::MAX);
                *parent
            }
            _ => return,
        };
        if self.is_region_active(region) {
            self.mark_parent_dirty(parent);
        }
    }

    /// Replaces the ordered child list of a `Group` region (used by keyed `For` / `ForKeyed`
    /// reconciliation). Does NOT free sub-regions that remain referenced in `new_children`.
    pub fn replace_group_children(&mut self, region: RegionId, new_children: &[RegionChild]) {
        let parent = match self.slots.get_mut(region.0 as usize) {
            Some(RegionSlot::Group {
                parent,
                children,
                total_nodes,
                ..
            }) => {
                if children.as_slice() == new_children {
                    return;
                }
                children.clear();
                children.extend_from_slice(new_children);
                *total_nodes = u32::try_from(new_children.len()).unwrap_or(u32::MAX);
                *parent
            }
            _ => return,
        };
        if self.is_region_active(region) {
            self.mark_parent_dirty(parent);
        }
    }

    /// Toggles the active branch (`0` or `1`) of a `Switch` region.
    pub fn set_switch_active(&mut self, switch: RegionId, next_active: u8) {
        let next = next_active.min(1);
        let parent = match self.slots.get_mut(switch.0 as usize) {
            Some(RegionSlot::Switch { parent, active, .. }) => {
                if *active == next {
                    return;
                }
                *active = next;
                *parent
            }
            _ => return,
        };
        if self.is_region_active(switch) {
            self.mark_parent_dirty(parent);
        }
    }

    /// Returns the active branch index (`0` or `1`) of a `Switch` region.
    #[inline]
    pub fn switch_active(&self, switch: RegionId) -> Option<u8> {
        match self.slots.get(switch.0 as usize) {
            Some(RegionSlot::Switch { active, .. }) => Some(*active),
            _ => None,
        }
    }

    /// Recursively frees `region` and all nested sub-regions into the recycle list.
    pub fn free_region_subtree(&mut self, region: RegionId) {
        let mut stack: SmallVec<[RegionId; 8]> = SmallVec::new();
        stack.push(region);
        while let Some(rid) = stack.pop() {
            let Some(slot) = self.slots.get_mut(rid.0 as usize) else {
                continue;
            };
            let prev = core::mem::replace(slot, RegionSlot::Free);
            match prev {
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
            self.free_list.push(rid.0);
        }
    }

    /// Appends the live `NodeId`s `region` currently contributes to its parent's child list (active
    /// switch branches only, in order) to `out`.
    pub fn collect_nodes(&self, store: &nativeview_store::NodeStore, region: RegionId, out: &mut Vec<NodeId>) {
        flatten_region(&self.slots, store, region, out);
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
        if parent.is_null() {
            return;
        }
        if self.dirty_flags.get(parent).copied().unwrap_or(false) {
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

    /// Returns the number of parent nodes currently backed by dynamic `ChildGroup` roots (0 for
    /// purely static containers).
    #[inline]
    pub fn dynamic_parent_count(&self) -> usize {
        self.parent_roots.len()
    }

    /// Flattens every dirty parent once and commits via `tx.set_children(parent, &child_scratch)`.
    ///
    /// Returns the number of `set_children` commits performed. Zero heap allocations in steady state.
    pub fn commit_dirty_parents(&mut self, tx: &mut Transaction<'_>) -> u64 {
        if self.dirty_parents.is_empty() {
            return 0;
        }
        let mut commits = 0u64;
        let mut idx = 0usize;
        while idx < self.dirty_parents.len() {
            let parent = self.dirty_parents[idx];
            idx += 1;
            let _ = self.dirty_flags.remove(parent);
            let Some(&root_region) = self.parent_roots.get(parent) else {
                continue;
            };
            if !tx.store().is_live(parent) {
                continue;
            }
            self.child_scratch.clear();
            flatten_region(&self.slots, tx.store(), root_region, &mut self.child_scratch);
            tx.set_children(parent, &self.child_scratch);
            commits += 1;
        }
        self.dirty_parents.clear();
        commits
    }
}

fn flatten_region(
    slots: &[RegionSlot],
    store: &nativeview_store::NodeStore,
    region: RegionId,
    out: &mut Vec<NodeId>,
) {
    let Some(slot) = slots.get(region.0 as usize) else {
        return;
    };
    match slot {
        RegionSlot::Free => {}
        RegionSlot::Group { children, .. } => {
            for &child in children {
                match child {
                    RegionChild::Node(nid) => {
                        if store.is_live(nid) {
                            out.push(nid);
                        }
                    }
                    RegionChild::Group(sub) => flatten_region(slots, store, sub, out),
                }
            }
        }
        RegionSlot::Switch {
            active, branches, ..
        } => {
            let branch = branches[(*active as usize).min(1)];
            flatten_region(slots, store, branch, out);
        }
    }
}
