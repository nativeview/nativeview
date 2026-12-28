//! Core types for [`crate::region::ChildGroupTree`]: generational [`RegionId`], [`RegionChild`],
//! [`Region`], [`ReparentError`], and internal slot storage.

use core::fmt;

use nativeview_store::NodeId;
use smallvec::SmallVec;

/// Generational opaque handle into [`crate::region::ChildGroupTree`] (`index: u32` in low 32 bits,
/// `generation: u32` in high 32 bits). Stale handles whose slot has been freed and recycled fail
/// generation checks instead of aliasing the new occupant.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionId(u64);

impl RegionId {
    #[inline]
    pub(crate) const fn new(index: u32, generation: u32) -> Self {
        Self((index as u64) | ((generation as u64) << 32))
    }

    #[inline]
    pub(crate) const fn index(self) -> usize {
        (self.0 as u32) as usize
    }

    #[inline]
    pub(crate) const fn raw_index(self) -> u32 {
        self.0 as u32
    }

    #[inline]
    pub(crate) const fn generation(self) -> u32 {
        (self.0 >> 32) as u32
    }
}

#[inline]
pub(crate) const fn next_generation(generation: u32) -> u32 {
    let next = generation.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// Element stored inside a [`Region::Group`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionChild {
    /// Concrete `NodeStore` child node.
    Node(NodeId),
    /// Nested dynamic child group or switch region.
    Group(RegionId),
}

/// Public representation of a region entry in [`crate::region::ChildGroupTree`].
#[derive(Debug)]
pub enum Region {
    /// Single concrete `NodeStore` node.
    Node(NodeId),
    /// Ordered sequence of nodes and nested regions.
    Group {
        /// Direct child entries belonging to this group.
        children: SmallVec<[RegionChild; 4]>,
    },
    /// Two-branch switch toggling visibility without unmounting the inactive branch.
    Switch {
        /// Index (`0` or `1`) of the currently active branch.
        active: u8,
        /// Branch region handles `[branch0, branch1]`.
        branches: [RegionId; 2],
    },
}

/// Error returned by [`crate::region::ChildGroupTree::reparent_group`] or
/// [`crate::region::ChildGroupTree::detach_group`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReparentError {
    /// Source region handle is invalid, freed, or stale.
    InvalidRegion,
    /// Target owner handle is invalid, freed, stale, or not a `Group` region.
    InvalidOwner,
    /// Root regions bound to a `NodeStore` parent cannot be reparented or detached.
    CannotReparentRoot,
    /// Switch branches cannot be reparented individually; reparent the `Switch` instead.
    CannotReparentSwitchBranch,
    /// Reparenting would make the region an ancestor of itself.
    Cycle,
}

impl fmt::Display for ReparentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRegion => "invalid or freed source region",
            Self::InvalidOwner => "invalid, freed, or non-group target owner region",
            Self::CannotReparentRoot => "cannot reparent or detach a root region",
            Self::CannotReparentSwitchBranch => "cannot reparent or detach a switch branch",
            Self::Cycle => "reparenting region would introduce a cycle",
        })
    }
}

impl std::error::Error for ReparentError {}

/// Ownership link for a region slot; only root slots store `parent: NodeId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegionOwner {
    Root(NodeId),
    Group(RegionId),
    Switch { switch: RegionId, branch: u8 },
    Detached,
}

pub(crate) enum RegionSlot {
    Free,
    Group {
        owner: RegionOwner,
        children: SmallVec<[RegionChild; 4]>,
    },
    Switch {
        owner: RegionOwner,
        active: u8,
        branches: [RegionId; 2],
    },
}

pub(crate) struct RegionEntry {
    pub(crate) generation: u32,
    pub(crate) slot: RegionSlot,
}

impl RegionSlot {
    #[inline]
    pub(crate) fn owner(&self) -> Option<RegionOwner> {
        match self {
            Self::Free => None,
            Self::Group { owner, .. } | Self::Switch { owner, .. } => Some(*owner),
        }
    }

    #[inline]
    pub(crate) fn owner_mut(&mut self) -> Option<&mut RegionOwner> {
        match self {
            Self::Free => None,
            Self::Group { owner, .. } | Self::Switch { owner, .. } => Some(owner),
        }
    }
}
