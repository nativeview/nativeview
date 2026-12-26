//! Criterion micro-benchmark for the CSS of adaptive colors.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_adaptive_paint::{SystemColor, TypedStyleAdaptiveExt};
    use nativeview_backend_web::WebBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_style::TypedStyle;

    fn bench_adaptive_paint_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = (0..32).map(|_| tx.create()).collect();
        let style = TypedStyle::new()
            .bg_adaptive(SystemColor::SurfaceElevated)
            .color_adaptive(SystemColor::LabelPrimary)
            .border_adaptive(1.0, SystemColor::BorderSubtle);
        for &node in &nodes {
            style.apply_to_tx(&mut tx, node);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_adaptive_paint_web::register(web.table_registry_mut());
        c.bench_function("adaptive_paint_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_adaptive_paint_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default().configure_from_args().final_summary();
}
