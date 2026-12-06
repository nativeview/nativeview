//! Criterion micro-benchmark for `nativeview-haptics-web` Direct-FFI dispatch through
//! `WebHaptics` (the shared `MemoryHaptics` off `wasm32`; the browser per-call cost is measured on
//! real `wasm-bindgen` output, see the README).

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, BatchSize, Criterion};
    use nativeview_abi::{OwnedHostOps, SurfaceToken};
    use nativeview_haptics::{
        box_haptics_host_ops, DirectHapticsClient, HapticsBackend as _, NvModHapticsHostOps,
    };
    use nativeview_haptics_web::WebHaptics;

    fn fresh_ops() -> OwnedHostOps<NvModHapticsHostOps> {
        box_haptics_host_ops(Arc::new(WebHaptics::default()))
    }

    fn bench_web_haptics(c: &mut Criterion) {
        // A fresh backend per input keeps the recording log bounded.
        c.bench_function("haptics_web_selection_direct", |b| {
            b.iter_batched_ref(
                fresh_ops,
                |ops| {
                    let direct = DirectHapticsClient::from_owned_ops(ops, SurfaceToken::NULL)
                        .expect("valid haptics host ops");
                    black_box(direct.selection())
                },
                BatchSize::SmallInput,
            );
        });
    }

    criterion_group!(benches, bench_web_haptics);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
