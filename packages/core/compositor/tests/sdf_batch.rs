//! Zero-allocation `SdfBatchSink` tests: `CountingAlloc == 0` on 10,000-box scenes via
//! `replay_scene_into` and `replay_scene_into_clipped`, plus clip/opacity/transform/shadow/border
//! semantics.

use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    CompositorScene, LocalPaintOp, ReplaySink, SDF_KIND_RECT, SDF_KIND_SHADOW, SceneSyncEnv,
    SdfBatchSink, SdfQuadInstance, SyncCommitParams, UNCLIPPED_RECT, replay_scene_into,
    replay_scene_into_clipped,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, FlexWrap, Layout, Overflow, Visual};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

fn build_10k_box_scene() -> (NodeStore, LaidOutScene<TaffyStoreLayout>, CompositorScene, Viewport) {
    let viewport = Viewport {
        width: 1000.0,
        height: 1000.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1000.0))
            .height(Length::points(1000.0))
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));

        // 100x100 grid of 10x10px boxes = 10,000 visible boxes inside the 1000x1000 viewport.
        let mut children = Vec::with_capacity(10_000);
        for i in 0..10_000u32 {
            let child = tx.create();
            tx.edit::<Layout>(child)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            let r = ((i * 37) & 0xFF) as u8;
            let g = ((i * 73) & 0xFF) as u8;
            let b = ((i * 109) & 0xFF) as u8;
            tx.edit::<Visual>(child)
                .background(Rgba::rgb(r, g, b))
                .border_radius(2.0);
            children.push(child);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
    }

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(viewport);
    layout.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
    (store, layout, scene, viewport)
}

#[test]
fn sdf_batch_10k_boxes_zero_alloc_full_and_clipped() {
    // Positive control: prove CountingAlloc observes real heap allocations via Box::new.
    let (_, probe) = measure_allocs(|| {
        let boxed = Box::new([42u64; 16]);
        std::hint::black_box(boxed);
    });
    assert!(
        probe.allocs >= 1 && probe.bytes >= 128,
        "CountingAlloc positive control failed: {probe:?}"
    );

    let (_store, _layout, scene, _viewport) = build_10k_box_scene();

    // Warm up the sink so its backing Vec has sufficient capacity.
    let mut sink = SdfBatchSink::with_capacity(10_016);
    replay_scene_into(&scene, &mut sink);
    assert_eq!(sink.unsupported_ops(), 0);
    assert_eq!(
        sink.instances().len(),
        10_001,
        "root + 10,000 child boxes should produce 10,001 SDF quads"
    );

    // Steady-state full 10k-box replay must allocate 0 bytes.
    let (_, full_allocs) = measure_allocs(|| {
        sink.clear();
        replay_scene_into(&scene, &mut sink);
    });
    assert_eq!(
        full_allocs.allocs, 0,
        "warm replay_scene_into into SdfBatchSink allocated: {full_allocs:?}"
    );
    assert_eq!(full_allocs.bytes, 0);
    assert_eq!(sink.instances().len(), 10_001);

    // Steady-state damage-clipped replay (single 10x10 box damage rect) must allocate 0 bytes.
    let damage = LayoutRect {
        x: 50.0,
        y: 50.0,
        width: 10.0,
        height: 10.0,
    };
    let (_, clipped_allocs) = measure_allocs(|| {
        sink.clear();
        replay_scene_into_clipped(&scene, damage, &mut sink);
    });
    assert_eq!(
        clipped_allocs.allocs, 0,
        "warm replay_scene_into_clipped into SdfBatchSink allocated: {clipped_allocs:?}"
    );
    assert_eq!(clipped_allocs.bytes, 0);
    assert!(
        !sink.instances().is_empty() && sink.instances().len() < 16,
        "damage-clipped replay should emit only overlapping quads, got {}",
        sink.instances().len()
    );
}

#[test]
fn sdf_batch_clips_opacity_transforms_borders_shadows_and_unsupported() {
    let mut sink = SdfBatchSink::new();
    let empty_scene = CompositorScene::new();

    // 1. Backdrop scrim
    sink.paint_backdrop(
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 240.0,
        },
        ColorRgba::rgba(0, 0, 0, 128),
    );
    assert_eq!(sink.instances().len(), 1);
    assert_eq!(sink.instances()[0].clip_rect, UNCLIPPED_RECT);
    assert_eq!(sink.instances()[0].params[2], SDF_KIND_RECT);

    // 2. Nested clip intersection + opacity multiplication + pure translation
    sink.push_clip(
        LayoutRect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 80.0,
        },
        0.0,
    );
    sink.push_clip(
        LayoutRect {
            x: 30.0,
            y: 10.0,
            width: 120.0,
            height: 50.0,
        },
        0.0,
    );
    sink.push_opacity(0.5);
    sink.push_opacity(0.5);
    sink.push_transform([1.0, 0.0, 0.0, 1.0, 5.0, -3.0]);

    sink.paint_local_op(
        &empty_scene,
        LocalPaintOp::FillRoundedRect {
            local_rect: LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 30.0,
            },
            radius: 6.0,
            color: ColorRgba::rgba(255, 0, 0, 255),
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
        },
        20.0,
        30.0,
        40.0,
        30.0,
    );

    let q = sink.instances()[1];
    assert_eq!(q.bounds, [25.0, 27.0, 40.0, 30.0]);
    assert_eq!(q.clip_rect, [30.0, 20.0, 110.0, 60.0]);
    assert_eq!(q.radii, [6.0; 4]);
    assert!((q.fill_rgba[3] - 0.25).abs() < 1e-5);

    // 3. Border stroke + drop shadow
    sink.paint_local_op(
        &empty_scene,
        LocalPaintOp::StrokeRoundedRect {
            local_rect: LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 30.0,
            },
            radius: 6.0,
            width: 2.0,
            color: ColorRgba::rgba(0, 255, 0, 255),
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            border_style: nativeview_tables::tables::BorderStyle::Solid,
        },
        20.0,
        30.0,
        40.0,
        30.0,
    );
    let bq = sink.instances()[2];
    assert_eq!(bq.params[0], 2.0);
    assert_eq!(bq.params[2], SDF_KIND_RECT);
    assert!((bq.border_rgba[3] - 0.25).abs() < 1e-5);

    sink.paint_local_op(
        &empty_scene,
        LocalPaintOp::DrawShadow {
            radius: 8.0,
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 12.0,
            spread_radius: 2.0,
            color: ColorRgba::rgba(0, 0, 0, 200),
            border_width: 0.0,
            inset: false,
            corner_curve: nativeview_tables::tables::CornerCurve::Circular,
        },
        20.0,
        30.0,
        40.0,
        30.0,
    );
    let sq = sink.instances()[3];
    assert_eq!(sq.bounds, [23.0, 29.0, 44.0, 34.0]);
    assert_eq!(sq.radii, [10.0; 4]);
    assert_eq!(sq.params[1], 12.0);
    assert_eq!(sq.params[2], SDF_KIND_SHADOW);

    // 4. Non-axis-aligned transform & unsupported text op increment unsupported_ops cleanly
    assert_eq!(sink.unsupported_ops(), 0);
    sink.push_transform([0.707, 0.707, -0.707, 0.707, 0.0, 0.0]);
    sink.paint_local_op(
        &empty_scene,
        LocalPaintOp::DrawText {
            local_rect: LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 12.0,
            },
            str_off: 0,
            str_len: 0,
            font_size: 12.0,
            font_weight: 400,
            text_align: nativeview_tables::tables::TextAlign::Left,
            color: ColorRgba::WHITE,
        },
        0.0,
        0.0,
        20.0,
        12.0,
    );
    sink.pop_transform();
    sink.pop_transform();
    sink.pop_opacity();
    sink.pop_opacity();
    sink.pop_clip();
    sink.pop_clip();

    assert_eq!(sink.unsupported_ops(), 2);
    assert_eq!(core::mem::size_of::<SdfQuadInstance>(), 96);
}

#[test]
fn sdf_batch_scene_overflow_clip_propagates_to_child_quads() {
    let viewport = Viewport {
        width: 200.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        let parent = tx.create();
        tx.edit::<Layout>(parent)
            .width(Length::points(80.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(parent)
            .background(Rgba::rgb(30, 30, 30))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        let child = tx.create();
        tx.edit::<Layout>(child)
            .width(Length::points(140.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(child).background(Rgba::rgb(255, 0, 0));
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[child]);
        tx.commit_into(&mut changes);
    }

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(viewport);
    layout.commit_frame(&store, &changes);

    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: true,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let mut sink = SdfBatchSink::new();
    replay_scene_into(&scene, &mut sink);
    assert_eq!(sink.instances().len(), 2);
    assert_eq!(sink.instances()[0].clip_rect, UNCLIPPED_RECT);
    assert_eq!(sink.instances()[1].clip_rect, [0.0, 0.0, 80.0, 60.0]);
}
