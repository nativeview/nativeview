use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, ScrollEventInput,
    ScrollPrepareEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_skia_desktop::{DesktopSession, ReactiveSkiaApp};
use nativeview_engine::Viewport;
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_view::{IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    Axis, Grid2DControllerConfig, ItemKey, OverscanConfig, PositioningMode, Px16, ScrollAlign,
    Sliver, SliverController, SliverControllerConfig, SliverScrollView, UserScrollState,
    VirtualGrid2D, VirtualGrid2DController, VirtualList, VirtualListController,
    VirtualListControllerConfig,
};
use nv_runtime::RuntimeBuilder;

use super::{
    TestRuntimeApp, assert_zero_blank_coverage, published_scroll_y, run_on_surface,
};

#[test]
fn overestimated_5x_dynamic_height_jump_zero_blanking_runtime_and_skia_pixels() {
    // Items 0..100 measure 160px (matching initial estimate 160px so the running estimate stays
    // 160px after initial mount); items 100..10_000 measure 32px (a genuine 5x overestimate!).
    // Uses default `VirtualList` overscan so bounded 4-pass convergence fills 100% of the
    // 480px viewport on Frame 0 after jumping directly into the unmeasured 32px region.
    let rt_ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let rt_ctrl_cap = Rc::clone(&rt_ctrl_slot);
    let (app, tasks) = TestRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            item_size_estimate: 160.0,
            positioning: PositioningMode::PositionedCanvas,
            ..VirtualListControllerConfig::default()
        });
        rt_ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(480.0)
            .test_id("dyn5x")
            .render_item(|idx: usize| {
                let h = if idx < 100 { 160.0 } else { 32.0 };
                let bg = if idx.is_multiple_of(2) {
                    ColorRgba::rgb(34, 197, 94)
                } else {
                    ColorRgba::rgb(59, 130, 246)
                };
                Node::new()
                    .style(move || TypedStyle::new().width_pct(100.0).height_px(h).background(bg))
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

    assert!(rt.tick_ex(1.0 / 60.0, 16).expect("initial tick").changed);
    let (scroller, canvas) = run_on_surface(&mut rt, &tasks, 17, |surface| {
        let store = surface.store();
        (
            store.find_by_test_id("dyn5x").expect("scroller"),
            store.find_by_test_id("dyn5x-canvas").expect("canvas"),
        )
    });
    assert_zero_blank_coverage(&rt, scroller, canvas, "dyn5x initial");

    // Jump straight into the unmeasured 5x-overestimated 32px region (y = 24,000px).
    // Single tick_ex MUST converge all 15+ 32px rows before publishing Frame 0 after jump!
    let rt_ctrl = rt_ctrl_slot.get().expect("rt_ctrl");
    let t0 = Instant::now();
    run_on_surface(&mut rt, &tasks, 32, move |surface| {
        surface.in_root_scope(|| {
            rt_ctrl.scroll_to_offset(24_000.0);
        });
    });
    let settle_us = t0.elapsed().as_micros();
    let (covered_rows, jumped_y) =
        assert_zero_blank_coverage(&rt, scroller, canvas, "dyn5x Frame 0 after 5x jump");
    assert!(
        jumped_y >= 5_000.0,
        "expected jump deep into unmeasured 32px region, got scroll_y={jumped_y}"
    );
    assert!(
        covered_rows >= 15,
        "480px viewport filled with 32px rows must have >= 15 rows on Frame 0, got {covered_rows}"
    );

    // Part B: Real SkiaDesktop pixel-rendered verification (default overscan + zero overscan).
    // Items 0..100 measure 160px (matching initial estimate so running estimate stays 160px), and
    // items 100..10_000 measure 32px (5x overestimate). Jumping directly to offset 24,000px must
    // fill 100% of the 480px viewport with 15 alternating 32px green/blue rows (14 transitions)
    // and 0 blank pixels on Frame 0!
    assert_skia_5x_dynamic_jump(OverscanConfig::default(), true, "default-overscan", settle_us);
    assert_skia_5x_dynamic_jump(
        OverscanConfig {
            base_px16: Px16::ZERO,
            trailing_px16: Px16::ZERO,
            max_leading_px16: Px16::ZERO,
            lookahead_secs: 0.0,
        },
        false,
        "zero-overscan",
        settle_us,
    );
}

fn assert_skia_5x_dynamic_jump(
    overscan: OverscanConfig,
    pre_mount_tall_prefix: bool,
    label: &str,
    runtime_settle_us: u128,
) {
    let skia_ctrl: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let skia_cap = Rc::clone(&skia_ctrl);
    let skia_app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            item_size_estimate: 160.0,
            positioning: PositioningMode::PositionedCanvas,
            overscan,
            ..VirtualListControllerConfig::default()
        });
        if !pre_mount_tall_prefix {
            ctrl.scroll_to_offset(32_000.0);
        }
        skia_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(480.0)
            .test_id("skia-dyn5x")
            .render_item(move |idx: usize| {
                let h = if pre_mount_tall_prefix && idx < 100 { 160.0 } else { 32.0 };
                let bg = if idx.is_multiple_of(2) {
                    ColorRgba::rgb(34, 197, 94)
                } else {
                    ColorRgba::rgb(59, 130, 246)
                };
                Node::new()
                    .style(move || TypedStyle::new().width_pct(100.0).height_px(h).background(bg))
                    .into_any_view()
            })
            .build()
    });

    let sentinel_clear = ColorRgba::rgb(255, 0, 255);
    let sentinel_rgb: u32 = 0x00FF_00FF;
    const GREEN_RGB: u32 = 0x0022_C55E;
    const BLUE_RGB: u32 = 0x003B_82F6;
    let mut session = DesktopSession::new(
        skia_app,
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 480.0,
            scale_factor: 1.0,
        },
        sentinel_clear,
        false,
    );

    if pre_mount_tall_prefix {
        let pb0 = session.render_and_rasterize().expect("initial skia render");
        assert_eq!((pb0.width(), pb0.height()), (400, 480));
        let ctrl = skia_ctrl.get().expect("skia controller");
        session
            .app_mut()
            .app_mut()
            .surface_mut()
            .in_root_scope(|| {
                ctrl.scroll_to_offset(24_000.0);
            });
    }
    let pb_after = session
        .render_and_rasterize()
        .expect("single-frame skia jump render");
    let ctrl = skia_ctrl.get().expect("skia controller");
    let pixels = pb_after.pixels();
    let w = pb_after.width() as usize;
    let h = pb_after.height() as usize;

    let mut blank_pixels = 0usize;
    let mut green_pixels = 0usize;
    let mut blue_pixels = 0usize;
    let mut col_transitions = [0usize; 3];
    for (ci, &x) in [50usize, 200, 350].iter().enumerate() {
        let mut prev_band: Option<u32> = None;
        for y in 0..h {
            let px = pixels[y * w + x] & 0x00FF_FFFF;
            if px == sentinel_rgb {
                blank_pixels += 1;
            } else if px == GREEN_RGB {
                green_pixels += 1;
            } else if px == BLUE_RGB {
                blue_pixels += 1;
            }
            if let Some(prev) = prev_band
                && prev != px
            {
                col_transitions[ci] += 1;
            }
            prev_band = Some(px);
        }
    }
    let jumped_scroll = session
        .app_mut()
        .app_mut()
        .surface_mut()
        .in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        jumped_scroll >= 5_000.0,
        "{label}: expected jump into 32px region, got scroll_offset={jumped_scroll}"
    );
    eprintln!(
        "[slice1-skia] 5x dynamic-height jump ({label}) Frame 0: runtime_settle={runtime_settle_us}µs scroll={jumped_scroll:.1} skia_blank_px={blank_pixels}/{} green_px={green_pixels} blue_px={blue_pixels} transitions={col_transitions:?}",
        h * 3
    );
    assert_eq!(
        blank_pixels, 0,
        "{label}: SkiaDesktop Frame 0 after 5x dynamic-height jump MUST expose 0 magenta blank pixels"
    );
    assert_eq!(
        green_pixels + blue_pixels,
        h * 3,
        "{label}: 100% of sampled pixels must be alternating green/blue rows (green={green_pixels}, blue={blue_pixels}, total={})",
        h * 3
    );
    for (ci, &t) in col_transitions.iter().enumerate() {
        assert_eq!(
            t, 14,
            "{label}: column {ci} must show 14 green<->blue transitions (15 x 32px rows filling 480px viewport), got {t}"
        );
    }
}

#[test]
fn scroll_event_prepare_premounts_without_scroll_mutation_and_clamps_hostile_rects() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let sliver_ctrl_slot: Rc<Cell<Option<SliverController>>> = Rc::new(Cell::new(None));
    let sliver_cap = Rc::clone(&sliver_ctrl_slot);
    let grid_ctrl_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let grid_cap = Rc::clone(&grid_ctrl_slot);

    let (app, tasks) = TestRuntimeApp::from_view(SurfaceId::ROOT, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            overscan: OverscanConfig {
                base_px16: Px16::ZERO,
                trailing_px16: Px16::ZERO,
                max_leading_px16: Px16::ZERO,
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        let s_ctrl = SliverController::new(SliverControllerConfig {
            axis: Axis::Vertical,
            overscan_px: 0.0,
            ..SliverControllerConfig::default()
        });
        sliver_cap.set(Some(s_ctrl));

        let g_ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 1_000,
            col_count: 50,
            default_row_height: 40.0,
            default_col_width: 100.0,
            overscan_rows: 0,
            overscan_cols: 0,
            ..Grid2DControllerConfig::default()
        });
        grid_cap.set(Some(g_ctrl));

        Node::new()
            .style(|| TypedStyle::new().width_px(400.0).height_px(1200.0).flex_col())
            .child((
                VirtualList::builder()
                    .controller(ctrl)
                    .viewport_override(400.0)
                    .test_id("prep-list")
                    .render_item(|idx: usize| {
                        Node::new()
                            .test_id(format!("prep-row-{idx}"))
                            .style(|| TypedStyle::new().width_pct(100.0).height_px(40.0))
                            .into_any_view()
                    })
                    .build(),
                SliverScrollView::builder()
                    .controller(s_ctrl)
                    .viewport_override(400.0)
                    .test_id("prep-sliver")
                    .slivers(vec![
                        Sliver::list(ItemKey(1), 1_000)
                            .fixed_item_size(40.0)
                            .render_item(|idx: usize| {
                                Node::new()
                                    .style(|| TypedStyle::new().width_pct(100.0).height_px(40.0))
                                    .child(Text(format!("s-{idx}")))
                                    .into_any_view()
                            }),
                    ])
                    .build(),
                VirtualGrid2D::builder()
                    .controller(g_ctrl)
                    .viewport_width_override(400.0)
                    .viewport_height_override(400.0)
                    .test_id("prep-grid2d")
                    .render_cell(
                        |(coord, _): (
                            nativeview_virtual_list::CellCoord,
                            nativeview_virtual_list::CellPin,
                        )| {
                        Node::new()
                            .style(|| TypedStyle::new().width_px(100.0).height_px(40.0))
                            .child(Text(format!("{},{}", coord.row, coord.col)))
                            .into_any_view()
                    })
                    .build(),
            ))
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 1200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();

    assert!(rt.tick_ex(1.0 / 60.0, 16).expect("initial tick").changed);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let s_ctrl = sliver_ctrl_slot.get().expect("sliver ctrl");
    let g_ctrl = grid_ctrl_slot.get().expect("grid ctrl");

    let (list_scroller, sliver_scroller, grid_scroller, init_range, init_scroll, init_seq) =
        run_on_surface(&mut rt, &tasks, 17, move |surface| {
            let (ir, isc, iseq) = surface.in_root_scope(|| {
                (
                    untrack(|| ctrl.visible_range().get()),
                    untrack(|| ctrl.scroll_offset().get()),
                    ctrl.requested_scroll_seq(),
                )
            });
            let store = surface.store();
            (
                store.find_by_test_id("prep-list").expect("list"),
                store.find_by_test_id("prep-sliver").expect("sliver"),
                store.find_by_test_id("prep-grid2d").expect("grid2d"),
                ir,
                isc,
                iseq,
            )
        });
    assert_eq!(init_range, 0..10, "400px / 40px with 0 overscan mounts 0..10");
    assert_eq!(init_scroll, 0.0);
    assert_eq!(init_seq, 0);

    // 1. Speculative Prepare ahead of viewport: [400 .. 1000] (+600px -> 15 extra rows -> 0..25).
    let mut buf = EventBatchBuf::with_capacity(3, 0);
    for node in [list_scroller, sliver_scroller, grid_scroller] {
        buf.push_scroll_prepare(ScrollPrepareEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(32_000),
            x: 0.0,
            y: 400.0,
            width: 400.0,
            height: 600.0,
        });
    }
    let _ = rt.dispatch_events(buf.as_validated()).expect("dispatch prepare");
    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("prepare tick");

    let (prep_range, prep_scroll, prep_seq, row24_mounted, sliver_items, grid_rows) =
        run_on_surface(&mut rt, &tasks, 33, move |surface| {
            let (pr, psc, pseq, si, gr) = surface.in_root_scope(|| {
                (
                    untrack(|| ctrl.visible_range().get()),
                    untrack(|| ctrl.scroll_offset().get()),
                    ctrl.requested_scroll_seq(),
                    s_ctrl.visible_items().len(),
                    untrack(|| g_ctrl.visible_rows().get()),
                )
            });
            let mounted = surface.store().find_by_test_id("prep-row-24").is_some();
            (pr, psc, pseq, mounted, si, gr)
        });
    assert_eq!(prep_range, 0..25, "Prepare [400..1000] must pre-mount items 0..25");
    assert!(row24_mounted, "pre-mounted row 24 must exist in NodeStore");
    assert_eq!(prep_scroll, 0.0, "Prepare must NEVER mutate logical scroll_offset");
    assert_eq!(prep_seq, 0, "Prepare must NEVER emit a scroll_cmd");
    assert_eq!(
        published_scroll_y(rt.acquire_scene().expect("scene").view(), list_scroller),
        0.0,
        "Prepare must NEVER move published NvScrollOffset"
    );
    assert!(
        sliver_items >= 25,
        "SliverScrollView must pre-mount >= 25 items, got {sliver_items}"
    );
    assert!(
        grid_rows.end >= 25,
        "VirtualGrid2D must pre-mount rows through >= 25, got {grid_rows:?}"
    );

    // 2. Hostile huge Prepare rect (height = 1e7) MUST clamp safely to <= +4 viewports (0..50).
    buf.clear();
    buf.push_scroll_prepare(ScrollPrepareEventInput {
        surface: SurfaceId::ROOT,
        node: list_scroller,
        timestamp: TimestampUs(48_000),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 1e7,
    });
    let _ = rt
        .dispatch_events(buf.as_validated())
        .expect("dispatch huge prepare");
    let _ = rt.tick_ex(1.0 / 60.0, 48).expect("huge prepare tick");

    let clamped_range = run_on_surface(&mut rt, &tasks, 49, move |surface| {
        surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()))
    });
    assert_eq!(
        clamped_range,
        0..50,
        "1e7 Prepare rect must clamp to viewport (400px) + 4*viewport (1600px) = 2000px = 50 items"
    );

    // 3. Non-finite / zero-extent Prepare rect clears prepared window back to base overscan.
    buf.clear();
    buf.push_scroll_prepare(ScrollPrepareEventInput {
        surface: SurfaceId::ROOT,
        node: list_scroller,
        timestamp: TimestampUs(64_000),
        x: 0.0,
        y: f32::NAN,
        width: 400.0,
        height: 0.0,
    });
    let _ = rt
        .dispatch_events(buf.as_validated())
        .expect("dispatch nan prepare");
    let _ = rt.tick_ex(1.0 / 60.0, 64).expect("nan prepare tick");
    let cleared_range = run_on_surface(&mut rt, &tasks, 65, move |surface| {
        surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()))
    });
    assert_eq!(
        cleared_range,
        0..10,
        "invalid Prepare rect must restore base visible range"
    );

    // 4. Prepared-window lifecycle: clears on Idle, Snap, PointerUp, mutations, and 500ms idle TTL
    //    across VirtualList, SliverScrollView, and VirtualGrid2D.
    let prepare_all = |rt: &mut nv_runtime::SurfaceRuntime, ts_ms: u64| {
        let mut b = EventBatchBuf::with_capacity(3, 0);
        for node in [list_scroller, sliver_scroller, grid_scroller] {
            b.push_scroll_prepare(ScrollPrepareEventInput {
                surface: SurfaceId::ROOT, node, timestamp: TimestampUs(ts_ms * 1_000),
                x: 0.0, y: 400.0, width: 400.0, height: 600.0,
            });
        }
        let _ = rt.dispatch_events(b.as_validated()).expect("prepare");
        let _ = rt.tick_ex(1.0 / 60.0, ts_ms).expect("prepare tick");
    };

    // 4a. Idle TTL expiry (499ms keeps prepared; 500ms expires across all 3 controllers).
    prepare_all(&mut rt, 1_000);
    let tick_all = |rt: &mut nv_runtime::SurfaceRuntime, ms: u64| {
        run_on_surface(rt, &tasks, ms, move |s| {
            s.in_root_scope(|| {
                ctrl.tick(ms);
                s_ctrl.tick(ms);
                g_ctrl.tick(ms);
                (untrack(|| ctrl.visible_range().get()), s_ctrl.visible_items().len(), untrack(|| g_ctrl.visible_rows().get()))
            })
        })
    };
    assert_eq!(tick_all(&mut rt, 1_499), (0..25, 25, 0..25));
    assert_eq!(tick_all(&mut rt, 1_500), (0..10, 10, 0..10), "500ms idle TTL must expire prepared_window across all 3 controllers");

    // 4b. set_user_scroll_state(Idle) and ScrollEvent::Snap clear prepared_window.
    prepare_all(&mut rt, 2_000);
    let after_idle = run_on_surface(&mut rt, &tasks, 2_016, move |s| {
        s.in_root_scope(|| {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
            s_ctrl.set_user_scroll_state(UserScrollState::Idle);
            g_ctrl.set_user_scroll_state(UserScrollState::Idle);
            (untrack(|| ctrl.visible_range().get()), s_ctrl.visible_items().len(), untrack(|| g_ctrl.visible_rows().get()))
        })
    });
    assert_eq!(after_idle, (0..10, 10, 0..10));

    prepare_all(&mut rt, 2_100);
    let mut snap_buf = EventBatchBuf::with_capacity(3, 0);
    for node in [list_scroller, sliver_scroller, grid_scroller] {
        snap_buf.push_scroll_snap(ScrollEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(2_116_000),
            x: 0.0, y: 0.0, content_width: 400.0, content_height: 40_000.0,
        });
    }
    let _ = rt.dispatch_events(snap_buf.as_validated()).expect("snap");
    let _ = rt.tick_ex(1.0 / 60.0, 2_116).expect("snap tick");
    let after_snap = run_on_surface(&mut rt, &tasks, 2_120, move |s| {
        s.in_root_scope(|| (untrack(|| ctrl.visible_range().get()), s_ctrl.visible_items().len(), untrack(|| g_ctrl.visible_rows().get())))
    });
    assert_eq!(after_snap, (0..10, 10, 0..10), "ScrollEvent::Snap must clear prepared_window");

    // 4c. A press that lifts clears prepared_window on SliverScrollView and VirtualGrid2D.
    prepare_all(&mut rt, 2_200);
    let mut ptr_buf = EventBatchBuf::with_capacity(4, 0);
    for node in [sliver_scroller, grid_scroller] {
        for (event, buttons) in [(InteractionEvent::PointerDown, 1), (InteractionEvent::PointerUp, 0)] {
            ptr_buf.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT, node, timestamp: TimestampUs(2_216_000),
                event, x: 10.0, y: 10.0, pointer_id: 1,
                flags: EventFlags::EMPTY, buttons, pointer_type: 0, primary: true, norm: None,
            });
        }
    }
    let _ = rt.dispatch_events(ptr_buf.as_validated()).expect("ptr up");
    let _ = rt.tick_ex(1.0 / 60.0, 2_216).expect("ptr tick");
    let after_ptr = run_on_surface(&mut rt, &tasks, 2_220, move |s| {
        s.in_root_scope(|| (s_ctrl.visible_items().len(), untrack(|| g_ctrl.visible_rows().get())))
    });
    assert_eq!(after_ptr, (10, 0..10), "PointerUp must clear prepared_window");

    // 4d. VirtualList mutations (prepend, append, insert_at, remove_at, set_count, scroll_to_index)
    //     all clear prepared_window.
    for op in 0..6 {
        prepare_all(&mut rt, 3_000 + op * 100);
        let after = run_on_surface(&mut rt, &tasks, 3_016 + op * 100, move |s| {
            s.in_root_scope(|| {
                match op {
                    0 => ctrl.prepend(1),
                    1 => ctrl.append(1),
                    2 => ctrl.insert_at(5, 1),
                    3 => ctrl.remove_at(5, 1),
                    4 => ctrl.set_count(9_999),
                    _ => ctrl.scroll_to_index(0, ScrollAlign::Start),
                }
                untrack(|| ctrl.visible_range().get())
            })
        });
        assert!(after.len() <= 11, "mutation op={op} must clear prepared_window (got {after:?})");
    }

    // 5. VirtualGrid2D directional/asymmetric Prepare overscan: preparing ahead along Y must NOT
    //    expand rows upward or columns; preparing ahead along X must NOT expand cols leftward or rows!
    let (base_r, base_c) = run_on_surface(&mut rt, &tasks, 4_000, move |s| {
        s.in_root_scope(|| {
            g_ctrl.scroll_to_offset(1_000.0, 1_000.0);
            (untrack(|| g_ctrl.visible_rows().get()), untrack(|| g_ctrl.visible_cols().get()))
        })
    });
    assert_eq!((base_r, base_c), (25..35, 10..14));

    let grid_prepare = |rt: &mut nv_runtime::SurfaceRuntime, ms: u64, x: f32, y: f32, w: f32, h: f32| {
        run_on_surface(rt, &tasks, ms, move |s| {
            s.in_root_scope(|| {
                g_ctrl.on_prepare_rect(x, y, w, h, ms);
                (untrack(|| g_ctrl.visible_rows().get()), untrack(|| g_ctrl.visible_cols().get()))
            })
        })
    };
    assert_eq!(grid_prepare(&mut rt, 4_016, 1_000.0, 1_400.0, 400.0, 400.0), (25..45, 10..14), "Y-ahead only");
    assert_eq!(grid_prepare(&mut rt, 4_032, 1_400.0, 1_000.0, 400.0, 400.0), (25..35, 10..18), "X-ahead only");
    assert_eq!(grid_prepare(&mut rt, 4_048, 1_000.0, 600.0, 400.0, 400.0), (15..35, 10..14), "Y-behind only");

    let after_mut_r = run_on_surface(&mut rt, &tasks, 4_064, move |s| {
        s.in_root_scope(|| {
            g_ctrl.set_row_height(0, 44.0);
            untrack(|| g_ctrl.visible_rows().get())
        })
    });
    assert!(after_mut_r.len() <= 11, "VirtualGrid2D mutation must clear prepared_window (got {after_mut_r:?})");
}
