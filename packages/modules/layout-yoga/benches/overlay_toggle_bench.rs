//! `display_toggle_1k`: a leaf `display: none` <-> `flex` toggle in a 1,001-node tree, with and
//! without one closed `Overlay` elsewhere, for Taffy and (when built with `RN_REACT_COMMON_DIR`)
//! Yoga. A closed overlay must not turn the toggle into a full box-tree walk / hoist rescan, so
//! both variants should cost the same.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
    use nativeview_layout_yoga::YogaLayoutEngine;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Display, Layout, Overlay, OverlayLayer, core_realization_order};

    const VP: Viewport = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };

    /// `root > [10 sections > 100 rows, host > closed menu > 4 items]`; returns the toggled row.
    fn build(closed_overlay: bool) -> (NodeStore, ChangeSet, NodeId) {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let mut top = Vec::with_capacity(11);
        let mut toggled = NodeId::ROOT;
        for s in 0..10 {
            let section = tx.create();
            let rows: Vec<NodeId> = (0..100)
                .map(|_| {
                    let row = tx.create();
                    tx.edit::<Layout>(row)
                        .width(Length::points(120.0))
                        .height(Length::points(4.0));
                    row
                })
                .collect();
            if s == 5 {
                toggled = rows[50];
            }
            tx.set_children(section, &rows);
            top.push(section);
        }
        if closed_overlay {
            let host = tx.create();
            let menu = tx.create();
            tx.edit::<Overlay>(menu).layer(OverlayLayer::Menu);
            let items: Vec<NodeId> = (0..4).map(|_| tx.create()).collect();
            tx.set_children(menu, &items);
            tx.set_children(host, &[menu]);
            top.push(host);
        }
        tx.set_children(NodeId::ROOT, &top);
        tx.commit_into(&mut changes);
        (store, changes, toggled)
    }

    fn bench_engine<L: StoreLayoutEngine>(
        c: &mut Criterion,
        name: &str,
        mut make: impl FnMut() -> L,
    ) {
        let mut group = c.benchmark_group(format!("display_toggle_1k/{name}"));
        for closed_overlay in [false, true] {
            let (mut store, mut changes, row) = build(closed_overlay);
            let mut engine = make();
            engine.sync_changes(&store, &changes);
            engine.compute_layout(&store, NodeId::ROOT, VP);
            let mut hidden = false;
            let label = if closed_overlay { "1_closed_overlay" } else { "no_overlay" };
            group.bench_function(label, |b| {
                b.iter(|| {
                    hidden = !hidden;
                    let mut tx = store.tx();
                    tx.edit::<Layout>(row)
                        .display(if hidden { Display::None } else { Display::Flex });
                    tx.commit_into(&mut changes);
                    engine.sync_changes(&store, &changes);
                    black_box(engine.compute_layout(&store, NodeId::ROOT, VP))
                });
            });
        }
        group.finish();
    }

    fn bench_display_toggle(c: &mut Criterion) {
        bench_engine(c, "taffy", TaffyStoreLayout::new);
        if YogaLayoutEngine::is_available() {
            bench_engine(c, "yoga", || YogaLayoutEngine::new().expect("real RN Yoga"));
        }
    }

    criterion_group!(benches, bench_display_toggle);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
