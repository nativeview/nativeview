//! Criterion micro-benchmarks for `nativeview-toggle-web`: `ToggleWebSystem` SSR emission across
//! 32 toggle nodes.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_toggle::Toggle;
    use nativeview_toggle_web::ToggleWebSystem;

    fn bench_toggle_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32u8 {
            let n = tx.create();
            tx.edit::<Toggle>(n)
                .checked(i % 2 == 0)
                .disabled(i % 8 == 0)
                .label("Feature toggle")
                .tint(Some(Rgba::rgb(52, 199, 89)));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ToggleWebSystem::new());

        c.bench_function("toggle_web_ssr_32_switches", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_toggle_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
