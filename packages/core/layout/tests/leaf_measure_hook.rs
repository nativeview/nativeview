//! Integration & zero-allocation guard tests for [`LeafMeasureHook`].

nve_test_support::install_counting_allocator!();

use std::sync::Arc;

use nve_abi::{FlexAlign, FlexDirection};
use nve_engine::Viewport;
use nve_layout::{
    AvailableSpace, LeafMeasureHook, Size, SizeConstraints, StoreLayoutEngine, TaffyStoreLayout,
};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};
use nve_tables::tables::{Layout, Visual};
use nve_test_support::count_allocs;

/// Non-core custom capability table with `effect::MEASURE` fields.
#[allow(dead_code)]
#[derive(NveTable)]
#[nve_table(name = "nve.test.custom_measured_leaf", storage = "sparse")]
struct CustomMeasuredLeaf {
    #[effect(measure)]
    pub intrinsic_w: f32,
    #[effect(measure)]
    pub intrinsic_h: f32,
    /// When `true`, hook returns `None` to verify fallthrough to `aspect_ratio` / `Size::ZERO`.
    #[effect(measure)]
    pub passthrough: bool,
}

struct CustomLeafHook;

impl LeafMeasureHook for CustomLeafHook {
    fn measure(
        &self,
        store: &NodeStore,
        node: NodeId,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Option<Size<f32>> {
        let row = store.try_row::<CustomMeasuredLeaf>(node)?;
        if row.passthrough() {
            return None;
        }
        let max_w = match available.width {
            AvailableSpace::Definite(w) => w,
            AvailableSpace::MinContent => 0.0,
            AvailableSpace::MaxContent => f32::INFINITY,
        };
        let w = known.width.unwrap_or(row.intrinsic_w().min(max_w));
        let h = known.height.unwrap_or(row.intrinsic_h());
        Some(Size { width: w, height: h })
    }
}

const VP: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    scale_factor: 1.0,
};

#[test]
fn custom_table_measures_via_leaf_hook_relayouts_on_mutation_and_dry_run() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let leaf = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into());
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(120.0)
        .intrinsic_h(44.0);
    tx.set_children(root, &[leaf]);
    tx.commit_into(&mut changes);

    let mut engine: Box<dyn StoreLayoutEngine> = Box::new(TaffyStoreLayout::new());
    engine.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook));
    engine.sync_changes(&store, &changes);
    assert!(engine.compute_layout(&store, root, VP));

    let r = engine.layout_of(leaf).expect("leaf laid out");
    assert_eq!((r.width, r.height), (120.0, 44.0));

    // Dry-run `measure_root` honors the same hook.
    let ideal = engine.measure_root(
        &store,
        root,
        SizeConstraints {
            min_w: 0.0,
            max_w: 400.0,
            min_h: 0.0,
            max_h: 300.0,
        },
        true,
    );
    assert_eq!((ideal.width, ideal.height), (120.0, 44.0));

    // Mutating an `effect::MEASURE` field invalidates layout and updates geometry.
    let mut tx = store.tx();
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(200.0)
        .intrinsic_h(60.0);
    tx.commit_into(&mut changes);
    engine.sync_changes(&store, &changes);
    assert!(engine.compute_layout(&store, root, VP));
    let r2 = engine.layout_of(leaf).expect("leaf relaid out");
    assert_eq!((r2.width, r2.height), (200.0, 60.0));

    // Returning `None` from the hook falls through to `aspect_ratio` / `Size::ZERO`.
    let mut tx = store.tx();
    tx.edit::<CustomMeasuredLeaf>(leaf).passthrough(true);
    tx.commit_into(&mut changes);
    engine.sync_changes(&store, &changes);
    assert!(engine.compute_layout(&store, root, VP));
    let r3 = engine.layout_of(leaf).expect("leaf fell through");
    assert_eq!((r3.width, r3.height), (0.0, 0.0));
}

#[test]
fn leaf_measure_hook_empty_fast_path_and_warm_measure_are_zero_alloc() {
    // 1. Empty registry fast path: paint-only steady state + plain leaf layout does 0 hook allocs.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let plain = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into());
    tx.edit::<Visual>(plain).opacity(1.0);
    tx.set_children(root, &[plain]);
    tx.commit_into(&mut changes);

    let mut empty_layout = TaffyStoreLayout::new();
    empty_layout.sync_changes(&store, &changes);
    assert!(empty_layout.compute_layout(&store, root, VP));
    // Warm up clean-frame paint path.
    for i in 0..4u32 {
        let mut tx = store.tx();
        tx.edit::<Visual>(plain).opacity(0.5 + i as f32 * 0.1);
        tx.commit_into(&mut changes);
        empty_layout.sync_changes(&store, &changes);
        assert!(!empty_layout.compute_layout(&store, root, VP));
    }
    let (_, empty_allocs) = count_allocs(|| {
        for i in 0..50u32 {
            let mut tx = store.tx();
            tx.edit::<Visual>(plain)
                .opacity(if i % 2 == 0 { 0.4 } else { 0.8 });
            tx.commit_into(&mut changes);
            empty_layout.sync_changes(&store, &changes);
            assert!(!empty_layout.compute_layout(&store, root, VP));
        }
    });
    assert_eq!(empty_allocs, 0, "empty measure_hooks fast path allocated {empty_allocs} times");

    // 2. Warm leaf measure directly on a single-leaf root via `measure_root`: hook dispatch +
    //    measurement performs strictly 0 heap allocations (no flex-container child scratch).
    let mut leaf_store = NodeStore::new();
    let mut leaf_changes = ChangeSet::default();
    let mut tx = leaf_store.tx();
    let leaf = tx.create();
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(80.0)
        .intrinsic_h(24.0);
    tx.commit_into(&mut leaf_changes);

    let constraints = SizeConstraints {
        min_w: 0.0,
        max_w: 400.0,
        min_h: 0.0,
        max_h: 300.0,
    };
    let mut layout = TaffyStoreLayout::new();
    layout.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook));
    layout.sync_changes(&leaf_store, &leaf_changes);
    assert!(layout.compute_layout(&leaf_store, leaf, VP));
    let m0 = layout.measure_root(&leaf_store, leaf, constraints, true);
    assert_eq!((m0.width, m0.height), (80.0, 24.0));

    // Warm up one mutation so all Taffy/store internal buffers are already allocated.
    let mut tx = leaf_store.tx();
    tx.edit::<CustomMeasuredLeaf>(leaf).intrinsic_w(90.0);
    tx.commit_into(&mut leaf_changes);
    layout.sync_changes(&leaf_store, &leaf_changes);
    let m1 = layout.measure_root(&leaf_store, leaf, constraints, true);
    assert_eq!((m1.width, m1.height), (90.0, 24.0));

    let (_, warm_allocs) = count_allocs(|| {
        for i in 0..20u32 {
            let w = 100.0 + (i % 5) as f32 * 10.0;
            let mut tx = leaf_store.tx();
            tx.edit::<CustomMeasuredLeaf>(leaf).intrinsic_w(w);
            tx.commit_into(&mut leaf_changes);
            layout.sync_changes(&leaf_store, &leaf_changes);
            let m = layout.measure_root(&leaf_store, leaf, constraints, true);
            assert_eq!((m.width, m.height), (w, 24.0));
        }
    });
    assert_eq!(
        warm_allocs, 0,
        "warm LeafMeasureHook relayout allocated {warm_allocs} times"
    );
}
