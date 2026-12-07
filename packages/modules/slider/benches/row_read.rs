//! Criterion micro-benchmarks for `nativeview-slider`: O(1) sparse row reads and range math.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_slider::{Slider, quantize_slider_value, slider_fraction};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_slider_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u32 {
            let n = tx.create();
            tx.edit::<Slider>(n)
                .value((i as f32) * 1.5)
                .min(0.0)
                .max(100.0)
                .step(0.5)
                .vertical(i % 4 == 0)
                .label("Slider item")
                .tint(Some(Rgba::rgb(37, 99, 235)));
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("slider_read_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0.0f32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Slider>(black_box(n)) {
                        let q =
                            quantize_slider_value(row.value(), row.min(), row.max(), row.step());
                        sum += slider_fraction(q, row.min(), row.max());
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_slider_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
