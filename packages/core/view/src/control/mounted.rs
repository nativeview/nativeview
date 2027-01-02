//! [`MountedView`]: a view that is mounted once, apart from the place where it is shown.

use nativeview_reactive::{ScopeId, in_scope};
use nativeview_store::{NodeId, TokenPaletteId};

use crate::context::{ChildTarget, MountCx};
use crate::region::RegionId;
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
        in_scope(scope, || view.mount(cx, &mut ChildTarget::region(region, palette)));
        Self { region }
    }

    /// Shows it in `place`, before the child at `at` or at the end. It is shown nowhere, and this is `false`, when `place` is
    /// gone or inside of the view itself.
    pub(crate) fn show_in(self, cx: &mut MountCx<'_>, place: RegionId, at: Option<usize>) -> bool {
        let is_shown = cx.regions.reparent_group(self.region, place, at).is_ok();
        if !is_shown {
            self.take_out(cx);
        }
        is_shown
    }

    /// Takes its nodes out of the tree, at once. So they survive when the node goes next that they are in: removing a node
    /// removes what the store has in it, and the store only hears of a new order of regions at the end of the wave.
    pub(crate) fn take_out(self, cx: &mut MountCx<'_>) {
        let mut nodes: Vec<NodeId> = Vec::new();
        cx.regions.collect_nodes(cx.tx.store(), self.region, &mut nodes);
        for node in nodes {
            cx.tx.detach_child(node);
        }
        let _ = cx.regions.detach_group(self.region);
    }

    /// Forgets the region of a view whose scope ends.
    pub(crate) fn end(self, cx: &mut MountCx<'_>) {
        let _ = cx.regions.detach_group(self.region);
        cx.regions.free_region_subtree(self.region);
    }
}
