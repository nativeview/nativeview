//! Swiping a toast away in `ToastViewport`.

mod edge_cases;
mod hold;
mod island_edge_cases;

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE};
use nativeview_interop::traits::{HostToolkit, Locale, ReducedMotion, SizeClass};
use nativeview_primitives::toast::island::{IslandToastPhysics, resolve_island_geometry};
use nativeview_store::Length;
use nativeview_tables::TouchAction;
use nativeview_tables::tables::{Direction, Interaction, Layout, Transform, Typography, UserSelect};
use nativeview_test_support::measure_allocs;
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node};

use crate::common::UiHarness;

#[test]
fn toast_viewport_ui_reverse_swipe_rubber_band_and_dismiss_handoff() {
    let toast_id_slot: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&toast_id_slot);

    let mut h = UiHarness::new(move || {
        let sc = Rc::clone(&slot_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("spawn-toast").on_press(move |_| {
                            let t = use_toast();
                            sc.set(Some(t.push(ToastOptions::new("Saved"))));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });

    // Desktop corner toast mode (`SizeClass::Expanded`): reverse swipe (-120px in LTR) uses
    // RubberBandSpec rising friction past the old 18px hard clamp and springs back without
    // dismissing!
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("spawn-toast");
    let tid = toast_id_slot.get().expect("toast spawned");
    let item_tid = format!("tv-item-{tid}");
    assert!(h.maybe_find(&item_tid).is_some());

    // Reverse swipe (-120px in LTR desktop corner) pulls smoothly with RubberBandSpec::APPLE
    // past the old 18px hard clamp and releases without dismissing!
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        200.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        80.0,
        20.0,
        1,
        true,
    );
    let item_node = h.find(&item_tid);
    let tx_rev = h
        .surface
        .store()
        .try_row::<Transform>(item_node)
        .expect("toast transform")
        .translate_x();
    assert!(
        tx_rev < -18.0 && tx_rev > -40.0,
        "reverse swipe should rubber-band smoothly beyond 18px clamp (got {tx_rev})"
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_some(),
        "reverse-axis pull must spring back without dismissing"
    );

    // Dismiss-axis swipe (+100px in LTR desktop corner) commits dismissal.
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        210.0,
        20.0,
        1,
        true,
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&item_tid).is_none(),
        "dismiss-axis swipe past threshold must dismiss toast"
    );
}

#[test]
fn toast_viewport_vertical_reject_slop_and_button_swipe_guard() {
    let tid_slot: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let slot_cb = Rc::clone(&tid_slot);

    let mut h = UiHarness::new(move || {
        let sc = Rc::clone(&slot_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("spawn").on_press(move |_| {
                            let t = use_toast();
                            sc.set(Some(t.push(ToastOptions::new("Guard test"))));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });

    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("spawn");
    let tid = tid_slot.get().expect("toast spawned");
    let item_tid = format!("tv-item-{tid}");
    let dismiss_tid = format!("tv-dismiss-{tid}");

    // 1. Sub-slop horizontal movement (< PAN_SLOP_PX = 4px) must NOT begin swipe or move toast.
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        102.0,
        20.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 102.0, 20.0, 0, true);

    // 2. Vertical drag (`|dy| >= |dx|`) rejects horizontal swipe lock cleanly!
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerDown,
        100.0,
        20.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        102.0,
        60.0,
        1,
        true,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        220.0,
        60.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0,
        "vertical scroll gesture must not lock horizontal toast swipe"
    );
    h.pointer_event(&item_tid, InteractionEvent::PointerUp, 220.0, 60.0, 0, true);
    assert!(h.maybe_find(&item_tid).is_some());

    // 3. PointerDown on interactive Dismiss button stops propagation so dragging from button does
    //    NOT swipe the toast card.
    h.pointer_event(
        &dismiss_tid,
        InteractionEvent::PointerDown,
        10.0,
        10.0,
        1,
        false,
    );
    h.pointer_event(
        &item_tid,
        InteractionEvent::PointerMove,
        180.0,
        10.0,
        1,
        true,
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Transform>(h.find(&item_tid))
            .map_or(0.0, |t| t.translate_x()),
        0.0,
        "drags starting on interactive dismiss button must not swipe toast"
    );
}

/// A harness with one toast in the corner of a large window, and the test id of its card.
fn corner_toast() -> (UiHarness, String) {
    let id: Rc<Cell<Option<u64>>> = Rc::default();
    let slot = Rc::clone(&id);
    let mut h = UiHarness::new(move || {
        let slot = Rc::clone(&slot);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ToastProvider::builder()
                    .children(AnyView::new((
                        Node::new().test_id("show").on_press(move |_| {
                            let toasts = use_toast();
                            let next = ToastOptions::new("Saved").with_key("save");
                            slot.set(Some(toasts.push(next)));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.press("show");
    let card = format!("tv-item-{}", id.get().expect("toast shown"));
    (h, card)
}

fn offset(h: &UiHarness, card: &str) -> f32 {
    h.surface
        .store()
        .try_row::<Transform>(h.find(card))
        .map_or(0.0, |t| t.translate_x())
}

/// The browser scrolls the page up and down over a toast and leaves sideways movement to it.
#[test]
fn a_finger_on_a_toast_scrolls_vertically_and_swipes_horizontally() {
    let (h, card) = corner_toast();
    let touch = h
        .surface
        .store()
        .try_row::<Interaction>(h.find(&card))
        .map(|i| i.touch_action());
    assert_eq!(touch, Some(TouchAction::PAN_Y));
    let select = h
        .surface
        .store()
        .try_row::<Typography>(h.find(&card))
        .map(|t| t.user_select());
    assert_eq!(select, Some(UserSelect::None));
}

#[test]
fn a_flick_dismisses_a_toast_but_not_after_the_finger_came_to_rest() {
    for (rests, is_dismissed) in [(false, true), (true, false)] {
        let (mut h, card) = corner_toast();
        h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
        h.pointer_event(&card, InteractionEvent::PointerMove, 120.0, 20.0, 1, true);
        h.pointer_event(&card, InteractionEvent::PointerMove, 140.0, 20.0, 1, true);
        if rests {
            // Half a second of 16 ms frames without a movement.
            for _ in 0..32 {
                let _ = h.next_ts();
            }
        }
        h.pointer_event(&card, InteractionEvent::PointerUp, 140.0, 20.0, 0, true);
        assert_eq!(
            h.maybe_find(&card).is_none(),
            is_dismissed,
            "rests: {rests}"
        );
    }
}

/// Other content in the same toast is nothing people meant to swipe away.
#[test]
fn a_toast_updated_under_the_finger_goes_back_and_stays() {
    let (mut h, card) = corner_toast();
    h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
    h.pointer_event(&card, InteractionEvent::PointerMove, 160.0, 20.0, 1, true);
    assert_eq!(offset(&h, &card), 60.0);
    h.press("show");
    h.pointer_event(&card, InteractionEvent::PointerMove, 180.0, 20.0, 1, true);
    assert_eq!(offset(&h, &card), 0.0);
    h.pointer_event(&card, InteractionEvent::PointerUp, 260.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some());

    // The next swipe works again.
    h.pointer_event(&card, InteractionEvent::PointerDown, 100.0, 20.0, 1, false);
    h.pointer_event(&card, InteractionEvent::PointerMove, 210.0, 20.0, 1, true);
    h.pointer_event(&card, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_none());
}

fn drag_moves(h: &mut UiHarness, card: &str, start_x: f32, moves: &[f32]) {
    h.pointer_event(card, InteractionEvent::PointerDown, start_x, 20.0, 1, false);
    for &x in moves {
        h.pointer_event(card, InteractionEvent::PointerMove, x, 20.0, 1, true);
    }
}

#[test]
fn reduced_motion_tracks_active_drag_and_snaps_on_release_or_cancel() {
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(true);
    });
    h.render();

    // Reverse pull under ReducedMotion still tracks the finger, then snaps to 0 on release.
    drag_moves(&mut h, &card, 200.0, &[80.0]);
    let rev_tx = offset(&h, &card);
    assert!(
        rev_tx < -18.0 && rev_tx > -40.0,
        "ReducedMotion must keep live finger tracking during reverse drag (got {rev_tx})"
    );
    h.pointer_event(&card, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some() && offset(&h, &card) == 0.0);

    // Dismiss-axis sub-threshold drag tracks 1:1; PointerCancel snaps immediately to 0.0.
    drag_moves(&mut h, &card, 100.0, &[140.0]);
    assert_eq!(offset(&h, &card), 40.0);
    h.pointer_event(&card, InteractionEvent::PointerCancel, 140.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some() && offset(&h, &card) == 0.0);

    // Full dismiss swipe still dismisses cleanly under ReducedMotion.
    drag_moves(&mut h, &card, 100.0, &[210.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_none());
}

#[test]
fn reverse_pull_snap_back_flick_stays_mounted_and_live_spring_has_no_overshoot_or_pop() {
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<HostToolkit>(HostToolkit::Skia);
        traits.set::<ReducedMotion>(false);
    });
    h.render();

    // Pull -120px onto reverse side, then flick back rapidly (+vx > 450 px/s) while still at -30px.
    drag_moves(&mut h, &card, 200.0, &[80.0, 140.0, 170.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 170.0, 20.0, 0, true);
    assert!(
        h.maybe_find(&card).is_some(),
        "fast snap-back flick while still on reverse side must NOT dismiss toast"
    );

    // Step live spring-back in small slices and assert strictly zero overshoot into +x!
    for _ in 0..45 {
        h.advance_real_time(18);
        let tx = offset(&h, &card);
        assert!(
            tx <= 0.001,
            "live spring-back from reverse pull must never overshoot into +x (got {tx})"
        );
        if tx == 0.0 {
            break;
        }
    }
    assert_eq!(offset(&h, &card), 0.0, "live spring must settle cleanly at 0.0");

    // Toggling ReducedMotion ON mid-flight immediately drops live spring displacement to 0.0.
    drag_moves(&mut h, &card, 200.0, &[80.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 80.0, 20.0, 0, true);
    assert!(offset(&h, &card) < -10.0, "spring starts animating from pulled offset");
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.render();
    assert_eq!(offset(&h, &card), 0.0);
}

#[test]
fn rtl_corner_pinning_mirrored_rubber_band_and_compact_bidirectional_swipe() {
    let (mut h, card) = corner_toast();
    let traits = h.traits.clone();

    // Arabic RTL pins desktop viewport to bottom-left (inset_left=16, inset_right=Auto).
    h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("ar-SA")));
    h.render();
    let vp_rtl = h.surface.store().try_row::<Layout>(h.find("tv")).unwrap();
    assert_eq!((vp_rtl.inset_left(), vp_rtl.inset_right()), (Length::points(16.0), Length::AUTO));
    assert_eq!(vp_rtl.direction(), Direction::Rtl);

    // RTL reverse pull (+120px) rubber-bands smoothly past +18px and snap-back flick stays mounted.
    drag_moves(&mut h, &card, 100.0, &[220.0]);
    let rtl_rev = offset(&h, &card);
    assert!(rtl_rev > 18.0 && rtl_rev < 40.0, "RTL reverse rubber-band got {rtl_rev}");
    h.pointer_event(&card, InteractionEvent::PointerMove, 160.0, 20.0, 1, true);
    h.pointer_event(&card, InteractionEvent::PointerMove, 130.0, 20.0, 1, true);
    h.pointer_event(&card, InteractionEvent::PointerUp, 130.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_some(), "RTL reverse-side snap-back flick must not dismiss");

    // Flipping back to LTR restores right corner pinning; back to RTL dismisses on -x.
    h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("en-US")));
    h.render();
    let vp_ltr = h.surface.store().try_row::<Layout>(h.find("tv")).unwrap();
    assert_eq!((vp_ltr.inset_left(), vp_ltr.inset_right()), (Length::AUTO, Length::points(16.0)));
    assert_eq!(vp_ltr.direction(), Direction::Ltr);

    h.surface.in_root_scope(|| traits.set::<Locale>(Locale::new("ar-SA")));
    h.render();
    drag_moves(&mut h, &card, 200.0, &[90.0]);
    h.pointer_event(&card, InteractionEvent::PointerUp, 90.0, 20.0, 0, true);
    assert!(h.maybe_find(&card).is_none(), "RTL -x swipe must dismiss");

    // Compact mode: 1:1 bidirectional, snap-back flick stays mounted, full swipe either way dismisses.
    let (mut hc, card_c1) = corner_toast();
    let tc = hc.traits.clone();
    hc.surface.in_root_scope(|| tc.set::<SizeClass>(SizeClass::Compact));
    hc.render();
    drag_moves(&mut hc, &card_c1, 150.0, &[100.0]);
    assert_eq!(offset(&hc, &card_c1), -50.0);
    hc.pointer_event(&card_c1, InteractionEvent::PointerMove, 130.0, 20.0, 1, true);
    hc.pointer_event(&card_c1, InteractionEvent::PointerUp, 130.0, 20.0, 0, true);
    assert!(hc.maybe_find(&card_c1).is_some(), "compact snap-back flick must not dismiss");
    drag_moves(&mut hc, &card_c1, 150.0, &[40.0]);
    hc.pointer_event(&card_c1, InteractionEvent::PointerUp, 40.0, 20.0, 0, true);
    assert!(hc.maybe_find(&card_c1).is_none(), "compact -x swipe dismisses");

    let (mut hc2, card_c2) = corner_toast();
    let tc2 = hc2.traits.clone();
    hc2.surface.in_root_scope(|| tc2.set::<SizeClass>(SizeClass::Compact));
    hc2.render();
    drag_moves(&mut hc2, &card_c2, 100.0, &[150.0]);
    assert_eq!(offset(&hc2, &card_c2), 50.0);
    hc2.pointer_event(&card_c2, InteractionEvent::PointerMove, 210.0, 20.0, 1, true);
    hc2.pointer_event(&card_c2, InteractionEvent::PointerUp, 210.0, 20.0, 0, true);
    assert!(hc2.maybe_find(&card_c2).is_none(), "compact +x swipe dismisses");
}

#[test]
fn pointer_cancel_lost_capture_a11y_landmark_and_multi_toast_drag_pause_isolation() {
    let ids: Rc<Cell<(u64, u64)>> = Rc::new(Cell::new((0, 0)));
    let ctrl_slot: Rc<Cell<Option<ToastController>>> = Rc::new(Cell::new(None));
    let (ids_cb, ctrl_cb) = (Rc::clone(&ids), Rc::clone(&ctrl_slot));
    let mut h = UiHarness::new(move || {
        let (ids_cb, ctrl_cb) = (Rc::clone(&ids_cb), Rc::clone(&ctrl_cb));
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                ToastProvider::builder()
                    .auto_dismiss(false)
                    .children(AnyView::new((
                        Node::new().test_id("spawn-two").on_press(move |_| {
                            let t = use_toast();
                            ctrl_cb.set(Some(t));
                            let a = t.push(ToastOptions::new("First").with_duration_ms(Some(500)));
                            let b = t.push(ToastOptions::new("Second").with_duration_ms(Some(500)));
                            ids_cb.set((a, b));
                        }),
                        ToastViewport::builder().test_id("tv").build(),
                    )))
                    .build(),
            ))
            .build()
    });
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.press("spawn-two");

    let vp = h.find("tv");
    assert_eq!(h.raw_str(vp, "accessibilityRole"), Some("region"));
    assert_eq!(h.raw_str(vp, "accessibilityLabel"), Some("Notifications"));

    let (id1, id2) = ids.get();
    let card2 = format!("tv-item-{id2}");
    let ctrl = ctrl_slot.get().expect("toast controller");

    // PointerCancel and LostPointerCapture past dismiss threshold never dismiss and reset to 0.
    for cancel_ev in [InteractionEvent::PointerCancel, InteractionEvent::LostPointerCapture] {
        drag_moves(&mut h, &card2, 100.0, &[210.0]);
        let node = h.find(&card2);
        let ts = TimestampUs(h.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE,
            flags: EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE),
            ..PointerEventInput::at(SurfaceId::ROOT, node, ts, cancel_ev, 210.0, 20.0)
        });
        assert!(h.dispatch_events(batch.as_validated()));
        h.render();
        assert!(h.maybe_find(&card2).is_some() && offset(&h, &card2) == 0.0, "{cancel_ev:?}");
    }

    // Dismissing toast 1 while toast 2 is actively dragged keeps toast 2's drag pause intact.
    drag_moves(&mut h, &card2, 200.0, &[140.0]);
    h.surface.run_in_runtime(|| {
        assert!(ctrl.is_paused() && ctrl.dismiss(id1) && ctrl.is_paused());
        assert!(ctrl.tick(10_000).is_empty(), "dragged toast must not auto-expire");
    });
    h.render();
    assert!(h.maybe_find(&card2).is_some());

    h.pointer_event(&card2, InteractionEvent::PointerUp, 140.0, 20.0, 0, true);
    h.surface.run_in_runtime(|| {
        assert!(!ctrl.is_paused());
        assert_eq!(ctrl.tick(10_000), vec![id2]);
    });
    h.render();
    assert!(h.maybe_find(&card2).is_none());
}

#[test]
fn toast_swipe_physics_hot_path_is_strictly_zero_alloc() {
    let ((), probe) = measure_allocs(|| drop(std::hint::black_box(Box::new(42u64))));
    assert!(probe.allocs >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let geo = resolve_island_geometry(
        nativeview_abi::DisplayCutout::default(), SafeAreaInsets::ZERO, 393.0, 320.0, 56.0,
    );
    let mut corner = CornerToastSwipePhysics::new();
    let mut island = IslandToastPhysics::new();
    island.present(1, geo, false);

    let ((), stats) = measure_allocs(|| {
        for i in 0..200u64 {
            let (is_rtl, is_compact) = (i % 2 == 1, i % 3 == 0);
            let dir = if is_rtl { -1.0_f32 } else { 1.0_f32 };
            corner.begin_drag(is_rtl, is_compact);
            let _ = corner.update_drag(-110.0 * dir, is_rtl, is_compact);
            let _ = corner.opacity(is_rtl, is_compact);
            let _ = corner.end_drag(-30.0 * dir, 600.0 * dir, is_rtl, is_compact, true, false);
            for _ in 0..8 {
                let _ = corner.step(1.0 / 60.0);
            }
            corner.begin_drag(is_rtl, is_compact);
            let _ = corner.update_drag(0.0, is_rtl, is_compact);
            let _ = corner.end_drag(0.0, 0.0, is_rtl, is_compact, true, i % 5 == 0);
            for _ in 0..120 {
                if !corner.step(1.0 / 60.0) { break; }
            }
            let _ = should_dismiss_corner_swipe(-25.0 * dir, 600.0 * dir, is_rtl, is_compact);
            let _ = corner_toast_rubber_band_offset(-120.0 * dir, is_rtl, is_compact);

            island.begin_drag(0.0, i * 100);
            island.update_drag(64.0, 64.0, i * 100 + 32);
            let _ = island.end_drag();
            for _ in 0..30 {
                let _ = island.frame();
                if !island.step(1.0 / 60.0) { break; }
            }
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "toast swipe physics hot paths must allocate 0 bytes (observed {} / {} B)",
        stats.allocs, stats.bytes
    );
}
