#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::SurfaceToken;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_sensors::{
    DirectSensorsClient, MemorySensors, SensorsBackend, box_sensors_host_ops,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{hint::black_box, sync::Arc};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let source = Arc::new(MemorySensors::default());
    let ops = box_sensors_host_ops(source.clone());
    let client =
        DirectSensorsClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("host registration");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("sensors/capabilities-direct", |b| {
        b.iter(|| black_box(&client).capabilities())
    });
    group.bench_function("sensors/capabilities-memory", |b| {
        b.iter(|| black_box(&source).capabilities())
    });
    group.final_summary();
}
