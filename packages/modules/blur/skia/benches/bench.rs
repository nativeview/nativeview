//! Criterion benchmarks for `nativeview-blur-skia`: warm direct-paint frames of 16 backdrop-blur
//! surfaces (cached `ImageFilter` per sigma) with circular and continuous (squircle) corners.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_backend_skia::{CpuSkiaSurface, SkiaBackend};
    use nativeview_blur::{BlurMaterial, BlurSurface};
    use nativeview_blur_skia::BlurSkiaSystem;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{CornerCurve, Layout, Visual};

    const SIDE: f32 = 256.0;

    fn scene(curve: CornerCurve) -> (NodeStore, SkiaBackend) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(SIDE))
                .height(Length::points(SIDE));
            let mut nodes = Vec::with_capacity(16);
            for i in 0..16u8 {
                let n = tx.create();
                tx.edit::<Layout>(n)
                    .width(Length::points(56.0))
                    .height(Length::points(56.0));
                tx.edit::<Visual>(n).border_radius(14.0).corner_curve(curve);
                tx.edit::<BlurSurface>(n)
                    .material(if i % 2 == 0 { BlurMaterial::Regular } else { BlurMaterial::Thick })
                    .intensity(0.8)
                    .tint(Some(Rgba::new(240, 245, 255, 64)));
                nodes.push(n);
            }
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.register_table_system(BlurSkiaSystem::new());
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport { width: SIDE, height: SIDE, scale_factor: 1.0 },
        );
        backend.commit(&store, &changes).expect("commit blur scene");
        (store, backend)
    }

    fn bench_blur_skia_frame(c: &mut Criterion) {
        let mut group = c.benchmark_group("blur_skia_frame_16_surfaces");
        for (name, curve) in [("circular", CornerCurve::Circular), ("continuous", CornerCurve::Continuous)] {
            let (store, backend) = scene(curve);
            let (scene, registry) = backend.scene_paint_parts();
            let mut cpu = CpuSkiaSurface::new(SIDE as u32, SIDE as u32).expect("cpu surface");
            // Warm the per-sigma filter cache so the loop measures steady-state frames.
            cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
                .expect("warm blur scene");
            group.bench_function(name, |b| {
                b.iter(|| {
                    cpu.render_scene_cached_with_plugins(
                        black_box(scene),
                        1.0,
                        ColorRgba::BLACK,
                        Some((&store, registry)),
                    )
                    .expect("render blur scene");
                });
            });
        }
        group.finish();
    }

    criterion_group!(benches, bench_blur_skia_frame);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
