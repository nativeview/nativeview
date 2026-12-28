//! Criterion micro-benchmarks for `nativeview-gpu-canvas-web`: SSR rendering of `GpuSurface`
//! nodes and BGRA8-to-RGBA8 pixel normalization.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_gpu_canvas::{GpuSurface, GpuSurfaceFrameHub};
    use nativeview_gpu_canvas_web::{normalize_rgba8_pixels, GpuSurfaceWebSystem};
    use nativeview_resources::external_frame::FramePixelFormat;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_gpu_surface_web(c: &mut Criterion) {
        let hub = Arc::new(GpuSurfaceFrameHub::new());
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(16);
        for i in 1..=16u32 {
            let n = tx.create();
            tx.edit::<GpuSurface>(n).surface_id(nativeview_gpu_canvas::GpuSurfaceId(i)).frame_rev(1);
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut()
            .register(GpuSurfaceWebSystem::with_hub(hub));

        c.bench_function("gpu_surface_web_ssr_16_surfaces", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });

        let bgra_64x64 = vec![0x80u8; 64 * 64 * 4];
        c.bench_function("gpu_surface_web_normalize_bgra_64x64", |b| {
            b.iter(|| {
                let out = normalize_rgba8_pixels(
                    64,
                    64,
                    64 * 4,
                    FramePixelFormat::Bgra8,
                    black_box(&bgra_64x64),
                );
                black_box(out.map_or(0, |v| v.len()))
            });
        });
    }

    criterion_group!(benches, bench_gpu_surface_web);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
