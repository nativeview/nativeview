//! Criterion micro-benchmarks for `nativeview-time-picker-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_time_picker::TimePicker;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_time_picker_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32u32 {
            let n = tx.create();
            tx.edit::<TimePicker>(n)
                .value(i as i32 * 1_800)
                .step_seconds(60)
                .use_24h(i % 2 == 0);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_time_picker_web::register(web.table_registry_mut());

        c.bench_function("time_picker_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_time_picker_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
