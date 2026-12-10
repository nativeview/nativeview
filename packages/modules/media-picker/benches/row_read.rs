//! Criterion micro-benchmarks for `nativeview-media-picker`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_media_picker::MediaPicker;

    let mut c = criterion::Criterion::default().configure_from_args();
    let (store, node) = support::store_with_row(7);
    c.bench_function("media_picker_row_read", |b| {
        b.iter(|| {
            store
                .try_row::<MediaPicker>(black_box(node))
                .map(|row| row.picker_id())
        });
    });
    let (_host, ops) = support::host_ops();
    let client = support::client(&ops);
    c.bench_function("media_picker_direct_capabilities", |b| {
        b.iter(|| black_box(&client).capabilities())
    });
    c.final_summary();
}
