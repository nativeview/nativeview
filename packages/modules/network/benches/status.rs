#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::SurfaceToken;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_network::{
    DirectNetworkClient, MemoryNetwork, NetworkBackend, box_network_host_ops,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{hint::black_box, sync::Arc};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let source = Arc::new(MemoryNetwork::default());
    let ops = box_network_host_ops(source.clone());
    let client =
        DirectNetworkClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("host registration");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("network/cached", |b| b.iter(|| black_box(&source).status()));
    group.bench_function("network/direct", |b| b.iter(|| black_box(&client).status()));
    group.final_summary();
}
