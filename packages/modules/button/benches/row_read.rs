//! Criterion micro-benchmarks for `nativeview-button`: O(1) sparse row reads for `Button` and `Pressable`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_button::{Button, Pressable};

    let mut c = criterion::Criterion::default().configure_from_args();
    let (store, btn, press) = support::store_with_rows();
    c.bench_function("button_row_read", |b| {
        b.iter(|| {
            store
                .try_row::<Button>(black_box(btn))
                .map(|row| (row.label().len(), row.variant(), row.size(), row.role()))
        });
    });
    c.bench_function("pressable_row_read", |b| {
        b.iter(|| {
            store
                .try_row::<Pressable>(black_box(press))
                .map(|row| (row.role(), row.disabled(), row.loading()))
        });
    });
    c.final_summary();
}
