//! Criterion micro-benchmarks for `nativeview-time-picker`: O(1) sparse row reads and zero-alloc
//! time formatting/parsing.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_time_picker::{
        TimePicker, TimePickerValue, format_iso_time, parse_iso_time, step_time_seconds,
    };

    fn bench_time_picker_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64i32 {
            let n = tx.create();
            TimePickerValue {
                value: 32_400 + i * 60,
                min: 28_800,
                max: 64_800,
                step_seconds: 60,
                use_24h: true,
                disabled: false,
                placeholder: "HH:MM".to_owned(),
                label: "Time".to_owned(),
                tint: None,
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("time_picker_read_and_iso_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0i64;
                let mut buf = [0u8; 8];
                for &n in &nodes {
                    if let Some(row) = store.try_row::<TimePicker>(black_box(n))
                        && let Some(s) = format_iso_time(row.value(), false, &mut buf)
                        && let Some(parsed) = parse_iso_time(s)
                    {
                        sum += step_time_seconds(parsed, row.min(), row.max(), row.step_seconds(), 1)
                            .unwrap_or(parsed) as i64;
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_time_picker_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
