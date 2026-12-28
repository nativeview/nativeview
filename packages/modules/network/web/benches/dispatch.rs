#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::{hint::black_box, sync::Arc};
    let backend = Arc::new(nativeview_network_web::WebNetwork::default());
    let ops = nativeview_network::box_network_host_ops(backend);
    let client = nativeview_network::DirectNetworkClient::from_owned_ops(
        &ops,
        nativeview_abi::SurfaceToken::NULL,
    )
    .expect("registered host");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("network/browser-fallback", |b| {
        b.iter(|| black_box(&client).status())
    });
    group.final_summary();
}
