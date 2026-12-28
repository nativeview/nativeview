//! Child-insertion target ([`ChildTarget`]) threaded into [`crate::View::mount`].

use nativeview_store::{NodeId, TokenPaletteId};
use smallvec::SmallVec;

use crate::region::RegionId;

use super::MountCx;

enum ChildTargetMode<'a> {
    /// Static container fast path: collects direct child `NodeId`s on stack with zero
    /// `ChildGroup` overhead unless a dynamic control-flow child lazily promotes it.
    Direct {
        parent: NodeId,
        buf: &'a mut SmallVec<[NodeId; 8]>,
        promoted: &'a mut Option<RegionId>,
    },
    /// Dynamic child insertion directly into an existing [`RegionId`]; resolves its owning
    /// `NodeId` parent dynamically via `ChildGroupTree` so reparenting never leaves stale parents.
    Region(RegionId),
}

/// Destination where a [`crate::View`] mounts its emitted [`NodeId`]s or dynamic [`RegionId`]s.
pub struct ChildTarget<'a> {
    mode: ChildTargetMode<'a>,
    first_node: Option<&'a mut Option<NodeId>>,
    token_palette: Option<TokenPaletteId>,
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
            mode: ChildTargetMode::Direct {
                parent,
                buf,
                promoted,
            },
            first_node: None,
            token_palette: None,
        }
    }

    /// Creates a target emitting into `region_id` while attaching `token_palette` (when `Some`)
    /// to each emitted root node (propagating an enclosing [`crate::ScopedTheme`] through dynamic
    /// control-flow boundaries such as `Show`, `For`, `Match`, `LazyView`, and `ErrorBoundary`).
    #[inline]
    pub fn region(region_id: RegionId, token_palette: Option<TokenPaletteId>) -> Self {
        Self {
            mode: ChildTargetMode::Region(region_id),
            first_node: None,
            token_palette,
        }
    }

    /// Resolves the current owning container `NodeId` in `NodeStore` dynamically (`NodeId::NULL`
    /// if targeting a detached region).
    #[inline]
    pub fn parent(&self, cx: &MountCx<'_>) -> NodeId {
        match &self.mode {
            ChildTargetMode::Direct { parent, .. } => *parent,
            ChildTargetMode::Region(rid) => cx.regions.root_parent(*rid).unwrap_or(NodeId::NULL),
        }
    }

    /// Resolves the active container `NodeId` in `NodeStore` (`None` if inside an inactive switch
    /// branch or detached).
    #[inline]
    pub fn active_parent(&self, cx: &MountCx<'_>) -> Option<NodeId> {
        match &self.mode {
            ChildTargetMode::Direct { parent, .. } => Some(*parent),
            ChildTargetMode::Region(rid) => cx.regions.active_parent(*rid),
        }
    }

    /// Returns the enclosing [`crate::ScopedTheme`]'s [`TokenPaletteId`] pending attachment to
    /// direct root nodes emitted into this target, if any.
    #[inline]
    pub fn token_palette(&self) -> Option<TokenPaletteId> {
        self.token_palette
    }

    /// Notes `node` when [`Self::capture_first_node`] waits for it.
    #[inline]
    fn note_first(&mut self, node: NodeId) {
        if let Some(slot) = self.first_node.as_deref_mut()
            && slot.is_none()
        {
            *slot = Some(node);
        }
    }

    /// Appends one mounted `node` to this target.
    #[inline]
    pub fn push_node(&mut self, cx: &mut MountCx<'_>, node: NodeId) {
        self.note_first(node);
        if let Some(pid) = self.token_palette {
            cx.tx.bind_node_token_palette(node, pid);
        }
        match &mut self.mode {
            ChildTargetMode::Direct { buf, promoted, .. } => {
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
            ChildTargetMode::Direct {
                parent,
                buf,
                promoted,
            } => {
                if let Some(rid) = **promoted {
                    return rid;
                }
                let rid = cx.regions.create_root_group(*parent);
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
        cx.regions.create_child_group(owner)
    }

    /// Allocates and appends a nested [`crate::region::Region::Switch`] (`[branch0, branch1]`) under this target.
    pub fn push_switch(
        &mut self,
        cx: &mut MountCx<'_>,
        initial_active: u8,
    ) -> (RegionId, [RegionId; 2]) {
        let owner = self.ensure_region(cx);
        cx.regions.create_child_switch(owner, initial_active)
    }

    /// Runs `f` with a sub-target targeting `sub_region` while propagating both the capture of
    /// the first node and any pending [`crate::ScopedTheme`] palette binding.
    pub(crate) fn mount_into_region<R>(
        &mut self,
        sub_region: RegionId,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = ChildTarget {
            mode: ChildTargetMode::Region(sub_region),
            first_node: self.first_node.as_deref_mut(),
            token_palette: self.token_palette,
        };
        f(&mut sub)
    }

    /// Runs `f` binding `palette_id` onto every direct root [`NodeId`] emitted into this target
    /// (independent of [`Self::capture_first_node`]).
    pub fn with_token_palette<R>(
        &mut self,
        palette_id: TokenPaletteId,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let first_node = self.first_node.as_deref_mut();
        let mut sub = match &mut self.mode {
            ChildTargetMode::Direct {
                parent,
                buf,
                promoted,
            } => ChildTarget {
                mode: ChildTargetMode::Direct {
                    parent: *parent,
                    buf,
                    promoted,
                },
                first_node,
                token_palette: Some(palette_id),
            },
            ChildTargetMode::Region(rid) => ChildTarget {
                mode: ChildTargetMode::Region(*rid),
                first_node,
                token_palette: Some(palette_id),
            },
        };
        f(&mut sub)
    }

    /// Runs `f` and puts the first root [`NodeId`] that it emits into `slot`. An outer capture does
    /// not get that node. A pending [`TokenPaletteId`] binding stays.
    pub fn capture_first_node<R>(
        &mut self,
        slot: &mut Option<NodeId>,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = match &mut self.mode {
            ChildTargetMode::Direct {
                parent,
                buf,
                promoted,
            } => ChildTarget {
                mode: ChildTargetMode::Direct {
                    parent: *parent,
                    buf,
                    promoted,
                },
                first_node: Some(slot),
                token_palette: self.token_palette,
            },
            ChildTargetMode::Region(rid) => ChildTarget {
                mode: ChildTargetMode::Region(*rid),
                first_node: Some(slot),
                token_palette: self.token_palette,
            },
        };
        f(&mut sub)
    }
}
