//! One measured, clipped viewport and one recognizer for all back destinations.
use nativeview_abi::InteractionEvent;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Overflow;
use nativeview_view::{AnyView, Node, table_fn};

use crate::gesture::{DragAxis, EdgeSwipeOutcome};
use crate::RoutePresentation;
use crate::view_ui::contact::{Contact, Recognizer};
use crate::view_ui::retention::SPLIT_BREAKPOINT_PX;
use super::BackGestureState;

pub(in crate::view_ui) fn container(
    gesture: BackGestureState,
    can_pop: impl Fn() -> bool + Copy + 'static,
    on_commit: impl Fn() + 'static,
    slots: AnyView,
) -> AnyView {
    let container = Node::new()
        .style(
            TypedStyle::new()
                .position_relative()
                .overflow(Overflow::Hidden)
                .width_pct(100.0)
                .height_pct(100.0),
        )
        .with(table_fn(move |_, node| {
            gesture.tracking.with_mut(|state| state.viewport = node);
        }))
        .on_layout(move |ev_cx| {
            let ev = ev_cx.event();
            gesture.set_viewport_rect(ev.x(), ev.y(), ev.width(), ev.height());
        });
    if !gesture.edge_swipe_enabled {
        return AnyView::new(container.child(slots));
    }
    let contact = Contact::new(gesture);
    let (press, moved, lifted) = (contact.clone(), contact.clone(), contact.clone());
    let container = container
        .on_pointer(InteractionEvent::PointerDown, move |ev_cx| {
            if !gesture.accepts_input() {
                return;
            }
            if gesture.is_external() || !press.accepts(ev_cx) {
                // A second finger over a child drag must not arm its parent.
                if gesture.is_active() || gesture.dragging().is_some() {
                    ev_cx.stop_propagation();
                }
                return;
            }
            if !can_pop()
                || !gesture.handlers.allows_pointer(gesture.scope, ev_cx.store(), ev_cx.current_target())
            {
                return;
            }
            let ev = ev_cx.event();
            let (origin_x, origin_y, width, height) = gesture.viewport_rect();
            let (x, y) = (ev.x() - origin_x, ev.y() - origin_y);
            let (id, us) = (ev.pointer_id(), ev.timestamp().0);
            let pres = gesture.presentation.peek();
            let config = gesture.config.peek();
            let outcome = gesture.tracking.with_mut(|t| match pres {
                RoutePresentation::Split if width >= SPLIT_BREAKPOINT_PX => EdgeSwipeOutcome::Ignored,
                RoutePresentation::Sheet => {
                    let span = if height > 0.0 { height } else { width };
                    t.presentation.down(DragAxis::SheetDown, id, x, y, span, us, true)
                }
                RoutePresentation::Drawer => {
                    let axis = DragAxis::DrawerLeading { rtl: config.rtl };
                    t.presentation.down(axis, id, x, y, width, us, true)
                }
                RoutePresentation::Push | RoutePresentation::Split => {
                    t.swipe.pointer_down_at_progress(id, x, y, width, us, true, t.inflight)
                }
            });
            if outcome == EdgeSwipeOutcome::Pending {
                press.follow(ev_cx, config.drag_slop);
                ev_cx.stop_propagation();
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |ev_cx| {
            // Cancellation can happen between samples (a signal or a platform trait changed).
            if ev_cx.has_pointer_capture(ev_cx.current_target()) && gesture.dragging().is_none() {
                ev_cx.release_pointer_capture(ev_cx.current_target());
                return;
            }
            if !moved.accepts_move(ev_cx) {
                // Keep the time anchor even while the scroll arena still has
                // first refusal. This does not start or capture the drag.
                if moved.owns(ev_cx) {
                    let ev = ev_cx.event();
                    gesture.tracking.with_mut(|t| {
                        let x = ev.x() - t.bounds.0;
                        if t.presentation.is_armed() {
                            t.presentation.update_velocity(x, ev.y() - t.bounds.1, ev.timestamp().0);
                        } else {
                            t.swipe.update_velocity(x, ev.timestamp().0);
                        }
                    });
                }
                return;
            }
            let ev = ev_cx.event();
            let (origin_x, origin_y, _, _) = gesture.viewport_rect();
            let (x, y) = (ev.x() - origin_x, ev.y() - origin_y);
            let (id, us) = (ev.pointer_id(), ev.timestamp().0);
            let was_dragging = gesture.active.peek();
            let outcome = gesture.tracking.with_mut(|t| {
                if t.presentation.is_armed() {
                    t.presentation.move_ptr(gesture.config.peek(), id, x, y, us)
                } else {
                    t.swipe.pointer_move(id, x, y, us)
                }
            });
            if !was_dragging && matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.set_pointer_capture(ev_cx.current_target());
                gesture.cancel_ancestors();
            }
            if matches!(outcome, EdgeSwipeOutcome::Updated(_)) {
                ev_cx.stop_propagation();
            }
            gesture.sync_outcome(outcome);
        })
        .on_pointer(InteractionEvent::PointerUp, move |ev_cx| {
            let ev = *ev_cx.event();
            if ev.pointer_button() != 0 || !lifted.owns(ev_cx) {
                return;
            }
            if lifted.is_lost(ev_cx) || !can_pop()
                || !gesture.handlers.allows_pointer(gesture.scope, ev_cx.store(), ev_cx.current_target())
            {
                lifted.give_up(ev_cx);
                return;
            }
            let (origin_x, origin_y, _, _) = gesture.viewport_rect();
            let (x, y) = (ev.x() - origin_x, ev.y() - origin_y);
            let (id, us) = (ev.pointer_id(), ev.timestamp().0);
            let (outcome, release) = gesture.tracking.with_mut(|t| {
                if t.presentation.is_armed() {
                    let out = t.presentation.up(gesture.config.peek(), id, x, y, us);
                    (out, t.presentation.release)
                } else {
                    let out = t.swipe.pointer_up(id, x, y, us);
                    (out, t.swipe.release)
                }
            });
            if matches!(
                outcome,
                EdgeSwipeOutcome::Committed | EdgeSwipeOutcome::Cancelled
            ) {
                gesture.release.set(release);
                ev_cx.release_pointer_capture(ev_cx.current_target());
                ev_cx.stop_propagation();
            }
            gesture.sync_outcome(outcome);
            if matches!(outcome, EdgeSwipeOutcome::Committed) {
                on_commit();
            }
        })
        .child(slots);

    AnyView::new(contact.watch(container))
}
