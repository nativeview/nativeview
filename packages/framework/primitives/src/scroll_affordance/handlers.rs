//! Wheel-redirect, pointer click-drag, and [`Modifier`] implementation for [`ScrollAffordance`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    InteractionEvent, LayoutEvent, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH, ScrollEvent,
    ValidatedEvent,
};
use nativeview_engine::ext::input::{InputKinds, InputPriority};
use nativeview_engine::is_subtree_disabled;
use nativeview_reactive::{
    Trigger, create_effect_with_payload_in_scope, current_scope_id, on_cleanup, untrack,
};
use nativeview_store::{NodeId, Transaction};
use nativeview_style::OVERRIDE_CURSOR;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    Interaction, Layout, Overflow, OverscrollBehavior, Scroll, ScrollAxes, Visual, is_node_rtl,
};
use nativeview_view::{
    EventCx, EventListener, Modifier, MountCx, TypedEventModifier, with_mount_cx,
};

use super::{
    AffordanceState, DELTA_EPS, DragPressSuppressor, PressSuppressionState,
    SCROLL_AFFORDANCE_PRESS_KEY, ScrollAffordance,
};

#[inline]
fn flush_scroll_request(tx: &mut Transaction<'_>, node: NodeId, x: f32) {
    let seq = tx
        .store()
        .try_row::<Scroll>(node)
        .map_or(1, |sc| sc.requested_scroll_seq().wrapping_add(1).max(1));
    tx.edit::<Scroll>(node)
        .requested_scroll_x(Some(x))
        .requested_scroll_y(None)
        .requested_scroll_seq(seq);
}

#[inline]
fn handle_wheel(
    node: NodeId,
    state_cell: &Cell<AffordanceState>,
    sync_trigger: Trigger,
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
) {
    let store = cx.store();
    if is_subtree_disabled(store, node) {
        return;
    }
    let (allow_x, allow_y, overscroll_x) = AffordanceState::scroll_policy(store, node);
    if !allow_x || allow_y {
        return;
    }
    let ev = cx.event();
    if ev.ctrl() || ev.meta() || ev.alt() || ev.shift() {
        return;
    }
    let (dx, dy) = (ev.delta_x(), ev.delta_y());
    if !dx.is_finite() || !dy.is_finite() || dx.abs() >= DELTA_EPS || dy.abs() < DELTA_EPS {
        return;
    }
    let rtl = is_node_rtl(store, node);
    let mut st = state_cell.get();
    if !st.max_scroll_x(store, node).is_some_and(|m| m > DELTA_EPS) {
        return;
    }
    let signed_delta = if rtl { -dy } else { dy };
    let moved = st.apply_scroll_delta(store, node, signed_delta, rtl);
    state_cell.set(st);
    if moved {
        sync_trigger.notify();
        cx.prevent_default();
        cx.stop_propagation();
    } else if overscroll_x != OverscrollBehavior::Auto {
        cx.prevent_default();
        cx.stop_propagation();
    }
}

fn handle_pointer_move(
    node: NodeId,
    slop: f32,
    manage_cursor: bool,
    state_cell: &Cell<AffordanceState>,
    sync_trigger: Trigger,
    ev_cx: &mut EventCx<'_, ValidatedEvent<'_>>,
) {
    let mut st = state_cell.get();
    let ev = ev_cx.event();
    if !st.tracking || ev.pointer_id() != st.pointer_id {
        return;
    }
    let store = ev_cx.store();
    if (!ev.is_capture() || ev.pointer_type() == NV_POINTER_TYPE_MOUSE)
        && (ev.pointer_buttons() & 1) == 0
    {
        let notify = st.abort_tracking(store, node, manage_cursor);
        state_cell.set(st);
        if notify {
            sync_trigger.notify();
        }
        return;
    }
    let (x, y) = (ev.x(), ev.y());
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    let rtl = is_node_rtl(store, node);
    if !st.dragging {
        let (total_dx, total_dy) = (x - st.start_x, y - st.start_y);
        if total_dy.abs() > slop && total_dy.abs() > total_dx.abs() {
            st.tracking = false;
            state_cell.set(st);
            return;
        }
        if total_dx.abs() <= slop {
            return;
        }
        if !st.max_scroll_x(store, node).is_some_and(|m| m > DELTA_EPS) {
            st.tracking = false;
            state_cell.set(st);
            return;
        }
        st.dragging = true;
        st.last_x = x;
        let moved = st.apply_scroll_delta(store, node, -total_dx, rtl);
        if manage_cursor {
            st.applied_cursor = Some(CursorKind::Grabbing);
            st.pending_cursor = Some(CursorKind::Grabbing);
        }
        state_cell.set(st);
        ev_cx.set_pointer_capture(node);
        ev_cx.stop_propagation();
        if moved || manage_cursor {
            sync_trigger.notify();
        }
    } else {
        let dx = x - st.last_x;
        st.last_x = x;
        let moved = st.apply_scroll_delta(store, node, -dx, rtl);
        state_cell.set(st);
        ev_cx.stop_propagation();
        if moved {
            sync_trigger.notify();
        }
    }
}

fn attach_pointer_drag(
    cx: &mut MountCx<'_>,
    node: NodeId,
    slop: f32,
    manage_cursor: bool,
    state: &Rc<Cell<AffordanceState>>,
    sync_trigger: Trigger,
) {
    let suppression = cx
        .surface_state(SCROLL_AFFORDANCE_PRESS_KEY, PressSuppressionState::default)
        .unwrap_or_else(|| Rc::new(PressSuppressionState::default()));
    let suppressor_state = Rc::clone(&suppression);
    cx.ensure_input_interceptor(
        SCROLL_AFFORDANCE_PRESS_KEY,
        InputKinds::one(InteractionEvent::Press)
            | InputKinds::one(InteractionEvent::KeyDown)
            | InputKinds::one(InteractionEvent::PointerDown),
        InputPriority::HIGH,
        move || Box::new(DragPressSuppressor(suppressor_state)),
    );
    let cleanup_suppression = Rc::clone(&suppression);
    on_cleanup(move || cleanup_suppression.disarm(node));

    let down_state = Rc::clone(state);
    let down_suppression = Rc::clone(&suppression);
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerDown,
        listener: Rc::new(move |ev_cx| {
            down_suppression.disarm(node);
            let store = ev_cx.store();
            let ev = ev_cx.event();
            if is_subtree_disabled(store, node)
                || ev.pointer_button() != 0
                || ev.pointer_type() == NV_POINTER_TYPE_TOUCH
            {
                return;
            }
            let (allow_x, allow_y, _) = AffordanceState::scroll_policy(store, node);
            let (x, y) = (ev.x(), ev.y());
            if !allow_x || allow_y || !x.is_finite() || !y.is_finite() {
                return;
            }
            let mut st = down_state.get();
            if st.tracking {
                return;
            }
            st.tracking = true;
            st.dragging = false;
            st.pointer_id = ev.pointer_id();
            st.start_x = x;
            st.start_y = y;
            st.last_x = x;
            down_state.set(st);
        }),
    }
    .apply(cx, node);

    let move_state = Rc::clone(state);
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerMove,
        listener: Rc::new(move |ev_cx| {
            handle_pointer_move(node, slop, manage_cursor, &move_state, sync_trigger, ev_cx);
        }),
    }
    .apply(cx, node);

    let up_state = Rc::clone(state);
    let up_suppression = Rc::clone(&suppression);
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerUp,
        listener: Rc::new(move |ev_cx| {
            let ev = ev_cx.event();
            let mut st = up_state.get();
            if ev.pointer_button() != 0 || !st.tracking || ev.pointer_id() != st.pointer_id {
                return;
            }
            let mut notify = false;
            if st.dragging {
                let x = ev.x();
                if x.is_finite() {
                    let dx = x - st.last_x;
                    if dx.abs() > DELTA_EPS {
                        let store = ev_cx.store();
                        notify |= st.apply_scroll_delta(store, node, -dx, is_node_rtl(store, node));
                    }
                }
                st.dragging = false;
                if manage_cursor {
                    st.applied_cursor = None;
                    notify |= st.sync_idle_cursor(ev_cx.store(), node, manage_cursor);
                }
                up_suppression.arm(node, ev.timestamp().0);
                ev_cx.release_pointer_capture(node);
                ev_cx.stop_propagation();
            }
            st.tracking = false;
            up_state.set(st);
            if notify {
                sync_trigger.notify();
            }
        }),
    }
    .apply(cx, node);

    let cancel_state = Rc::clone(state);
    let on_abort: EventListener = Rc::new(move |ev_cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
        let mut st = cancel_state.get();
        if !st.tracking || ev_cx.event().pointer_id() != st.pointer_id {
            return;
        }
        let notify = st.abort_tracking(ev_cx.store(), node, manage_cursor);
        cancel_state.set(st);
        if notify {
            sync_trigger.notify();
        }
    });
    for event in [
        InteractionEvent::PointerCancel,
        InteractionEvent::LostPointerCapture,
    ] {
        TypedEventModifier::<Interaction> {
            event,
            listener: Rc::clone(&on_abort),
        }
        .apply(cx, node);
    }
}

impl Modifier for ScrollAffordance {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if !self.wheel_redirect && !self.pointer_drag {
            return;
        }
        let scope = current_scope_id();
        let state = Rc::new(Cell::new(AffordanceState::default()));
        let sync_trigger = Trigger::new_in_scope(scope);
        let manage_cursor = self.pointer_drag && self.drag_cursor;

        if manage_cursor {
            cx.mark_style_override(node, |m| {
                m.extra |= OVERRIDE_CURSOR;
            });
        }

        let effect_state = Rc::clone(&state);
        let mut initialized = false;
        create_effect_with_payload_in_scope(scope, move |payload| {
            sync_trigger.track();
            if !core::mem::replace(&mut initialized, true) {
                return;
            }
            let mut cur = effect_state.get();
            let (req_x, cursor) = (cur.pending_scroll_x.take(), cur.pending_cursor.take());
            effect_state.set(cur);
            if req_x.is_none() && cursor.is_none() {
                return;
            }
            untrack(|| {
                let _ = with_mount_cx(payload, |mcx| {
                    if !mcx.tx.store().is_live(node) {
                        return;
                    }
                    if let Some(x) = req_x {
                        flush_scroll_request(&mut mcx.tx, node, x);
                    }
                    if let Some(c) = cursor {
                        mcx.tx.edit::<Interaction>(node).cursor(c);
                    }
                });
            });
        });

        let had_scroll_before = cx.tx.store().has::<Scroll>(node);
        let scroll_state = Rc::clone(&state);
        TypedEventModifier::<Scroll> {
            event: ScrollEvent::Scroll,
            listener: Rc::new(move |ev_cx| {
                let ev = ev_cx.event();
                let mut st = scroll_state.get();
                if ev.x().is_finite() {
                    st.scroll_x = ev.x();
                }
                if ev.width().is_finite() && ev.width() > 0.0 {
                    st.content_width = ev.width();
                }
                let notify = st.sync_idle_cursor(ev_cx.store(), node, manage_cursor);
                scroll_state.set(st);
                if notify {
                    sync_trigger.notify();
                }
            }),
        }
        .apply(cx, node);

        if !had_scroll_before {
            cx.on_node_post_mount(node, move |tx| {
                let promote = tx
                    .store()
                    .try_row::<Scroll>(node)
                    .is_some_and(|sc| sc.axes() == ScrollAxes::Vertical)
                    && tx.store().try_row::<Visual>(node).is_some_and(|v| {
                        matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll)
                            && !matches!(v.overflow_y(), Overflow::Auto | Overflow::Scroll)
                    });
                if promote {
                    tx.edit::<Scroll>(node).axes(ScrollAxes::Horizontal);
                }
            });
        }

        let resize_state = Rc::clone(&state);
        TypedEventModifier::<Layout> {
            event: LayoutEvent::Resize,
            listener: Rc::new(move |ev_cx| {
                let vw = ev_cx.event().width();
                if vw.is_finite() && vw > 0.0 {
                    let mut st = resize_state.get();
                    st.viewport_width = vw;
                    let notify = st.sync_idle_cursor(ev_cx.store(), node, manage_cursor);
                    resize_state.set(st);
                    if notify {
                        sync_trigger.notify();
                    }
                }
            }),
        }
        .apply(cx, node);

        if self.wheel_redirect {
            let wheel_state = Rc::clone(&state);
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::Wheel,
                listener: Rc::new(move |ev_cx| {
                    handle_wheel(node, &wheel_state, sync_trigger, ev_cx)
                }),
            }
            .apply(cx, node);
        }

        if self.pointer_drag {
            attach_pointer_drag(
                cx,
                node,
                self.drag_slop_px,
                manage_cursor,
                &state,
                sync_trigger,
            );
        }
    }
}
