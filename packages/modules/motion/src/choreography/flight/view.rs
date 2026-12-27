//! View-layer hook and unclipped overlay builder for [`TargetFlightPool`] (`feature = "view"`).

use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Overflow, PointerEvents};
use nativeview_view::{AnyView, AriaProps, Node};

use crate::value::use_motion_values;
use crate::view_ext::NodeMotionExt;

use super::{TargetFlightPool, TargetFlightSpec};

/// Creates a scope-owned [`TargetFlightPool`] bound to the current surface's [`MotionValues`]
/// arena and automatically disposes all of its slots when the component scope unmounts.
pub fn use_target_flight(capacity: usize, spec: TargetFlightSpec) -> TargetFlightPool {
    let pool = TargetFlightPool::new(use_motion_values(), capacity, spec);
    let cleanup = pool.clone();
    nativeview_reactive::on_cleanup(move || cleanup.dispose());
    pool
}

/// Mounts an unclipped, non-interactive overlay (`pointer-events: none`, `aria-hidden: true`,
/// `z-index: 30`) containing one centered [`Node`] per [`FlightSlot`](super::FlightSlot) in `pool`,
/// bound directly to the slot's `x`, `y`, `scale`, `rotate`, and `opacity` motion channels.
///
/// `render_item` is called once per slot (`0..pool.capacity()`) at mount time; subsequent flight
/// launches never re-render the overlay or its children.
pub fn target_flight_overlay(
    pool: &TargetFlightPool,
    item_width: f32,
    item_height: f32,
    mut render_item: impl FnMut(usize) -> AnyView,
) -> Node {
    let w = if item_width.is_finite() {
        item_width.max(0.0)
    } else {
        0.0
    };
    let h = if item_height.is_finite() {
        item_height.max(0.0)
    } else {
        0.0
    };

    let mut overlay = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .overflow(Overflow::Visible)
                .pointer_events(PointerEvents::None)
                .z_index(30),
        );

    for (idx, &slot) in pool.slots().iter().enumerate() {
        let slot_node = Node::new()
            .style(
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(-w * 0.5)
                    .inset_top_px(-h * 0.5)
                    .width_px(w)
                    .height_px(h)
                    .opacity(0.0)
                    .transform_origin(0.5, 0.5)
                    .pointer_events(PointerEvents::None)
                    .overflow(Overflow::Visible),
            )
            .motion_x(slot.x)
            .motion_y(slot.y)
            .motion_scale(slot.scale)
            .motion_rotate(slot.rotate)
            .motion_opacity(slot.opacity)
            .child(render_item(idx));
        overlay = overlay.child(slot_node);
    }

    overlay
}
