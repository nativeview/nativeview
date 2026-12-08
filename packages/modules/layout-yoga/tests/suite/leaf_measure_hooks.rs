//! End-to-end Yoga `LeafMeasureHook` tests: initial & incremental sizing, Taffy parity,
//! hoisted-overlay leaf preservation (P0-8), and leaf→container measure-hook cleanup (P2-6).

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_layout::{
    replaced_intrinsic_size, LaidOutScene, LeafMeasureContext, LeafMeasureHook, Size,
    TaffyStoreLayout,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    AlignItems, FlexDirection, Layout, Overlay, OverlayFlags, OverlayLayer, Position,
    register_core_tables,
};
use crate::require::require_yoga_or_skip;

#[derive(NvTable)]
#[nv_table(name = "test.yoga.replaced_leaf", storage = "sparse")]
struct YogaReplaced {
    #[effect(measure)]
    pub w: f32,
    #[effect(measure)]
    pub h: f32,
}

struct YogaReplacedHook;

impl LeafMeasureHook for YogaReplacedHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<YogaReplaced>(ctx.node)?;
        replaced_intrinsic_size(row.w(), row.h(), ctx.known_dimensions, ctx.aspect_ratio)
    }
}

#[test]
fn yoga_leaf_measure_hook_initial_incremental_hoisted_overlay_and_container_transition() {
    if !require_yoga_or_skip() {
        return;
    }
    register_core_tables();

    let vp = Viewport {
        width: 500.0,
        height: 400.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (leaf, overlay) = {
        let mut tx = store.tx();
        let leaf = tx.create();
        let overlay = tx.create();
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.set_children(leaf, &[overlay]);
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(500.0))
            .height(Length::points(400.0));
        // Definite width 100, auto height -> intrinsic 200x80 transfers to 100x40.
        tx.edit::<Layout>(leaf).width(Length::points(100.0));
        tx.edit::<YogaReplaced>(leaf).w(200.0).h(80.0);
        // Open top-layer overlay child of `leaf` — hoisted to root, so `leaf` stays a box leaf!
        tx.edit::<Layout>(overlay)
            .position(Position::Absolute)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<Overlay>(overlay)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
        (leaf, overlay)
    };

    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    taffy.register_measure_hook(YogaReplaced::slot(), Arc::new(YogaReplacedHook));
    taffy.commit_frame(&store, &changes);

    // 1. Register hook AFTER initial commit (exercises `reconcile_leaf_measure_hooks` with a
    //    hoisted overlay child — P0-8).
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);
    yoga.commit_frame(&store, &changes);
    yoga.register_measure_hook(YogaReplaced::slot(), Arc::new(YogaReplacedHook));
    yoga.commit_frame(&store, &ChangeSet::default());

    let tr = taffy.layout_of(leaf).expect("taffy rect");
    let yr = yoga.layout_of(leaf).expect("yoga rect");
    assert!((tr.width - 100.0).abs() < 0.01 && (tr.height - 40.0).abs() < 0.01, "tr={tr:?}");
    assert!((yr.width - 100.0).abs() < 0.01 && (yr.height - 40.0).abs() < 0.01, "yr={yr:?}");
    assert!(yoga.layout_engine().has_measure_hook_allocated(leaf));

    // 2. Incremental `#[effect(measure)]` update while overlay stays open/hoisted (exercises
    //    `sync_node_props` agreement on hoisted overlay — P0-8).
    {
        let mut tx = store.tx();
        tx.edit::<YogaReplaced>(leaf).w(200.0).h(120.0);
        tx.commit_into(&mut changes);
    }
    let t_out = taffy.commit_frame(&store, &changes);
    let y_out = yoga.commit_frame(&store, &changes);
    assert!(t_out.layout_ran && y_out.layout_ran);
    let tr2 = taffy.layout_of(leaf).expect("taffy rect 2");
    let yr2 = yoga.layout_of(leaf).expect("yoga rect 2");
    assert!((tr2.height - 60.0).abs() < 0.01, "tr2={tr2:?}");
    assert!((yr2.height - 60.0).abs() < 0.01, "yr2={yr2:?}");
    assert!(yoga.layout_engine().has_measure_hook_allocated(leaf));

    // 3. Leaf -> container transition (adding a real non-hoisted box child) MUST detach and free
    //    `YogaNodeEntry::measure_hook` (P2-6) and size from the child instead.
    let box_child = {
        let mut tx = store.tx();
        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::points(100.0))
            .height(Length::points(95.0));
        tx.set_children(leaf, &[overlay, c]);
        tx.commit_into(&mut changes);
        c
    };
    yoga.commit_frame(&store, &changes);
    assert!(
        !yoga.layout_engine().has_measure_hook_allocated(leaf),
        "leaf->container transition must free YogaNodeEntry::measure_hook"
    );
    let yr_container = yoga.layout_of(leaf).expect("container rect");
    assert!((yr_container.height - 95.0).abs() < 0.01, "yr_container={yr_container:?}");

    // 4. Container -> leaf transition (removing box_child, leaving only hoisted overlay) restores
    //    leaf measurement cleanly.
    {
        let mut tx = store.tx();
        tx.set_children(leaf, &[overlay]);
        tx.remove(box_child);
        tx.commit_into(&mut changes);
    }
    yoga.commit_frame(&store, &changes);
    assert!(yoga.layout_engine().has_measure_hook_allocated(leaf));
    let yr_restored = yoga.layout_of(leaf).expect("restored leaf rect");
    assert!((yr_restored.height - 60.0).abs() < 0.01, "yr_restored={yr_restored:?}");
    let schema = YogaReplaced { w: 1.0, h: 1.0 };
    assert!(schema.w > 0.0 && schema.h > 0.0);
}

#[test]
fn yoga_unregister_measure_hook_releases_arc_and_detaches_leaf() {
    if !require_yoga_or_skip() {
        return;
    }
    register_core_tables();

    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let leaf = {
        let mut tx = store.tx();
        let leaf = tx.create();
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(leaf).width(Length::points(120.0));
        tx.edit::<YogaReplaced>(leaf).w(120.0).h(48.0);
        tx.commit_into(&mut changes);
        leaf
    };

    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);
    let hook: Arc<dyn LeafMeasureHook> = Arc::new(YogaReplacedHook);
    let weak = Arc::downgrade(&hook);
    yoga.register_measure_hook(YogaReplaced::slot(), Arc::clone(&hook));
    drop(hook);
    yoga.commit_frame(&store, &changes);

    let r1 = yoga.layout_of(leaf).expect("leaf rect with hook");
    assert!((r1.height - 48.0).abs() < 0.01, "r1={r1:?}");
    assert!(yoga.layout_engine().has_measure_hook_allocated(leaf));
    assert!(weak.upgrade().is_some(), "hook Arc stays alive while registered");

    assert!(yoga.unregister_measure_hook(YogaReplaced::slot()));
    assert!(!yoga.unregister_measure_hook(YogaReplaced::slot()));
    assert!(weak.upgrade().is_none(), "unregister must release hook Arc cleanly");

    let out = yoga.commit_frame(&store, &ChangeSet::default());
    assert!(out.layout_ran, "unregister must dirty and relayout Yoga tree");
    assert!(
        !yoga.layout_engine().has_measure_hook_allocated(leaf),
        "unregister must detach and free YogaNodeEntry::measure_hook"
    );
    let r2 = yoga.layout_of(leaf).expect("leaf rect after unregister");
    assert_eq!(r2.height, 0.0, "unregistered leaf must collapse back to 0 height: {r2:?}");
}
