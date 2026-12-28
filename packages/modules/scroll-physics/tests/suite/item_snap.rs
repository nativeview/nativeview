//! Item-level scroll-snap solver tests: `Start`/`Center`/`End`, `scroll-padding`, RTL flipping,
//! `Mandatory`/`Proximity`, `Always` fling barriers, `Display::Contents`/`None`, end-to-end
//! `LaidOutScene` + `PlatformScrollPhysics` fling & wheel snapping, `ScrollEvent::Snap` item
//! index reporting, and zero-allocation `CountingAlloc` verification.

use nativeview_abi::{EventBatchBuf, EventSet, ScrollEvent, SurfaceId, TimestampUs};
use nativeview_engine::Viewport;
use nativeview_layout::{
    AxisSnapParams, LaidOutScene, ResolvedSnapTarget, ScrollAxis, ScrollGestureEnd,
    ScrollInputKind, ScrollTouchPhase, SnapItemIndex, SnapItemSpan, TaffyStoreLayout,
    resolve_axis_snap, scroll_snap_proximity_threshold,
};
use nativeview_scroll_physics::PlatformScrollPhysics;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, Scroll, ScrollAxes, ScrollSnapAlign,
    ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
};
use nativeview_test_support::measure_allocs;

fn uniform_spans(count: u32, extent: f32, gap: f32, align: ScrollSnapAlign, stop: ScrollSnapStop) -> Vec<SnapItemSpan> {
    (0..count)
        .map(|i| SnapItemSpan {
            start: i as f32 * (extent + gap),
            extent,
            align,
            stop,
            index: i,
        })
        .collect()
}

#[test]
fn start_center_end_and_scroll_padding() {
    // 5 cards of width 200, gap 20 -> starts: 0, 220, 440, 660, 880; total = 1080; viewport = 400; max = 680.
    let start_items = uniform_spans(5, 200.0, 20.0, ScrollSnapAlign::Start, ScrollSnapStop::Normal);
    let r = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 0.0,
            projected_offset: 250.0,
            velocity: 400.0,
            viewport: 400.0,
            min_offset: 0.0,
            max_offset: 680.0,
            pad_start: 16.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Mandatory,
            is_rtl: false,
        },
        &start_items,
    )
    .expect("mandatory start snap");
    // Item 1 start = 220; with scroll-padding-left = 16 -> offset = 204.
    assert_eq!(r, ResolvedSnapTarget { offset: 204.0, item_index: SnapItemIndex(1) });

    // Center alignment: item 2 is [440, 640], center = 540; snapport center = 200 -> offset = 340.
    let center_items = uniform_spans(5, 200.0, 20.0, ScrollSnapAlign::Center, ScrollSnapStop::Normal);
    let rc = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 100.0,
            projected_offset: 360.0,
            velocity: 300.0,
            viewport: 400.0,
            min_offset: 0.0,
            max_offset: 680.0,
            pad_start: 0.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Mandatory,
            is_rtl: false,
        },
        &center_items,
    )
    .expect("mandatory center snap");
    assert_eq!(rc, ResolvedSnapTarget { offset: 340.0, item_index: SnapItemIndex(2) });

    // End alignment with scroll-padding-right = 20: snapport_end = 380.
    // Item 2 end = 640 -> offset = 640 - 380 = 260.
    let end_items = uniform_spans(5, 200.0, 20.0, ScrollSnapAlign::End, ScrollSnapStop::Normal);
    let re = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 0.0,
            projected_offset: 250.0,
            velocity: 200.0,
            viewport: 400.0,
            min_offset: 0.0,
            max_offset: 680.0,
            pad_start: 0.0,
            pad_end: 20.0,
            strictness: ScrollSnapStrictness::Mandatory,
            is_rtl: false,
        },
        &end_items,
    )
    .expect("mandatory end snap");
    assert_eq!(re, ResolvedSnapTarget { offset: 260.0, item_index: SnapItemIndex(2) });
}

#[test]
fn rtl_flips_start_and_end_for_negative_and_positive_offsets() {
    // Negative-offset RTL (`scroll_x in [-300, 0]`, viewport = 300):
    // Item 0: [100, 300], Item 1: [-100, 100], Item 2: [-300, -100].
    let items = [
        SnapItemSpan { start: 100.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 0 },
        SnapItemSpan { start: -100.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 1 },
        SnapItemSpan { start: -300.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 2 },
    ];
    // RTL Start aligns item's right edge with viewport right edge (300):
    // Item 0 -> 300 - 300 = 0; Item 1 -> 100 - 300 = -200; Item 2 -> -100 - 300 = -400 -> clamped -300.
    let r = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 0.0,
            projected_offset: -180.0,
            velocity: -500.0,
            viewport: 300.0,
            min_offset: -300.0,
            max_offset: 0.0,
            pad_start: 0.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Mandatory,
            is_rtl: true,
        },
        &items,
    )
    .expect("rtl negative start");
    assert_eq!(r, ResolvedSnapTarget { offset: -200.0, item_index: SnapItemIndex(1) });

    // Positive-offset RTL (`scroll_x in [0, 300]`): Item 0 = [400, 600], Item 1 = [200, 400], Item 2 = [0, 200].
    let pos_items = [
        SnapItemSpan { start: 400.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 0 },
        SnapItemSpan { start: 200.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 1 },
        SnapItemSpan { start: 0.0, extent: 200.0, align: ScrollSnapAlign::Start, stop: ScrollSnapStop::Normal, index: 2 },
    ];
    let rp = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 300.0,
            projected_offset: 120.0,
            velocity: -400.0,
            viewport: 300.0,
            min_offset: 0.0,
            max_offset: 300.0,
            pad_start: 0.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Mandatory,
            is_rtl: true,
        },
        &pos_items,
    )
    .expect("rtl positive start");
    // Item 1 right edge = 400 -> 400 - 300 = 100.
    assert_eq!(rp, ResolvedSnapTarget { offset: 100.0, item_index: SnapItemIndex(1) });
}

#[test]
fn always_stop_prevents_skipping_on_fast_fling_both_directions() {
    // 6 items of width 300 -> targets 0, 300, 600, 900, 1200, 1500.
    let always_items = uniform_spans(6, 300.0, 0.0, ScrollSnapAlign::Start, ScrollSnapStop::Always);
    let normal_items = uniform_spans(6, 300.0, 0.0, ScrollSnapAlign::Start, ScrollSnapStop::Normal);

    let forward_fling = AxisSnapParams {
        current_offset: 20.0,
        projected_offset: 1150.0,
        velocity: 2400.0,
        viewport: 300.0,
        min_offset: 0.0,
        max_offset: 1500.0,
        pad_start: 0.0,
        pad_end: 0.0,
        strictness: ScrollSnapStrictness::Mandatory,
        is_rtl: false,
    };
    // Normal skips past items 1, 2, 3 to item 4 (1200).
    assert_eq!(
        resolve_axis_snap(forward_fling, &normal_items),
        Some(ResolvedSnapTarget { offset: 1200.0, item_index: SnapItemIndex(4) })
    );
    // Always stops at item 1 (300), the first Always item strictly ahead of 20.0.
    assert_eq!(
        resolve_axis_snap(forward_fling, &always_items),
        Some(ResolvedSnapTarget { offset: 300.0, item_index: SnapItemIndex(1) })
    );

    // Fast backward fling from 1480 toward 100 stops at item 4 (1200).
    let backward_fling = AxisSnapParams {
        current_offset: 1480.0,
        projected_offset: 100.0,
        velocity: -2400.0,
        ..forward_fling
    };
    assert_eq!(
        resolve_axis_snap(backward_fling, &normal_items),
        Some(ResolvedSnapTarget { offset: 0.0, item_index: SnapItemIndex(0) })
    );
    assert_eq!(
        resolve_axis_snap(backward_fling, &always_items),
        Some(ResolvedSnapTarget { offset: 1200.0, item_index: SnapItemIndex(4) })
    );

    // Slow manual drag with zero fling (projected == current == 910) lands on item 3 (900).
    let slow_drag = AxisSnapParams {
        current_offset: 910.0,
        projected_offset: 910.0,
        velocity: 0.0,
        ..forward_fling
    };
    assert_eq!(
        resolve_axis_snap(slow_drag, &always_items),
        Some(ResolvedSnapTarget { offset: 900.0, item_index: SnapItemIndex(3) })
    );
}

#[test]
fn proximity_only_captures_within_threshold() {
    // 3 items at 0, 500, 1000; viewport = 400 -> proximity threshold = min(120, 200) = 120.
    assert!((scroll_snap_proximity_threshold(400.0) - 120.0).abs() < 1e-4);
    let items = uniform_spans(3, 500.0, 0.0, ScrollSnapAlign::Start, ScrollSnapStop::Normal);

    // 250px away from 0 and 250px away from 500 -> outside 120px threshold -> None!
    let far = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 250.0,
            projected_offset: 250.0,
            velocity: 0.0,
            viewport: 400.0,
            min_offset: 0.0,
            max_offset: 1100.0,
            pad_start: 0.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Proximity,
            is_rtl: false,
        },
        &items,
    );
    assert_eq!(far, None);

    // 80px away from 500 -> inside 120px threshold -> snaps to 500!
    let near = resolve_axis_snap(
        AxisSnapParams {
            current_offset: 420.0,
            projected_offset: 420.0,
            velocity: 0.0,
            viewport: 400.0,
            min_offset: 0.0,
            max_offset: 1100.0,
            pad_start: 0.0,
            pad_end: 0.0,
            strictness: ScrollSnapStrictness::Proximity,
            is_rtl: false,
        },
        &items,
    );
    assert_eq!(near, Some(ResolvedSnapTarget { offset: 500.0, item_index: SnapItemIndex(1) }));
}

fn build_carousel_scene(
    stop: ScrollSnapStop,
    strictness: ScrollSnapStrictness,
    rtl: bool,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(360.0))
            .height(Length::points(240.0));
        let sc = tx.create();
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.edit::<Layout>(sc)
            .width(Length::points(360.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(16.0))
            .padding_left(Length::points(60.0))
            .padding_right(Length::points(60.0))
            .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .scroll_snap_axis(ScrollSnapAxis::X)
            .scroll_snap_strictness(strictness)
            .listeners(EventSet::one(ScrollEvent::Scroll) | EventSet::one(ScrollEvent::Snap));

        // Leading hidden item + Display::Contents wrapper + 6 visible cards of width 240px.
        let hidden = tx.create();
        tx.edit::<Layout>(hidden)
            .width(Length::points(240.0))
            .height(Length::points(160.0))
            .display(Display::None)
            .scroll_snap_align(ScrollSnapAlign::Center);
        let wrapper = tx.create();
        tx.edit::<Layout>(wrapper).display(Display::Contents);
        let mut children = vec![hidden, wrapper];
        let mut wrap_kids = Vec::new();
        for i in 0..6 {
            let card = tx.create();
            tx.edit::<Layout>(card)
                .width(Length::points(240.0))
                .height(Length::points(160.0))
                .flex_shrink(0.0)
                .scroll_snap_align(ScrollSnapAlign::Center)
                .scroll_snap_stop(stop);
            if i < 2 {
                wrap_kids.push(card);
            } else {
                children.push(card);
            }
        }
        tx.set_children(wrapper, &wrap_kids);
        tx.set_children(sc, &children);
        tx.commit_into(&mut changes);
        sc
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    let mut physics = PlatformScrollPhysics::apple();
    nativeview_layout::ScrollPhysicsEngine::set_synthetic_momentum(&mut physics, true);
    scene.set_scroll_physics(Box::new(physics));
    scene.set_viewport(Viewport { width: 360.0, height: 240.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    (store, scene, scroller)
}

#[test]
fn scene_fling_snaps_to_centered_card_and_reports_item_index_zero_alloc() {
    let (store, mut scene, scroller) =
        build_carousel_scene(ScrollSnapStop::Normal, ScrollSnapStrictness::Mandatory, false);

    // Card stride = 240 + 16 = 256px. Padding left = 60px, viewport = 360px.
    // Card 0 center = 60 + 120 = 180 -> offset 0.
    // Card 1 center = 316 + 120 = 436 -> offset 256.
    // Card 2 center = 572 + 120 = 692 -> offset 512.
    assert_eq!(scene.active_scroll_snap_index(&store, scroller), Some(0));

    // Warm up event batch and scroll state once.
    let mut batch = EventBatchBuf::with_capacity(8, 0);
    let warm_fling = |scene: &mut LaidOutScene<TaffyStoreLayout>, batch: &mut EventBatchBuf, start_x: f32, vx: f32| {
        scene.set_scroll_offset_clamped(&store, scroller, start_x, 0.0);
        scene.clear_physics_snapped_nodes();
        scene.apply_scroll_chain(
            &store,
            scroller,
            10.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 100,
            },
        );
        scene.apply_scroll_chain(
            &store,
            scroller,
            10.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 116,
            },
        );
        scene.end_scroll_gesture(
            &store,
            132,
            ScrollGestureEnd {
                cancelled: false,
                release_velocity: Some((vx, 0.0)),
            },
        );
        for _ in 0..180 {
            let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
            if !active {
                break;
            }
        }
        batch.clear();
        scene.push_scroll_snap_events(
            &store,
            SurfaceId::new(1, 0),
            TimestampUs(200_000),
            scene.last_physics_snapped_nodes(),
            false,
            batch,
        );
        scene.clear_physics_snapped_nodes();
    };

    // Warm pass (initializes ScrollOffsets entry).
    warm_fling(&mut scene, &mut batch, 0.0, 900.0);
    let settled_x = scene.scroll_offset(scroller).0;
    assert!(
        (settled_x - 256.0).abs() < 1.0 || (settled_x - 512.0).abs() < 1.0,
        "expected settled carousel offset on card 1 (256) or card 2 (512), got {settled_x}"
    );
    let ev = batch.as_validated().get(0).expect("ScrollEvent::Snap emitted");
    assert_eq!(ev.scroll_event(), Some(ScrollEvent::Snap));
    let expected_idx = (settled_x / 256.0).round() as u32;
    assert_eq!(ev.scroll_snap_index(), Some(expected_idx));

    // Steady-state warm check: resolve_scroll_snap, active_scroll_snap_index, and full fling-to-snap = 0 allocs!
    let (res, stats) = measure_allocs(|| {
        let target = scene.resolve_scroll_snap(&store, scroller, ScrollAxis::X, 0.0, 500.0, 1200.0);
        warm_fling(&mut scene, &mut batch, 0.0, 1400.0);
        let idx = scene.active_scroll_snap_index(&store, scroller);
        (target, idx)
    });
    assert_eq!(
        res.0,
        Some(ResolvedSnapTarget {
            offset: 512.0,
            item_index: SnapItemIndex(2),
        })
    );
    assert!(res.1.is_some());
    assert_eq!(
        stats.allocs, 0,
        "warm item scroll-snap resolution and fling settle must perform 0 heap allocations (got {})",
        stats.allocs
    );
}

#[test]
fn scene_always_stop_caps_fast_fling_to_next_card() {
    let (store, mut scene, scroller) =
        build_carousel_scene(ScrollSnapStop::Always, ScrollSnapStrictness::Mandatory, false);
    // Start at card 0 (offset 0), fling very fast (2500 px/s -> projected ~1200px -> card 5 without Always).
    scene.apply_scroll_chain(
        &store,
        scroller,
        12.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 100,
        },
    );
    scene.apply_scroll_chain(
        &store,
        scroller,
        12.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 116,
        },
    );
    scene.end_scroll_gesture(
        &store,
        132,
        ScrollGestureEnd {
            cancelled: false,
            release_velocity: Some((2500.0, 0.0)),
        },
    );
    for _ in 0..180 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    let settled_x = scene.scroll_offset(scroller).0;
    assert!(
        (settled_x - 256.0).abs() < 1.0,
        "snap-always must stop at card 1 (256.0), got {settled_x}"
    );
    assert_eq!(scene.active_scroll_snap_index(&store, scroller), Some(1));
}
