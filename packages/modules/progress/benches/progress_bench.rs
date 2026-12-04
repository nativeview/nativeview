//! Criterion micro-benchmarks for `nativeview-progress`: determinate/timer `fraction_at` and sparse
//! `NodeStore` row reads.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_progress::Progress;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_progress_hot_paths(c: &mut Criterion) {
        c.bench_function("progress_compute_fraction_timer", |b| {
            b.iter(|| {
                let mut acc = 0.0f32;
                for i in 0..64i64 {
                    if let Some(f) = Progress::compute_fraction(
                        0.0,
                        1.0,
                        false,
                        false,
                        black_box(1_700_000_000),
                        black_box(1_700_000_600),
                        black_box(1_700_000_000 + i * 10),
                    ) {
                        acc += f;
                    }
                }
                black_box(acc)
            });
        });

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            tx.edit::<Progress>(n)
                .value(i as f32)
                .total(64.0)
                .indeterminate(i % 8 == 0)
                .tint(Some(Rgba::rgb(0, 122, 255)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("progress_read_64_rows", |b| {
            b.iter(|| {
                let mut acc = 0.0f32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Progress>(black_box(n))
                        && let Some(f) = row.fraction_at(black_box(1_700_000_000))
                    {
                        acc += f;
                    }
                }
                black_box(acc)
            });
        });
    }

    criterion_group!(benches, bench_progress_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
