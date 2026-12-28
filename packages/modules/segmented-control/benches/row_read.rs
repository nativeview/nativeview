//! Criterion micro-benchmarks for `nativeview-segmented-control`: O(1) sparse row reads and
//! zero-copy `SegmentedOptionsView` indexing/iteration.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_segmented_control::{
        SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedControlValue, SegmentedOptions,
        read_segmented_options,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_segmented_control_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let opts = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week"),
            SegmentOptionItem::new("month", "Month"),
            SegmentOptionItem::new("year", "Year"),
        ]);
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64i32 {
            let n = tx.create();
            SegmentedControlValue {
                sizing_labels: opts.sizing_labels(),
                options: Some(opts.clone()),
                selected_index: SegmentIndex(i % 4),
                disabled: false,
                label: "Period".to_owned(),
                tint: Some(Rgba::rgb(37, 99, 235)),
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("segmented_control_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0usize;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<SegmentedControl>(black_box(n))
                        && let Some(view) = read_segmented_options(&store, row.options())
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

    criterion_group!(benches, bench_segmented_control_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
