//! [`MountedView`]: a view that is mounted once, apart from the place where it is shown.

use nativeview_reactive::{ScopeId, in_scope};
use nativeview_store::{NodeId, TokenPaletteId};

use crate::context::{ChildTarget, MountCx};
use crate::region::{RegionChild, RegionId};
use crate::view::{AnyView, View};

/// A view in a region of its own. Where the region hangs can change, and the nodes stay the same. The scope in which it was mounted
/// says how long it lives and which contexts it has.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MountedView {
    region: RegionId,
}

impl MountedView {
    /// Mounts `view` in `scope` and shows it at the end of `place`.
    pub(crate) fn new(
        cx: &mut MountCx<'_>,
        scope: ScopeId,
        place: RegionId,
        palette: Option<TokenPaletteId>,
        view: AnyView,
    ) -> Self {
        let region = cx.regions.create_child_group(place);
        in_scope(scope, || {
            view.mount(cx, &mut ChildTarget::region(region, palette))
        });
        Self { region }
    }

    /// Shows it at the end of `place`, or nowhere when `place` is gone or inside of the view itself.
    #[cfg(feature = "origins")]
    pub(crate) fn show_in(self, cx: &mut MountCx<'_>, place: RegionId) {
        if cx
            .regions
            .reparent_group_to_end(self.region, place)
            .is_err()
        {
            self.take_out(cx);
        }
    }

    /// Itself among the children of a region, for a place that puts many in order at once.
    pub(crate) fn child(self) -> RegionChild {
        RegionChild::Group(self.region)
    }

    /// Lets go of its place, to be shown in another one in the same wave.
    pub(crate) fn leave(self, cx: &mut MountCx<'_>) {
        let _ = cx.regions.detach_group(self.region);
    }

    /// Takes its nodes out of the tree, at once. So they survive when the node goes next that they are in: removing a node
    /// removes what the store has in it, and the store only hears of a new order of regions at the end of the wave.
    pub(crate) fn take_out(self, cx: &mut MountCx<'_>) {
        let mut nodes: Vec<NodeId> = Vec::new();
        cx.regions
            .collect_nodes(cx.tx.store(), self.region, &mut nodes);
        for node in nodes {
            cx.tx.detach_child(node);
        }
        self.leave(cx);
    }

    /// Forgets the region of a view whose scope ends.
    pub(crate) fn end(self, cx: &mut MountCx<'_>) {
        self.leave(cx);
        cx.regions.free_region_subtree(self.region);
    }
}
