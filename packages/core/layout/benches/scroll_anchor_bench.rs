//! Criterion benchmarks for core `InstantScrollPhysics` nested chaining and Layer-1 CSS scroll
//! anchor capture + reconcile on a 1,000-row container.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, ScrollInputKind, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
    };

    pub fn bench_scroll_anchor_and_chain(c: &mut Criterion) {
        register_core_tables();
        let mut store3 = NodeStore::new();
        let mut changes3 = ChangeSet::default();
        let [outer, mid, inner] = {
            let mut tx = store3.tx();
            let outer = tx.create();
            let mid = tx.create();
            let inner = tx.create();
            let leaf = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(400.0))
                .height(Length::points(400.0));
            for &(n, h) in &[(outer, 400.0), (mid, 900.0), (inner, 1400.0)] {
                tx.edit::<Layout>(n)
                    .width(Length::points(400.0))
                    .height(Length::points(h))
                    .flex_shrink(0.0)
                    .flex_direction(FlexDirection::Column);
                tx.edit::<Scroll>(n)
                    .axes(ScrollAxes::Both)
                    .overscroll_behavior_y(OverscrollBehavior::Auto);
            }
            tx.edit::<Layout>(leaf)
                .width(Length::points(800.0))
                .height(Length::points(4000.0))
                .flex_shrink(0.0);
            tx.set_children(inner, &[leaf]);
            tx.set_children(mid, &[inner]);
            tx.set_children(outer, &[mid]);
            tx.set_children(NodeId::ROOT, &[outer]);
            tx.commit_into(&mut changes3);
            [outer, mid, inner]
        };
        let mut scene3 = LaidOutScene::new(TaffyStoreLayout::new());
        scene3.set_viewport(Viewport {
            width: 400.0,
            height: 400.0,
            scale_factor: 1.0,
        });
        scene3.commit_frame(&store3, &changes3);
        let _ = scene3.set_scroll_offset_clamped(&store3, outer, 0.0, 400.0);
        let _ = mid;
        c.bench_function("scroll_chain_instant_nested_3", |b| {
            b.iter(|| {
                if scene3.scroll_offset(outer).1 < 20.0 {
                    let _ = scene3.set_scroll_offset_clamped(&store3, outer, 0.0, 480.0);
                }
                black_box(scene3.apply_scroll_chain(
                    &store3,
                    inner,
                    0.0,
                    black_box(-1.0),
                    ScrollInputKind::Instant,
                ))
            });
        });

        // Layer-1 scroll anchor capture + reconcile on a 1,000-row container.
        let mut store_1k = NodeStore::new();
        let mut changes_1k = ChangeSet::default();
        let (scroller_1k, rows_1k) = {
            let mut tx = store_1k.tx();
            let sc = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(320.0))
                .height(Length::points(480.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(sc)
                .width(Length::points(320.0))
                .height(Length::points(480.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
            let mut kids = Vec::with_capacity(1000);
            for _ in 0..1000 {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .width(Length::points(320.0))
                    .height(Length::points(40.0))
                    .flex_shrink(0.0);
                kids.push(r);
            }
            tx.set_children(sc, &kids);
            tx.set_children(NodeId::ROOT, &[sc]);
            tx.commit_into(&mut changes_1k);
            (sc, kids)
        };
        let mut scene_1k = LaidOutScene::new(TaffyStoreLayout::new());
        scene_1k.set_viewport(Viewport {
            width: 320.0,
            height: 480.0,
            scale_factor: 1.0,
        });
        scene_1k.commit_frame(&store_1k, &changes_1k);
        let _ = scene_1k.set_scroll_offset_clamped(&store_1k, scroller_1k, 0.0, 2000.0);
        let _ = scene_1k.reconcile_scroll_offsets(&store_1k);

        c.bench_function("scroll_anchor_capture_reconcile_only_1k", |b| {
            b.iter(|| {
                scene_1k.capture_scroll_anchors(&store_1k);
                let changed = scene_1k.reconcile_scroll_offsets(&store_1k);
                black_box(changed.len())
            });
        });

        let mut toggle = false;
        c.bench_function("scroll_anchor_capture_reconcile_1k", |b| {
            b.iter(|| {
                toggle = !toggle;
                let h = if toggle { 56.0 } else { 40.0 };
                {
                    let mut tx = store_1k.tx();
                    tx.edit::<Layout>(rows_1k[5]).height(Length::points(h));
                    tx.commit_into(&mut changes_1k);
                }
                let ran = scene_1k.commit_frame(&store_1k, &changes_1k);
                let changed = scene_1k.reconcile_scroll_offsets(&store_1k);
                black_box((ran, changed.len()))
            });
        });
    }

    criterion_group!(benches, bench_scroll_anchor_and_chain);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native::benches);
