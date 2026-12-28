#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::SurfaceToken;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_app_lifecycle::{
    box_app_lifecycle_host_ops, AppLifecycleBackend, DirectAppLifecycleClient, MemoryAppLifecycle,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{hint::black_box, sync::Arc};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let source = Arc::new(MemoryAppLifecycle::new());
    let ops = box_app_lifecycle_host_ops(source.clone());
    let client =
        DirectAppLifecycleClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("registration");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("app_lifecycle/cached", |b| {
        b.iter(|| black_box(&source).state())
    });
    group.bench_function("app_lifecycle/direct", |b| {
        b.iter(|| black_box(&client).state())
    });
    group.final_summary();
}
