//! Criterion micro-benchmarks for `nativeview-date-picker`: O(1) sparse row reads, ISO formatting,
//! and calendar arithmetic.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_date_picker::{
        DatePicker, DatePickerValue, clamp_date, format_iso_date, parse_iso_date,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_date_picker_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64i32 {
            let n = tx.create();
            DatePickerValue {
                value: 20260101 + (i % 28),
                min: 20260101,
                max: 20261231,
                disabled: false,
                placeholder: "YYYY-MM-DD".to_owned(),
                label: "Date".to_owned(),
                tint: Some(Rgba::rgb(37, 99, 235)),
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("date_picker_read_format_parse_64", |b| {
            b.iter(|| {
                let mut sum = 0i32;
                let mut buf = [0u8; 10];
                for &n in &nodes {
                    if let Some(row) = store.try_row::<DatePicker>(black_box(n)) {
                        let c = clamp_date(row.value(), row.min(), row.max());
                        if let Some(iso) = format_iso_date(c, &mut buf)
                            && let Some(p) = parse_iso_date(iso)
                        {
                            sum = sum.wrapping_add(p);
                        }
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_date_picker_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
