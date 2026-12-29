//! What the system covers of a list: rounded corners, the bar at the bottom, and a keyboard on the screen.

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_reactive::Memo;
use nativeview_view::{NodeRef, use_node_rect, use_safe_area_insets};

use crate::components::collection::CollectionFrame;
use crate::components::layout::keyboard::avoiding::{use_effective_bottom_inset, use_keyboard_insets};

/// How much of a list is covered.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct Edges {
    pub(super) left: f32,
    pub(super) right: f32,
    /// Room that stays free below the list.
    pub(super) below: f32,
    /// Room after the last record, so that the others can go on below the bar of the system.
    pub(super) room: f32,
}

/// Follows what the system covers, as long as nothing around the list has made room for it already.
pub(super) fn follow(frame: CollectionFrame, node: NodeRef) -> Memo<Edges> {
    let rect = use_node_rect(node);
    // Room for the footer is where people see all of it.
    let has_footer = Memo::new(move || !frame.look.get().is_footer_hidden || frame.table.problem().is_some());
    Memo::new(move || {
        let (safe, bottom) = (use_safe_area_insets(), use_effective_bottom_inset());
        let window = use_trait::<ContainerSize>();
        // A list in the middle of a page is not where the system covers something.
        let (left, right, below) = rect.get().filter(|_| window.height > 0.0).map_or((0.0, 0.0, 0.0), |rect| {
            (rect.x, window.width - rect.x - rect.width, window.height - rect.y - rect.height)
        });
        let covered = |inset: f32, distance: f32| (inset - distance.max(0.0)).max(0.0);
        let bottom = covered(bottom, below);
        let is_solid = has_footer.get() || use_keyboard_insets().visible();
        Edges {
            left: covered(safe.left, left),
            right: covered(safe.right, right),
            below: if is_solid { bottom } else { 0.0 },
            room: if is_solid { 0.0 } else { bottom },
        }
    })
}
