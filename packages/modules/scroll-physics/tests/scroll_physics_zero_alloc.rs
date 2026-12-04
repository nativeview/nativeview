//! Strict `CountingAlloc` zero-allocation guards (`[INV:bench-and-alloc-guards]`) proving
//! `PooledScrollPhysics`, per-container `nv.scroll_physics` override lookups, `PageSnap`, and
//! `SkiaBackend::{apply_scroll_chain, step_scroll_physics}` + `CompositorScene::update_scroll`
//! perform **0 heap allocations** in steady state.

nativeview_test_support::install_counting_allocator!();

use std::hint::black_box;

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_scroll_physics::{
    PlatformScrollPhysics, ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn build_nested_3_scrollers() -> (NodeStore, LaidOutScene, [NodeId; 3]) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ids = {
        let mut tx = store.tx();
        let outer = tx.create();
        let mid = tx.create();
        let inner = tx.create();
        let leaf = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        for &(n, h) in &[(outer, 400.0), (mid, 900.0), (inner, 1400.0)] {
            tx.edit::<Layout>(n)
                .width(Length::points(400.0))
                .height(Length::points(h))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(n)
                .axes(ScrollAxes::Both)
                .bounce(true)
                .overscroll_behavior_y(OverscrollBehavior::Auto);
        }
        tx.edit::<Layout>(leaf)
            .width(Length::points(800.0))
            .height(Length::points(2200.0))
            .flex_shrink(0.0);

        tx.set_children(inner, &[leaf]);
        tx.set_children(mid, &[inner]);
        tx.set_children(outer, &[mid]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        [outer, mid, inner]
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, ids)
}

#[test]
fn scroll_chain_and_physics_120hz_are_zero_alloc_steady_state() {
    assert_counts_only_this_thread();
    let (_, probe) = count_allocs(|| black_box(vec![1u8; 64]));
    assert!(probe > 0, "CountingAlloc failed positive probe");

    let (store, mut scene, [outer, mid, inner]) = build_nested_3_scrollers();

    // Warm up ScrollOffsets map slots & scratch buffers across all 3 nested containers once.
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 60.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 60.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 60.0);
    for i in 0..16u64 {
        let phase = match i {
            0 => ScrollTouchPhase::Started,
            15 => ScrollTouchPhase::Ended,
            _ => ScrollTouchPhase::Moved,
        };
        let dy = if i == 15 { 0.0 } else { -20.0 };
        let _ = scene.apply_scroll_chain(
            &store,
            inner,
            0.0,
            dy,
            ScrollInputKind::SmoothPixels {
                phase,
                timestamp_ms: 10 + i * 8,
            },
        );
    }
    for _ in 0..300 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    // Warm up momentum boundary chaining across all 3 levels as well.
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 80.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 20.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 20.0);
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 500,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -9.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 508,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 512,
        },
    );
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }

    // Guard 1: Steady-state 3-level chaining (`inner -> mid -> outer -> on_outermost_overscroll`) -> 0 allocs.
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 60.0);
    let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 60.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 60.0);
    let mut peak_outer_overscroll = 0.0f32;
    let (_, chain_allocs) = count_allocs(|| {
        for i in 0..20u64 {
            let phase = match i {
                0 => ScrollTouchPhase::Started,
                19 => ScrollTouchPhase::Ended,
                _ => ScrollTouchPhase::Moved,
            };
            let dy = if i == 19 { 0.0 } else { -16.0 };
            let out = scene.apply_scroll_chain(
                &store,
                inner,
                0.0,
                dy,
                ScrollInputKind::SmoothPixels {
                    phase,
                    timestamp_ms: 1000 + i * 8,
                },
            );
            peak_outer_overscroll = peak_outer_overscroll.min(scene.scroll_overscroll(outer).1);
            black_box(out);
        }
    });
    assert_eq!(chain_allocs, 0);
    assert_eq!(scene.scroll_offset(inner).1, 0.0);
    assert_eq!(scene.scroll_offset(mid).1, 0.0);
    assert_eq!(scene.scroll_offset(outer).1, 0.0);
    assert!(
        peak_outer_overscroll < -5.0,
        "Guard 1 must drive past inner & mid into outer's on_outermost_overscroll, got {peak_outer_overscroll}"
    );

    // Guard 2: Steady-state 120 Hz rubber-band settle + momentum boundary chaining -> 0 allocs.
    assert!(scene.has_active_scroll_physics());
    let (_, step_allocs) = count_allocs(|| {
        for _ in 0..300 {
            let (active, changed) = scene.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, changed));
            if !active {
                break;
            }
        }
        let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 80.0);
        let _ = scene.set_scroll_offset_clamped(&store, mid, 0.0, 20.0);
        let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 20.0);
        let _ = scene.apply_scroll_chain(
            &store,
            inner,
            0.0,
            -10.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 2000,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            inner,
            0.0,
            -9.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 2008,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            inner,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 2012,
            },
        );
        for _ in 0..400 {
            let (active, changed) = scene.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, changed));
            if !active {
                break;
            }
        }
    });
    assert_eq!(step_allocs, 0);
    assert!(!scene.has_active_scroll_physics());
}

#[test]
fn cold_inline_pool_activation_up_to_cap_performs_zero_allocs() {
    use nativeview_layout::{ScrollContainerCtx, ScrollDeltaResult, ScrollPhysicsEngine};
    use nativeview_scroll_physics::MAX_ACTIVE_SCROLL_ENTRIES;

    assert_counts_only_this_thread();
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        let mut out = Vec::with_capacity(MAX_ACTIVE_SCROLL_ENTRIES + 4);
        for _ in 0..(MAX_ACTIVE_SCROLL_ENTRIES + 4) {
            let n = tx.create();
            tx.edit::<Scroll>(n).axes(ScrollAxes::Vertical).bounce(true);
            out.push(n);
        }
        tx.set_children(NodeId::ROOT, &out);
        tx.commit_into(&mut changes);
        out
    };

    // Brand-new engine (cold, zero warm-up): activating #1..#16 + evicting must allocate 0 bytes.
    let mut engine = PlatformScrollPhysics::apple();
    let (_, allocs) = count_allocs(|| {
        for &n in &nodes {
            let ctx = ScrollContainerCtx {
                store: &store,
                node: n,
                viewport: (200.0, 200.0),
                offset: (0.0, 0.0),
                max_offset: (0.0, 500.0),
                allow_axes: (false, true),
                overscroll_behavior: (OverscrollBehavior::Auto, OverscrollBehavior::Auto),
                bounce_requested: true,
            };
            let mut res = ScrollDeltaResult {
                next_offset: (0.0, 0.0),
                remaining: (0.0, 40.0),
                ..Default::default()
            };
            engine.on_scroll_delta(&ctx, 0.0, 40.0, ScrollInputKind::DiscreteLines, &mut res);
            black_box(res);
        }
    });
    assert_eq!(
        allocs, 0,
        "cold inline pool activation up to MAX_ACTIVE_SCROLL_ENTRIES + eviction must allocate 0 bytes, saw {allocs}"
    );
    assert_eq!(engine.active_count(), MAX_ACTIVE_SCROLL_ENTRIES);
}

#[test]
fn per_container_override_page_snap_lookup_and_step_are_zero_alloc() {
    assert_counts_only_this_thread();
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let carousel = {
        let mut tx = store.tx();
        let sc = tx.create();
        let wide = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Horizontal);
        tx.edit::<ScrollPhysics>(sc)
            .boundary(ScrollBoundaryMode::Bounce)
            .snap_mode(ScrollSnapMode::Page)
            .spring_omega(20.0);
        tx.edit::<Layout>(wide)
            .width(Length::points(1500.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[wide]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);

    // Warm up once.
    let _ = scene.apply_scroll_chain(
        &store,
        carousel,
        160.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        carousel,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 200,
        },
    );
    for _ in 0..300 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    assert!((scene.scroll_offset(carousel).0 - 300.0).abs() < 0.5);

    let (_, allocs) = count_allocs(|| {
        let _ = scene.apply_scroll_chain(
            &store,
            carousel,
            180.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 500,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            carousel,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 700,
            },
        );
        for _ in 0..300 {
            let (active, vis) = scene.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, vis));
            if !active {
                break;
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "per-container nv.scroll_physics override lookup + PageSnap step must perform 0 allocs, saw {allocs}"
    );
    assert!((scene.scroll_offset(carousel).0 - 600.0).abs() < 0.5);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_scroll_physics_and_compositor_update_are_zero_alloc_steady_state() {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::Rgba;
    use nativeview_tables::tables::{Position, Visual};

    assert_counts_only_this_thread();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 400.0,
            scale_factor: 1.0,
        },
    );
    backend.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    backend.set_scroll_synthetic_momentum(true);

    let scroller = {
        let mut tx = store.tx();
        let sc = tx.create();
        let sticky = tx.create();
        let tall = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(400.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(320.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
        tx.edit::<Layout>(sticky)
            .width(Length::points(320.0))
            .height(Length::points(40.0))
            .position(Position::Sticky)
            .inset_top(Length::points(0.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(sticky).background(Rgba::rgb(20, 30, 40));
        tx.edit::<Layout>(tall)
            .width(Length::points(320.0))
            .height(Length::points(2400.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(tall).background(Rgba::rgb(240, 240, 240));
        tx.set_children(sc, &[sticky, tall]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    backend.commit(&store, &changes).unwrap();

    // Warm up once.
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 200.0);
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -25.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -35.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 30,
        },
    );
    for _ in 0..300 {
        let (active, _) = backend.step_scroll_physics(&store, 1.0 / 120.0);
        if !active {
            break;
        }
    }

    let ((), allocs) = count_allocs(|| {
        let _ = backend.set_scroll_offset(&store, scroller, 0.0, 200.0);
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            -25.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 100,
            },
        );
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            -35.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 116,
            },
        );
        let _ = backend.apply_scroll_chain(
            &store,
            scroller,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 120,
            },
        );
        for _ in 0..300 {
            let (active, vis) = backend.step_scroll_physics(&store, 1.0 / 120.0);
            black_box((active, vis));
            if !active {
                break;
            }
        }
    });
    assert_eq!(allocs, 0);
    assert!(!backend.needs_next_frame());

    // Cached fast-path `set_scroll_offset` clears rubber-band overscroll immediately.
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 0.0);
    let _ = backend.apply_scroll_chain(
        &store,
        scroller,
        0.0,
        -60.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 500,
        },
    );
    assert!(backend.scroll_overscroll(scroller).1 < -5.0);
    let _ = backend.set_scroll_offset(&store, scroller, 0.0, 0.0);
    assert_eq!(backend.scroll_overscroll(scroller).1, 0.0);
    assert!(!backend.has_active_scroll_physics());
}
