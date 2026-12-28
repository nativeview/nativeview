//! Criterion micro-benchmarks for `nativeview-select-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_select_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let opts = SelectOptions::new(vec![
            SelectOptionItem::new("us", "United States"),
            SelectOptionItem::new("de", "Germany"),
            SelectOptionItem::new("jp", "Japan"),
            SelectOptionItem::new("gb", "United Kingdom"),
        ]);
        let mut nodes = Vec::with_capacity(32);
        for i in 0..32i32 {
            let n = tx.create();
            SelectValue {
                options: Some(opts.clone()),
                selected_index: SelectIndex((i % 5) - 1),
                placeholder: "Choose country".to_owned(),
                sizing_labels: String::new(),
                disabled: i % 8 == 0,
                label: "Country".to_owned(),
                tint: Some(Rgba::rgb(37, 99, 235)),
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_select_web::register(web.table_registry_mut());

        c.bench_function("select_web_ssr_32", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_select_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
