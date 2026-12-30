//! Core gesture arena conformance (`scene::pointer::gesture`, Rank 5 P5b): tap vs scroll drag vs
//! nested scroll vs long press vs capture, `touch-action`, the mouse's W3C click rules,
//! multi-pointer, cancel, and a zero-allocation steady state.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, TimestampUs, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_layout::PointerOutcomeFlags as O;
use nativeview_store::ChangeSet;
use nativeview_tables::tables::{Interaction, Overflow, Overlay, OverlayFlags, OverlayLayer, Scroll, ScrollAxes, TouchAction, Visual};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{
    ContextMenu, LostPointerCapture as Lost, PointerCancel as Cancel, PointerDown as Down, PointerLeave as Leave,
    PointerMove as Move, PointerUp as Up, Press,
};

use super::{boxed, listeners, Fx, S};

#[test]
fn tap_within_slop_presses_and_never_scrolls() {
    let mut f = Fx::new();
    let r = f.touch(Down, 0, 50.0, 50.0);
    assert!(!r.outcome.intersects(O::KEEP_STREAM));
    assert!(f.active(f.button));
    let r = f.touch(Move, 16, 55.0, 45.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.button)]);
    f.touch(Up, 32, 55.0, 45.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "{:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    assert_eq!(f.scene.gesture_demand(0), TickDemand::Idle);
}

#[test]
fn vertical_drag_takes_the_pointer_over_and_scrolls_from_the_slop() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    assert!(f.active(f.button));
    let r = f.touch(Move, 16, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED) && r.scrolled && r.changed, "{r:?}");
    // W3C: the UA took over panning: `pointercancel` (+ the implicit touch capture's loss).
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)]);
    assert!(!f.active(f.button));
    // 20 px of travel, 8 inside the slop: the content follows the finger from the slop on.
    assert_eq!(f.offset(f.list), (0.0, 12.0));
    assert_eq!(f.scrolls(), [(f.list, 12.0)]);
    let r = f.touch(Move, 32, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().is_empty(), "the app no longer sees the pointer: {:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    let r = f.touch(Up, 48, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().is_empty(), "no Press after a takeover: {:?}", f.kinds());
    // The pointer ended: a new tap works again.
    f.touch(Down, 500, 50.0, 50.0);
    f.touch(Up, 510, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn nested_scroll_is_decided_once_by_the_dominant_axis() {
    let mut f = Fx::new();
    // Horizontal swipe on the carousel: the inner horizontal scroller takes it.
    f.touch(Down, 0, 200.0, 150.0);
    f.touch(Move, 16, 170.0, 152.0);
    // W3C: `pointercancel`, `lostpointercapture`, then the touch's boundary `pointerleave`.
    assert_eq!(f.kinds(), [(Some(Cancel), f.slide), (Some(Lost), f.slide), (Some(Leave), f.slide)]);
    // The travel past the 8 px slop along the 2-D path, projected on x.
    let x = f.offset(f.carousel).0;
    assert!((x - 22.0).abs() < 0.05, "{x}");
    // Turning vertical mid-gesture never re-arbitrates: the list stays put.
    f.touch(Move, 32, 170.0, 100.0);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 48, 170.0, 100.0);
    // Vertical swipe on the carousel: it cannot pan vertically, the list chain does.
    f.touch(Down, 100, 200.0, 150.0);
    f.touch(Move, 116, 200.0, 120.0);
    assert!(f.kinds().contains(&(Some(Cancel), f.slide)));
    assert_eq!(f.offset(f.list), (0.0, 22.0));
    assert_eq!(f.offset(f.carousel).0, x);
    f.touch(Up, 132, 200.0, 120.0);
}

/// Turn the list's first row into a nested viewport. Use the resolved origin for a top-layer hit.
fn nested_viewport(overlay: bool, overflow: Option<Overflow>) -> (Fx, f32, f32) {
    let mut f = Fx::new();
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    tx.edit::<Interaction>(f.list).listeners(listeners());
    if let Some(overflow) = overflow {
        tx.edit::<Visual>(f.button).overflow_y(overflow);
        let content = boxed(&mut tx, 0.0, 0.0, 300.0, 400.0);
        tx.set_children(f.button, &[content]);
    }
    if overlay {
        tx.edit::<Overlay>(f.button).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
    }
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    assert!(!f.store.has::<Scroll>(f.button));
    let (x, y) = if overlay {
        let popover = f.scene.resolved_overlay(f.button).expect("open popover");
        (popover.origin_x, popover.origin_y)
    } else {
        (0.0, 0.0)
    };
    (f, x + 50.0, y + 80.0)
}

fn drag_nested_viewport(overlay: bool, overflow: Option<Overflow>, expected: f32) {
    let (mut f, x, y) = nested_viewport(overlay, overflow);
    f.touch(Down, 0, x, y);
    assert!(f.kinds().contains(&(Some(Down), f.button)));
    let moved = f.touch(Move, 16, x, y - 60.0);
    f.touch(Up, 32, x, y - 60.0);
    assert_eq!((f.offset(f.button).1, f.offset(f.list).1), (expected, 0.0));
    assert_eq!(moved.outcome.contains(O::CONSUMED), expected > 0.0);
}

#[test]
fn drag_scrolls_overflow_only_row_before_its_list() {
    for overflow in [Overflow::Auto, Overflow::Scroll] {
        drag_nested_viewport(false, Some(overflow), 52.0);
    }
}

#[test]
fn drag_scrolls_the_open_popover_itself() {
    drag_nested_viewport(true, Some(Overflow::Auto), 52.0);
}

#[test]
fn drag_in_a_static_popover_never_scrolls_the_background() {
    drag_nested_viewport(true, None, 0.0);
}

#[test]
fn long_press_in_a_popover_never_opens_the_background_menu() {
    let (mut f, x, y) = nested_viewport(true, None);
    f.touch(Down, 0, x, y);
    f.tick(0);
    assert!(!f.tick(600).outcome.contains(O::CONSUMED));
    assert!(!f.kinds().contains(&(Some(ContextMenu), f.list)));
    f.touch(Up, 610, x, y);
}

#[test]
fn overflow_only_scroller_hands_off_to_a_second_finger() {
    let (mut f, x, y) = nested_viewport(true, Some(Overflow::Auto));
    f.touch(Down, 0, x, y);
    f.touch(Move, 16, x, y - 20.0);
    f.send(Down, NV_POINTER_TYPE_TOUCH, 4, 24, x, y);
    f.touch(Up, 32, x, y - 20.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 4, 48, x, y - 30.0);
    assert_eq!((f.offset(f.button).1, f.offset(f.list).1), (42.0, 0.0));
    f.send(Up, NV_POINTER_TYPE_TOUCH, 4, 64, x, y - 30.0);
}

#[test]
fn background_scroll_cannot_take_a_second_finger_inside_a_popover() {
    let (mut f, x, y) = nested_viewport(true, None);
    f.touch(Down, 0, 50.0, 280.0);
    f.touch(Move, 16, 50.0, 260.0);
    assert_eq!(f.offset(f.list).1, 12.0);
    f.send(Down, NV_POINTER_TYPE_TOUCH, 4, 24, x, y);
    assert!(f.kinds().contains(&(Some(Down), f.button)));
    f.touch(Up, 32, 50.0, 260.0);
    assert!(!f.kinds().contains(&(Some(Cancel), f.button)));
    f.send(Move, NV_POINTER_TYPE_TOUCH, 4, 48, x, y - 30.0);
    assert_eq!(f.offset(f.list).1, 12.0);
    f.send(Up, NV_POINTER_TYPE_TOUCH, 4, 64, x, y - 30.0);
}

#[test]
fn a_chain_that_cannot_consume_leaves_the_pointer_to_the_app_and_drops_the_tap() {
    let mut f = Fx::new();
    // The list is at the top: pulling down cannot scroll it.
    f.touch(Down, 0, 50.0, 50.0);
    let r = f.touch(Move, 16, 50.0, 90.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.button)]);
    assert!(!f.active(f.button), "the tap stopped being one");
    f.touch(Up, 32, 50.0, 90.0);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(Press)), "{:?}", f.kinds());
    assert!(f.kinds().contains(&(Some(Up), f.button)));
}

#[test]
fn touch_action_restricts_the_pan_axes() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 350.0);
    let r = f.touch(Move, 16, 50.0, 320.0);
    assert!(!r.outcome.contains(O::CONSUMED), "pan-x forbids the vertical pan");
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    assert_eq!(f.kinds(), [(Some(Move), f.panx)]);
    f.touch(Up, 32, 50.0, 320.0);
}

#[test]
fn a_capture_owner_wins_eagerly_and_is_never_taken_over() {
    let mut f = Fx::new();
    let r = f.touch(Down, 0, 50.0, 420.0);
    assert!(r.outcome.contains(O::CLAIMED));
    let r = f.touch(Move, 16, 50.0, 360.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.kinds(), [(Some(Move), f.slider)]);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    let r = f.touch(Up, 32, 52.0, 422.0);
    assert!(r.outcome.contains(O::CLAIMED));
    assert!(f.kinds().contains(&(Some(Lost), f.slider)));
}

#[test]
fn long_press_requests_a_context_menu_on_the_frame_clock() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 250.0);
    // Hosts and the runtime tick on their own clock: the countdown starts on the next frame.
    assert_eq!(f.scene.gesture_demand(5_000), TickDemand::NextFrame);
    assert!(f.tick(5_000).outcome.is_empty());
    assert_eq!(f.scene.gesture_demand(5_100), TickDemand::AfterMs(400));
    assert!(f.tick(5_499).outcome.is_empty() && f.kinds().is_empty());
    let r = f.tick(5_500);
    assert!(r.outcome.contains(O::CONSUMED) && r.changed);
    assert_eq!(f.kinds(), [(Some(Cancel), f.menu), (Some(Lost), f.menu), (Some(Leave), f.menu), (Some(ContextMenu), f.menu)]);
    assert!(!f.active(f.menu));
    assert_eq!(f.scene.gesture_demand(5_500), TickDemand::Idle);
    // The rest of the contact is the core's: no move scrolls, no Press.
    let r = f.touch(Move, 700, 50.0, 150.0);
    assert!(r.outcome.contains(O::CONSUMED) && f.kinds().is_empty());
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 720, 50.0, 150.0);
    assert!(f.kinds().is_empty());
}

#[test]
fn slop_or_release_before_the_deadline_cancel_the_long_press() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 250.0);
    f.tick(1_000);
    f.touch(Move, 100, 50.0, 230.0);
    assert!(f.kinds().contains(&(Some(Cancel), f.menu)), "the list took the drag over");
    assert_eq!(f.scene.gesture_demand(1_100), TickDemand::Idle);
    f.tick(2_000);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(ContextMenu)));
    f.touch(Up, 120, 50.0, 230.0);

    f.touch(Down, 3_000, 50.0, 250.0);
    f.tick(3_000);
    f.touch(Up, 3_100, 50.0, 250.0);
    assert!(f.kinds().contains(&(Some(Press), f.menu)) || !f.kinds().iter().any(|k| k.0 == Some(ContextMenu)));
    f.tick(4_000);
    assert!(f.kinds().is_empty());
}

#[test]
fn the_mouse_keeps_w3c_click_rules_and_never_drag_scrolls() {
    let mut f = Fx::new();
    f.send(Down, NV_POINTER_TYPE_MOUSE, 1, 0, 50.0, 80.0);
    let r = f.send(Move, NV_POINTER_TYPE_MOUSE, 1, 16, 50.0, 20.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.send(Up, NV_POINTER_TYPE_MOUSE, 1, 32, 50.0, 20.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "{:?}", f.kinds());
}

#[test]
fn pen_drags_scroll_like_touch() {
    let mut f = Fx::new();
    f.send(Down, NV_POINTER_TYPE_PEN, 9, 0, 50.0, 80.0);
    let r = f.send(Move, NV_POINTER_TYPE_PEN, 9, 16, 50.0, 40.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    f.send(Up, NV_POINTER_TYPE_PEN, 9, 32, 50.0, 40.0);
}

#[test]
fn a_second_finger_during_a_scroll_stays_a_secondary_app_pointer() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    f.touch(Move, 16, 50.0, 60.0);
    let r = f.send(Down, NV_POINTER_TYPE_TOUCH, 4, 20, 450.0, 50.0);
    assert!(r.outcome.contains(O::TARGETED) && !r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Down), f.outside)));
    assert!(!f.active(f.outside), "secondary contacts never take :active");
    f.touch(Move, 32, 50.0, 40.0);
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    f.send(Up, NV_POINTER_TYPE_TOUCH, 4, 40, 450.0, 50.0);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(Press)), "secondary contacts never click");
    f.touch(Up, 48, 50.0, 40.0);
    // Both ended: the next contact is primary again and taps.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 5, 100, 450.0, 50.0);
    f.send(Up, NV_POINTER_TYPE_TOUCH, 5, 110, 450.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.outside)));
}

#[test]
fn cancel_ends_a_scroll_silently_and_a_pending_arena_with_pointercancel() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    f.touch(Move, 16, 50.0, 60.0);
    let r = f.touch(Cancel, 32, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED) && f.kinds().is_empty());
    f.touch(Down, 100, 50.0, 250.0);
    f.tick(100);
    let r = f.touch(Cancel, 120, 50.0, 250.0);
    assert!(!r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Cancel), f.menu)));
    assert_eq!(f.scene.gesture_demand(200), TickDemand::Idle);
    // Cancel-all (window blur) mid-scroll drops every arena.
    f.touch(Down, 300, 50.0, 80.0);
    f.touch(Move, 316, 50.0, 40.0);
    f.send(Cancel, NV_POINTER_TYPE_TOUCH, NV_POINTER_ID_ALL, 320, 0.0, 0.0);
    f.touch(Down, 400, 50.0, 50.0);
    f.touch(Up, 410, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn a_new_down_replaces_a_taken_over_contact_whose_end_was_lost() {
    let mut f = Fx::new();
    f.touch(Down, 0, 50.0, 80.0);
    assert!(f.touch(Move, 16, 50.0, 40.0).outcome.contains(O::CONSUMED));
    // The host never delivered the up: the same contact id goes down again.
    let r = f.touch(Down, 500, 50.0, 30.0);
    assert!(!r.outcome.contains(O::CONSUMED) && r.outcome.contains(O::TARGETED), "{r:?}");
    assert!(f.kinds().contains(&(Some(Down), f.button)));
    f.touch(Up, 510, 50.0, 30.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn gesture_settings_drive_the_slop_and_the_long_press() {
    let mut f = Fx::new();
    f.scene.set_gesture_settings(NvGestureSettings { touch_slop_dp: 30.0, long_press_ms: nativeview_abi::DurationMs(200), ..NvGestureSettings::default() });
    f.touch(Down, 0, 50.0, 250.0);
    let r = f.touch(Move, 16, 50.0, 225.0);
    assert!(!r.outcome.contains(O::CONSUMED), "25 px is inside a 30 px slop");
    f.tick(1_000);
    assert_eq!(f.scene.gesture_demand(1_000), TickDemand::AfterMs(200));
    f.tick(1_200);
    assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)));
    f.touch(Up, 1_300, 50.0, 225.0);
}

#[test]
fn warm_gesture_cycles_do_not_allocate() {
    let mut f = Fx::new();
    let cycle = |f: &mut Fx, t: u64| {
        f.touch(Down, t, 50.0, 80.0);
        f.touch(Up, t + 10, 50.0, 80.0);
        f.touch(Down, t + 20, 50.0, 280.0);
        f.touch(Move, t + 30, 50.0, 250.0);
        f.touch(Move, t + 40, 50.0, 230.0);
        f.touch(Up, t + 50, 50.0, 230.0);
        f.touch(Down, t + 60, 50.0, 250.0);
        f.tick(t + 60);
        f.tick(t + 600);
        f.touch(Up, t + 700, 50.0, 250.0);
        // Scroll back so every cycle drags the same way.
        f.scene.set_scroll_offset_raw(f.list, 0.0, 0.0);
    };
    for i in 0..3 {
        cycle(&mut f, i * 1_000);
    }
    let ((), allocs) = count_allocs(|| {
        for i in 3..11 {
            cycle(&mut f, i * 1_000);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm tap / scroll / long-press cycles allocate");
}

#[test]
fn scroll_drag_and_touch_action_use_deepest_painted_under_ancestor_listener() {
    let mut f = Fx::new();
    // Attach an interaction listener to ROOT (above `list`) and place two non-interactive
    // children inside `list`: one normal, one with `touch-action: none`.
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    tx.edit::<Interaction>(NodeId::ROOT).listeners(listeners());
    let plain = boxed(&mut tx, 0.0, 460.0, 150.0, 100.0);
    let blocked = boxed(&mut tx, 150.0, 460.0, 150.0, 100.0);
    let filler = boxed(&mut tx, 0.0, 900.0, 300.0, 100.0);
    tx.edit::<Interaction>(blocked).touch_action(TouchAction::NONE);
    tx.set_children(f.list, &[f.button, f.carousel, f.menu, f.panx, f.slider, plain, blocked, filler]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);

    // Dragging on `plain` must still find `list` even though `p.hit` resolves to `ROOT`.
    f.touch(Down, 0, 50.0, 510.0);
    let r = f.touch(Move, 16, 50.0, 480.0);
    assert!(r.outcome.contains(O::CONSUMED), "scroll container below ancestor listener must consume drag");
    assert!(f.offset(f.list).1 > 0.0, "list must scroll when dragging a non-interactive child");
    f.touch(Up, 32, 50.0, 480.0);

    // Dragging on `blocked` (`touch-action: none`, no listener) must still honor `touch-action`.
    let before = f.offset(f.list).1;
    f.touch(Down, 100, 200.0, 510.0);
    let r = f.touch(Move, 116, 200.0, 480.0);
    assert!(!r.outcome.contains(O::CONSUMED), "touch-action: none on non-interactive child must block scroll");
    assert_eq!(f.offset(f.list).1, before);
    f.touch(Up, 132, 200.0, 480.0);
}

#[test]
fn tick_fired_long_press_uses_event_clock_timestamp() {
    let mut f = Fx::new();
    // Pointer down at event clock t = 200 ms; frame clock is at 50_000 ms.
    f.touch(Down, 200, 50.0, 250.0);
    f.tick(50_000);
    let r = f.tick(50_500);
    assert!(r.outcome.contains(O::CONSUMED));
    let ctx = f
        .out
        .as_validated()
        .iter()
        .find(|e| e.interaction() == Some(ContextMenu))
        .expect("ContextMenu emitted");
    assert_eq!(ctx.timestamp(), TimestampUs(700_000), "must use pointer event clock (200ms + 500ms)");
}

/// A menu that covers its trigger needs the trigger's place on screen, which `Layout` rects do not
/// follow while a scroller moves: the event carries the position inside the visible box.
#[test]
fn context_menu_goes_to_its_listener_with_the_position_inside_the_visible_box() {
    let mut f = Fx::new();
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let label = boxed(&mut tx, 20.0, 20.0, 100.0, 40.0);
    tx.edit::<Interaction>(label).focusable(true);
    tx.set_children(f.menu, &[label]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    f.touch(Down, 0, 50.0, 580.0);
    f.touch(Move, 16, 50.0, 480.0);
    f.touch(Up, 400, 50.0, 480.0);
    let scrolled = f.offset(f.list).1;
    assert!(scrolled > 0.0);

    // On the label, 40 px right and 30 px down inside the menu's trigger (300×100 at y = 200).
    let at = (40.0, 230.0 - scrolled);
    let check = |f: &Fx, norm: (f32, f32)| {
        let events = f.out.as_validated();
        let ev = events.iter().find(|e| e.interaction() == Some(ContextMenu)).expect("ContextMenu emitted");
        assert_eq!(ev.node(), f.menu);
        let (nx, ny) = (ev.target_norm_x().expect("norm x"), ev.target_norm_y().expect("norm y"));
        assert!((nx - norm.0).abs() < 1e-3 && (ny - norm.1).abs() < 1e-3, "{nx} {ny} != {norm:?}");
    };
    f.touch(Down, 5_000, at.0, at.1);
    f.tick(5_000);
    f.tick(5_600);
    check(&f, (40.0 / 300.0, 0.3));
    f.touch(Up, 5_700, at.0, at.1);

    f.scene.set_context_menu_on_secondary_down(true);
    f.send_button(Down, 0, 1, 2, 6_000, at.0, at.1);
    check(&f, (40.0 / 300.0, 0.3));
    f.send_button(Up, 0, 1, 2, 6_010, at.0, at.1);

    f.scene.set_context_menu_on_secondary_down(false);
    f.send_button(Down, 0, 1, 2, 6_100, at.0, at.1);
    f.send_button(Up, 0, 1, 2, 6_110, at.0, at.1);
    check(&f, (40.0 / 300.0, 0.3));

    let mut keys = EventBatchBuf::new();
    keys.push_key_down(nativeview_abi::KeyEventInput { surface: S, node: label, timestamp: TimestampUs(7_000_000), key: "ContextMenu", code: "ContextMenu", flags: EventFlags::EMPTY, key_code: 0 });
    let batch = keys.as_validated();
    let key = batch.get(0).expect("one key");
    assert!(f.scene.synthesize_context_menu_key(&f.store, &key, &mut f.out));
    check(&f, (70.0 / 300.0, 0.4));
}

#[test]
fn lifting_scrolling_finger_hands_off_to_second_finger_on_same_scroller() {
    let mut f = Fx::new();
    // Finger 1 starts scrolling `list`.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50.0, 80.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 10, 16, 50.0, 60.0);
    let after_first = f.offset(f.list).1;
    assert_eq!(after_first, 12.0);
    // Finger 2 lands inside `list` (on `f.button`, viewport y = 50 -> content y = 62).
    f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 24, 50.0, 50.0);
    // Finger 1 lifts: scroll hands off to Finger 2 (no jump, Finger 2 cancelled from app).
    let r = f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 32, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert!(f.kinds().contains(&(Some(Cancel), f.button)), "Finger 2 handed off: {:?}", f.kinds());
    assert_eq!(f.offset(f.list).1, after_first, "handoff must not jump");
    // Moving Finger 2 continues scrolling `list`.
    let r = f.send(Move, NV_POINTER_TYPE_TOUCH, 11, 48, 50.0, 20.0);
    assert!(r.outcome.contains(O::CONSUMED));
    assert_eq!(f.offset(f.list).1, after_first + 30.0);
    // Lifting Finger 2 ends the scroll gesture cleanly.
    let r = f.send(Up, NV_POINTER_TYPE_TOUCH, 11, 64, 50.0, 20.0);
    assert!(r.outcome.contains(O::CONSUMED));
}

#[test]
fn bounce_container_without_overflow_does_not_claim_scroll_drag() {
    let mut f = Fx::new();
    // Add a non-overflowing vertical scroll container with bounce=true outside `list`.
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let short_scroller = boxed(&mut tx, 520.0, 0.0, 200.0, 200.0);
    tx.edit::<Scroll>(short_scroller).axes(ScrollAxes::Vertical).bounce(true);
    let child = boxed(&mut tx, 0.0, 0.0, 200.0, 50.0);
    tx.edit::<Interaction>(child).listeners(listeners());
    tx.set_children(short_scroller, &[child]);
    tx.set_children(NodeId::ROOT, &[f.list, f.outside, short_scroller]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);

    assert!(
        !f.scene.scroll_chain_can_consume(&f.store, child, 0.0, 20.0),
        "non-overflowing bounce container must not report consumable"
    );
    f.touch(Down, 0, 550.0, 25.0);
    let r = f.touch(Move, 16, 550.0, 5.0);
    assert!(!r.outcome.contains(O::CONSUMED), "non-overflowing bounce container must not take over drag");
    f.touch(Up, 32, 550.0, 5.0);
}

#[test]
fn scroll_handoff_never_steals_captured_or_taken_over_second_finger() {
    let mut f = Fx::new();
    // Finger 1 starts scrolling `list`.
    f.send(Down, NV_POINTER_TYPE_TOUCH, 10, 0, 50.0, 80.0);
    f.send(Move, NV_POINTER_TYPE_TOUCH, 10, 16, 50.0, 60.0);
    let after_first = f.offset(f.list).1;
    assert_eq!(after_first, 12.0);
    // Finger 2 lands on `slider` (y = 400..450 -> viewport y = 400 after scroll 12), which claims capture!
    let r_slider = f.send(Down, NV_POINTER_TYPE_TOUCH, 11, 24, 50.0, 405.0);
    assert!(r_slider.outcome.contains(O::CLAIMED), "slider must claim Finger 2: {:?}", r_slider.outcome);
    // Finger 1 lifts: scroll must NOT hand off to Finger 2 (slider keeps capture, no PointerCancel on slider).
    let _ = f.send(Up, NV_POINTER_TYPE_TOUCH, 10, 32, 50.0, 60.0);
    assert!(
        !f.kinds().iter().any(|&(k, _)| k == Some(Cancel)),
        "captured slider finger must not be cancelled/stolen by scroll handoff: {:?}",
        f.kinds()
    );
    // Moving Finger 2 continues driving `slider`, NOT scrolling `list`.
    let r_move = f.send(Move, NV_POINTER_TYPE_TOUCH, 11, 48, 80.0, 360.0);
    assert!(!r_move.outcome.contains(O::CONSUMED));
    assert!(r_move.outcome.contains(O::CLAIMED));
    assert_eq!(f.offset(f.list).1, after_first, "list must not scroll while slider owns Finger 2");
    assert!(f.kinds().contains(&(Some(Move), f.slider)), "slider must keep receiving Finger 2 moves: {:?}", f.kinds());
    let _ = f.send(Up, NV_POINTER_TYPE_TOUCH, 11, 64, 80.0, 360.0);
}

#[test]
fn windows_secondary_up_nested_native_trigger_blocks_outer_custom_context_menu() {
    use nativeview_abi::RawPointerInput;
    let mut f = Fx::new();
    f.scene.set_context_menu_on_secondary_down(false);
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let native_child = boxed(&mut tx, 0.0, 0.0, 100.0, 40.0);
    tx.set_children(f.menu, &[native_child]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    f.scene.set_menu_trigger(Some(|store, id| {
        store.parent(id).is_some_and(|p| p != NodeId::ROOT && store.children(p).contains(&id))
            && store.try_row::<Interaction>(id).is_none()
    }));

    let mut send_right = |kind: InteractionEvent, ts: u64, buttons: u16| {
        f.out.clear();
        let mut raw = EventBatchBuf::with_capacity(2, 0);
        raw.push_pointer_raw(RawPointerInput {
            surface: S,
            timestamp: TimestampUs(ts),
            event: kind,
            x: 50.0,
            y: 220.0,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::EMPTY.with_pointer_button(2),
        });
        let ev = raw.as_validated().get(0).expect("sample");
        f.scene.resolve_pointer(&f.store, &ev, &mut f.out).expect("resolved")
    };

    let r_down = send_right(Down, 100, 1 << 2);
    assert!(!r_down.outcome.contains(O::CONSUMED));
    let r_up = send_right(Up, 120, 0);
    assert!(!r_up.outcome.contains(O::CONSUMED), "nested native menu_trigger must block outer Custom listener on Windows button-up");
    assert!(f.kinds().iter().all(|(k, _)| *k != Some(ContextMenu)), "outer Custom listener must not fire ContextMenu: {:?}", f.kinds());
    let _ = native_child;
}

#[test]
fn state_rule_per_side_box_borders_bumps_interaction_layout_epoch() {
    use nativeview_abi::ColorRgba;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{BoxBorders, Responsive};
    use nativeview_tables::{InteractionState, RowPatch, StylePatchExt};

    let mut f = Fx::new();
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let side_borders = BoxBorders {
        side_width_mask: nativeview_tables::tables::BorderSideMask(1),
        widths: [4.0, 0.0, 0.0, 0.0],
        ..BoxBorders::EMPTY
    };
    tx.with_temp_resources(|res| {
        let border_id = res.intern(&side_borders);
        let side_rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            RowPatch::new().box_borders_id(border_id),
        )]);
        res.tx().edit::<Responsive>(f.button).style_rules(Some(&side_rules));
    });
    let color_rules = StyleRules::new(vec![StyleRule::state(
        InteractionState::HOVER,
        RowPatch::new().bg(ColorRgba::rgb(10, 20, 30)),
    )]);
    tx.edit::<Responsive>(f.outside).style_rules(Some(&color_rules));
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);

    let ep0 = f.scene.interaction_layout_epoch();
    let _ = f.send(Move, NV_POINTER_TYPE_MOUSE, 1, 10, 450.0, 50.0); // hover paint-only `outside`
    assert_eq!(f.scene.interaction_layout_epoch(), ep0, "paint-only hover must not bump interaction_layout_epoch");
    let _ = f.send(Move, NV_POINTER_TYPE_MOUSE, 1, 20, 50.0, 50.0); // hover side-border `button`
    assert!(f.scene.interaction_layout_epoch() > ep0, "per-side HAS_STATE_BOX_BORDERS must bump interaction_layout_epoch");
}
