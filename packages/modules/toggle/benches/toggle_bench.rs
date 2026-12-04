//! Criterion micro-benchmarks for `nativeview-toggle`: sparse `NodeStore` row writes and O(1) reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_toggle::Toggle;

    fn bench_toggle_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            tx.edit::<Toggle>(n)
                .checked(i % 2 == 0)
                .disabled(i % 8 == 0)
                .label("Toggle item")
                .tint(Some(Rgba::rgb(52, 199, 89)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("toggle_read_64_rows", |b| {
            b.iter(|| {
                let mut count = 0usize;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Toggle>(black_box(n)) {
                        count += usize::from(row.checked()) + row.label().len();
                    }
                }
                black_box(count)
            });
        });
    }

    criterion_group!(benches, bench_toggle_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
