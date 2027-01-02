use nativeview_compositor::{CompositorFrameHook, NodeTargets};
use nativeview_engine::snapshots::VisualSnapshot;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::transform::Transform2D;

use super::MotionDriver;
use crate::projection::{write_layout_projection, LayoutAnimMode, LayoutProjection};

#[test]
fn motion_driver_has_any_overrides_tracks_non_promoted_projection_poses() {
    let driver = moved_driver(MotionDriver::new());
    assert!(driver.inner.projection_ref().has_poses());
    assert!(driver.has_any_overrides());
}

#[test]
fn adaptive_duration_survives_driver_reset_with_and_without_linked_values() {
    let timing = crate::AdaptiveDurationSpec { min_ms: nativeview_abi::DurationMs(111), max_ms: nativeview_abi::DurationMs(111), ..crate::AdaptiveDurationSpec::PROJECTION };
    for mut driver in [MotionDriver::new(), MotionDriver::with_motion_values(crate::MotionValues::new())] {
        driver.set_adaptive_duration(Some(timing));
        driver.reset();
        let driver = moved_driver(driver);
        assert_eq!(driver.inner.projection_ref().remaining_s(), 0.111);
    }
}

fn moved_driver(mut driver: MotionDriver) -> MotionDriver {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        write_layout_projection(
            &mut tx,
            n,
            Some(LayoutProjection::new(LayoutAnimMode::Bounds)),
        );
        tx.commit_into(&mut changes);
        n
    };

    let targets = |_: NodeId| NodeTargets {
        visual: VisualSnapshot::default(),
        transform: Transform2D::IDENTITY,
        border_shape: nativeview_store::ResourceId::NONE,
        filter: nativeview_store::ResourceId::NONE,
        backdrop_filter: nativeview_store::ResourceId::NONE,
    };
    driver.after_commit(&store, &changes, &targets);

    let rect_at = |x: f32| LayoutRect { x, y: 0.0, width: 100.0, height: 50.0 };
    let no_scroll = |_: NodeId| None;
    let (mut c_dirty, mut p_dirty) = (Vec::new(), Vec::new());

    driver.after_layout(
        &store,
        &|id| {
            (id == node)
                .then_some(rect_at(0.0))
                .or(Some(LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }))
        },
        &no_scroll,
        false,
        &mut c_dirty,
        &mut p_dirty,
    );
    assert!(!driver.has_top_layer_promotions());
    assert!(!driver.inner.projection_ref().has_poses());
    assert!(!driver.has_any_overrides());
    let ep_before = driver.overrides_epoch();

    c_dirty.clear();
    p_dirty.clear();
    driver.after_layout(
        &store,
        &|id| {
            (id == node)
                .then_some(rect_at(200.0))
                .or(Some(LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }))
        },
        &no_scroll,
        false,
        &mut c_dirty,
        &mut p_dirty,
    );
    assert!(!driver.has_top_layer_promotions(), "plain FLIP pose is not top-layer promoted");
    assert!(driver.overrides_epoch().zip(ep_before).is_some_and(|(after, before)| after > before));
    driver
}

#[test]
fn transform_only_commit_refreshes_scroll_driven_origin_without_relayout() {
    use nativeview_abi::{FlexDirection, SurfaceId};
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, Scroll, ScrollAxes, Transform};

    use crate::{
        write_scroll_animations, ScrollAnimationSpec, ScrollDrivenProperty,
        ScrollTimelineSource,
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, hero) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(100.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let hero = tx.create();
        tx.edit::<Layout>(hero).width(Length::points(200.0)).height(Length::points(100.0)).flex_shrink(0.0);
        tx.edit::<Transform>(hero).origin_x(0.1).origin_y(0.2);
        write_scroll_animations(
            &mut tx,
            hero,
            &[ScrollAnimationSpec::from_to(
                ScrollDrivenProperty::RotateDeg,
                ScrollTimelineSource::nearest_scroll(false),
                0.0,
                90.0,
            )],
        );
        let tail = tx.create();
        tx.edit::<Layout>(tail).width(Length::points(200.0)).height(Length::points(200.0)).flex_shrink(0.0);
        tx.set_children(sc, &[hero, tail]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, hero)
    };

    let mut skia = SkiaBackend::new();
    skia.register_frame_hook(MotionDriver::new());
    skia.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 });
    skia.commit(&store, &changes).expect("initial commit");
    skia.set_scroll_offset(&store, scroller, 0.0, 100.0);
    let tf0 = skia.animated_transform(&store, hero).expect("scroll transform");
    assert!((tf0.rotate_deg - 45.0).abs() < 1e-2);
    assert!((tf0.origin_x - 0.1).abs() < 1e-4 && (tf0.origin_y - 0.2).abs() < 1e-4);

    // Transform-only commit (no layout pass): origin_x/origin_y must refresh immediately!
    let layout_syncs_before = skia.scene().stats().layout_tree_syncs;
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(hero).origin_x(0.8).origin_y(0.9);
        tx.commit_into(&mut changes);
    }
    skia.commit(&store, &changes).expect("transform-only commit");
    assert_eq!(skia.scene().stats().layout_tree_syncs, layout_syncs_before, "no relayout");
    let tf1 = skia.animated_transform(&store, hero).expect("updated scroll transform");
    assert!((tf1.rotate_deg - 45.0).abs() < 1e-2);
    assert!(
        (tf1.origin_x - 0.8).abs() < 1e-4 && (tf1.origin_y - 0.9).abs() < 1e-4,
        "Transform-only commit must refresh scroll_origin without relayout: {tf1:?}"
    );
}
