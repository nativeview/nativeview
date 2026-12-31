//! `NodeGestureExt` shorthands on a `ReactiveSurface`, recognized by the Stage 2 engine in the
//! scene and by the surface itself (Stage 3) alike.

use nativeview_abi::InteractionEvent::Magnify;
use nativeview_abi::NvTrackpadPhase as T;
use nativeview_gestures::SwipeDirection;
use nativeview_gestures::view::NodeGestureExt;
use nativeview_view::{LeafNode, Node};

use super::fixture::{BOTH, Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};

fn scene(stage: Stage) -> (ViewFx, Log) {
    let log = log();
    let l = log.clone();
    let f = ViewFx::new(stage, move || {
        let (a, b, c, d, e, g) = (l.clone(), l.clone(), l.clone(), l.clone(), l.clone(), l);
        Node::new()
            .child(
                Node::new()
                    .with(place(&id_slot(), 0.0, 0.0, 200.0, 200.0))
                    .on_double_tap(move |ev| push(&a, format!("double {}", ev.tap_count))),
            )
            .child(
                LeafNode::new()
                    .with(place(&id_slot(), 200.0, 0.0, 200.0, 200.0))
                    .on_long_press(move |ev| push(&b, format!("long {}", ev.duration_ms.raw() >= 500))),
            )
            .child(
                Node::new()
                    .with(place(&id_slot(), 400.0, 0.0, 200.0, 200.0))
                    .on_pan(move |ev| {
                        push(&c, format!("pan {:?} {:.0}", ev.common.phase, ev.translation_x))
                    }),
            )
            .child(
                Node::new()
                    .with(place(&id_slot(), 0.0, 200.0, 200.0, 200.0))
                    .on_swipe(SwipeDirection::LEFT, move |ev| {
                        push(&d, format!("swipe {:?}", ev.direction))
                    }),
            )
            .child(
                Node::new()
                    .with(place(&id_slot(), 300.0, 250.0, 400.0, 300.0))
                    .on_pinch(move |ev| {
                        push(&e, format!("pinch {:?} {}", ev.common.phase, ev.scale > 1.0))
                    })
                    .on_rotate(move |ev| {
                        push(&g, format!("rotate {:?} {}", ev.common.phase, ev.rotation_rad > 0.0))
                    }),
            )
    });
    (f, log)
}

#[test]
fn double_tap_fires_once_per_double_tap() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 50.0, 50.0);
        f.touch(Up, 1, 40, 50.0, 50.0);
        f.touch(Down, 1, 120, 52.0, 51.0);
        f.touch(Up, 1, 160, 52.0, 51.0);
        assert_eq!(take(&log), ["double 2"], "{stage:?}");
        // A lone tap never completes a double tap.
        f.touch(Down, 1, 1_000, 50.0, 50.0);
        f.touch(Up, 1, 1_040, 50.0, 50.0);
        f.tick(1_600);
        assert!(take(&log).is_empty(), "{stage:?}");
    }
}

#[test]
fn long_press_fires_once_the_press_rested() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 300.0, 50.0);
        f.hold(1, 300, [300.0, 50.0]);
        assert!(take(&log).is_empty(), "{stage:?}: too early");
        f.hold(1, 600, [300.0, 50.0]);
        assert_eq!(take(&log), ["long true"], "{stage:?}");
        f.touch(Up, 1, 700, 300.0, 50.0);
        assert!(take(&log).is_empty(), "{stage:?}");
        // Moving away before the duration fails it.
        f.touch(Down, 1, 1_000, 300.0, 50.0);
        f.drag(1, 1_000, [300.0, 50.0], [340.0, 50.0], 3);
        f.hold(1, 1_700, [340.0, 50.0]);
        f.touch(Up, 1, 1_800, 340.0, 50.0);
        assert!(take(&log).is_empty(), "{stage:?}");
    }
}

#[test]
fn pan_reports_activation_moves_and_end() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 450.0, 50.0);
        let t = f.drag(1, 0, [450.0, 50.0], [530.0, 50.0], 4);
        f.touch(Up, 1, t + 16, 530.0, 50.0);
        let got = take(&log);
        assert_eq!(got.first().map(String::as_str), Some("pan Active 20"), "{stage:?}: {got:?}");
        assert_eq!(got.last().map(String::as_str), Some("pan End 80"), "{stage:?}: {got:?}");
        assert!(got[1..got.len() - 1].iter().all(|s| s.starts_with("pan Update")), "{got:?}");
    }
}

#[test]
fn swipe_left_fires_on_a_fast_release() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 180.0, 300.0);
        let t = f.drag(1, 0, [180.0, 300.0], [40.0, 302.0], 3);
        f.touch(Up, 1, t, 40.0, 302.0);
        assert_eq!(take(&log), ["swipe SwipeDirection(LEFT)"], "{stage:?}");
        // A swipe the other way is not a left swipe.
        f.touch(Down, 1, 1_000, 40.0, 300.0);
        let t = f.drag(1, 1_000, [40.0, 300.0], [180.0, 300.0], 3);
        f.touch(Up, 1, t, 180.0, 300.0);
        assert!(take(&log).is_empty(), "{stage:?}");
    }
}

#[test]
fn pinch_and_rotate_run_together_on_two_fingers_and_the_trackpad() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 400.0, 400.0);
        f.touch(Down, 2, 1, 600.0, 400.0);
        for i in 1..=6u64 {
            let d = i as f32 * 10.0;
            // Spread and turn clockwise.
            f.touch(Move, 1, i * 16, 400.0 - d, 400.0 - d * 0.5);
            f.touch(Move, 2, i * 16 + 1, 600.0 + d, 400.0 + d * 0.5);
        }
        f.touch(Up, 2, 200, 660.0, 430.0);
        f.touch(Up, 1, 201, 340.0, 370.0);
        let got = take(&log);
        for want in ["pinch Active true", "rotate Active true", "pinch End true", "rotate End true"] {
            assert!(got.iter().any(|s| s == want), "{stage:?}: {want} in {got:?}");
        }
        f.trackpad(Magnify, 1_000, [500.0, 400.0], 1.0, T::Began);
        for i in 0..4u64 {
            f.trackpad(Magnify, 1_008 + i * 8, [500.0, 400.0], 1.05, T::Changed);
        }
        f.trackpad(Magnify, 1_100, [500.0, 400.0], 1.0, T::Ended);
        let got = take(&log);
        assert_eq!(got.first().map(String::as_str), Some("pinch Active true"), "{stage:?}: {got:?}");
        assert_eq!(got.last().map(String::as_str), Some("pinch End true"), "{stage:?}: {got:?}");
        assert!(got.iter().all(|s| s.starts_with("pinch")), "{stage:?}: {got:?}");
    }
}

#[test]
fn pan_takeover_suppresses_drag_release_press_but_keeps_next_tap_and_keyboard_press() {
    use nativeview_abi::{EventBatchBuf, TimestampUs};
    for stage in BOTH {
        let log = log();
        let l = log.clone();
        let target = id_slot();
        let slot = target.clone();
        let mut f = ViewFx::new(stage, move || {
            let (p, k) = (l.clone(), l);
            Node::new().child(
                Node::new()
                    .with(place(&slot, 0.0, 0.0, 200.0, 200.0))
                    .on_pan(move |ev| push(&p, format!("pan {:?}", ev.common.phase)))
                    .on_press(move |_| push(&k, "press")),
            )
        });

        // 1. Drag across the node: pan activates and suppresses the release's synthesized Press.
        f.touch(Down, 1, 0, 40.0, 40.0);
        let t = f.drag(1, 0, [40.0, 40.0], [140.0, 40.0], 4);
        f.touch(Up, 1, t + 16, 140.0, 40.0);
        let got = take(&log);
        assert!(
            got.iter().any(|s| s == "pan Active") && got.iter().any(|s| s == "pan End"),
            "{stage:?}: expected pan lifecycle: {got:?}"
        );
        assert!(
            !got.iter().any(|s| s == "press"),
            "{stage:?}: drag release must not fire on_press: {got:?}"
        );

        // 2. Very next legitimate tap fires on_press on the first try (no stuck suppression).
        f.touch(Down, 1, 500, 50.0, 50.0);
        f.touch(Up, 1, 540, 50.0, 50.0);
        assert_eq!(take(&log), ["press"], "{stage:?}: first tap after drag must fire press");

        // 3. Drag off-node (no press emitted on release), then synthetic/keyboard press at a
        //    later timestamp still fires cleanly.
        f.touch(Down, 1, 1_000, 50.0, 50.0);
        let t2 = f.drag(1, 1_000, [50.0, 50.0], [320.0, 50.0], 4);
        f.touch(Up, 1, t2 + 16, 320.0, 50.0);
        let _ = take(&log);

        let mut kb = EventBatchBuf::new();
        kb.push_press(
            super::fixture::S,
            target.get(),
            TimestampUs((t2 + 200) * 1_000),
            0.0,
            0.0,
        );
        assert!(f.surface.dispatch_events(kb.as_validated()), "{stage:?}: keyboard press handled");
        assert_eq!(take(&log), ["press"], "{stage:?}: keyboard press after off-node drag must fire");
    }
}

#[test]
fn stage3_press_suppression_handles_delayed_web_click_multitouch_keyboard_cancel_and_many_contacts() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_ID_ALL, NV_POINTER_TYPE_TOUCH,
        NodeId, PointerEventInput, TimestampUs,
    };
    use super::fixture::{Cancel, S};

    let log = log();
    let l = log.clone();
    let node_x = id_slot();
    let node_y = id_slot();
    let (sx, sy) = (node_x.clone(), node_y.clone());
    let mut f = ViewFx::new(Stage::Three, move || {
        let (px, kx, ky) = (l.clone(), l.clone(), l);
        Node::new()
            .child(
                Node::new()
                    .with(place(&sx, 0.0, 0.0, 200.0, 200.0))
                    .on_pan(move |ev| push(&px, format!("pan {:?}", ev.common.phase)))
                    .on_press(move |_| push(&kx, "press X")),
            )
            .child(
                Node::new()
                    .with(place(&sy, 250.0, 0.0, 200.0, 200.0))
                    .on_press(move |_| push(&ky, "press Y")),
            )
    });

    let push_ptr = |b: &mut EventBatchBuf, node: NodeId, id: u32, ev: InteractionEvent, ms: u64, x: f32, buttons: u16| {
        b.push_pointer(PointerEventInput {
            surface: S,
            node,
            timestamp: TimestampUs(ms * 1_000),
            event: ev,
            x,
            y: 50.0,
            pointer_id: id,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: id == 1,
            flags: EventFlags::EMPTY,
            norm: None,
        });
    };
    let dispatch = |f: &mut ViewFx, b: EventBatchBuf| {
        let _ = f.surface.dispatch_events(b.as_validated());
        f.reconcile();
    };
    let (x_id, y_id) = (node_x.get(), node_y.get());

    // 1. Web Stage 3 timing: click arrives +5ms after pointerup -> swallowed!
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 100, 20.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 116, 60.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 132, 110.0, 1);
    push_ptr(&mut b, x_id, 1, Up, 148, 110.0, 0);
    dispatch(&mut f, b);
    let _ = take(&log);
    let mut click = EventBatchBuf::new();
    click.push_press_with_detail(S, x_id, TimestampUs(153_000), 110.0, 50.0, 1);
    dispatch(&mut f, click);
    assert!(take(&log).is_empty(), "delayed (+5ms) Web-like click after drag must be swallowed");

    // 2. Keyboard press (detail == 0) at the EXACT release timestamp tA is NEVER swallowed
    //    and does NOT steal the pointer swallow from the following pointer click!
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 1_000, 20.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 1_016, 90.0, 1);
    push_ptr(&mut b, x_id, 1, Up, 1_032, 90.0, 0);
    b.push_press_with_detail(S, x_id, TimestampUs(1_032_000), 0.0, 0.0, 0);
    b.push_press_with_detail(S, x_id, TimestampUs(1_032_000), 90.0, 50.0, 1);
    dispatch(&mut f, b);
    let got = take(&log);
    assert_eq!(
        got.iter().filter(|s| s.as_str() == "press X").count(),
        1,
        "keyboard press (detail=0) fires while pointer press (detail=1) is swallowed: {got:?}"
    );

    // 3. Multi-touch [Press(Y, tA), Press(X, tA)]: unrelated tap on Y passes through AND
    //    does NOT consume X's swallow; Press(X, tA) is still swallowed!
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 2_000, 20.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 2_016, 90.0, 1);
    push_ptr(&mut b, x_id, 1, Up, 2_032, 90.0, 0);
    b.push_press_with_detail(S, y_id, TimestampUs(2_032_000), 300.0, 50.0, 1);
    b.push_press_with_detail(S, x_id, TimestampUs(2_032_000), 90.0, 50.0, 1);
    dispatch(&mut f, b);
    let got = take(&log);
    assert!(got.iter().any(|s| s == "press Y"), "unrelated tap on Y must pass through: {got:?}");
    assert!(!got.iter().any(|s| s == "press X"), "dragged X release press must still be swallowed: {got:?}");

    // 4. [PointerUp(A, tA), PointerCancel(B, tA), Press(A, tA)] preserves A's swallow.
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 3_000, 20.0, 1);
    push_ptr(&mut b, y_id, 2, Down, 3_004, 300.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 3_016, 90.0, 1);
    push_ptr(&mut b, x_id, 1, Up, 3_032, 90.0, 0);
    push_ptr(&mut b, y_id, 2, Cancel, 3_032, 300.0, 0);
    b.push_press_with_detail(S, x_id, TimestampUs(3_032_000), 90.0, 50.0, 1);
    dispatch(&mut f, b);
    assert!(
        !take(&log).iter().any(|s| s == "press X"),
        "cancelling unrelated pointer B must not wipe pointer A's pending swallow"
    );

    // 5. [PointerUp(A, tA), PointerDown(B, tA), Press(A, tA)] preserves A's swallow.
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 4_000, 20.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 4_016, 90.0, 1);
    push_ptr(&mut b, x_id, 1, Up, 4_032, 90.0, 0);
    push_ptr(&mut b, y_id, 2, Down, 4_032, 300.0, 1);
    b.push_press_with_detail(S, x_id, TimestampUs(4_032_000), 90.0, 50.0, 1);
    dispatch(&mut f, b);
    assert!(
        !take(&log).iter().any(|s| s == "press X"),
        "unrelated pointer B down must not wipe pointer A's pending swallow"
    );

    // 6. NV_POINTER_ID_ALL cancel clears all taken-over active contacts cleanly.
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, x_id, 1, Down, 5_000, 20.0, 1);
    push_ptr(&mut b, x_id, 1, Move, 5_016, 90.0, 1);
    push_ptr(&mut b, NodeId::NULL, NV_POINTER_ID_ALL, Cancel, 5_032, 0.0, 0);
    push_ptr(&mut b, x_id, 1, Up, 5_040, 90.0, 0);
    b.push_press_with_detail(S, x_id, TimestampUs(5_040_000), 90.0, 50.0, 1);
    dispatch(&mut f, b);
    assert!(
        take(&log).iter().any(|s| s == "press X"),
        "NV_POINTER_ID_ALL cancel must clear taken-over state so later contact isn't stale-swallowed"
    );

    // 7. 6 simultaneous taken-over contacts (> 4 old cap, <= MAX_ACTIVE_POINTERS = 10) all suppress release Press.
    let mut b = EventBatchBuf::new();
    for id in 1..=6u32 {
        push_ptr(&mut b, x_id, id, Down, 6_000 + u64::from(id), 20.0, 1);
    }
    for id in 1..=6u32 {
        push_ptr(&mut b, x_id, id, Move, 6_020 + u64::from(id), 100.0, 1);
    }
    for id in 1..=6u32 {
        push_ptr(&mut b, x_id, id, Up, 6_050 + u64::from(id), 100.0, 0);
        b.push_press_with_detail(S, x_id, TimestampUs((6_050 + u64::from(id)) * 1_000), 100.0, 50.0, 1);
    }
    dispatch(&mut f, b);
    assert!(
        !take(&log).iter().any(|s| s == "press X"),
        "all 6 simultaneous taken-over contacts must suppress their release presses"
    );
}

#[test]
fn stage3_monotonic_touch_ids_non_gesture_ancestor_and_null_or_dead_nodes_fail_closed() {
    use nativeview_abi::{
        EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
        NodeId, PointerEventInput, TimestampUs,
    };
    use nativeview_reactive::LocalSignal;
    use nativeview_view::Show;
    use super::fixture::S;

    let log = log();
    let l = log.clone();
    let card_slot = id_slot();
    let handle_slot = id_slot();
    let (sc, sh) = (card_slot.clone(), handle_slot.clone());
    let show_handle = std::rc::Rc::new(std::cell::Cell::new(None::<LocalSignal<bool>>));
    let sh_sig = show_handle.clone();
    let mut f = ViewFx::new(Stage::Three, move || {
        let visible = LocalSignal::new(true);
        sh_sig.set(Some(visible));
        let (lc, lp, lk) = (l.clone(), l.clone(), l);
        Node::new().child(
            Node::new()
                .with(place(&sc, 0.0, 0.0, 300.0, 200.0))
                .on_press(move |_| push(&lc, "press card"))
                .child(Show::new(
                    move || visible.get(),
                    move || {
                        let (lp, lk) = (lp.clone(), lk.clone());
                        Node::new()
                            .with(place(&sh, 10.0, 10.0, 120.0, 120.0))
                            .on_pan(move |ev| push(&lp, format!("pan {:?}", ev.common.phase)))
                            .on_press(move |_| push(&lk, "press handle"))
                    },
                )),
        )
    });

    let push_ptr = |b: &mut EventBatchBuf,
                    node: NodeId,
                    ptype: u8,
                    id: u32,
                    ev: InteractionEvent,
                    ms: u64,
                    x: f32,
                    buttons: u16| {
        b.push_pointer(PointerEventInput {
            surface: S,
            node,
            timestamp: TimestampUs(ms * 1_000),
            event: ev,
            x,
            y: 50.0,
            pointer_id: id,
            buttons,
            pointer_type: ptype,
            primary: true,
            flags: EventFlags::EMPTY,
            norm: None,
        });
    };
    let dispatch = |f: &mut ViewFx, b: EventBatchBuf| {
        let _ = f.surface.dispatch_events(b.as_validated());
        f.reconcile();
    };
    let (card, handle) = (card_slot.get(), handle_slot.get());

    // 1. Monotonic Touch IDs: Touch id=1 drags handle and lifts without click;
    //    even 20ms OR 150ms later, Touch id=2 taps handle -> MUST fire press handle!
    for delay_ms in [20u64, 150u64] {
        let base = delay_ms * 100;
        let mut b = EventBatchBuf::new();
        push_ptr(&mut b, handle, NV_POINTER_TYPE_TOUCH, 1, Down, base, 20.0, 1);
        push_ptr(&mut b, handle, NV_POINTER_TYPE_TOUCH, 1, Move, base + 16, 100.0, 1);
        push_ptr(&mut b, handle, NV_POINTER_TYPE_TOUCH, 1, Up, base + 32, 100.0, 0);
        dispatch(&mut f, b);
        let _ = take(&log);

        let mut tap = EventBatchBuf::new();
        push_ptr(&mut tap, handle, NV_POINTER_TYPE_TOUCH, 2, Down, base + 32 + delay_ms, 50.0, 1);
        push_ptr(&mut tap, handle, NV_POINTER_TYPE_TOUCH, 2, Up, base + 52 + delay_ms, 50.0, 0);
        tap.push_press_with_detail(S, handle, TimestampUs((base + 52 + delay_ms) * 1_000), 50.0, 50.0, 1);
        dispatch(&mut f, tap);
        assert!(
            take(&log).iter().any(|s| s == "press handle"),
            "Touch id=2 tap {delay_ms}ms after Touch id=1 no-click drag must fire press"
        );
    }

    // 2. Non-gesture ancestor click: Mouse drags handle and lifts without click;
    //    150ms later user clicks non-gesture `card` (no PointerDown seen by Stage 3) -> MUST fire!
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Down, 30_000, 20.0, 1);
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Move, 30_016, 100.0, 1);
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Up, 30_032, 100.0, 0);
    dispatch(&mut f, b);
    let _ = take(&log);
    let mut card_click = EventBatchBuf::new();
    card_click.push_press_with_detail(S, card, TimestampUs(30_182_000), 250.0, 50.0, 1);
    dispatch(&mut f, card_click);
    assert_eq!(
        take(&log),
        ["press card"],
        "150ms post-drag click on non-gesture ancestor card must not be swallowed"
    );

    // 3. Off-surface NULL up_node release MUST NOT push a wildcard swallow.
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Down, 40_000, 20.0, 1);
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Move, 40_016, 100.0, 1);
    push_ptr(&mut b, NodeId::NULL, NV_POINTER_TYPE_MOUSE, 1, Up, 40_032, -50.0, 0);
    b.push_press_with_detail(S, card, TimestampUs(40_035_000), 250.0, 50.0, 1);
    dispatch(&mut f, b);
    assert!(
        take(&log).iter().any(|s| s == "press card"),
        "NULL up_node off-surface release must fail closed and never swallow card press"
    );

    // 4. Dead down_node/up_node unmounted before Press MUST fail closed (never match card).
    let mut b = EventBatchBuf::new();
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Down, 50_000, 20.0, 1);
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Move, 50_016, 100.0, 1);
    push_ptr(&mut b, handle, NV_POINTER_TYPE_MOUSE, 1, Up, 50_032, 100.0, 0);
    dispatch(&mut f, b);
    let _ = take(&log);
    // Unmount `handle` before a Press arrives on `card` within 10ms.
    let sig = show_handle.get().expect("visible signal");
    f.surface.run_in_runtime(|| sig.set(false));
    f.reconcile();
    let mut press = EventBatchBuf::new();
    press.push_press_with_detail(S, card, TimestampUs(50_040_000), 250.0, 50.0, 1);
    dispatch(&mut f, press);
    assert_eq!(
        take(&log),
        ["press card"],
        "unmounted/dead drag node swallow must fail closed and not swallow card press"
    );
}
