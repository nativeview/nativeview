//! Criterion benchmarks comparing Visual Layout Inspector OFF vs ON on an in-viewport 1,000-node
//! 40×25 flex-wrap grid (hovered box-model + 64 active paint flashes + stacking-context badges +
//! full-tree layout warnings).

#[cfg(not(target_arch = "wasm32"))]
mod native_bench {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_skia::{CpuSkiaSurface, FramePaintLayers, PaintLayer, SkiaBackend};
    use nativeview_inspector_skia::{InspectorFlags, SkiaInspector};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{FlexDirection, FlexWrap, Layout, Position, Visual};

    /// Builds a 40×25 flex-wrap grid (1,000 cells of 20×24) completely inside the 800×600 viewport
    /// so `LAYOUT_WARNINGS` scans every live node rather than bailing early on offscreen rows.
    fn build_1000_node_in_viewport_grid() -> (NodeStore, ChangeSet, SkiaBackend, Vec<NodeId>) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 800.0,
                height: 600.0,
                scale_factor: 1.0,
            },
        );
        let nodes = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(800.0))
                .height(Length::points(600.0))
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap);
            let mut children = Vec::with_capacity(1000);
            for i in 0..1000usize {
                let n = tx.create();
                tx.edit::<Layout>(n)
                    .width(Length::points(20.0))
                    .height(Length::points(24.0))
                    .padding_left(Length::points(2.0))
                    .padding_top(Length::points(2.0))
                    .position(if i % 64 == 0 {
                        Position::Relative
                    } else {
                        Position::Static
                    });
                let vis = tx
                    .edit::<Visual>(n)
                    .background(Rgba::rgb((i & 255) as u8, 80, 150))
                    .border_width(1.0);
                if i % 64 == 0 {
                    vis.z_index(Some((i / 64) as i32 + 1));
                }
                children.push(n);
            }
            tx.set_children(NodeId::ROOT, &children);
            tx.commit_into(&mut changes);
            children
        };
        backend.commit(&store, &changes).expect("initial commit");
        (store, changes, backend, nodes)
    }

    pub fn bench_inspector_1k(c: &mut Criterion) {
        let mut group = c.benchmark_group("inspector_1k_nodes");

        // 1. Inspector OFF: 64-node PaintOnly commit + disabled overlay check.
        {
            let (mut store, mut changes, mut backend, nodes) = build_1000_node_in_viewport_grid();
            let mut inspector = SkiaInspector::new();
            let mut tick = 0u8;
            group.bench_function("off_commit_64_dirty", |b| {
                b.iter(|| {
                    tick = tick.wrapping_add(1);
                    let mut tx = store.tx();
                    for (i, &n) in nodes.iter().take(64).enumerate() {
                        tx.edit::<Visual>(n).background(Rgba::rgb(
                            (i as u8).wrapping_add(tick),
                            90,
                            160,
                        ));
                    }
                    tx.commit_into(&mut changes);
                    let stats = backend.commit(&store, &changes).expect("off commit");
                    let ov = inspector.build_overlays(&backend, &store, 0);
                    black_box((stats.mutation_count, ov.is_some()));
                });
            });
        }

        // 2. Inspector ON: 64-node PaintOnly commit + build_overlays (box-model + 64 flashes + SC badges + full-tree warnings).
        {
            let (mut store, mut changes, mut backend, nodes) = build_1000_node_in_viewport_grid();
            let mut inspector = SkiaInspector::new();
            inspector.set_flags_with_store(&mut backend, &store, InspectorFlags::ALL);
            inspector.set_inspected_node(Some(nodes[0]));
            let mut tick = 0u8;
            group.bench_function("on_commit_64_dirty_and_build_overlays", |b| {
                b.iter(|| {
                    tick = tick.wrapping_add(1);
                    let mut tx = store.tx();
                    for (i, &n) in nodes.iter().take(64).enumerate() {
                        tx.edit::<Visual>(n).background(Rgba::rgb(
                            (i as u8).wrapping_add(tick),
                            90,
                            160,
                        ));
                    }
                    tx.commit_into(&mut changes);
                    let stats = backend.commit(&store, &changes).expect("on commit");
                    inspector.record_commit(&backend, &store, &changes);
                    let ov = inspector
                        .build_overlays(&backend, &store, 350)
                        .expect("inspector overlays");
                    black_box((stats.mutation_count, ov.rects.len(), ov.labels.len()));
                });
            });
        }

        // 3. Inspector ON: steady-state build_overlays only (cached warnings + hovered box + 64 flashes + SC badges).
        {
            let (mut store, mut changes, mut backend, nodes) = build_1000_node_in_viewport_grid();
            let mut inspector = SkiaInspector::new();
            inspector.set_flags_with_store(&mut backend, &store, InspectorFlags::ALL);
            inspector.set_inspected_node(Some(nodes[0]));
            let mut tx = store.tx();
            for (i, &n) in nodes.iter().take(64).enumerate() {
                tx.edit::<Visual>(n)
                    .background(Rgba::rgb((i as u8).wrapping_add(5), 90, 160));
            }
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("seed flashes");
            inspector.record_commit(&backend, &store, &changes);
            // Warm warning cache for this commit epoch.
            let _ = inspector.build_overlays(&backend, &store, 350);
            group.bench_function("on_build_overlays_64_flashes", |b| {
                b.iter(|| {
                    let ov = inspector
                        .build_overlays(&backend, &store, 350)
                        .expect("inspector overlays");
                    black_box((ov.rects.len(), ov.labels.len()));
                });
            });
        }

        // 4. Skia CPU raster frame OFF vs ON (320x240 surface).
        {
            let (mut store, mut changes, mut backend, nodes) = build_1000_node_in_viewport_grid();
            let mut inspector = SkiaInspector::new();
            let mut surface = CpuSkiaSurface::new(320, 240).expect("cpu skia surface");
            group.bench_function("off_rasterize_320x240", |b| {
                b.iter(|| {
                    surface
                        .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::BLACK, None)
                        .expect("render");
                    black_box(&surface);
                });
            });

            inspector.set_flags_with_store(&mut backend, &store, InspectorFlags::ALL);
            inspector.set_inspected_node(Some(nodes[0]));
            let mut tx = store.tx();
            for (i, &n) in nodes.iter().take(64).enumerate() {
                tx.edit::<Visual>(n)
                    .background(Rgba::rgb((i as u8).wrapping_add(11), 90, 160));
            }
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("seed flashes");
            inspector.record_commit(&backend, &store, &changes);
            let _ = inspector.build_overlays(&backend, &store, 350);
            group.bench_function("on_rasterize_and_overlays_320x240", |b| {
                b.iter(|| {
                    let ov = inspector.overlays().expect("overlays");
                    let layers: [&dyn PaintLayer; 1] = [ov];
                    let overlays = FramePaintLayers::new(None, &layers);
                    surface
                        .render_scene_cached_with_overlays(
                            backend.scene(),
                            1.0,
                            ColorRgba::BLACK,
                            overlays,
                            None,
                        )
                        .expect("render");
                    black_box(&surface);
                });
            });
        }

        group.finish();
    }

    criterion_group!(benches, bench_inspector_1k);
}

#[cfg(not(target_arch = "wasm32"))]
criterion::criterion_main!(native_bench::benches);

#[cfg(target_arch = "wasm32")]
fn main() {}
