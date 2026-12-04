//! Criterion micro-benchmarks for `nativeview-gauge`: fraction normalization and sparse `NodeStore`
//! row reads/writes.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_gauge::{Gauge, GaugeStyle};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_gauge_hot_paths(c: &mut Criterion) {
        c.bench_function("gauge_normalize_fraction", |b| {
            b.iter(|| {
                let mut acc = 0.0f32;
                for i in 0..64 {
                    acc += Gauge::normalize(black_box(i as f32 * 1.5), black_box(0.0), black_box(100.0));
                }
                black_box(acc)
            });
        });

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            tx.edit::<Gauge>(n)
                .value(i as f32)
                .min(0.0)
                .max(64.0)
                .style(if i % 2 == 0 {
                    GaugeStyle::Circular
                } else {
                    GaugeStyle::Linear
                })
                .label("CPU")
                .value_text("50%")
                .tint(Some(Rgba::rgb(0, 122, 255)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        c.bench_function("gauge_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0.0f32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Gauge>(black_box(n)) {
                        sum += row.normalized_fraction();
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_gauge_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
