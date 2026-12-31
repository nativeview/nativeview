//! Adversarial edge-case regressions for `ToastViewport` and `IslandToastViewport` swipe physics
//! (`P1-1`, `P1-2`, `P2-1`, `P2-2`, `P3-2`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_interop::traits::{HostToolkit, Locale, ReducedMotion, SizeClass};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node};

use super::{corner_toast, drag_moves, offset};
use crate::common::UiHarness;

/// P1-1: Toggling `ReducedMotion = true` mid-spring MUST cancel the spring task and reset
/// `CornerToastSwipePhysics` immediately so a fresh drag within <16 ms never teleports or
/// falsely dismisses, and `false -> true -> false` within <16 ms stays settled at `0.0`.
#[test]
fn reduced_motion_toggle_mid_spring_resets_swipe_without_regrab_teleport_or_false_dismiss() {
    // (a) +65 px sub-threshold release -> ReducedMotion = true -> immediate +10 px drag starts at 0.
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();

    drag_moves(&mut h, &card, 100.0, &[165.0]);
    for _ in 0..32 {
        let _ = h.next_ts();
    }
    h.pointer_event(&card, InteractionEvent::PointerUp, 165.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some());
    assert!(offset(&h, &card) > 50.0, "spring starts animating at +65px");

    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert_eq!(offset(&h, &card), 0.0);

    // Immediate fresh +10 px drag (<16 ms later) MUST start from 0.0 (not +65 -> +75 -> dismiss!).
    drag_moves(&mut h, &card, 100.0, &[110.0]);
    assert_eq!(
        offset(&h, &card),
        10.0,
        "fresh drag after mid-spring ReducedMotion must start from 0.0, not stale +65"
    );
    for _ in 0..32 {
        let _ = h.next_ts();
    }
    h.pointer_event(&card, InteractionEvent::PointerUp, 110.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&card).is_some(),
        "10 px drag after mid-spring ReducedMotion must NOT falsely dismiss"
    );
    assert_eq!(offset(&h, &card), 0.0);

    // (b) Reverse -120 px release -> ReducedMotion = true -> immediate +5 px nudge starts at 0.
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(false));
    h.render();
    drag_moves(&mut h, &card, 200.0, &[80.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(offset(&h, &card) < -18.0);
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    drag_moves(&mut h, &card, 100.0, &[105.0]);
    assert_eq!(offset(&h, &card), 5.0, "nudge after reverse mid-spring RM must start at 0");
    h.pointer_event(&card, InteractionEvent::PointerUp, 105.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some() && offset(&h, &card) == 0.0);

    // (c) `false -> true -> false` within <16 ms must stay settled at 0.0 (never resume stale spring).
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(false));
    h.render();
    drag_moves(&mut h, &card, 100.0, &[160.0]);
    for _ in 0..32 {
        let _ = h.next_ts();
    }
    h.pointer_event(&card, InteractionEvent::PointerUp, 160.0, 20.0, 0, true);
    assert!(offset(&h, &card) > 50.0);
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(false));
    h.render();
    assert_eq!(
        offset(&h, &card),
        0.0,
        "false -> true -> false within <16ms must NOT resume stale spring"
    );
    h.advance_real_time(25);
    assert_eq!(offset(&h, &card), 0.0);
}

/// P1-2: Live `ToastViewport` releasing back at `start_x` (`total_dx == 0.0`) after dragging
/// `+60 px` or `-120 px` must clear displacement immediately with zero phantom spring-back.
#[test]
fn toast_viewport_release_back_at_origin_clears_offset_without_phantom_spring() {
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();

    // Drag +60 px then release back at origin 100.0 without an intervening Move at 100.0.
    drag_moves(&mut h, &card, 100.0, &[160.0]);
    assert_eq!(offset(&h, &card), 60.0);
    h.pointer_event(&card, InteractionEvent::PointerUp, 100.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some());
    assert_eq!(
        offset(&h, &card),
        0.0,
        "PointerUp back at start_x must settle at 0.0 immediately, not leave stale +60"
    );

    // Reverse -120 px then release back at origin 200.0.
    drag_moves(&mut h, &card, 200.0, &[80.0]);
    assert!(offset(&h, &card) < -18.0);
    h.pointer_event(&card, InteractionEvent::PointerUp, 200.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some());
    assert_eq!(offset(&h, &card), 0.0);
}

/// P2-1: Switching `Locale` (LTR <-> RTL) or `SizeClass` (Expanded <-> Compact) mid-drag must
/// cancel cleanly and spring/snap back without teleporting or falsely dismissing.
#[test]
fn switching_locale_or_size_class_mid_drag_cancels_cleanly_without_teleport_or_dismiss() {
    // 1. Desktop LTR reverse pull -> switch to ar-EG mid-drag -> Move(79) -> Up(79): stays mounted!
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    drag_moves(&mut h, &card, 200.0, &[80.0]);
    let pulled = offset(&h, &card);
    assert!(pulled < -18.0 && pulled > -40.0);

    h.surface
        .in_root_scope(|| traits.set::<Locale>(Locale::new("ar-EG")));
    h.render();
    h.pointer_event(&card, InteractionEvent::PointerMove, 79.0, 20.0, 1, true);
    assert!(
        offset(&h, &card).abs() < 40.0,
        "LTR->RTL flip mid-drag must not teleport to -121 (got {})",
        offset(&h, &card)
    );
    h.pointer_event(&card, InteractionEvent::PointerUp, 79.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&card).is_some(),
        "LTR->RTL flip mid-reverse-drag must NOT falsely dismiss"
    );
    assert_eq!(offset(&h, &card), 0.0);

    // 2. Re-grab mid-flight in LTR at reverse offset -> flip to RTL -> immediate Up at delta 0.
    let (mut h2, card2) = corner_toast();
    let t2 = h2.traits.clone();
    h2.surface.in_root_scope(|| {
        t2.set::<HostToolkit>(HostToolkit::Skia);
        t2.set::<ReducedMotion>(false);
    });
    h2.render();
    drag_moves(&mut h2, &card2, 200.0, &[80.0]);
    h2.pointer_event(&card2, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(offset(&h2, &card2) < -18.0);
    // Re-grab mid-flight in LTR (cross slop to start drag).
    drag_moves(&mut h2, &card2, 150.0, &[145.0]);
    h2.surface
        .in_root_scope(|| t2.set::<Locale>(Locale::new("ar-EG")));
    h2.render();
    h2.pointer_event(&card2, InteractionEvent::PointerUp, 150.0, 20.0, 0, true);
    assert!(h2.maybe_find(&card2).is_some(), "re-grab + LTR->RTL flip must not dismiss");

    // 3. Expanded -> Compact flip mid-reverse-drag must not teleport to -120 or dismiss!
    let (mut h3, card3) = corner_toast();
    let t3 = h3.traits.clone();
    drag_moves(&mut h3, &card3, 200.0, &[80.0]);
    assert!(offset(&h3, &card3) < -18.0 && offset(&h3, &card3) > -40.0);
    h3.surface
        .in_root_scope(|| t3.set::<SizeClass>(SizeClass::Compact));
    h3.render();
    h3.pointer_event(&card3, InteractionEvent::PointerMove, 79.0, 20.0, 1, true);
    assert!(
        offset(&h3, &card3).abs() < 40.0,
        "Expanded->Compact flip mid-drag must not teleport to -121 (got {})",
        offset(&h3, &card3)
    );
    h3.pointer_event(&card3, InteractionEvent::PointerUp, 79.0, 20.0, 0, true);
    assert!(
        h3.maybe_find(&card3).is_some(),
        "Expanded->Compact flip mid-reverse-drag must NOT falsely dismiss"
    );
    assert_eq!(offset(&h3, &card3), 0.0);
}

/// P2-2: Compact bidirectional snap-back all the way to resting `total_dx == 0.0` with high
/// velocity (`vx > +450 px/s`) must NOT falsely dismiss at `0.0`.
#[test]
fn compact_snap_back_to_zero_with_high_velocity_does_not_dismiss() {
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Compact));
    h.render();

    // Pull left -60 px, then flick right back to exact start_x (total_dx == 0.0, vx > +450 px/s).
    drag_moves(&mut h, &card, 200.0, &[140.0, 175.0, 200.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 200.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&card).is_some(),
        "compact snap-back to resting dx == 0.0 must NOT dismiss on return velocity"
    );
}

/// P3-2: `IslandToastViewport` downward rubber-band pull + sharp upward snap-back flick while
/// still below rest (`total_dy > 0`) must NOT falsely dismiss; true upward flick DOES dismiss.
#[test]
fn island_toast_viewport_downward_pull_upward_snap_back_does_not_dismiss() {
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let ctrl_cb = Rc::clone(&ctrl_slot);
    let mut h = UiHarness::new(move || {
        let ctrl_cb = Rc::clone(&ctrl_cb);
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                ToastProvider::builder()
                    .presentation(ToastPresentation::Island)
                    .auto_dismiss(false)
                    .test_id("ivp")
                    .children(AnyView::new(
                        Node::new().test_id("spawn-island").on_press(move |_| {
                            let t = use_toast();
                            ctrl_cb.set(Some(t));
                            let _ = t.push(ToastOptions::new("Syncing"));
                        }),
                    ))
                    .build(),
            ))
            .build()
    });
    h.press("spawn-island");
    let ctrl = ctrl_slot.get().expect("island toast controller");
    let shell = h.find("ivp-shell");
    let pan_node = h.children_of(shell)[0];

    let send_ptr = |h: &mut UiHarness, ev: InteractionEvent, y: f32, buttons: u16| {
        let ts = TimestampUs(h.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::EMPTY.with_pointer_button(0),
            ..PointerEventInput::at(SurfaceId::ROOT, pan_node, ts, ev, 100.0, y)
        });
        assert!(h.dispatch_events(batch.as_validated()));
        h.render();
    };

    // Pull downward (+80 pt), then flick sharply upward back to +20 pt (still > 0, vy << -420 pt/s).
    send_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerMove, 180.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerMove, 150.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerMove, 120.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerUp, 120.0, 0);
    assert_eq!(
        h.surface.run_in_runtime(|| ctrl.len()),
        1,
        "IslandToastViewport downward pull + upward snap-back while dy > 0 must NOT dismiss queue"
    );
    assert!(
        h.maybe_find("ivp-shell").is_some(),
        "IslandToastViewport shell must remain mounted after downward snap-back"
    );

    // True upward flick past rest (dy = -20 < 0, vy <= -420 pt/s) DOES dismiss both queue & shell!
    send_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerMove, 90.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerMove, 80.0, 1);
    send_ptr(&mut h, InteractionEvent::PointerUp, 80.0, 0);
    assert!(
        h.surface.run_in_runtime(|| ctrl.is_empty()),
        "IslandToastViewport true upward flick (dy < 0) must dismiss queue"
    );
    assert!(
        h.maybe_find("ivp-shell").is_none(),
        "IslandToastViewport shell must unmount cleanly after upward flick dismiss"
    );
}
