#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_app_lifecycle_web::WebAppLifecycle::new());
    let ops = nativeview_app_lifecycle::box_app_lifecycle_host_ops(backend);
    let client = nativeview_app_lifecycle::DirectAppLifecycleClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("app_lifecycle/browser-fallback", |b| {
        b.iter(|| black_box(&client).state())
    });
    group.final_summary();
}
