//! Adversarial edge-case regressions for `ToastViewport` and `IslandToastViewport` swipe physics
//! (`P1-1`, `P1-2`, `P2-1`, `P2-2`, `P3-2`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_interop::traits::{HostToolkit, Locale, ReducedMotion, SizeClass};
use nativeview_tables::tables::Layout;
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

pub(super) fn island_harness() -> (UiHarness, ToastController) {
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
                            let _ = t.push(ToastOptions::new("Syncing").with_key("sync"));
                        }),
                    ))
                    .build(),
            ))
            .build()
    });
    h.press("spawn-island");
    let ctrl = ctrl_slot.get().expect("island toast controller");
    (h, ctrl)
}

pub(super) fn island_top(h: &UiHarness) -> f32 {
    h.surface
        .store()
        .try_row::<Layout>(h.find("ivp-shell"))
        .expect("island shell layout")
        .inset_top()
        .value()
}

pub(super) fn island_ptr(h: &mut UiHarness, ev: InteractionEvent, y: f32, buttons: u16) {
    let pan_node = h.children_of(h.find("ivp-shell"))[0];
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
}

/// P2-2 UI: Toggling `ReducedMotion` `false -> true` mid-drag-return on `IslandToastViewport`
/// snaps `inset_top` immediately back to rest without stranding `drag_y`.
#[test]
fn island_toast_viewport_reduced_motion_mid_drag_return_snaps_y_cleanly() {
    let (mut h, _ctrl) = island_harness();
    let traits = h.traits.clone();
    let rest_top = island_top(&h);
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();

    island_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerMove, 180.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerUp, 180.0, 0);
    assert!(island_top(&h) > rest_top + 10.0, "spring return starts below rest");

    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert!(
        (island_top(&h) - rest_top).abs() < 0.1,
        "enabling ReducedMotion mid-return must snap inset_top to rest ({} vs {rest_top})",
        island_top(&h)
    );
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(false));
    h.render();
    assert!((island_top(&h) - rest_top).abs() < 0.1);
}

/// P2-3 UI: If a toast is updated in `ctrl` (bumping `rev`) before the view flushes `item_sig` /
/// `display_item`, finishing a dismiss-threshold swipe MUST spring/snap back instead of stranding
/// the updated toast off-screen (or collapsing/hiding `IslandToastViewport`).
#[test]
fn stale_revision_dismiss_swipe_recovers_instead_of_stranding_toast() {
    // 1. Corner ToastViewport: drag +100px, update in `ctrl` without rendering, then PointerUp.
    let id_slot: Rc<Cell<Option<u64>>> = Rc::default();
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::default();
    let (id_cb, ctrl_cb) = (Rc::clone(&id_slot), Rc::clone(&ctrl_slot));
    let mut h = UiHarness::new(move || {
        let (id_cb, ctrl_cb) = (Rc::clone(&id_cb), Rc::clone(&ctrl_cb));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .auto_dismiss(false)
                    .children(AnyView::new((
                        Node::new().test_id("spawn").on_press(move |_| {
                            let t = use_toast();
                            ctrl_cb.set(Some(t));
                            id_cb.set(Some(t.push(ToastOptions::new("Old").with_key("k"))));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.press("spawn");
    let card = format!("tv-item-{}", id_slot.get().expect("id"));
    let ctrl = ctrl_slot.get().expect("ctrl");

    drag_moves(&mut h, &card, 100.0, &[210.0]);
    assert_eq!(offset(&h, &card), 110.0);
    // Bump revision in `ctrl` WITHOUT calling `h.render()` so `item_sig` still holds stale rev.
    h.surface.run_in_runtime(|| {
        let _ = ctrl.push(ToastOptions::new("Fresh").with_key("k"));
    });
    h.pointer_event(&card, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some(), "updated toast must remain mounted");
    assert_eq!(
        offset(&h, &card),
        0.0,
        "stale-revision dismiss swipe must spring/snap back to 0.0 instead of stranding at +110"
    );

    // 2. IslandToastViewport: drag upward -40pt, update in `ctrl` without rendering, then PointerUp.
    let (mut hi, ictrl) = island_harness();
    island_ptr(&mut hi, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut hi, InteractionEvent::PointerMove, 60.0, 1);
    hi.surface.run_in_runtime(|| {
        let _ = ictrl.push(ToastOptions::new("Synced!").with_key("sync"));
    });
    island_ptr(&mut hi, InteractionEvent::PointerUp, 60.0, 0);
    assert_eq!(hi.surface.run_in_runtime(|| ictrl.len()), 1);
    assert!(
        hi.maybe_find("ivp-shell").is_some(),
        "stale-revision upward swipe on IslandToastViewport must keep updated toast mounted"
    );
}

/// P2-4 UI: `IslandToastViewport` `PointerCancel` in Headless mode snaps back to `rest_top`.
#[test]
fn island_toast_viewport_headless_cancel_snaps_back_to_rest_y() {
    let (mut h, _ctrl) = island_harness();
    let rest_top = island_top(&h);
    island_ptr(&mut h, InteractionEvent::PointerDown, 100.0, 1);
    island_ptr(&mut h, InteractionEvent::PointerMove, 180.0, 1);
    assert!(island_top(&h) > rest_top + 15.0);
    island_ptr(&mut h, InteractionEvent::PointerCancel, 180.0, 0);
    assert!(
        (island_top(&h) - rest_top).abs() < 0.1,
        "Headless PointerCancel must snap IslandToast back to rest_top ({} vs {rest_top})",
        island_top(&h)
    );
}

/// P3-1 UI: Flipping `Locale` (LTR <-> RTL) or `SizeClass` (Compact <-> Expanded) while a return
/// spring is in flight resets `offset_x` cleanly to `0.0` so a re-grab never hits inverse-rubber-band
/// clamp lockup.
#[test]
fn locale_or_size_class_flip_mid_spring_resets_offset_without_regrab_lockup() {
    // 1. LTR +65px release -> flip to ar-EG mid-spring -> settles at 0.0 -> fresh -10px drag tracks -10.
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
    assert!(offset(&h, &card) > 50.0, "spring animating at +65px");

    h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("ar-EG")));
    h.render();
    assert_eq!(
        offset(&h, &card),
        0.0,
        "LTR->RTL flip mid-spring must reset in-flight offset to 0.0"
    );
    drag_moves(&mut h, &card, 100.0, &[90.0]);
    assert_eq!(offset(&h, &card), -10.0, "fresh RTL drag after flip starts cleanly at 0.0");
    h.pointer_event(&card, InteractionEvent::PointerCancel, 90.0, 20.0, 0, true);

    // 2. Compact -65px release -> flip to Expanded LTR mid-spring -> settles at 0.0 cleanly.
    let (mut hc, card_c) = corner_toast();
    let tc = hc.traits.clone();
    hc.surface.in_root_scope(|| {
        tc.set::<HostToolkit>(HostToolkit::Skia);
        tc.set::<SizeClass>(SizeClass::Compact);
    });
    hc.render();
    drag_moves(&mut hc, &card_c, 200.0, &[135.0]);
    for _ in 0..32 {
        let _ = hc.next_ts();
    }
    hc.pointer_event(&card_c, InteractionEvent::PointerUp, 135.0, 20.0, 0, true);
    assert!(offset(&hc, &card_c) < -50.0);
    hc.surface.in_root_scope(|| tc.set::<SizeClass>(SizeClass::Expanded));
    hc.render();
    assert_eq!(
        offset(&hc, &card_c),
        0.0,
        "Compact->Expanded flip mid-spring must reset in-flight offset to 0.0"
    );
}
