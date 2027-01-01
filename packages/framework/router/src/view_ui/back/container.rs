//! One measured, clipped viewport and one recognizer for all back destinations.
use nativeview_abi::{InteractionEvent, ValidatedEvent};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    Interaction, Overflow, Overlay, OverlayFlags, PointerCaptureMode, Scroll, ScrollAxes,
    TEXT_HIGHLIGHT_FLAG_END_HANDLE, TEXT_HIGHLIGHT_FLAG_START_HANDLE, TextHighlightKind,
    TextHighlights, Visual,
};
use nativeview_view::{AnyView, ContactFollower, EventCx, Node, PointerContact, table_fn};

use crate::gesture::{DragAxis, EdgeSwipeBlockers, EdgeSwipeOutcome};
use crate::RoutePresentation;
use crate::view_ui::retention::SPLIT_BREAKPOINT_PX;
use super::BackGestureState;

/// Returns `true` when `node` carries an active user text selection (`TextHighlightKind::Selection`)
/// with visible touch drag handles or a non-empty selected range.
fn node_has_active_text_selection(store: &NodeStore, node: NodeId) -> bool {
    let Some(vis) = store.try_row::<Visual>(node) else {
        return false;
    };
    let res = vis.text_highlights();
    if res.is_none() {
        return false;
    }
    let Some(view) = store.resource::<TextHighlights>(res) else {
        return false;
    };
    const HANDLE_FLAGS: u8 = TEXT_HIGHLIGHT_FLAG_START_HANDLE | TEXT_HIGHLIGHT_FLAG_END_HANDLE;
    view.iter().any(|span| {
        span.kind == TextHighlightKind::Selection
            && ((span.flags & HANDLE_FLAGS) != 0 || span.end_byte > span.start_byte)
    })
}

/// Checks inner responders between `ev_cx.target()` and `ev_cx.current_target()` so nested
/// horizontal scrollers (`scroll_x > 0`), active text-selection handles, and open non-modal
/// overlays (e.g. non-modal bottom sheets) win over leading-edge back-swipes.
fn detect_back_swipe_blockers(
    ev_cx: &EventCx<'_, ValidatedEvent<'_>>,
    rtl: bool,
) -> EdgeSwipeBlockers {
    let store = ev_cx.store();
    let target = ev_cx.target();
    let boundary = ev_cx.current_target();
    let mut blockers = EdgeSwipeBlockers::NONE;

    if target.is_null() || !store.is_live(target) {
        return blockers;
    }

    let mut cur = target;
    for _ in 0..MAX_TREE_DEPTH {
        if !store.is_live(cur) || cur == boundary {
            break;
        }
        if !blockers.pointer_in_non_modal_overlay
            && store
                .try_row::<Overlay>(cur)
                .is_some_and(|ov| ov.options().contains(OverlayFlags::OPEN))
        {
            blockers.pointer_in_non_modal_overlay = true;
        }
        if !blockers.active_text_selection_handle
            && (node_has_active_text_selection(store, cur)
                || store
                    .try_row::<Interaction>(cur)
                    .is_some_and(|i| i.capture_mode() == PointerCaptureMode::OnPrimaryDown))
        {
            blockers.active_text_selection_handle = true;
        }
        if !blockers.nested_horizontal_scroll_can_consume {
            let allows_horiz = store
                .try_row::<Scroll>(cur)
                .is_some_and(|s| s.axes().allow().0)
                || store.try_row::<Visual>(cur).is_some_and(|v| {
                    ScrollAxes::from_overflow(v.overflow_x(), v.overflow_y())
                        .is_some_and(|axes| axes.allow().0)
                });
            if allows_horiz {
                let offset_x = ev_cx
                    .last_scroll_offset(cur)
                    .map(|(x, _)| x)
                    .or_else(|| {
                        store
                            .try_row::<Scroll>(cur)
                            .and_then(|s| s.requested_scroll_x())
                    })
                    .unwrap_or(0.0);
                let can_consume = if rtl {
                    offset_x < -0.5
                } else {
                    offset_x > 0.5
                };
                if can_consume {
                    blockers.nested_horizontal_scroll_can_consume = true;
                }
            }
        }
        if blockers.pointer_in_non_modal_overlay
            && blockers.active_text_selection_handle
            && blockers.nested_horizontal_scroll_can_consume
        {
            break;
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => break,
        }
    }
    blockers
}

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
    let contact = PointerContact::new(gesture);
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
            let blockers = detect_back_swipe_blockers(ev_cx, config.rtl);
            let outcome = gesture.tracking.with_mut(|t| match pres {
                RoutePresentation::Split if width >= SPLIT_BREAKPOINT_PX => EdgeSwipeOutcome::Ignored,
                RoutePresentation::Sheet => {
                    if blockers.blocks_back_swipe() {
                        return EdgeSwipeOutcome::Ignored;
                    }
                    let span = if height > 0.0 { height } else { width };
                    t.presentation.down(DragAxis::SheetDown, id, x, y, span, us, true)
                }
                RoutePresentation::Drawer => {
                    if blockers.blocks_back_swipe() {
                        return EdgeSwipeOutcome::Ignored;
                    }
                    let axis = DragAxis::DrawerLeading { rtl: config.rtl };
                    t.presentation.down(axis, id, x, y, width, us, true)
                }
                RoutePresentation::Push
                | RoutePresentation::Split
                | RoutePresentation::CardStack { .. } => {
                    t.swipe.pointer_down_coordinated(id, x, y, width, us, true, t.inflight, blockers)
                }
            });
            if outcome == EdgeSwipeOutcome::Pending {
                // At the edge, the swipe of a row waits for this one. Elsewhere on a page the row comes first.
                if gesture.tracking.with(|t| t.presentation.is_armed()) {
                    press.follow(ev_cx, config.drag_slop);
                } else {
                    press.follow_first(ev_cx, config.drag_slop);
                }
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
