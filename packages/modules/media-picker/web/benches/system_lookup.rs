//! Criterion micro-benchmark for `nativeview-media-picker-web`: the registry lookup of its table system.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_backend_web::WebTableRegistry;
    use nativeview_store::NvTable;
    use nativeview_media_picker::MediaPicker;

    let mut registry = WebTableRegistry::new();
    nativeview_media_picker_web::register(&mut registry);
    let mut c = criterion::Criterion::default().configure_from_args();
    c.bench_function("media_picker_web_system_lookup", |b| {
        b.iter(|| registry.get(black_box(MediaPicker::slot())).is_some());
    });
    c.final_summary();
}
