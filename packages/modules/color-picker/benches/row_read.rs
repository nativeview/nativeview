//! Criterion micro-benchmarks for `nativeview-color-picker`: O(1) sparse row reads and zero-alloc
//! hex color formatting/parsing.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_color_picker::{
        ColorPicker, ColorPickerValue, format_hex_rgba, parse_hex_color,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_color_picker_hot_paths(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut nodes = Vec::with_capacity(64);
        for i in 0..64u8 {
            let n = tx.create();
            ColorPickerValue {
                value: Rgba::new(i.wrapping_mul(4), 99, 235, 200),
                supports_alpha: true,
                disabled: false,
                label: "Color".to_owned(),
                tint: None,
            }
            .write(&mut tx, n);
            nodes.push(n);
        }
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut ChangeSet::default());

        c.bench_function("color_picker_read_and_hex_64_rows", |b| {
            b.iter(|| {
                let mut sum = 0u32;
                let mut buf = [0u8; 9];
                for &n in &nodes {
                    if let Some(row) = store.try_row::<ColorPicker>(black_box(n)) {
                        let s = format_hex_rgba(row.value(), &mut buf);
                        if let Some(c) = parse_hex_color(s) {
                            sum = sum.wrapping_add(c.to_word());
                        }
                    }
                }
                black_box(sum)
            });
        });
    }

    criterion_group!(benches, bench_color_picker_hot_paths);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
