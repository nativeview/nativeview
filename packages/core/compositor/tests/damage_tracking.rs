//! Damage-rect tracking (`DamageRegion`, `DamageHistory`), `CountingAlloc == 0` steady-state
//! single-node damage + `replay_scene_into_clipped` verification, and 10k-node replay timing test.

use std::time::Instant;

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    replay_scene_into, replay_scene_into_clipped, CompositorScene, DamageHistory, DamageRegion,
    LocalPaintOp, ReplaySink, SceneDirtyKind, SceneSyncEnv, SyncCommitParams, MAX_DAMAGE_RECTS,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Overflow, Scroll, ScrollAxes, Visual};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[derive(Default)]
struct OpCounterSink {
    ops: usize,
    clip_depth: i32,
}

impl ReplaySink for OpCounterSink {
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn push_transform(&mut self, _: [f32; 6]) {}
    fn pop_transform(&mut self) {}
    fn push_clip(&mut self, _: LayoutRect, _: f32) {
        self.clip_depth += 1;
    }
    fn pop_clip(&mut self) {
        self.clip_depth -= 1;
    }
    fn paint_local_op(
        &mut self,
        _: &CompositorScene,
        _: LocalPaintOp,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
    ) {
        self.ops += 1;
    }
    fn paint_scrollbar_thumb(&mut self, _: LayoutRect, _: f32, _: ColorRgba) {
        self.ops += 1;
    }
    fn paint_backdrop(&mut self, _: LayoutRect, _: ColorRgba) {
        self.ops += 1;
    }
}

fn rect_covered_by_any(r: LayoutRect, rects: &[LayoutRect]) -> bool {
    rects.iter().any(|c| {
        c.x <= r.x + 1e-3
            && c.y <= r.y + 1e-3
            && (c.x + c.width) >= (r.x + r.width) - 1e-3
            && (c.y + c.height) >= (r.y + r.height) - 1e-3
    })
}

#[test]
fn damage_region_coalescing_and_never_under_damages() {
    let vp = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };

    let mut region = DamageRegion::empty();
    assert!(region.is_empty());
    assert!(region.bounding_rect().is_none());

    // Add 12 disjoint 10x10 rects; region must stay <= MAX_DAMAGE_RECTS and cover every rect.
    let mut added = Vec::new();
    for i in 0..12 {
        let r = LayoutRect {
            x: (i as f32) * 60.0 + 10.0,
            y: ((i % 4) as f32) * 150.0 + 10.0,
            width: 10.0,
            height: 10.0,
        };
        added.push(r);
        region.add_rect(r, vp);
    }
    assert!(!region.is_empty());
    assert!(region.len() <= MAX_DAMAGE_RECTS);
    for r in &added {
        assert!(
            rect_covered_by_any(*r, region.rects()),
            "rect {r:?} was not covered by {:?}",
            region.rects()
        );
    }

    // Non-finite rect falls back to full viewport damage.
    let mut nan_region = DamageRegion::empty();
    nan_region.add_rect(
        LayoutRect {
            x: f32::NAN,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
        vp,
    );
    assert!(nan_region.is_full());
    assert_eq!(nan_region.bounding_rect(), Some(vp));

    // Rect completely outside viewport is ignored.
    let mut offscreen = DamageRegion::empty();
    offscreen.add_rect(
        LayoutRect {
            x: 1500.0,
            y: 1500.0,
            width: 20.0,
            height: 20.0,
        },
        vp,
    );
    assert!(offscreen.is_empty());
}

#[test]
fn damage_history_buffer_age_ring() {
    let vp = LayoutRect {
        x: 0.0,
        y: 0.0,
        width: 800.0,
        height: 600.0,
    };
    let mut hist = DamageHistory::new();
    assert!(hist.damage_for_buffer_age(0, vp).is_full());
    assert!(hist.damage_for_buffer_age(1, vp).is_full());

    let rects = [
        LayoutRect { x: 10.0, y: 10.0, width: 20.0, height: 20.0 },
        LayoutRect { x: 100.0, y: 10.0, width: 20.0, height: 20.0 },
        LayoutRect { x: 200.0, y: 10.0, width: 20.0, height: 20.0 },
        LayoutRect { x: 300.0, y: 10.0, width: 20.0, height: 20.0 },
        LayoutRect { x: 400.0, y: 10.0, width: 20.0, height: 20.0 },
    ];
    for r in rects {
        let mut d = DamageRegion::empty();
        d.add_rect(r, vp);
        hist.push(d);
    }

    assert_eq!(hist.len(), 4);
    assert!(hist.damage_for_buffer_age(0, vp).is_full());
    assert!(hist.damage_for_buffer_age(5, vp).is_full());

    let age1 = hist.damage_for_buffer_age(1, vp);
    assert!(!age1.is_full());
    assert_eq!(age1.len(), 1);
    assert!(rect_covered_by_any(rects[4], age1.rects()));

    let age2 = hist.damage_for_buffer_age(2, vp);
    assert!(!age2.is_full());
    assert_eq!(age2.len(), 2);
    assert!(rect_covered_by_any(rects[3], age2.rects()));
    assert!(rect_covered_by_any(rects[4], age2.rects()));

    let age3 = hist.damage_for_buffer_age(3, vp);
    assert!(!age3.is_full());
    assert_eq!(age3.len(), 3);
    assert!(rect_covered_by_any(rects[2], age3.rects()));
    assert!(rect_covered_by_any(rects[3], age3.rects()));
    assert!(rect_covered_by_any(rects[4], age3.rects()));
}

#[test]
fn steady_state_single_node_damage_and_clipped_replay_zero_alloc() {
    // Positive control: prove CountingAlloc observes real heap allocations.
    let (_, probe) = measure_allocs(|| {
        let v: Vec<u8> = Vec::with_capacity(64);
        std::hint::black_box(v);
    });
    assert!(probe.allocs >= 1, "CountingAlloc positive control failed");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let viewport = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };

    let (cursor, other) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let cursor = tx.create();
        tx.edit::<Layout>(cursor)
            .width(Length::points(20.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(cursor)
            .background(Rgba::rgb(255, 255, 255));

        let other = tx.create();
        tx.edit::<Layout>(other)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(other)
            .background(Rgba::rgb(30, 64, 175));

        tx.set_children(NodeId::ROOT, &[cursor, other]);
        tx.commit_into(&mut changes);
        (cursor, other)
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let _ = scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    assert!(scene.last_damage().is_full(), "first sync must be full damage");

    // Warm up dirty paint + composite paths once so all scratch vecs have capacity.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(cursor).background(Rgba::rgb(0, 0, 0));
        tx.commit_into(&mut changes);
    }
    let outcome = layout_scene.commit_frame(&store, &changes);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let _ = scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: false,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    let mut sink = OpCounterSink::default();
    let bounds = scene.last_damage().bounding_rect().expect("damage rect");
    replay_scene_into_clipped(&scene, bounds, &mut sink);

    // Steady-state single-node paint + composite + clipped replay must allocate 0 bytes.
    let (_, stats) = measure_allocs(|| {
        for i in 0..16u8 {
            {
                let mut tx = store.tx();
                tx.edit::<Visual>(cursor).background(Rgba::rgb(i * 10, 200, 100));
                tx.commit_into(&mut changes);
            }
            let outcome = layout_scene.commit_frame(&store, &changes);
            let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
            let kind = scene.sync_commit(
                &env,
                SyncCommitParams {
                    changes: &changes,
                    viewport,
                    viewport_dirty: false,
                    layout_ran: outcome.layout_ran,
                    plugin_dirty_nodes: &[],
                    plugin_base_epoch_changed: false,
                },
                None,
            );
            assert_eq!(kind, SceneDirtyKind::PaintOnly);
            let dmg = scene.damage_for_buffer_age(1);
            assert!(!dmg.is_full() && !dmg.is_empty());
            sink.ops = 0;
            replay_scene_into_clipped(&scene, dmg.bounding_rect().unwrap(), &mut sink);
            assert_eq!(sink.clip_depth, 0);
            assert!(sink.ops >= 1);

            // Also verify O(1) short-circuit on empty intersection outside viewport.
            sink.ops = 0;
            replay_scene_into_clipped(
                &scene,
                LayoutRect { x: 9999.0, y: 9999.0, width: 10.0, height: 10.0 },
                &mut sink,
            );
            assert_eq!(sink.ops, 0);
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state single-node damage tracking + replay_scene_into_clipped must allocate 0 bytes, got {stats:?}"
    );
    let _ = other;
}

#[test]
fn ten_thousand_node_scene_single_edit_clipped_replay_vs_full() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let viewport = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };

    let (scroll_box, target_row) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(800.0))
            .height(Length::points(600.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        let scroll_box = tx.create();
        tx.edit::<Layout>(scroll_box)
            .width(Length::points(800.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroll_box)
            .overflow_y(Overflow::Scroll)
            .background(Rgba::rgb(20, 30, 48));
        tx.edit::<Scroll>(scroll_box).axes(ScrollAxes::Vertical);

        let mut rows = Vec::with_capacity(10_000);
        for i in 0..10_000u32 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .width(Length::points(780.0))
                .height(Length::points(20.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(row)
                .background(Rgba::rgb((i % 200) as u8, 40, 80));
            rows.push(row);
        }
        tx.set_children(scroll_box, &rows);
        tx.set_children(NodeId::ROOT, &[scroll_box]);
        tx.commit_into(&mut changes);
        (scroll_box, rows[5])
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(viewport);
    let outcome = layout_scene.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let _ = scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    // Mutate a single visible row (row #5).
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(target_row)
            .background(Rgba::rgb(255, 200, 0));
        tx.commit_into(&mut changes);
    }
    let outcome = layout_scene.commit_frame(&store, &changes);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    let kind = scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: false,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    assert_eq!(kind, SceneDirtyKind::PaintOnly);
    let dmg = scene.damage_for_buffer_age(1);
    assert!(!dmg.is_full() && !dmg.is_empty());
    let dmg_bounds = dmg.bounding_rect().unwrap();

    let mut full_sink = OpCounterSink::default();
    let t0 = Instant::now();
    for _ in 0..200 {
        full_sink.ops = 0;
        replay_scene_into(&scene, &mut full_sink);
    }
    let full_us = t0.elapsed().as_micros();

    let mut clip_sink = OpCounterSink::default();
    let t1 = Instant::now();
    for _ in 0..200 {
        clip_sink.ops = 0;
        replay_scene_into_clipped(&scene, dmg_bounds, &mut clip_sink);
    }
    let clip_us = t1.elapsed().as_micros();

    eprintln!(
        "[10k-node replay x200] full: {} ops ({} us) | clipped: {} ops ({} us)",
        full_sink.ops, full_us, clip_sink.ops, clip_us
    );
    assert!(
        clip_sink.ops < full_sink.ops / 4,
        "clipped replay should emit far fewer ops than full viewport ({} vs {})",
        clip_sink.ops,
        full_sink.ops
    );
    let _ = scroll_box;
}
