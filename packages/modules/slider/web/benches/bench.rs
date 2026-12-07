//! Criterion micro-benchmarks for `nativeview-slider-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_slider::Slider;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_slider_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32u32 {
            let n = tx.create();
            tx.edit::<Slider>(n)
                .value((i as f32) * 3.0)
                .min(0.0)
                .max(100.0)
                .step(1.0)
                .vertical(i % 4 == 0)
                .label("Slider")
                .tint(Some(Rgba::rgb(37, 99, 235)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_slider_web::register(web.table_registry_mut());

        c.bench_function("slider_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_slider_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
