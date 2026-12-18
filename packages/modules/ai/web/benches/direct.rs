//! Direct-FFI dispatch through `nativeview-ai-web`'s host table (`WebAi`, the shared
//! `MemoryAiBackend` off `wasm32`): the per-call codec and vtable cost a browser page pays on top
//! of the Prompt API itself.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::SurfaceToken;
    use nativeview_ai::{AiBackend as _, DirectAiClient};
    use nativeview_ai_web::{web_ai, web_ai_host_ops};

    fn bench_web_ai(c: &mut Criterion) {
        let ops = web_ai_host_ops(web_ai());
        let client = DirectAiClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("valid ai host ops");
        c.bench_function("ai_web_availability_direct", |b| {
            b.iter(|| black_box(client.availability()));
        });
        c.bench_function("ai_web_capabilities_direct", |b| {
            b.iter(|| black_box(client.capabilities()));
        });
    }

    criterion_group!(benches, bench_web_ai);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default().configure_from_args().final_summary();
}
