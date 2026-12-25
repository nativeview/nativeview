//! Integration & zero-allocation guard tests for [`LeafMeasureHook`].

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{FlexAlign, FlexDirection};
use nativeview_engine::Viewport;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, SizeConstraints, StoreLayoutEngine,
    TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{ContainerType, Layout, TextContent, Typography, Visual};
use nativeview_test_support::count_allocs;

/// Non-core custom capability table with `effect::MEASURE` fields.
#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.test.custom_measured_leaf", storage = "sparse")]
struct CustomMeasuredLeaf {
    #[effect(measure)]
    pub intrinsic_w: f32,
    #[effect(measure)]
    pub intrinsic_h: f32,
    /// When `true`, hook returns `None` to verify fallthrough to `aspect_ratio` / `Size::ZERO`.
    #[effect(measure)]
    pub passthrough: bool,
}

/// Secondary non-core measured table for multi-hook registration order & fallthrough tests.
#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.test.secondary_measured_leaf", storage = "sparse")]
struct SecondaryMeasuredLeaf {
    #[effect(measure)]
    pub width: f32,
    #[effect(measure)]
    pub height: f32,
}

struct CustomLeafHook;

impl LeafMeasureHook for CustomLeafHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<CustomMeasuredLeaf>(ctx.node)?;
        if row.passthrough() {
            return None;
        }
        let max_w = match ctx.available_space.width {
            AvailableSpace::Definite(w) => w,
            AvailableSpace::MinContent => 0.0,
            AvailableSpace::MaxContent => f32::INFINITY,
        };
        let w = ctx.known_dimensions.width.unwrap_or(row.intrinsic_w().min(max_w));
        let h = ctx.known_dimensions.height.unwrap_or(row.intrinsic_h());
        Some(Size { width: w, height: h })
    }
}

struct SecondaryLeafHook;

impl LeafMeasureHook for SecondaryLeafHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<SecondaryMeasuredLeaf>(ctx.node)?;
        Some(Size {
            width: row.width(),
            height: row.height(),
        })
    }
}

struct ContextProbeHook {
    calls: Arc<AtomicUsize>,
}

impl LeafMeasureHook for ContextProbeHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let row = ctx.store.try_row::<CustomMeasuredLeaf>(ctx.node)?;
        if row.passthrough() {
            return None;
        }
        // Verify inherited typography + text measurer are wired into `LeafMeasureContext`.
        let font_size = ctx.resolved_text.font_size;
        let style = nativeview_layout::TextStyle::sized(font_size);
        let (tw, th) = ctx.text_measurer.measure("AB", &style, None);
        assert!(tw > 0.0 && th > 0.0);
        if let Some(ar) = ctx.aspect_ratio {
            assert!(ar.is_finite() && ar > 0.0);
        }
        Some(Size {
            width: row.intrinsic_w(),
            height: row.intrinsic_h(),
        })
    }
}

const VP: Viewport = Viewport {
    width: 400.0,
    height: 300.0,
    scale_factor: 1.0,
};

#[test]
fn custom_table_measures_via_leaf_hook_relayouts_on_mutation_detach_and_dry_run() {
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
    assert!(
        !engine.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook)),
        "first registration at a slot must return false"
    );
    assert!(
        engine.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook)),
        "replacing an existing hook at the same slot must return true"
    );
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

    // Detaching the measured table invalidates layout and collapses the leaf to (0, 0).
    let mut tx = store.tx();
    tx.detach::<CustomMeasuredLeaf>(leaf);
    tx.commit_into(&mut changes);
    engine.sync_changes(&store, &changes);
    assert!(engine.compute_layout(&store, root, VP));
    let r_detached = engine.layout_of(leaf).expect("detached leaf relaid out");
    assert_eq!((r_detached.width, r_detached.height), (0.0, 0.0));
}

#[test]
fn leaf_measure_hook_clamps_non_finite_and_negative_sizes() {
    struct RawReturnHook;
    impl LeafMeasureHook for RawReturnHook {
        fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
            let row = ctx.store.try_row::<CustomMeasuredLeaf>(ctx.node)?;
            Some(Size {
                width: row.intrinsic_w(),
                height: row.intrinsic_h(),
            })
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let n_nan_neg = tx.create();
    let n_inf = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into());
    tx.edit::<CustomMeasuredLeaf>(n_nan_neg)
        .intrinsic_w(f32::NAN)
        .intrinsic_h(-18.0);
    tx.edit::<CustomMeasuredLeaf>(n_inf)
        .intrinsic_w(f32::INFINITY)
        .intrinsic_h(f32::NEG_INFINITY);
    tx.set_children(root, &[n_nan_neg, n_inf]);
    tx.commit_into(&mut changes);

    let mut layout = TaffyStoreLayout::new();
    assert!(!layout.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(RawReturnHook)));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));

    let r1 = layout.layout_of(n_nan_neg).expect("nan/neg laid out");
    let r2 = layout.layout_of(n_inf).expect("inf laid out");
    assert_eq!((r1.width, r1.height), (0.0, 0.0));
    assert_eq!((r2.width, r2.height), (0.0, 0.0));
}

#[test]
fn multi_hook_registration_order_fallthrough_and_aspect_ratio_interaction() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let dual = tx.create();
    let ratio_leaf = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Row)
        .align_items(FlexAlign::FlexStart.into());
    tx.edit::<Typography>(root).font_size(20.0);
    // `dual` carries both hooked tables; registration order selects CustomLeafHook first.
    tx.edit::<CustomMeasuredLeaf>(dual)
        .intrinsic_w(110.0)
        .intrinsic_h(32.0);
    tx.edit::<SecondaryMeasuredLeaf>(dual)
        .width(75.0)
        .height(28.0);
    // `ratio_leaf` has a definite flex-basis (width=200) and explicit CSS `aspect-ratio: 2.0`.
    tx.edit::<Layout>(ratio_leaf)
        .flex_basis(Length::points(200.0))
        .aspect_ratio(Some(2.0));
    tx.edit::<CustomMeasuredLeaf>(ratio_leaf)
        .intrinsic_w(120.0)
        .intrinsic_h(44.0);
    tx.set_children(root, &[dual, ratio_leaf]);
    tx.commit_into(&mut changes);

    let calls = Arc::new(AtomicUsize::new(0));
    let mut layout = TaffyStoreLayout::new();
    assert!(!layout.register_measure_hook(
        CustomMeasuredLeaf::slot(),
        Arc::new(ContextProbeHook {
            calls: Arc::clone(&calls),
        }),
    ));
    assert!(!layout.register_measure_hook(
        SecondaryMeasuredLeaf::slot(),
        Arc::new(SecondaryLeafHook),
    ));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    assert!(calls.load(Ordering::Relaxed) >= 2);

    // Registration order: CustomMeasuredLeaf hook wins over SecondaryMeasuredLeaf.
    let rd = layout.layout_of(dual).expect("dual");
    assert_eq!((rd.width, rd.height), (110.0, 32.0));
    // Known width (200) + explicit CSS aspect-ratio (2.0) overrides hook's intrinsic height -> (200, 100).
    let rr = layout.layout_of(ratio_leaf).expect("ratio_leaf");
    assert_eq!((rr.width, rr.height), (200.0, 100.0));

    // When first hook returns `None`, `dual` falls through to SecondaryLeafHook (75 x 28),
    // and `ratio_leaf` falls through to `aspect_ratio_content_size` (200 x 100).
    let mut tx = store.tx();
    tx.edit::<CustomMeasuredLeaf>(dual).passthrough(true);
    tx.edit::<CustomMeasuredLeaf>(ratio_leaf).passthrough(true);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    let rd2 = layout.layout_of(dual).expect("dual fallback");
    assert_eq!((rd2.width, rd2.height), (75.0, 28.0));
    let rr2 = layout.layout_of(ratio_leaf).expect("ratio_leaf fallback");
    assert_eq!((rr2.width, rr2.height), (200.0, 100.0));
}

#[test]
fn empty_paragraph_leaf_invokes_measure_hook_and_invalidates_on_mutation() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let leaf = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into());
    // Empty `TextContent` makes `leaf` an empty paragraph (`paragraph_view` is `Some` with len 0).
    tx.edit::<TextContent>(leaf).text("");
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(130.0)
        .intrinsic_h(36.0);
    tx.set_children(root, &[leaf]);
    tx.commit_into(&mut changes);

    let mut layout = TaffyStoreLayout::new();
    layout.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    let r0 = layout.layout_of(leaf).expect("empty paragraph leaf");
    assert_eq!((r0.width, r0.height), (130.0, 36.0));

    // Mutating `CustomMeasuredLeaf` on an empty paragraph invalidates layout and resizes it.
    let mut tx = store.tx();
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(180.0)
        .intrinsic_h(52.0);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    let r1 = layout.layout_of(leaf).expect("empty paragraph leaf resized");
    assert_eq!((r1.width, r1.height), (180.0, 52.0));
}

#[test]
fn container_boundary_relayout_honors_leaf_measure_hook() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    let boundary = tx.create();
    let sibling = tx.create();
    let leaf = tx.create();
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into());
    tx.edit::<Layout>(boundary)
        .width(Length::points(260.0))
        .height(Length::points(120.0))
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart.into())
        .container_type(ContainerType::Size);
    tx.edit::<Layout>(sibling)
        .width(Length::points(100.0))
        .height(Length::points(30.0));
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(90.0)
        .intrinsic_h(28.0);
    tx.set_children(boundary, &[leaf]);
    tx.set_children(root, &[boundary, sibling]);
    tx.commit_into(&mut changes);

    let mut layout = TaffyStoreLayout::new();
    layout.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(CustomLeafHook));
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    assert_eq!(layout.boundary_pass_count(), 0);
    assert_eq!(
        layout.layout_of(leaf).map(|r| (r.width, r.height)),
        Some((90.0, 28.0))
    );

    // Mutate `CustomMeasuredLeaf` inside the size+layout containment boundary -> boundary pass!
    let mut tx = store.tx();
    tx.edit::<CustomMeasuredLeaf>(leaf)
        .intrinsic_w(160.0)
        .intrinsic_h(48.0);
    tx.commit_into(&mut changes);
    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, root, VP));
    assert_eq!(
        layout.boundary_pass_count(),
        1,
        "measured leaf edit inside definite ContainerType::Size + Contain::LAYOUT must use boundary relayout"
    );
    assert_eq!(
        layout.layout_of(leaf).map(|r| (r.width, r.height)),
        Some((160.0, 48.0))
    );
    assert_eq!(
        layout.layout_of(sibling).map(|r| (r.width, r.height)),
        Some((100.0, 30.0))
    );
}

#[test]
fn leaf_measure_hook_empty_fast_path_and_warm_measure_are_zero_alloc() {
    let constraints = SizeConstraints {
        min_w: 0.0,
        max_w: 400.0,
        min_h: 0.0,
        max_h: 300.0,
    };

    // 1. Empty registry fast path: mutate an `effect::MEASURE` field on a single-leaf root and
    //    run both `compute_layout` and `measure_root(..., ideal=true)` (where `known = (None, None)`
    //    guarantees `LayoutView::measure` -> `measure_leaf_hook` runs with 0 registered hooks).
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let plain_leaf = tx.create();
    tx.edit::<CustomMeasuredLeaf>(plain_leaf)
        .intrinsic_w(80.0)
        .intrinsic_h(20.0);
    tx.commit_into(&mut changes);

    let mut empty_layout = TaffyStoreLayout::new();
    empty_layout.sync_changes(&store, &changes);
    assert!(empty_layout.compute_layout(&store, plain_leaf, VP));
    let _ = empty_layout.measure_root(&store, plain_leaf, constraints, true);
    // Warm up Taffy/store internal buffers on real measure passes.
    for i in 0..4u32 {
        let mut tx = store.tx();
        tx.edit::<CustomMeasuredLeaf>(plain_leaf)
            .intrinsic_w(90.0 + i as f32);
        tx.commit_into(&mut changes);
        empty_layout.sync_changes(&store, &changes);
        assert!(empty_layout.compute_layout(&store, plain_leaf, VP));
        let m = empty_layout.measure_root(&store, plain_leaf, constraints, true);
        assert_eq!((m.width, m.height), (0.0, 0.0));
    }
    let (_, empty_allocs) = count_allocs(|| {
        for i in 0..50u32 {
            let mut tx = store.tx();
            tx.edit::<CustomMeasuredLeaf>(plain_leaf)
                .intrinsic_w(100.0 + (i % 7) as f32);
            tx.commit_into(&mut changes);
            empty_layout.sync_changes(&store, &changes);
            assert!(empty_layout.compute_layout(&store, plain_leaf, VP));
            let m = empty_layout.measure_root(&store, plain_leaf, constraints, true);
            assert_eq!((m.width, m.height), (0.0, 0.0));
        }
    });
    assert_eq!(
        empty_allocs, 0,
        "empty measure_hooks fast path allocated {empty_allocs} times"
    );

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

/// Lays out `leaf` in a column at its own `width` and returns its height.
fn height_at(width: f32, padding: f32, border: f32, edit: impl Fn(&mut nativeview_store::Transaction<'_>, NodeId)) -> f32 {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (root, leaf) = (tx.create(), tx.create());
    tx.edit::<Layout>(root)
        .flex_direction(FlexDirection::Column)
        .align_items(FlexAlign::FlexStart);
    tx.edit::<Layout>(leaf)
        .width(Length::points(width))
        .padding_left(Length::points(padding))
        .padding_right(Length::points(padding));
    tx.edit::<Visual>(leaf).border_width(border);
    edit(&mut tx, leaf);
    tx.set_children(root, &[leaf]);
    tx.commit_into(&mut changes);
    let mut engine = TaffyStoreLayout::new();
    let _ = engine.register_measure_hook(CustomMeasuredLeaf::slot(), Arc::new(AreaHook));
    engine.sync_changes(&store, &changes);
    assert!(engine.compute_layout(&store, root, VP));
    engine.layout_of(leaf).expect("leaf laid out").height
}

/// Covers `intrinsic_w` square points at whatever width it is given.
struct AreaHook;

impl LeafMeasureHook for AreaHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let area = ctx.store.try_row::<CustomMeasuredLeaf>(ctx.node)?.intrinsic_w();
        let available = match ctx.available_space.width {
            AvailableSpace::Definite(w) => w,
            _ => 100.0,
        };
        let width = ctx.known_dimensions.width.unwrap_or(available);
        Some(Size { width, height: area / width })
    }
}

/// Padding and border take room from the text, so it wraps and is as high as text without them in a
/// box as wide as what they leave.
#[test]
fn a_leaf_of_known_width_is_measured_at_the_width_of_its_content() {
    let text = "one text of several words that needs more lines the less room it has ".repeat(3);
    let mut wrong = Vec::new();
    for (width, padding, border) in [(200.0, 20.0, 0.0), (200.0, 0.0, 1.0), (240.0, 40.0, 3.0), (120.0, 16.0, 1.0)] {
        let content = width - 2.0 * (padding + border);
        let with_text = |width, padding, border| {
            height_at(width, padding, border, |tx, leaf| {
                tx.edit::<TextContent>(leaf).text(&text);
            })
        };
        let with_hook = |width, padding, border| {
            height_at(width, padding, border, |tx, leaf| {
                tx.edit::<CustomMeasuredLeaf>(leaf).intrinsic_w(12_000.0);
            })
        };
        for (kind, got, want) in [
            ("text", with_text(width, padding, border), with_text(content, 0.0, 0.0) + 2.0 * border),
            ("hook", with_hook(width, padding, border), with_hook(content, 0.0, 0.0) + 2.0 * border),
        ] {
            if (got - want).abs() > 0.5 {
                wrong.push(format!("{kind} {width} wide, padding {padding}, border {border}: {got} high instead of {want}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
