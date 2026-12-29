//! Differential parity, zero-allocation (`CountingAlloc`), and 10,000-cell 2D grid hit-test
//! tests for [`nativeview_layout::SpatialGrid2D`] and `StackingPlan`'s per-scope 2D spatial grid
//! acceleration.

use std::hint::black_box;
use std::time::Instant;

use nativeview_abi::{EventSet, InteractionEvent};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{
    HitOverrides, LaidOutScene, SPATIAL_GRID_THRESHOLD, SceneStackingStyleSource, StackingPlan,
    TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Isolation, Layout, PointerEvents, Position, Scroll, ScrollAxes,
    Visibility, Visual, core_realization_order,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::measure_allocs;

fn build_linear_reference_plan(
    scene: &LaidOutScene<TaffyStoreLayout>,
    store: &NodeStore,
) -> StackingPlan {
    let mut plan = StackingPlan::default();
    let style = SceneStackingStyleSource::new(scene.style_cascade(), |_, base| base);
    // Intentionally omit `build_scope_bands` so both `ScopeBand` and `ScopeSpatialGrid` stay off
    // (pure linear CSS 2.1 Appendix E reverse walk reference).
    plan.build(store, &[], &[], &style);
    plan
}

#[test]
fn spatial_grid_hit_test_matches_linear_reference_across_overlaps_z_clips_scroll_and_overrides() {
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (scroller, transformed_child, override_target) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp.width))
            .height(Length::points(vp.height));

        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(vp.width))
            .height(Length::points(vp.height));
        tx.edit::<Visual>(sc).isolation(Isolation::Isolate);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Both);
        tx.edit::<Interaction>(sc)
            .listeners(EventSet::one(InteractionEvent::Press));

        // 20x20 = 400 cells (> SPATIAL_GRID_THRESHOLD = 128) with mixed CSS features.
        let mut kids = Vec::with_capacity(420);
        let mut transformed_child = NodeId::NULL;
        let mut override_target = NodeId::NULL;

        for row in 0..20usize {
            for col in 0..20usize {
                let idx = row * 20 + col;
                let cell = tx.create();
                let x = col as f32 * 40.0;
                let y = row as f32 * 30.0;
                tx.edit::<Layout>(cell)
                    .position(Position::Absolute)
                    .inset_left(Length::points(x))
                    .inset_top(Length::points(y))
                    .width(Length::points(44.0)) // 4px horizontal overlap with neighbor
                    .height(Length::points(34.0)); // 4px vertical overlap with neighbor
                tx.edit::<Interaction>(cell)
                    .listeners(EventSet::one(InteractionEvent::Press));

                match idx % 17 {
                    // Negative z-index stacking context (exercises `neg_end > 0` + Step 7 boundary).
                    0 => {
                        tx.edit::<Visual>(cell).z_index(Some(-2));
                    }
                    // Positive z-index stacking context overlapping neighbors.
                    3 => {
                        tx.edit::<Visual>(cell).z_index(Some(5));
                    }
                    // `pointer-events: none` frontmost item must fall through.
                    5 => {
                        tx.edit::<Visual>(cell).z_index(Some(10));
                        tx.edit::<Interaction>(cell)
                            .pointer_events(Some(PointerEvents::None));
                    }
                    // `visibility: hidden` frontmost item must fall through.
                    7 => {
                        tx.edit::<Visual>(cell).z_index(Some(12));
                        tx.edit::<Visual>(cell).visibility(Visibility::Hidden);
                    }
                    // Child scope with a nested interactive badge inside it.
                    11 => {
                        tx.edit::<Visual>(cell).isolation(Isolation::Isolate);
                        let badge = tx.create();
                        tx.edit::<Layout>(badge)
                            .position(Position::Absolute)
                            .inset_left(Length::points(8.0))
                            .inset_top(Length::points(6.0))
                            .width(Length::points(20.0))
                            .height(Length::points(16.0));
                        tx.edit::<Interaction>(badge)
                            .listeners(EventSet::one(InteractionEvent::Press));
                        tx.set_children(cell, &[badge]);
                    }
                    _ => {}
                }

                if idx == 42 {
                    transformed_child = cell;
                    tx.edit::<Visual>(cell).isolation(Isolation::Isolate);
                }
                if idx == 100 {
                    override_target = cell;
                }
                kids.push(cell);
            }
        }

        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, transformed_child, override_target)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    assert!(scene.commit_frame(&store, &changes).layout_ran);
    const _: () = assert!(400 >= SPATIAL_GRID_THRESHOLD);

    let linear_plan = build_linear_reference_plan(&scene, &store);

    // 1. Differential parity across multiple scroll offsets (including points outside viewport).
    for &(sx, sy) in &[(0.0f32, 0.0f32), (125.0, 75.0), (400.0, 300.0)] {
        let _ = scene.set_scroll_offset_clamped(&store, scroller, sx, sy);
        for py_i in -1..=16 {
            for px_i in -1..=21 {
                let x = px_i as f32 * 20.0;
                let y = py_i as f32 * 20.0;
                let expected_evt = scene.hit_test_with_plan(
                    &store,
                    &linear_plan,
                    x,
                    y,
                    |_, base| base,
                    |id| LaidOutScene::<TaffyStoreLayout>::is_event_target(&store, id),
                );
                let actual_evt = scene.hit_test(&store, x, y);
                assert_eq!(
                    actual_evt, expected_evt,
                    "event hit mismatch at ({x}, {y}) scroll=({sx}, {sy})"
                );

                let expected_painted =
                    scene.hit_test_with_plan(&store, &linear_plan, x, y, |_, base| base, |_| true);
                let actual_painted = scene.hit_test_painted(&store, x, y);
                assert_eq!(
                    actual_painted, expected_painted,
                    "painted hit mismatch at ({x}, {y}) scroll=({sx}, {sy})"
                );
            }
        }
    }

    // 2. Differential parity with live `HitOverrides` (transform override on a child).
    let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 0.0);
    let tf = Transform2D {
        translate_x: 50.0,
        translate_y: 40.0,
        ..Default::default()
    };
    let mut tf_linear_plan = StackingPlan::default();
    let tf_style = SceneStackingStyleSource::new(scene.style_cascade(), |id, base| {
        if id == transformed_child { Some(tf) } else { base }
    });
    tf_linear_plan.build(&store, &[], &[], &tf_style);

    for py_i in 0..15 {
        for px_i in 0..20 {
            let x = px_i as f32 * 20.0 + 5.0;
            let y = py_i as f32 * 20.0 + 5.0;
            let expected = scene.hit_test_with_plan(
                &store,
                &tf_linear_plan,
                x,
                y,
                |id, base| if id == transformed_child { Some(tf) } else { base },
                |_| true,
            );
            let actual = scene.hit_test_where_with_transform(
                &store,
                x,
                y,
                |id, base| if id == transformed_child { Some(tf) } else { base },
                |_| true,
            );
            assert_eq!(
                actual, expected,
                "transform-override hit mismatch at ({x}, {y})"
            );
        }
    }

    // 3. Differential parity with live `has_rect_overrides() == true` (must bypass spatial grid).
    struct RectMoveOverride {
        target: NodeId,
        rect: LayoutRect,
    }
    impl HitOverrides for RectMoveOverride {
        fn has_rect_overrides(&self) -> bool {
            true
        }
        fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
            if id == self.target { Some(self.rect) } else { base }
        }
    }
    let rect_ov = RectMoveOverride {
        target: override_target,
        rect: LayoutRect {
            x: 10.0,
            y: 10.0,
            width: 30.0,
            height: 20.0,
        },
    };
    for &(x, y) in &[(20.0, 20.0), (150.0, 150.0), (350.0, 250.0)] {
        let expected =
            scene.hit_test_with_plan_and_overrides(&store, &linear_plan, x, y, &rect_ov, |_| true);
        let actual = scene.hit_test_where_with_overrides(&store, x, y, &rect_ov, |_| true);
        assert_eq!(
            actual, expected,
            "rect-override hit mismatch at ({x}, {y})"
        );
    }
}

#[test]
fn ten_thousand_cell_2d_grid_hit_test_is_zero_alloc_and_beats_linear_scan() {
    let vp = Viewport {
        width: 4000.0,
        height: 3000.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let cells = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp.width))
            .height(Length::points(vp.height))
            .flex_direction(FlexDirection::Row);
        let mut cells = Vec::with_capacity(10_000);
        for row in 0..100usize {
            for col in 0..100usize {
                let c = tx.create();
                tx.edit::<Layout>(c)
                    .position(Position::Absolute)
                    .inset_left(Length::points(col as f32 * 40.0))
                    .inset_top(Length::points(row as f32 * 30.0))
                    .width(Length::points(38.0))
                    .height(Length::points(28.0));
                tx.edit::<Interaction>(c)
                    .listeners(EventSet::one(InteractionEvent::Press));
                cells.push(c);
            }
        }
        tx.set_children(NodeId::ROOT, &cells);
        tx.commit_into(&mut changes);
        cells
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    assert!(scene.commit_frame(&store, &changes).layout_ran);

    // Warm cached `StackingPlan` + `ScopeSpatialGrid` once.
    let mid_cell = cells[50 * 100 + 50];
    assert_eq!(
        scene.hit_test(&store, 50.0 * 40.0 + 19.0, 50.0 * 30.0 + 14.0),
        Some(mid_cell)
    );

    // Verify exact hits across corners and center.
    let probes = [
        (19.0, 14.0, cells[0]),
        (99.0 * 40.0 + 19.0, 14.0, cells[99]),
        (19.0, 99.0 * 30.0 + 14.0, cells[99 * 100]),
        (99.0 * 40.0 + 19.0, 99.0 * 30.0 + 14.0, cells[9999]),
        (50.0 * 40.0 + 19.0, 50.0 * 30.0 + 14.0, mid_cell),
    ];
    for &(x, y, expected) in &probes {
        assert_eq!(scene.hit_test(&store, x, y), Some(expected));
    }

    // Positive control for CountingAlloc.
    let (_, ctrl) = measure_allocs(|| black_box(vec![1u8; 64]));
    assert!(
        ctrl.allocs > 0,
        "CountingAlloc positive control must observe heap allocation"
    );

    // Zero-allocation invariant across 100 hit-test queries on the 10,000-cell 2D grid.
    let (hits, stats) = measure_allocs(|| {
        let mut ok = 0usize;
        for i in 0..100usize {
            let row = (i * 7) % 100;
            let col = (i * 13) % 100;
            let x = col as f32 * 40.0 + 19.0;
            let y = row as f32 * 30.0 + 14.0;
            if scene.hit_test(&store, x, y) == Some(cells[row * 100 + col]) {
                ok += 1;
            }
        }
        ok
    });
    assert_eq!(hits, 100);
    assert_eq!(
        stats.allocs, 0,
        "10,000-cell 2D grid hit_test must allocate 0 bytes, got {stats:?}"
    );
    assert_eq!(
        stats.bytes, 0,
        "10,000-cell 2D grid hit_test must allocate 0 bytes, got {stats:?}"
    );

    // Timing comparison: linear reference vs spatial-grid accelerated hit-test.
    let linear_plan = build_linear_reference_plan(&scene, &store);
    let t_lin = Instant::now();
    for i in 0..20usize {
        let row = (i * 3) % 100;
        let col = (i * 5) % 100;
        let hit = scene.hit_test_with_plan(
            &store,
            &linear_plan,
            col as f32 * 40.0 + 19.0,
            row as f32 * 30.0 + 14.0,
            |_, b| b,
            |id| LaidOutScene::<TaffyStoreLayout>::is_event_target(&store, id),
        );
        assert_eq!(black_box(hit), Some(cells[row * 100 + col]));
    }
    let linear_ns_per_query = t_lin.elapsed().as_nanos() / 20;

    let t_spat = Instant::now();
    for i in 0..200usize {
        let row = (i * 3) % 100;
        let col = (i * 5) % 100;
        let hit = scene.hit_test(&store, col as f32 * 40.0 + 19.0, row as f32 * 30.0 + 14.0);
        assert_eq!(black_box(hit), Some(cells[row * 100 + col]));
    }
    let spatial_ns_per_query = t_spat.elapsed().as_nanos() / 200;

    assert!(
        spatial_ns_per_query * 5 < linear_ns_per_query,
        "expected SpatialGrid2D ({spatial_ns_per_query} ns) to be >5x faster than linear ({linear_ns_per_query} ns)"
    );
}

#[test]
fn alternating_resort_and_refresh_reuses_spatial_slot_with_zero_allocs() {
    use nativeview_layout::{BAND_CULL_MIN_ITEMS, ItemOutsetPads};

    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        let mut kids = Vec::with_capacity(200);
        for i in 0..200usize {
            let c = tx.create();
            tx.edit::<Layout>(c)
                .position(Position::Absolute)
                .inset_left(Length::points((i % 20) as f32 * 35.0))
                .inset_top(Length::points((i / 20) as f32 * 35.0))
                .width(Length::points(30.0))
                .height(Length::points(30.0));
            kids.push(c);
        }
        tx.set_children(NodeId::ROOT, &kids);
        tx.commit_into(&mut changes);
    }

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(vp);
    scene.commit_frame(&store, &changes);

    let mut plan = StackingPlan::default();
    let style = SceneStackingStyleSource::new(scene.style_cascade(), |_, b| b);
    plan.build(&store, &[], &[], &style);
    plan.build_scope_bands(
        BAND_CULL_MIN_ITEMS,
        |id| scene.layout_of(id),
        |_| ItemOutsetPads::ZERO,
    );
    let root_scope = plan.root.expect("root scope");
    assert!(plan.scope_spatial_grid(root_scope).is_some());

    // Warm one cycle so all internal buffers are at steady-state capacity.
    plan.resort_scope_in_place(root_scope);
    plan.refresh_single_scope_band(
        root_scope,
        BAND_CULL_MIN_ITEMS,
        |id| scene.layout_of(id),
        |_| ItemOutsetPads::ZERO,
    );
    assert!(plan.scope_spatial_grid(root_scope).is_some());

    // Positive control for CountingAlloc.
    let (_, ctrl) = measure_allocs(|| black_box(vec![1u8; 64]));
    assert!(
        ctrl.allocs > 0 && ctrl.bytes >= 64,
        "CountingAlloc positive control must observe heap allocation"
    );

    let (_, stats) = measure_allocs(|| {
        for _ in 0..16 {
            plan.resort_scope_in_place(root_scope);
            assert!(plan.scope_spatial_grid(root_scope).is_none());
            plan.refresh_single_scope_band(
                root_scope,
                BAND_CULL_MIN_ITEMS,
                |id| scene.layout_of(id),
                |_| ItemOutsetPads::ZERO,
            );
            assert!(plan.scope_spatial_grid(root_scope).is_some());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "alternating resort_scope_in_place + refresh_single_scope_band must allocate 0 times, got {stats:?}"
    );
    assert_eq!(
        stats.bytes, 0,
        "alternating resort_scope_in_place + refresh_single_scope_band must allocate 0 bytes, got {stats:?}"
    );
}

#[test]
fn skew_transform_hit_test_unprojection_is_accurate_and_zero_alloc() {
    use nativeview_tables::tables::{
        Position, TextContent, TextDecoration, TextDecorationStyle, Transform, Typography,
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (skewed, text_parent, text_child, text_override) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        // 100x100 box at (100, 100), origin (0, 0), skew_x = 45 deg ->
        // local (lx, ly) maps to surface (100 + lx + ly, 100 + ly).
        let skewed = tx.create();
        tx.edit::<Layout>(skewed)
            .position(Position::Absolute)
            .inset_left(Length::points(100.0))
            .inset_top(Length::points(100.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Transform>(skewed)
            .origin_x(0.0)
            .origin_y(0.0)
            .skew_x(45.0);
        tx.edit::<Interaction>(skewed)
            .listeners(EventSet::one(InteractionEvent::Press));

        let text_parent = tx.create();
        tx.edit::<Layout>(text_parent)
            .width(Length::points(200.0))
            .height(Length::points(40.0));
        tx.edit::<Typography>(text_parent)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_style(TextDecorationStyle::Wavy);
        let text_child = tx.create();
        tx.edit::<TextContent>(text_child).text("inherited wavy");
        let text_override = tx.create();
        tx.edit::<Typography>(text_override)
            .text_decoration_style(TextDecorationStyle::Dashed);
        tx.edit::<TextContent>(text_override).text("dashed child");
        tx.set_children(text_parent, &[text_child, text_override]);

        tx.set_children(NodeId::ROOT, &[skewed, text_parent]);
        tx.commit_into(&mut changes);
        (skewed, text_parent, text_child, text_override)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    let _ = scene.commit_frame(&store, &changes);

    // Verify TextDecorationStyle inheritance + override in compiled paragraph runs.
    let paras = scene.paragraphs().expect("paragraph store");
    let child_runs = paras.paragraph_runs_slice(text_child);
    assert_eq!(child_runs[0].text_decoration_style, TextDecorationStyle::Wavy as u8);
    let ov_runs = paras.paragraph_runs_slice(text_override);
    assert_eq!(ov_runs[0].text_decoration_style, TextDecorationStyle::Dashed as u8);
    let _ = text_parent;

    // Skewed box bottom-left corner (lx=10, ly=80) shifts right by +80 -> surface (190, 180)
    // and outside untransformed box at (240, 180) (lx=60, ly=80 -> sx=240) MUST HIT!
    assert_eq!(scene.hit_test(&store, 240.0, 180.0), Some(skewed), "sheared overhang must hit");
    assert_eq!(scene.hit_test_painted(&store, 240.0, 180.0), Some(skewed), "painted sheared overhang must hit");
    // Unsheared bottom-left (110, 180) maps to lx = 10 - 80 = -70 -> MUST MISS!
    assert_ne!(scene.hit_test(&store, 110.0, 180.0), Some(skewed), "empty shear wedge must miss");
    assert_ne!(scene.hit_test_painted(&store, 110.0, 180.0), Some(skewed), "painted empty shear wedge must miss");

    // Zero-alloc steady-state hit_test guard on skewed node.
    let (_, stats) = measure_allocs(|| {
        for _ in 0..32 {
            assert_eq!(black_box(scene.hit_test(&store, 240.0, 180.0)), Some(skewed));
            assert_ne!(black_box(scene.hit_test(&store, 110.0, 180.0)), Some(skewed));
        }
    });
    assert_eq!(stats.allocs, 0, "skew hit_test must allocate 0 times, got {stats:?}");
}
