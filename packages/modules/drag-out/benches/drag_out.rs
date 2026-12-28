#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::SurfaceToken;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_drag_out::{
    box_drag_out_host_ops, DirectDragOutClient, DragOutBackend, MemoryDragOut,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{hint::black_box, sync::Arc};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let source = Arc::new(MemoryDragOut::new());
    let ops = box_drag_out_host_ops(source.clone());
    let client =
        DirectDragOutClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("registration");
    let mut group = criterion::Criterion::default().configure_from_args();
    group.bench_function("drag_out/cached", |b| {
        b.iter(|| black_box(&source).capabilities())
    });
    group.bench_function("drag_out/direct", |b| {
        b.iter(|| black_box(&client).capabilities())
    });
    group.final_summary();
}
