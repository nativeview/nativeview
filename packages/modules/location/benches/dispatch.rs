#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::SurfaceToken;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_location::{
    DirectLocationClient, LocationBackend, MemoryLocation, box_location_host_ops,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{hint::black_box, sync::Arc};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let source = Arc::new(MemoryLocation::default());
    let ops = box_location_host_ops(source.clone());
    let client =
        DirectLocationClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("host registration");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("location/status-direct", |b| {
        b.iter(|| black_box(&client).authorization_status())
    });
    group.bench_function("location/status-memory", |b| {
        b.iter(|| black_box(&source).authorization_status())
    });
    group.final_summary();
}
