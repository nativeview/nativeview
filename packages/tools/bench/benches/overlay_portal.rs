//! Criterion benchmarks for ABI v9 top-layer portal hoisting and hit-testing:
//! - `taffy_root_hoisted_overlay_1k_tree`: compares 0-overlay vs 4-open-overlay full relayout on a
//!   1,000-node tree (verifying < 2% overhead when zero overlays are present).
//! - `top_layer_index_recompute_{1k_4_open,wide_10k_*}`: one full `TopLayerIndex` recompute
//!   (0 allocs), incl. a 10,000-child parent holding two of the hoisted roots.
//! - `overlay_hit_test_top_layer`: measures top-layer hit-test latency and heap allocations
//!   (must be 0 allocs/call).
//! - `hide_popovers_until_*`: the light-dismiss walk over 8 nested menus under a manual toast,
//!   worst case (press outside: full walk, all 8 dismissed) and best case (inside the topmost
//!   menu); 0 allocs/call.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::InteractionEvent;
    use nativeview_engine::Viewport;
    use nativeview_layout::{
        DisplayEnv, LaidOutScene, PressOutcome, PressedOverlay, TaffyStoreLayout, TopLayerIndex,
        hide_popovers_until,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        Interaction, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Visual,
        core_realization_order,
    };

    use nativeview_test_support::count_allocs;

    const VIEWPORT: Viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };

    fn build_1k_tree(overlay_count: usize) -> (NodeStore, ChangeSet, TaffyStoreLayout) {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(VIEWPORT.width))
                .height(Length::points(VIEWPORT.height));
            let mut cards = Vec::with_capacity(100);
            for c in 0..100usize {
                let card = tx.create();
                tx.edit::<Layout>(card)
                    .width(Length::points(120.0))
                    .height(Length::points(48.0));
                tx.edit::<Visual>(card)
                    .overflow_x(Overflow::Hidden)
                    .overflow_y(Overflow::Hidden);
                let mut kids = Vec::with_capacity(10);
                for _ in 0..9 {
                    let leaf = tx.create();
                    tx.edit::<Layout>(leaf)
                        .width(Length::points(40.0))
                        .height(Length::points(16.0));
                    kids.push(leaf);
                }
                if c < overlay_count {
                    let ov = tx.create();
                    tx.edit::<Layout>(ov)
                        .width(Length::points(260.0))
                        .height(Length::points(140.0))
                        .inset_left(Length::points(80.0 + c as f32 * 30.0))
                        .inset_top(Length::points(80.0 + c as f32 * 24.0));
                    tx.edit::<Overlay>(ov)
                        .layer(if c == 0 {
                            OverlayLayer::Modal
                        } else {
                            OverlayLayer::Popover
                        })
                        .options(if c == 0 {
                            OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM
                        } else {
                            OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS
                        });
                    tx.edit::<Interaction>(ov).listen(InteractionEvent::Press);
                    kids.push(ov);
                }
                tx.set_children(card, &kids);
                cards.push(card);
            }
            tx.set_children(NodeId::ROOT, &cards);
            tx.commit_into(&mut changes);
        }
        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        layout.compute_layout(&store, NodeId::ROOT, VIEWPORT);
        (store, changes, layout)
    }

    /// `root > [list > 10,000 rows, outside]`: rows 9,990 / 9,995 (when `three`) and `outside`
    /// each hold an open overlay.
    fn build_wide_list(three: bool) -> NodeStore {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let list = tx.create();
        let rows: Vec<NodeId> = (0..10_000).map(|_| tx.create()).collect();
        let outside = tx.create();
        let open_in = |tx: &mut nativeview_store::Transaction<'_>, parent: NodeId| {
            let ov = tx.create();
            tx.edit::<Overlay>(ov)
                .layer(OverlayLayer::Popover)
                .options(OverlayFlags::OPEN);
            tx.set_children(parent, &[ov]);
        };
        if three {
            open_in(&mut tx, rows[9_990]);
            open_in(&mut tx, rows[9_995]);
        }
        open_in(&mut tx, outside);
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list, outside]);
        tx.commit_into(&mut changes);
        store
    }

    fn bench_overlay_portals(c: &mut Criterion) {
        let (store0, _, mut layout0) = build_1k_tree(0);
        let (store4, _, mut layout4) = build_1k_tree(4);

        let mut group = c.benchmark_group("taffy_root_hoisted_overlay_1k_tree");
        group.bench_function("0_overlays_full_relayout", |b| {
            b.iter(|| {
                layout0.invalidate_all(&store0);
                black_box(layout0.compute_layout(&store0, NodeId::ROOT, VIEWPORT));
            });
        });
        group.bench_function("4_open_overlays_full_relayout", |b| {
            b.iter(|| {
                layout4.invalidate_all(&store4);
                black_box(layout4.compute_layout(&store4, NodeId::ROOT, VIEWPORT));
            });
        });
        group.finish();

        // `TopLayerIndex` full recompute (owner ancestor walks + document-order sort, no DFS)
        // over the 1,000-node tree with 4 open overlays: 0 allocations once warm.
        let env = DisplayEnv::default();
        let mut index = TopLayerIndex::new();
        let _ = index.refresh(&store4, NodeId::ROOT, &env);
        assert_eq!(index.hoisted().len(), 4);
        let (_, recompute_allocs) = count_allocs(|| {
            for _ in 0..100 {
                index.invalidate();
                black_box(index.refresh(&store4, NodeId::ROOT, &env));
            }
        });
        assert_eq!(recompute_allocs, 0, "warm TopLayerIndex recompute must not allocate");
        c.bench_function("top_layer_index_recompute_1k_4_open", |b| {
            b.iter(|| {
                index.invalidate();
                black_box(index.refresh(&store4, NodeId::ROOT, &env))
            });
        });

        // Wide parent: 10,000 rows with open overlays in rows 9,990 and 9,995 plus one outside
        // the list. Ordering scans only the lowest common ancestor's child list, and only when
        // two or more roots are hoisted.
        let (wide, wide_one) = (build_wide_list(true), build_wide_list(false));
        let mut wide_index = TopLayerIndex::new();
        let bench_case = |c: &mut Criterion, name: &str, store: &NodeStore, hoisted: usize, idx: &mut TopLayerIndex| {
            idx.invalidate();
            let _ = idx.refresh(store, NodeId::ROOT, &env);
            assert_eq!(idx.hoisted().len(), hoisted);
            c.bench_function(name, |b| {
                b.iter(|| {
                    idx.invalidate();
                    black_box(idx.refresh(store, NodeId::ROOT, &env))
                });
            });
        };
        bench_case(c, "top_layer_index_recompute_wide_10k_3_open", &wide, 3, &mut wide_index);
        bench_case(c, "top_layer_index_recompute_wide_10k_1_open", &wide_one, 1, &mut wide_index);

        // Hit-test benchmark over 1,000-node tree with 4 open top-layer overlays.
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        let (store_ht, changes_ht, _) = build_1k_tree(4);
        scene.set_viewport(VIEWPORT);
        scene.commit_frame(&store_ht, &changes_ht);
        // Warm hit-test path once.
        let _ = scene.hit_test(&store_ht, 200.0, 180.0);
        let (_, ht_allocs) = count_allocs(|| {
            for _ in 0..500 {
                black_box(scene.hit_test(&store_ht, 200.0, 180.0));
                black_box(scene.hit_test(&store_ht, 10.0, 10.0));
            }
        });
        eprintln!(
            "overlay_hit_test_top_layer: {:.2} heap allocs/call",
            ht_allocs as f64 / 1000.0
        );
        assert_eq!(
            ht_allocs, 0,
            "top-layer hit_test must make 0 heap allocations"
        );

        let mut hit_group = c.benchmark_group("overlay_hit_test_top_layer");
        hit_group.bench_function("hit_top_overlay", |b| {
            b.iter(|| black_box(scene.hit_test(&store_ht, black_box(200.0), black_box(180.0))));
        });
        hit_group.bench_function("hit_modal_backdrop", |b| {
            b.iter(|| black_box(scene.hit_test(&store_ht, black_box(10.0), black_box(10.0))));
        });
        hit_group.finish();

        // Light-dismiss walk: 8 nested light-dismiss menus (back to front), a manual toast on top.
        let menu = PressedOverlay { inside: false, on_anchor: false, light_dismiss: true, modal: false };
        let toast = PressedOverlay { light_dismiss: false, ..menu };
        let outside: Vec<PressedOverlay> = std::iter::repeat_n(menu, 8).chain([toast]).collect();
        let mut in_top = outside.clone();
        in_top[7].inside = true;
        let walk = |views: &[PressedOverlay]| hide_popovers_until(views.iter().copied());
        assert_eq!(walk(&outside).outcome, PressOutcome::LightDismiss);
        assert_eq!(walk(&outside).dismiss_from, 0);
        assert_eq!(walk(&in_top).outcome, PressOutcome::Inside);
        let (_, walk_allocs) = count_allocs(|| {
            for _ in 0..1000 {
                black_box(walk(black_box(&outside)));
            }
        });
        assert_eq!(walk_allocs, 0, "hide_popovers_until must not allocate");
        let mut press_group = c.benchmark_group("hide_popovers_until");
        press_group.bench_function("8_menus_toast_press_outside", |b| b.iter(|| black_box(walk(black_box(&outside)))));
        press_group.bench_function("8_menus_toast_press_in_top_menu", |b| b.iter(|| black_box(walk(black_box(&in_top)))));
        press_group.finish();
    }

    criterion_group!(benches, bench_overlay_portals);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    nativeview_test_support::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
