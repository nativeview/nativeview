//! Criterion micro-benchmarks for `nativeview-checkbox`: O(1) sparse row reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_checkbox::{Checkbox, CheckboxState};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_checkbox_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            let state = match i % 3 {
                0 => CheckboxState::Unchecked,
                1 => CheckboxState::Checked,
                _ => CheckboxState::Indeterminate,
            };
            tx.edit::<Checkbox>(n)
                .state(state)
                .disabled(i % 8 == 0)
                .label("Checkbox item")
                .tint(Some(Rgba::rgb(37, 99, 235)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("checkbox_read_64_rows", |b| {
            b.iter(|| {
                let mut count = 0usize;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Checkbox>(black_box(n)) {
                        count += usize::from(row.state().is_checked()) + row.label().len();
                    }
                }
                black_box(count)
            });
        });
    }

    criterion_group!(benches, bench_checkbox_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
