//! Core pointer-stage overlay scrollbar thumb drag, track jump, `Scrollbars::Never`,
//! modal-barrier, touch parity, cancellation, and zero-allocation tests.

nativeview_test_support::install_counting_allocator!();

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvEvent, ScrollEvent, SurfaceId,
    TimestampUs, ValidatedEvents, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerOutcomeFlags, ScrollInputKind, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer,
    Position, Scroll, ScrollAxes, Scrollbars, Transform, Visual, register_core_tables,
};
use nativeview_test_support::count_allocs;

#[allow(clippy::too_many_arguments)]
fn send_raw(
    scene: &mut LaidOutScene<TaffyStoreLayout>,
    store: &NodeStore,
    kind: InteractionEvent,
    x: f32,
    y: f32,
    pointer_id: u32,
    pointer_type: u8,
    buttons: u16,
    out: &mut EventBatchBuf,
) -> nativeview_layout::PointerResolution {
    let mut in_batch = EventBatchBuf::with_capacity(1, 0);
    in_batch.push_pointer_raw(
        SurfaceId::ROOT,
        TimestampUs(10_000),
        kind,
        x,
        y,
        pointer_id,
        buttons,
        pointer_type,
        EventFlags::EMPTY,
    );
    let v = in_batch.as_validated();
    let ev = v.get(0).expect("one raw pointer sample");
    scene.resolve_pointer(store, &ev, out).expect("resolved")
}

fn setup_scroll_scene(
    overlay_scrollbars: bool,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroll, child) = {
        let mut tx = store.tx();
        let scroll = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(scroll)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(scroll)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Auto)
            .listen(ScrollEvent::Scroll);

        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(child).listen(InteractionEvent::Press);

        tx.set_children(scroll, &[child]);
        tx.set_children(NodeId::ROOT, &[scroll]);
        tx.commit_into(&mut changes);
        (scroll, child)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.set_overlay_scrollbars(overlay_scrollbars);
    scene.commit_frame(&store, &changes);
    (store, scene, scroll, child)
}

fn count_events(
    batch: &EventBatchBuf,
    pred: impl Fn(&nativeview_abi::ValidatedEvent<'_>) -> bool,
) -> usize {
    batch.as_validated().iter().filter(|e| pred(e)).count()
}

#[test]
fn thumb_drag_track_jump_touch_and_cancel_behave_identically() {
    let (mut store, mut scene, scroll, child) = setup_scroll_scene(true);
    let mut out = EventBatchBuf::with_capacity(16, 64);

    // 1. Click off the bar hits the child normally (`Press`, not consumed).
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 100.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED));
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 100.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED));
    assert_eq!(count_events(&out, |e| e.interaction() == Some(InteractionEvent::Press) && e.node() == child), 1);

    // 2. Thumb press does not scroll; drag maps 35.25px -> 150px, clamps at 300/0, emits no Press.
    out.clear();
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED));
    assert!(!r.scrolled && scene.is_scrollbar_dragging());
    assert_eq!(scene.scroll_offset(scroll).1, 0.0);

    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 45.25, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!((scene.scroll_offset(scroll).1 - 150.0).abs() < 0.5);
    assert_eq!(count_events(&out, |e| e.scroll_event() == Some(ScrollEvent::Scroll) && e.node() == scroll), 1);

    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 0.0, 500.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!((scene.scroll_offset(scroll).1 - 300.0).abs() < 0.5);

    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, -500.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!(scene.scroll_offset(scroll).1.abs() < 0.5);

    let r = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
    assert_eq!(count_events(&out, |e| e.interaction() == Some(InteractionEvent::Press)), 0);

    // 3. Track jump centers the thumb on press (y=50 -> 150px) then drags back to 0.
    out.clear();
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!((scene.scroll_offset(scroll).1 - 150.0).abs() < 0.5);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 50.0 - 35.25, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!(scene.scroll_offset(scroll).1.abs() < 0.5);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 14.75, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);

    // 4. Touch thumb drag works identically.
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 7, NV_POINTER_TYPE_TOUCH, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED));
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 45.25, 7, NV_POINTER_TYPE_TOUCH, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!((scene.scroll_offset(scroll).1 - 150.0).abs() < 0.5);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 45.25, 7, NV_POINTER_TYPE_TOUCH, 0, &mut out);

    // 5. `NV_POINTER_ID_ALL` cancel (e.g. capture loss / Alt+Tab) ends active drag cleanly.
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 45.25, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene.is_scrollbar_dragging());
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerCancel, 0.0, 0.0, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(!scene.is_scrollbar_dragging());

    // 6. `Scrollbars::Never` hides drag AND cancels an active drag when container vanishes mid-drag.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroll).scrollbars(Scrollbars::Never);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);

    // Restore Auto, start drag, then remove container mid-drag.
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroll).scrollbars(Scrollbars::Auto);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene.is_scrollbar_dragging());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(scroll);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 20.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
}

#[test]
fn disabled_overlay_scrollbars_and_modal_barrier_never_hijack() {
    // Default (`overlay_scrollbars == false`) never hijacks clicks near the right edge.
    let (store, mut scene, _, child) = setup_scroll_scene(false);
    let mut out = EventBatchBuf::with_capacity(8, 32);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert_eq!(count_events(&out, |e| e.interaction() == Some(InteractionEvent::Press) && e.node() == child), 1);

    // Open modal barrier blocks scrollbar drag behind it.
    let (mut store, mut scene, scroll, _) = setup_scroll_scene(true);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .position(Position::Absolute)
            .width(Length::points(50.0))
            .height(Length::points(50.0))
            .display(Display::Flex);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.set_children(NodeId::ROOT, &[scroll, modal]);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    out.clear();
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::MODAL_BARRIER));
    assert!(!scene.is_scrollbar_dragging());
    assert_eq!(scene.scroll_offset(scroll).1, 0.0);
}

#[test]
fn steady_state_scrollbar_drag_allocates_zero_bytes() {
    let (store, mut scene, scroll, _) = setup_scroll_scene(true);
    let mut out = EventBatchBuf::with_capacity(16, 64);

    // Warm up hover chains, scroll-offset slot, anchor scratch, and output batch before counting.
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 100.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 30.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 30.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 30.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(scene.scroll_offset(scroll).1.abs() < 0.01);

    // Pre-build validated raw pointer events on stack for strict 0-alloc measurement.
    let make = |kind: InteractionEvent, y: f32, buttons: u16| {
        let word3 = nativeview_abi::pointer_word3(buttons, NV_POINTER_TYPE_MOUSE, false);
        let ev = NvEvent::pointer(
            SurfaceId::ROOT,
            NodeId::NULL,
            TimestampUs(20_000),
            kind,
            194.0,
            y,
            1,
            word3,
            EventFlags::EMPTY,
            None,
        )
        .with_flags(EventFlags::RAW_POINTER);
        [ev]
    };
    let down_rec = make(InteractionEvent::PointerDown, 10.0, 1);
    let move_a = make(InteractionEvent::PointerMove, 25.0, 1);
    let move_b = make(InteractionEvent::PointerMove, 45.25, 1);
    let up_rec = make(InteractionEvent::PointerUp, 45.25, 0);

    let (_, allocs) = count_allocs(|| {
        out.clear();
        for rec in [&down_rec, &move_a, &move_b, &up_rec] {
            let v = ValidatedEvents::validate(rec, &[]).expect("valid");
            let ev = v.get(0).expect("one");
            let r = scene.resolve_pointer(&store, &ev, &mut out).expect("raw pointer resolved");
            assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED));
        }
    });
    assert_eq!(allocs, 0, "steady-state scrollbar thumb drag must perform 0 heap allocations");
    assert!((scene.scroll_offset(scroll).1 - 150.0).abs() < 0.5);
}

#[test]
fn review_regressions_touch_cancel_all_overflow_reconcile_scaled_drag_uncaptured_mouse_axes_hover() {
    // 1. (#7) `NV_POINTER_ID_ALL` cancel with MOUSE kind clears an active TOUCH scrollbar drag.
    let (store, mut scene, _scroll, child) = setup_scroll_scene(true);
    let mut out = EventBatchBuf::with_capacity(16, 64);
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 9, NV_POINTER_TYPE_TOUCH, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene.is_scrollbar_dragging());
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerCancel, 0.0, 0.0, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(!scene.is_scrollbar_dragging(), "NV_POINTER_ID_ALL cancel must clear touch scrollbar drag too");

    // 2. (#10) Uncaptured mouse released outside window (`PointerMove` with buttons==0) ends drag.
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene.is_scrollbar_dragging());
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerLeave, 250.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(scene.is_scrollbar_dragging());
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerMove, 100.0, 50.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(!scene.is_scrollbar_dragging(), "PointerMove with buttons==0 must release uncaptured mouse drag");
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED));
    assert_eq!(scene.interaction_tracker().hovered(), Some(child), "normal hover must resume immediately");

    // 3. (#14) Hover clears on scrollbar drag start and restores to under-cursor node on PointerUp.
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 194.0, 10.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene.is_scrollbar_dragging());
    assert_ne!(scene.interaction_tracker().hovered(), Some(child), ":hover must clear when scrollbar drag starts");
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 100.0, 20.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
    assert_eq!(scene.interaction_tracker().hovered(), Some(child), ":hover must re-sync on drag release");

    // 4. (#14) `ScrollAxes::Vertical` ignores horizontal overflow (no bottom strip hijacking).
    let (mut store, mut scene, scroll_v, wide_child) = setup_scroll_scene(true);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wide_child)
            .width(Length::points(500.0))
            .height(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    // Bottom edge (y=95) would hit horizontal scrollbar if axes were ignored.
    let r = send_raw(&mut scene, &store, InteractionEvent::PointerDown, 50.0, 95.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(!r.outcome.contains(PointerOutcomeFlags::CONSUMED) && !scene.is_scrollbar_dragging());
    assert_eq!(scene.scroll_offset(scroll_v), (0.0, 0.0));
    let _ = send_raw(&mut scene, &store, InteractionEvent::PointerUp, 50.0, 95.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);

    // 5. (#8) CSS `Visual::overflow_y = Scroll` without a `Scroll` row survives `reconcile_scroll_offsets`
    //    and reports true for `scroll_chain_can_consume`.
    register_core_tables();
    let mut store_ov = NodeStore::new();
    let mut ch_ov = ChangeSet::default();
    let (ov_box, ov_child) = {
        let mut tx = store_ov.tx();
        let b = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(200.0));
        tx.edit::<Layout>(b).width(Length::points(200.0)).height(Length::points(100.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(b).overflow_y(Overflow::Scroll);
        let c = tx.create();
        tx.edit::<Layout>(c).width(Length::points(200.0)).height(Length::points(300.0)).flex_shrink(0.0);
        tx.set_children(b, &[c]);
        tx.set_children(NodeId::ROOT, &[b]);
        tx.commit_into(&mut ch_ov);
        (b, c)
    };
    let mut sc_ov = LaidOutScene::<TaffyStoreLayout>::default();
    sc_ov.set_viewport(Viewport { width: 200.0, height: 200.0, scale_factor: 1.0 });
    sc_ov.commit_frame(&store_ov, &ch_ov);
    assert!(sc_ov.scroll_chain_can_consume(&store_ov, ov_child, 0.0, 40.0));
    let chain = sc_ov.apply_scroll_chain(&store_ov, ov_child, 0.0, 80.0, ScrollInputKind::DiscreteLines);
    assert!(chain.consumed_y && (sc_ov.scroll_offset(ov_box).1 - 80.0).abs() < 0.5);
    // Reconcile after another commit must NOT wipe the scroll offset!
    let _ = sc_ov.reconcile_scroll_offsets(&store_ov);
    assert!((sc_ov.scroll_offset(ov_box).1 - 80.0).abs() < 0.5, "overflow-only scroll offset must survive reconcile");

    // 6. (#9) Scaled (`Transform2D::scale(2.0, 2.0)`) scroll container hit-tests and drags 1:1 in local space.
    let (mut store_tf, mut scene_tf, scroll_tf, child_tf) = setup_scroll_scene(true);
    let mut ch_tf = ChangeSet::default();
    {
        let mut tx = store_tf.tx();
        // Content height 180 > layout height 100, but 180 < 2*100 = 200 (the transformed AABB!).
        tx.edit::<Layout>(child_tf).height(Length::points(180.0));
        tx.edit::<Transform>(scroll_tf)
            .scale_x(2.0)
            .scale_y(2.0)
            .origin_x(0.0)
            .origin_y(0.0);
        tx.commit_into(&mut ch_tf);
    }
    scene_tf.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene_tf.commit_frame(&store_tf, &ch_tf);
    // Right-edge thumb in local space is x in [190, 200], y in [4, 55] -> in 2x surface space: x=388, y=20!
    let r = send_raw(&mut scene_tf, &store_tf, InteractionEvent::PointerDown, 388.0, 20.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && scene_tf.is_scrollbar_dragging(),
        "scaled scroll container thumb must be clickable");
    // Drag +40px in 2x surface space = +20px in local space; track=92, thumb=51.11, travel=40.89, max=80 -> ~39.1px!
    let r = send_raw(&mut scene_tf, &store_tf, InteractionEvent::PointerMove, 388.0, 60.0, 1, NV_POINTER_TYPE_MOUSE, 1, &mut out);
    assert!(r.outcome.contains(PointerOutcomeFlags::CONSUMED) && r.scrolled);
    assert!(
        (scene_tf.scroll_offset(scroll_tf).1 - 39.1).abs() < 2.0,
        "scaled drag expected ~39.1px, got {}",
        scene_tf.scroll_offset(scroll_tf).1
    );
    let _ = send_raw(&mut scene_tf, &store_tf, InteractionEvent::PointerUp, 388.0, 60.0, 1, NV_POINTER_TYPE_MOUSE, 0, &mut out);
}
