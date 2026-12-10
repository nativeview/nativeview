//! Child-insertion target ([`ChildTarget`]) threaded into [`crate::View::mount`].

use nativeview_store::NodeId;
use smallvec::SmallVec;

use crate::region::RegionId;

use super::MountCx;

enum ChildTargetMode<'a> {
    /// Static container fast path: collects direct child `NodeId`s on stack with zero
    /// `ChildGroup` overhead unless a dynamic control-flow child lazily promotes it.
    Direct {
        buf: &'a mut SmallVec<[NodeId; 8]>,
        promoted: &'a mut Option<RegionId>,
    },
    /// Dynamic child insertion directly into an existing [`RegionId`].
    Region(RegionId),
}

/// Destination where a [`crate::View`] mounts its emitted [`NodeId`]s or dynamic [`RegionId`]s.
pub struct ChildTarget<'a> {
    parent: NodeId,
    mode: ChildTargetMode<'a>,
    anchor_capture: Option<&'a mut Option<NodeId>>,
}

impl<'a> ChildTarget<'a> {
    /// Creates a direct static-container target backed by stack `buf`.
    #[inline]
    pub(crate) fn direct(
        parent: NodeId,
        buf: &'a mut SmallVec<[NodeId; 8]>,
        promoted: &'a mut Option<RegionId>,
    ) -> Self {
        Self {
            parent,
            mode: ChildTargetMode::Direct { buf, promoted },
            anchor_capture: None,
        }
    }

    /// Creates a target emitting directly into an existing [`RegionId`] owned by `parent`.
    #[inline]
    pub fn region(parent: NodeId, region_id: RegionId) -> Self {
        Self {
            parent,
            mode: ChildTargetMode::Region(region_id),
            anchor_capture: None,
        }
    }

    /// Returns the owning container `NodeId` in `NodeStore`.
    #[inline]
    pub fn parent(&self) -> NodeId {
        self.parent
    }

    /// Records `node` as the first emitted root node if an enclosing [`crate::AnchoredView`] is
    /// listening.
    #[inline]
    fn record_anchor(&mut self, node: NodeId) {
        if let Some(slot) = self.anchor_capture.as_deref_mut()
            && slot.is_none()
        {
            *slot = Some(node);
        }
    }

    /// Appends one mounted `node` to this target.
    #[inline]
    pub fn push_node(&mut self, cx: &mut MountCx<'_>, node: NodeId) {
        self.record_anchor(node);
        match &mut self.mode {
            ChildTargetMode::Direct { buf, promoted } => {
                if let Some(rid) = **promoted {
                    cx.regions.push_node(rid, node);
                } else {
                    buf.push(node);
                }
            }
            ChildTargetMode::Region(rid) => {
                cx.regions.push_node(*rid, node);
            }
        }
    }

    /// Ensures this target is backed by a [`RegionId`] (lazily promoting a static container's
    /// stack buffer on first dynamic child).
    pub fn ensure_region(&mut self, cx: &mut MountCx<'_>) -> RegionId {
        match &mut self.mode {
            ChildTargetMode::Region(rid) => *rid,
            ChildTargetMode::Direct { buf, promoted } => {
                if let Some(rid) = **promoted {
                    return rid;
                }
                let rid = cx.regions.create_root_group(self.parent);
                for node in buf.drain(..) {
                    cx.regions.push_node(rid, node);
                }
                **promoted = Some(rid);
                rid
            }
        }
    }

    /// Allocates and appends a nested [`crate::region::Region::Group`] under this target.
    pub fn push_group(&mut self, cx: &mut MountCx<'_>) -> RegionId {
        let owner = self.ensure_region(cx);
        cx.regions.create_child_group(self.parent, owner)
    }

    /// Allocates and appends a nested [`crate::region::Region::Switch`] (`[branch0, branch1]`) under this target.
    pub fn push_switch(
        &mut self,
        cx: &mut MountCx<'_>,
        initial_active: u8,
    ) -> (RegionId, [RegionId; 2]) {
        let owner = self.ensure_region(cx);
        cx.regions
            .create_child_switch(self.parent, owner, initial_active)
    }

    /// Runs `f` with a sub-target targeting `sub_region` while propagating anchor capture back to
    /// any enclosing [`crate::AnchoredView`].
    pub(crate) fn mount_into_region<R>(
        &mut self,
        sub_region: RegionId,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = ChildTarget {
            parent: self.parent,
            mode: ChildTargetMode::Region(sub_region),
            anchor_capture: self.anchor_capture.as_deref_mut(),
        };
        f(&mut sub)
    }

    /// Runs `f` capturing the first root [`NodeId`] emitted into `slot` without propagating the
    /// claimed node outward to outer [`crate::AnchoredView`] wrappers (so nested anchors keep
    /// their innermost `AnchorKey`).
    pub fn with_anchor_capture<R>(
        &mut self,
        slot: &mut Option<NodeId>,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = match &mut self.mode {
            ChildTargetMode::Direct { buf, promoted } => ChildTarget {
                parent: self.parent,
                mode: ChildTargetMode::Direct { buf, promoted },
                anchor_capture: Some(slot),
            },
            ChildTargetMode::Region(rid) => ChildTarget {
                parent: self.parent,
                mode: ChildTargetMode::Region(*rid),
                anchor_capture: Some(slot),
            },
        };
        f(&mut sub)
    }
}
