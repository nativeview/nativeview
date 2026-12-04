//! Positive-controlled `CountingAlloc` zero-allocation guard for `NvSceneView::overlays` and
//! `NvSceneView::facts` publication (read back through `SceneReadGuard::fact`) and top-layer
//! `hit_test` inside `SurfaceRuntime`.

nativeview_test_support::install_counting_allocator!();

use std::hint::black_box;

use nativeview_abi::{InteractionEvent, SceneFact, NV_TOP_LAYER_STATE_HOISTED};
use nativeview_engine::Viewport;
use nv_runtime::RuntimeBuilder;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Visual,
    core_realization_order,
};

use nativeview_test_support::count_allocs;

#[test]
fn runtime_overlay_publish_and_hit_test_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Vec::<u64>::with_capacity(32)));
    assert!(
        probe >= 1,
        "CountingAlloc positive probe must record heap allocs"
    );

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let overlay_node = {
        let mut tx = store.tx();
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);

        let ov = tx.create();
        tx.edit::<Layout>(ov)
            .width(Length::points(240.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(ov).background(Rgba::rgb(30, 41, 59));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Modal)
            .options(
                OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM | OverlayFlags::LIGHT_DISMISS,
            );
        tx.edit::<Interaction>(ov).listen(InteractionEvent::Press);

        tx.set_children(card, &[ov]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        ov
    };

    let mut enc = WireEncoder::default();
    let mut init_frame = Vec::new();
    enc.encode(&store, &changes, &mut init_frame);

    let mut delta_a = Vec::new();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(overlay_node).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    enc.encode(&store, &changes, &mut delta_a);

    let mut delta_b = Vec::new();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(overlay_node).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    enc.encode(&store, &changes, &mut delta_b);

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        })
        .build();
    rt.submit_nv02(&init_frame).expect("submit init");

    // Warm initial publication & buffers.
    for i in 0..4usize {
        let payload = if i % 2 == 0 { &delta_a } else { &delta_b };
        rt.submit_nv02(payload).expect("warm submit");
        let guard = rt.acquire_scene().expect("warm acquire");
        assert_eq!(guard.view().overlay_count, 1);
        drop(guard);
        let _ = rt.hit_test(400.0, 300.0);
        let _ = rt.hit_test(10.0, 10.0);
    }

    let (published, allocs) = count_allocs(|| {
        let mut count = 0usize;
        for i in 0..40usize {
            let payload = if i % 2 == 0 { &delta_a } else { &delta_b };
            rt.submit_nv02(payload).expect("steady submit");
            let guard = rt.acquire_scene().expect("acquire");
            assert_eq!(guard.view().overlay_count, 1);
            black_box(guard.view().frame_id);
            // Scene facts publish with every frame and read back through the validating reader.
            let facts = guard.facts().expect("valid fact table");
            assert_eq!(facts.bytes(SceneFact::TopLayerStates)[overlay_node.index()], NV_TOP_LAYER_STATE_HOISTED);
            black_box((
                facts.bytes(SceneFact::BoxKinds).len(),
                facts.bytes(SceneFact::Focusable).len(),
                facts.node(SceneFact::CloseTarget),
                facts.node(SceneFact::TopmostModal),
            ));
            drop(guard);
            let hit_center = rt.hit_test(400.0, 300.0).expect("hit center");
            let hit_bg = rt.hit_test(10.0, 10.0).expect("hit backdrop");
            assert_eq!(hit_center, Some(overlay_node));
            assert!(hit_bg.is_none());
            count += 1;
        }
        count
    });

    assert_eq!(published, 40);
    assert_eq!(
        allocs, 0,
        "steady-state SurfaceRuntime overlay publish + hit_test must make 0 heap allocs, got {allocs}"
    );
}
