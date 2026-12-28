//! Criterion micro-benchmarks for `nativeview-select`: O(1) sparse row reads and zero-copy
//! `SelectOptionsView` indexing/iteration.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_select::{
        Select, SelectIndex, SelectOptionItem, SelectOptions, SelectValue, read_select_options,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_select_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let opts = SelectOptions::new(vec![
            SelectOptionItem::new("us", "United States"),
            SelectOptionItem::new("de", "Germany"),
            SelectOptionItem::new("jp", "Japan"),
            SelectOptionItem::new("gb", "United Kingdom"),
        ]);
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64i32 {
            let n = tx.create();
            SelectValue {
                options: Some(opts.clone()),
                selected_index: SelectIndex(i % 4),
                placeholder: "Choose".to_owned(),
                sizing_labels: String::new(),
                disabled: false,
                label: "Country".to_owned(),
                tint: Some(Rgba::rgb(37, 99, 235)),
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("select_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0usize;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Select>(black_box(n))
                        && let Some(view) = read_select_options(&store, row.options())
                        && let Some(idx) = row.selected_index().as_usize()
                        && let Some(opt) = view.get(idx)
                    {
                        sum += opt.label.len();
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_select_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
