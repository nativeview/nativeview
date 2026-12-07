//! Criterion micro-benchmarks for `nativeview-date-picker-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_date_picker::DatePickerValue;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_date_picker_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32i32 {
            let n = tx.create();
            DatePickerValue {
                value: if i % 4 == 0 { 0 } else { 20260101 + (i % 28) },
                min: 20260101,
                max: 20261231,
                disabled: i % 8 == 0,
                placeholder: "YYYY-MM-DD".to_owned(),
                label: "Date".to_owned(),
                tint: Some(Rgba::rgb(37, 99, 235)),
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_date_picker_web::register(web.table_registry_mut());

        c.bench_function("date_picker_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_date_picker_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
