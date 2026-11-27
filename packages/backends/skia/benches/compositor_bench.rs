//! Criterion benchmarks comparing Slice 4C retained `CompositorScene` 120 Hz fast paths against
//! full `rebuild_display_list` on a 1,000-node tree.

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nve_abi::ColorRgba;
    use nve_components::tables::{FlexDirection, Layout, Overflow, Scroll, Transform, Visual};
    use nve_engine::{StoreBackend, Viewport};
    use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

    use nve_backend_skia::raster::{rasterize_display_list, PixelBuffer};
    use nve_backend_skia::SkiaBackend;

    fn build_1000_node_tree() -> (NodeStore, ChangeSet, SkiaBackend, NodeId, Vec<NodeId>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            1,
            Viewport {
                width: 320.0,
                height: 240.0,
                scale_factor: 1.0,
            },
        );

        let (scroll, cards) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(320.0))
                .height(Length::points(240.0));
            let scroll = tx.create();
            tx.edit::<Layout>(scroll)
                .width(Length::points(320.0))
                .height(Length::points(240.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroll);
            tx.edit::<Visual>(scroll).overflow_y(Overflow::Scroll);

            let mut cards = Vec::with_capacity(1000);
            for i in 0..1000usize {
                let c = tx.create();
                tx.edit::<Layout>(c)
                    .width(Length::points(300.0))
                    .height(Length::points(20.0));
                tx.edit::<Visual>(c)
                    .background(Rgba::rgb((i & 255) as u8, 90, 150))
                    .border_radius(4.0);
                cards.push(c);
            }
            tx.set_children(scroll, &cards);
            tx.set_children(NodeId::ROOT, &[scroll]);
            tx.commit_into(&mut changes);
            (scroll, cards)
        };
        backend.commit(&store, &changes).expect("initial 1k commit");
        (store, changes, backend, scroll, cards)
    }

    pub fn bench_compositor(c: &mut Criterion) {
        let (mut store, mut changes, mut backend, scroll, cards) = build_1000_node_tree();

        // 1. 120 Hz scroll fast path vs legacy full display-list rebuild on 1,000 nodes.
        let mut sy = 0.0f32;
        c.bench_function("compositor_scroll_1000_nodes_fast_path", |b| {
            b.iter(|| {
                sy = (sy + 16.0) % 10_000.0;
                black_box(backend.set_scroll_offset(&store, scroll, 0.0, black_box(sy)))
            });
        });

        c.bench_function("display_list_scroll_1000_nodes_full_rebuild", |b| {
            b.iter(|| {
                sy = (sy + 16.0) % 10_000.0;
                backend.rebuild_display_list(&store);
                black_box(backend.display_list().ops.len())
            });
        });

        // 2. Single-node COMPOSITE-only opacity+transform commit on 1,000 nodes.
        let target = cards[0];
        let mut tick = 0u32;
        c.bench_function("compositor_opacity_transform_commit_1000_nodes", |b| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut tx = store.tx();
                tx.edit::<Visual>(target)
                    .opacity(0.5 + ((tick & 63) as f32) * 0.005);
                tx.edit::<Transform>(target)
                    .translate_x(((tick & 63) as f32) * 0.5);
                tx.commit_into(&mut changes);
                backend
                    .commit(&store, &changes)
                    .expect("composite commit");
                black_box(backend.scene().property_epoch())
            });
        });

        // 3. Single-node PAINT-only background edit on 1,000 nodes.
        c.bench_function("compositor_single_node_paint_commit_1000_nodes", |b| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut tx = store.tx();
                tx.edit::<Visual>(target)
                    .background(Rgba::rgb((tick & 255) as u8, 100, 180));
                tx.commit_into(&mut changes);
                backend.commit(&store, &changes).expect("paint commit");
                black_box(backend.scene().live_op_count())
            });
        });

        // Reset opacity/transform to opaque identity for clean replay comparison.
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(target).opacity(1.0);
            tx.edit::<Transform>(target).translate_x(0.0);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("reset target");
        }
        backend.set_scroll_offset(&store, scroll, 0.0, 200.0);
        backend.rebuild_display_list(&store);
        let dl = backend.display_list().clone();
        let mut fb = PixelBuffer::new(320, 240);

        c.bench_function("compositor_software_replay_1000_nodes_culled", |b| {
            b.iter(|| {
                backend.rasterize(black_box(&mut fb), ColorRgba::BLACK);
                black_box(fb.pixels().len())
            });
        });

        c.bench_function("display_list_software_replay_1000_nodes", |b| {
            b.iter(|| {
                rasterize_display_list(black_box(&dl), &mut fb, 1.0, ColorRgba::BLACK);
                black_box(fb.pixels().len())
            });
        });
    }

    criterion_group!(benches, bench_compositor);

    pub fn run() {
        benches();
        criterion::Criterion::default()
            .configure_from_args()
            .final_summary();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native_bench::run();
}

#[cfg(target_arch = "wasm32")]
fn main() {}
