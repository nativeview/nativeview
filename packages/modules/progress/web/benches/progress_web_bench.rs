//! Criterion micro-benchmarks for `nativeview-progress-web`: `ProgressWebSystem` SSR emission across
//! 32 progress bars.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_progress::Progress;
    use nativeview_progress_web::ProgressWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_progress_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32u8 {
            let n = tx.create();
            tx.edit::<Progress>(n)
                .value(f32::from(i) * 3.0)
                .total(100.0)
                .indeterminate(i % 4 == 0)
                .tint(Some(Rgba::rgb(0, 122, 255)));
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.register_table_system(ProgressWebSystem::with_fixed_now(1_700_000_000));

        c.bench_function("progress_web_ssr_32_bars", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_progress_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
