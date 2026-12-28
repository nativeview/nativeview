#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_location_web::WebLocation::default());
    let ops = nativeview_location::box_location_host_ops(backend);
    let client = nativeview_location::DirectLocationClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("location/browser-fallback", |b| {
        b.iter(|| black_box(&client).authorization_status())
    });
    group.final_summary();
}
