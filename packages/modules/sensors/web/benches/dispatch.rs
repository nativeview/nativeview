#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_sensors_web::WebSensors::default());
    let ops = nativeview_sensors::box_sensors_host_ops(backend);
    let client = nativeview_sensors::DirectSensorsClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("sensors/browser-fallback", |b| {
        b.iter(|| black_box(&client).capabilities())
    });
    group.final_summary();
}
