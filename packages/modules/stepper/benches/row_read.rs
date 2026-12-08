//! Criterion micro-benchmarks for `nativeview-stepper`: O(1) sparse row reads and stepping math.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_stepper::{Stepper, StepperValue, step_stepper_value};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_stepper_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u16 {
            let n = tx.create();
            StepperValue {
                value: f32::from(i),
                min: 0.0,
                max: 100.0,
                step: 1.0,
                wraps: false,
                disabled: false,
                label: "Qty".to_owned(),
                tint: None,
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("stepper_read_and_step_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0.0f32;
                for &n in &nodes {
                    if let Some(row) = store.try_row::<Stepper>(black_box(n)) {
                        sum += step_stepper_value(
                            row.value(),
                            row.min(),
                            row.max(),
                            row.step(),
                            row.wraps(),
                            1,
                        )
                        .unwrap_or(row.value());
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_stepper_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
