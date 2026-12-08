//! Criterion micro-benchmarks for `nativeview-shader-web`: `ShaderWebSystem` SSR emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_abi::ColorRgba;
    use nativeview_backend_web::WebBackend;
    use nativeview_shader::{ShaderPreset, ShaderView};
    use nativeview_shader_web::ShaderWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_shader_web_ssr(c: &mut Criterion) {
        let mut web = WebBackend::new();
        web.register_table_system(ShaderWebSystem::new());

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::preset(ShaderPreset::MeshGradient)
            .uniform_color("uColorA", ColorRgba::rgb(37, 99, 235))
            .uniform_color("uColorB", ColorRgba::rgb(124, 58, 237))
            .animate(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("shader_web_render_ssr_mesh_gradient", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_shader_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
