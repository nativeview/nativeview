//! Positive-controlled `CountingAlloc` zero-allocation guards for ABI v9 top-layer portal
//! layout, overlay reconciliation on scroll/transform, stacking plan rebuild, and hit-testing.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use std::hint::black_box;

use nve_abi::InteractionEvent;
use nve_engine::Viewport;
use nve_layout::{LaidOutScene, SceneStackingStyleSource, StackingPlan, TaffyStoreLayout};
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{
    DebugId, Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Scroll,
    ScrollAxes, Transform, Visual, core_realization_order,
};

use counting_alloc::{assert_counts_only_this_thread, count_allocs};

const VP: Viewport = Viewport {
    width: 800.0,
    height: 600.0,
    scale_factor: 1.0,
};

#[test]
fn top_layer_overlay_reconcile_stacking_and_hit_test_are_zero_alloc() {
    assert_counts_only_this_thread();

    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (scroller, anchor, popover, modal) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(VP.width))
            .height(Length::points(VP.height));

        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(400.0))
            .height(Length::points(240.0));
        tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(scroller)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Scroll);

        let spacer = tx.create();
        tx.edit::<Layout>(spacer)
            .width(Length::points(400.0))
            .height(Length::points(800.0));

        let anchor = tx.create();
        tx.edit::<Layout>(anchor)
            .width(Length::points(120.0))
            .height(Length::points(36.0))
            .inset_top(Length::points(120.0))
            .inset_left(Length::points(40.0));
        tx.edit::<DebugId>(anchor).id("portal-anchor");
        tx.edit::<Transform>(anchor).translate_x(0.0);

        let popover = tx.create();
        tx.edit::<Layout>(popover)
            .width(Length::points(180.0))
            .height(Length::points(80.0));
        tx.edit::<Overlay>(popover)
            .layer(OverlayLayer::Popover)
            .anchor_id("portal-anchor")
            .options(
                OverlayFlags::OPEN
                    | OverlayFlags::LIGHT_DISMISS
                    | OverlayFlags::FLIP
                    | OverlayFlags::SHIFT,
            );
        tx.edit::<Interaction>(popover)
            .listen(InteractionEvent::Press);

        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(260.0))
            .height(Length::points(140.0));
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.edit::<Interaction>(modal)
            .listen(InteractionEvent::Press);

        tx.set_children(spacer, &[anchor, popover, modal]);
        tx.set_children(scroller, &[spacer]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, anchor, popover, modal)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(VP);
    scene.commit_frame(&store, &changes);
    assert_eq!(scene.open_overlays().len(), 2);

    // Warm StackingPlan + scroll/reconcile/hit-test scratch buffers.
    let mut plan = StackingPlan::default();
    for step in 0..4u32 {
        let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, (step as f32) * 12.0);
        let mut tx = store.tx();
        tx.edit::<Transform>(anchor)
            .translate_x((step as f32) * 4.0);
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        let style_src = SceneStackingStyleSource {
            interaction: scene.interaction_tracker(),
            resolve_transform: |_, tf| tf,
        };
        plan.build(&store, scene.open_overlays(), &style_src);
        let _ = scene.hit_test(&store, 400.0, 300.0);
    }

    // Steady-state scroll + transform + overlay reconcile + StackingPlan + hit_test: 0 heap allocs!
    let (hits, allocs) = count_allocs(|| {
        let mut hit_count = 0usize;
        for step in 0..50u32 {
            let y = ((step % 10) as f32) * 16.0;
            let _ = scene.set_scroll_offset_clamped(&store, scroller, 0.0, y);
            {
                let mut tx = store.tx();
                tx.edit::<Transform>(anchor)
                    .translate_x(((step % 8) as f32) * 3.0);
                tx.commit_into(&mut changes);
            }
            scene.commit_frame(&store, &changes);
            assert!(scene.resolved_overlay(popover).is_some());
            assert!(scene.resolved_overlay(modal).is_some());
            let style_src = SceneStackingStyleSource {
                interaction: scene.interaction_tracker(),
                resolve_transform: |_, tf| tf,
            };
            plan.build(&store, scene.open_overlays(), &style_src);
            if black_box(scene.hit_test(&store, 400.0, 300.0)).is_some() {
                hit_count += 1;
            }
            black_box(scene.hit_test(&store, 10.0, 10.0));
        }
        hit_count
    });

    assert_eq!(hits, 50, "modal center hit_test must succeed on every step");
    assert_eq!(
        allocs, 0,
        "steady-state scroll + transform + overlay reconcile + StackingPlan + hit_test must allocate 0 bytes, got {allocs}"
    );
}
