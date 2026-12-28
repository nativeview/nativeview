//! Criterion micro-benchmark for `nativeview-segmented-control-web` SSR rendering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_web::WebBackend;
    use nativeview_segmented_control::{
        SegmentIndex, SegmentOptionItem, SegmentedControlValue, SegmentedOptions,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_segmented_control_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let opts = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week"),
            SegmentOptionItem::new("month", "Month"),
        ]);
        let mut children = Vec::with_capacity(16);
        for i in 0..16i32 {
            let n = tx.create();
            SegmentedControlValue {
                sizing_labels: opts.sizing_labels(),
                options: Some(opts.clone()),
                selected_index: SegmentIndex(i % 3),
                disabled: false,
                label: "Period".to_owned(),
                tint: None,
            }
            .write(&mut tx, n);
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut ChangeSet::default());

        let mut web = WebBackend::new();
        nativeview_segmented_control_web::register(web.table_registry_mut());

        c.bench_function("segmented_control_web_ssr_16", |b| {
            b.iter(|| black_box(web.render_ssr(black_box(&store))));
        });
    }

    criterion_group!(benches, bench_segmented_control_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
