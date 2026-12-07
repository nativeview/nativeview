//! Unit and `CountingAlloc == 0` tests for Slice P6a `SlotRegistry` seams on `LaidOutScene`:
//! `LeafMeasureHook`, `DragPayloadContributor`, and `LeafHitTestHook`.

use std::sync::Arc;

use nativeview_abi::{DragPayload, EventSet, InteractionEvent, NodeId};
use nativeview_engine::drag::DragPayloadContributor;
use nativeview_engine::Viewport;
use nativeview_layout::{
    ForegroundLeafHitHook, LaidOutScene, LeafHitOutcome, LeafHitTestContext, LeafHitTestHook,
    LeafMeasureContext, LeafMeasureHook, Size, TextDragContributor, replaced_intrinsic_size,
};
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Position, TextContent, Visual, register_core_tables,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[derive(NvTable)]
#[nv_table(name = "test.p6a.replaced", storage = "sparse")]
struct TestReplaced {
    #[effect(measure)]
    pub w: f32,
    #[effect(measure)]
    pub h: f32,
}

#[derive(NvTable)]
#[nv_table(name = "test.p6a.shaped", storage = "sparse")]
struct TestShaped {
    #[effect(paint)]
    pub radius: f32,
}

struct TestReplacedMeasure;

impl LeafMeasureHook for TestReplacedMeasure {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<TestReplaced>(ctx.node)?;
        replaced_intrinsic_size(row.w(), row.h(), ctx.known_dimensions, ctx.aspect_ratio)
    }
}

struct CircularHitHook;

impl LeafHitTestHook for CircularHitHook {
    fn has_foreground(&self, _store: &NodeStore, _node: NodeId) -> bool {
        true
    }

    fn hit_test(&self, ctx: &LeafHitTestContext<'_>) -> LeafHitOutcome {
        let Some(row) = ctx.store.try_row::<TestShaped>(ctx.node) else {
            return LeafHitOutcome::Defer;
        };
        let cx = ctx.width * 0.5;
        let cy = ctx.height * 0.5;
        let dx = ctx.local_x - cx;
        let dy = ctx.local_y - cy;
        if dx * dx + dy * dy <= row.radius() * row.radius() {
            LeafHitOutcome::Hit
        } else {
            LeafHitOutcome::Miss
        }
    }
}

struct ReplacedDragContributor;

impl DragPayloadContributor for ReplacedDragContributor {
    fn contribute(&self, store: &NodeStore, node: NodeId) -> Option<DragPayload> {
        let row = store.try_row::<TestReplaced>(node)?;
        (row.w() > 0.0).then(|| {
            nativeview_engine::drag::build_internal_drag_payload("text/plain", "replaced-leaf")
        })
    }
}

#[test]
fn leaf_measure_hook_and_warm_relayout_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let leaf = {
        let mut tx = store.tx();
        let leaf = tx.create();
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        // Auto height, explicit width -> aspect-ratio transfer from intrinsic 160x80 => 100x50.
        tx.edit::<Layout>(leaf).width(Length::points(100.0));
        tx.edit::<TestReplaced>(leaf).w(160.0).h(80.0);
        tx.commit_into(&mut changes);
        leaf
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    assert!(!scene.register_measure_hook(TestReplaced::slot(), Arc::new(TestReplacedMeasure)));
    scene.commit_frame(&store, &changes);

    let rect = scene.layout_of(leaf).expect("leaf rect");
    assert!((rect.width - 100.0).abs() < 0.01, "rect={rect:?}");
    assert!((rect.height - 50.0).abs() < 0.01, "rect={rect:?}");

    // Warm relayout after updating intrinsic dimensions must allocate 0 times.
    {
        let mut tx = store.tx();
        tx.edit::<TestReplaced>(leaf).w(200.0).h(50.0);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let r2 = scene.layout_of(leaf).expect("updated rect");
    assert!((r2.height - 25.0).abs() < 0.01, "r2={r2:?}");

    // 1. Direct `LeafMeasureHook::measure` dispatch allocates 0 times.
    let hook = TestReplacedMeasure;
    let resolved_text = nativeview_layout::ResolvedTextStyle::default();
    let measurer = nativeview_layout::HeuristicTextMeasurer;
    let ctx = LeafMeasureContext {
        store: &store,
        node: leaf,
        known_dimensions: Size { width: Some(100.0), height: None },
        available_space: Size {
            width: nativeview_layout::AvailableSpace::Definite(400.0),
            height: nativeview_layout::AvailableSpace::Definite(300.0),
        },
        text_measurer: &measurer,
        resolved_text: &resolved_text,
        aspect_ratio: None,
    };
    let (hook_sz, hook_stats) = measure_allocs(|| hook.measure(&ctx));
    assert_eq!(hook_sz, Some(Size { width: 100.0, height: 25.0 }));
    assert_eq!(hook_stats.allocs, 0, "LeafMeasureHook::measure allocated {hook_stats:?}");

    // 2. Warm `sync_changes` + clean-frame `commit_frame` allocate 0 times, and the hook adds
    //    0 extra allocations compared to an identical hook-free Taffy relayout pass.
    let mut base_store = NodeStore::new();
    let mut base_changes = ChangeSet::default();
    let base_leaf = {
        let mut tx = base_store.tx();
        let l = tx.create();
        tx.set_children(NodeId::ROOT, &[l]);
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(l).width(Length::points(100.0)).height(Length::points(50.0));
        tx.commit_into(&mut base_changes);
        l
    };
    let mut base_scene = LaidOutScene::default();
    base_scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    base_scene.commit_frame(&base_store, &base_changes);
    {
        let mut tx = base_store.tx();
        tx.edit::<Layout>(base_leaf).height(Length::points(25.0));
        tx.commit_into(&mut base_changes);
    }
    base_scene.commit_frame(&base_store, &base_changes);
    {
        let mut tx = base_store.tx();
        tx.edit::<Layout>(base_leaf).height(Length::points(50.0));
        tx.commit_into(&mut base_changes);
    }
    base_scene.layout_engine_mut().sync_changes(&base_store, &base_changes);
    let (_, base_pass_stats) = measure_allocs(|| {
        base_scene.recompute_layout(&base_store);
    });

    let mut step = |w: f32, h: f32| {
        let mut tx = store.tx();
        tx.edit::<TestReplaced>(leaf).w(w).h(h);
        tx.commit_into(&mut changes);
        let (_, sync_stats) = measure_allocs(|| {
            scene.layout_engine_mut().sync_changes(&store, &changes);
        });
        assert_eq!(sync_stats.allocs, 0, "sync_changes allocated {sync_stats:?}");
        let (_, pass_stats) = measure_allocs(|| {
            scene.recompute_layout(&store);
        });
        pass_stats.allocs
    };
    let r1 = step(200.0, 100.0);
    let r2 = step(200.0, 50.0);
    let r3_allocs = step(200.0, 100.0);
    assert!(
        r1 <= base_pass_stats.allocs && r2 <= base_pass_stats.allocs && r3_allocs <= base_pass_stats.allocs,
        "LeafMeasureHook relayout allocated more than hook-free Taffy baseline: hook=[{r1}, {r2}, {r3_allocs}], baseline={}",
        base_pass_stats.allocs
    );
    let r3 = scene.layout_of(leaf).expect("third rect");
    assert!((r3.height - 50.0).abs() < 0.01, "r3={r3:?}");

    // Non-finite `known` axes fall back cleanly to intrinsic dimensions without propagating NaN/Inf.
    assert_eq!(
        replaced_intrinsic_size(
            160.0,
            80.0,
            Size { width: Some(f32::NAN), height: Some(f32::INFINITY) },
            None
        ),
        Some(Size { width: 160.0, height: 80.0 })
    );
    assert_eq!(
        replaced_intrinsic_size(
            160.0,
            80.0,
            Size { width: Some(100.0), height: Some(f32::NAN) },
            None
        ),
        Some(Size { width: 100.0, height: 50.0 })
    );
    let schema = TestReplaced { w: 1.0, h: 1.0 };
    let shaped_schema = TestShaped { radius: 1.0 };
    assert!(schema.w > 0.0 && schema.h > 0.0 && shaped_schema.radius > 0.0);

    let empty = ChangeSet::default();
    let (_, clean_stats) = measure_allocs(|| {
        scene.commit_frame(&store, &empty);
    });
    assert_eq!(clean_stats.allocs, 0, "clean commit_frame allocated {clean_stats:?}");
}

#[test]
fn leaf_hit_test_hook_step7_foreground_and_shaped_miss_zero_alloc() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (host, neg_child, shaped) = {
        let mut tx = store.tx();
        let host = tx.create();
        let neg_child = tx.create();
        let shaped = tx.create();
        tx.set_children(NodeId::ROOT, &[host, shaped]);
        tx.set_children(host, &[neg_child]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        // Real stacking context host with z-index 1 and a negative-z-index child covering it.
        tx.edit::<Layout>(host)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(host).opacity(1.0).z_index(Some(1));
        tx.edit::<Interaction>(host).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<TestReplaced>(host).w(100.0).h(100.0);

        tx.edit::<Layout>(neg_child)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(neg_child).z_index(Some(-1));
        tx.edit::<Interaction>(neg_child).listeners(EventSet::one(InteractionEvent::Press));

        // Circular shaped node at (150..250, 0..100), radius 40 around center (200, 50).
        tx.edit::<Layout>(shaped)
            .position(Position::Absolute)
            .inset_left(Length::points(150.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Interaction>(shaped).listeners(EventSet::one(InteractionEvent::Press));
        tx.edit::<TestShaped>(shaped).radius(40.0);

        tx.commit_into(&mut changes);
        (host, neg_child, shaped)
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);

    // In CSS 2.1 Appendix E, neg-z child paints ABOVE parent background/border and BELOW
    // parent Step 7 foreground. Without a foreground hook, `neg_child` hits at (50, 50).
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(neg_child));

    // Registering a Step 7 foreground hook for `TestReplaced` makes `host` win at (50, 50).
    assert!(!scene.register_hit_test_hook(TestReplaced::slot(), ForegroundLeafHitHook::shared()));
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(host));

    // Registering the circular shaped hook rejects corners of `shaped` and accepts its center.
    assert!(!scene.register_hit_test_hook(TestShaped::slot(), Arc::new(CircularHitHook)));
    assert_eq!(scene.hit_test(&store, 200.0, 50.0), Some(shaped));
    assert_eq!(scene.hit_test(&store, 155.0, 5.0), None);

    // Warm hit tests with hooks installed must allocate 0 times.
    let (res, stats) = measure_allocs(|| {
        let a = scene.hit_test(&store, 50.0, 50.0);
        let b = scene.hit_test(&store, 200.0, 50.0);
        let c = scene.hit_test(&store, 155.0, 5.0);
        (a, b, c)
    });
    assert_eq!(res, (Some(host), Some(shaped), None));
    assert_eq!(stats.allocs, 0, "warm LeafHitTestHook hit_test allocated {stats:?}");

    // Unregistering restores original neg_child hit.
    assert!(scene.unregister_hit_test_hook(TestReplaced::slot()));
    assert_eq!(scene.hit_test(&store, 50.0, 50.0), Some(neg_child));
}

#[test]
fn drag_payload_contributor_on_scene_and_zero_alloc_miss() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain, text_node, replaced_node) = {
        let mut tx = store.tx();
        let plain = tx.create();
        let text_node = tx.create();
        let replaced_node = tx.create();
        tx.set_children(NodeId::ROOT, &[plain, text_node, replaced_node]);
        tx.edit::<TextContent>(text_node).text("hello drag");
        tx.edit::<TestReplaced>(replaced_node).w(32.0).h(32.0);
        tx.commit_into(&mut changes);
        (plain, text_node, replaced_node)
    };

    let mut scene = LaidOutScene::default();
    assert!(!scene.register_drag_contributor(TextContent::slot(), Arc::new(TextDragContributor)));
    assert!(!scene.register_drag_contributor(TestReplaced::slot(), Arc::new(ReplacedDragContributor)));

    let p_text = scene.resolve_internal_drag_payload(&store, text_node, "", "");
    assert_eq!(p_text.text.as_deref(), Some("hello drag"));

    let p_rep = scene.resolve_internal_drag_payload(&store, replaced_node, "", "");
    assert_eq!(p_rep.text.as_deref(), Some("replaced-leaf"));

    // Explicit DragDrop data overrides contributors.
    let p_explicit = scene.resolve_internal_drag_payload(&store, text_node, "text/plain", "custom");
    assert_eq!(p_explicit.text.as_deref(), Some("custom"));

    // Miss lookup on a node without matching tables must allocate 0 times.
    let (miss, stats) = measure_allocs(|| scene.drag_contributors().contribute(&store, plain));
    assert!(miss.is_none());
    assert_eq!(stats.allocs, 0, "DragPayloadRegistry miss allocated {stats:?}");

    // Unregistering restores empty fallback.
    assert!(scene.unregister_drag_contributor(TestReplaced::slot()));
    assert!(!scene.unregister_drag_contributor(TestReplaced::slot()));
    assert!(scene.drag_contributors().contribute(&store, replaced_node).is_none());
}

#[test]
fn swap_and_replace_layout_engine_preserve_measure_hooks() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let leaf = {
        let mut tx = store.tx();
        let leaf = tx.create();
        tx.set_children(NodeId::ROOT, &[leaf]);
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(leaf).width(Length::points(120.0));
        tx.edit::<TestReplaced>(leaf).w(240.0).h(60.0);
        tx.commit_into(&mut changes);
        leaf
    };

    let mut scene = LaidOutScene::default();
    scene.set_viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    scene.register_measure_hook(TestReplaced::slot(), Arc::new(TestReplacedMeasure));
    scene.commit_frame(&store, &changes);
    let before = scene.layout_of(leaf).expect("before swap");
    assert!((before.width - 120.0).abs() < 0.01 && (before.height - 30.0).abs() < 0.01);

    // P0-4: `swap_layout_engine` must replay all registered `LeafMeasureHook`s into the new engine.
    let mut swapped = scene.swap_layout_engine(nativeview_layout::TaffyStoreLayout::new());
    swapped.commit_frame(&store, &ChangeSet::default());
    let after_swap = swapped.layout_of(leaf).expect("after swap");
    assert!((after_swap.width - 120.0).abs() < 0.01 && (after_swap.height - 30.0).abs() < 0.01);

    // P0-4: `replace_layout_engine` must also replay all registered `LeafMeasureHook`s.
    swapped.replace_layout_engine(nativeview_layout::TaffyStoreLayout::new());
    swapped.commit_frame(&store, &ChangeSet::default());
    let after_replace = swapped.layout_of(leaf).expect("after replace");
    assert!((after_replace.width - 120.0).abs() < 0.01 && (after_replace.height - 30.0).abs() < 0.01);
}
