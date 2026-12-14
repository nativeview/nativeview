use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_engine::Viewport;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_test_support::count_allocs;
use nativeview_view::{IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    ItemLoadState, LifecycleMode, OverscanConfig, PositioningMode, Px16, RecyclePoolConfig,
    RecycledSlot, VirtualList, VirtualListController, VirtualListControllerConfig,
};
use nv_runtime::{RuntimeBuilder, TickDemand};

use super::{
    ConstantVelocityFlingPhysics, TestRuntimeApp, assert_zero_blank_coverage, published_scroll_y,
    run_on_surface,
};

#[test]
fn fling_1m_items_zero_blanking_latency_and_steady_allocs() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let (app, tasks) = TestRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 1_000_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            lifecycle: LifecycleMode::Recycled(RecyclePoolConfig::default()),
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(120),
                trailing_px16: Px16::from_px_u32(80),
                max_leading_px16: Px16::from_px_u32(480),
                lookahead_secs: 0.08,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(480.0)
            .test_id("fling-1m")
            .render_recycled_item(|slot: RecycledSlot| {
                Node::new()
                    .style(move || {
                        let idx = slot.index.get();
                        let bg = if idx.is_multiple_of(2) {
                            ColorRgba::rgb(34, 197, 94)
                        } else {
                            ColorRgba::rgb(59, 130, 246)
                        };
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(40.0)
                            .background(bg)
                    })
                    .into_any_view()
            })
            .build()
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 480.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    rt.set_scroll_physics(Box::new(ConstantVelocityFlingPhysics::new(8_000.0, 72)))
        .expect("install fling physics");

    let out0 = rt.tick_ex(1.0 / 120.0, 0).expect("initial tick");
    assert!(out0.changed);

    let (scroller, canvas) = run_on_surface(&mut rt, &tasks, 1, |surface| {
        let store = surface.store();
        (
            store.find_by_test_id("fling-1m").expect("scroller"),
            store.find_by_test_id("fling-1m-canvas").expect("canvas"),
        )
    });

    assert_zero_blank_coverage(&rt, scroller, canvas, "frame 0 (initial)");

    // Kick off 8,000 px/s fling via a wheel event on the scroll container.
    let mut wheel_buf = EventBatchBuf::with_capacity(1, 0);
    wheel_buf.push_wheel(
        SurfaceId::ROOT,
        scroller,
        TimestampUs(8_333),
        0.0,
        40.0,
        EventFlags::EMPTY,
    );
    let _ = rt
        .dispatch_events(wheel_buf.as_validated())
        .expect("dispatch wheel");

    let dt = 1.0 / 120.0f32;
    let mut frame_us: Vec<u128> = Vec::with_capacity(72);
    let mut prev_scroll_y = 0.0f32;
    let mut steady_alloc_total = 0usize;
    let mut steady_frames = 0usize;

    for frame in 1u64..=72 {
        let now_ms = (frame * 1_000) / 120 + 2;
        let t0 = Instant::now();
        let (out, allocs) = count_allocs(|| rt.tick_ex(dt, now_ms).expect("fling tick"));
        frame_us.push(t0.elapsed().as_micros());

        assert!(out.changed, "frame {frame}: fling tick must publish new frame");
        if frame < 72 {
            assert_eq!(out.demand, TickDemand::NextFrame);
        } else {
            assert_eq!(
                out.demand,
                TickDemand::Idle,
                "final physics frame must clear needs_render and settle to Idle"
            );
        }

        let label = format!("1M fling frame {frame}");
        let (visible_rows, scroll_y) = assert_zero_blank_coverage(&rt, scroller, canvas, &label);
        assert!(
            visible_rows >= 12,
            "{label}: expected >= 12 covering rows, got {visible_rows}"
        );
        assert!(
            scroll_y > prev_scroll_y + 50.0,
            "{label}: expected ~66.7px advance per 120Hz frame at 8000 px/s (prev={prev_scroll_y}, cur={scroll_y})"
        );
        prev_scroll_y = scroll_y;

        if frame > 12 {
            steady_alloc_total += allocs;
            steady_frames += 1;
        }
    }

    assert!(
        prev_scroll_y >= 4_500.0,
        "72 frames at 8000 px/s @ 120Hz must travel >= 4500px, got {prev_scroll_y}"
    );
    frame_us.sort_unstable();
    let p50 = frame_us[frame_us.len() / 2];
    let p95 = frame_us[(frame_us.len() * 95) / 100];
    let max_us = *frame_us.last().unwrap();
    let avg_steady_allocs = steady_alloc_total as f64 / steady_frames.max(1) as f64;
    eprintln!(
        "[slice1-bench] 1M-item 8000px/s @ 120Hz (72 frames, 0 blank frames): p50={p50}µs p95={p95}µs max={max_us}µs steady_allocs/frame={avg_steady_allocs:.2}"
    );
    assert!(
        avg_steady_allocs <= 32.0,
        "steady-state recycled 1M-item fling tick must stay O(1) bounded allocs/frame, got {avg_steady_allocs:.2}"
    );
}

#[test]
fn lazy_loaded_list_flings_freely_into_placeholders_and_swaps_without_jump() {
    let loaded_until_slot: Rc<Cell<Option<LocalSignal<usize>>>> = Rc::new(Cell::new(None));
    let loaded_cap = Rc::clone(&loaded_until_slot);
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let (app, tasks) = TestRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let loaded_until = LocalSignal::new(20usize);
        loaded_cap.set(Some(loaded_until));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 1_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("lazy-list")
            .get_load_state(move |idx: usize| {
                if idx < loaded_until.get() {
                    ItemLoadState::Ready
                } else {
                    ItemLoadState::Loading
                }
            })
            .render_item(|idx: usize| {
                Node::new()
                    .test_id(format!("ready-item-{idx}"))
                    .style(|| {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(40.0)
                            .background(ColorRgba::rgb(59, 130, 246))
                    })
                    .child(Text(format!("Loaded #{idx}")))
                    .into_any_view()
            })
            .render_placeholder(|idx: usize| {
                Node::new()
                    .test_id(format!("skeleton-item-{idx}"))
                    .style(|| {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(40.0)
                            .background(ColorRgba::rgb(245, 158, 11))
                    })
                    .child(Text("Loading..."))
                    .into_any_view()
            })
            .build()
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    rt.set_scroll_physics(Box::new(ConstantVelocityFlingPhysics::new(6_000.0, 30)))
        .expect("install fling physics");

    assert!(rt.tick_ex(1.0 / 60.0, 0).expect("initial tick").changed);
    let (scroller, canvas) = run_on_surface(&mut rt, &tasks, 1, |surface| {
        let store = surface.store();
        (
            store.find_by_test_id("lazy-list").expect("scroller"),
            store.find_by_test_id("lazy-list-canvas").expect("canvas"),
        )
    });

    let mut wheel = EventBatchBuf::with_capacity(1, 0);
    wheel.push_wheel(
        SurfaceId::ROOT,
        scroller,
        TimestampUs(16_000),
        0.0,
        50.0,
        EventFlags::EMPTY,
    );
    let _ = rt.dispatch_events(wheel.as_validated()).expect("wheel");

    let mut prev_y = 0.0f32;
    for frame in 1u64..=30 {
        let out = rt.tick_ex(1.0 / 60.0, frame * 16).expect("lazy fling tick");
        assert!(out.changed);
        let (_, y) =
            assert_zero_blank_coverage(&rt, scroller, canvas, &format!("lazy frame {frame}"));
        assert!(
            y > prev_y + 80.0,
            "lazy list must scroll freely without stall (frame {frame}: prev={prev_y}, cur={y})"
        );
        prev_y = y;
    }

    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroll_before_swap = published_scroll_y(rt.acquire_scene().expect("scene").view(), scroller);
    let visible_item = (scroll_before_swap / 40.0).floor() as usize + 3;
    let (has_skeleton, has_ready) = run_on_surface(&mut rt, &tasks, 600, move |surface| {
        let store = surface.store();
        (
            store
                .find_by_test_id(&format!("skeleton-item-{visible_item}"))
                .is_some(),
            store
                .find_by_test_id(&format!("ready-item-{visible_item}"))
                .is_some(),
        )
    });
    assert!(
        visible_item >= 60,
        "expected fling deep into Loading region, visible_item={visible_item}"
    );
    assert!(
        has_skeleton && !has_ready,
        "Loading item {visible_item} must render placeholder"
    );

    // Resolve async data -> placeholders swap cleanly to real items with zero scroll jump!
    let loaded_sig = loaded_until_slot.get().expect("signal");
    run_on_surface(&mut rt, &tasks, 1_000, move |surface| {
        surface.in_root_scope(|| {
            loaded_sig.set(1_000);
            ctrl.tick(1_000);
        });
    });

    let (_, scroll_after_swap) =
        assert_zero_blank_coverage(&rt, scroller, canvas, "lazy post-swap");
    assert!(
        (scroll_after_swap - scroll_before_swap).abs() < 1.0,
        "resolving loaded data must not jump scroll offset (before={scroll_before_swap}, after={scroll_after_swap})"
    );
    let (still_skeleton, now_ready) = run_on_surface(&mut rt, &tasks, 1_016, move |surface| {
        let store = surface.store();
        (
            store
                .find_by_test_id(&format!("skeleton-item-{visible_item}"))
                .is_some(),
            store
                .find_by_test_id(&format!("ready-item-{visible_item}"))
                .is_some(),
        )
    });
    assert!(
        !still_skeleton && now_ready,
        "resolved item {visible_item} must swap to real view"
    );
}
