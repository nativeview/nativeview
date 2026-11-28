//! Criterion micro- and macro-benchmarks for `nve-http-wasip2` measuring latency and
//! steady-state allocations/sizes via `iter_batched` (so `MockWasiExchange` setup is excluded
//! from timed and counted regions) across ready-path `block_on`, request metadata translation,
//! `OPTIONS` CORS preflight, small CBOR RPC queries, and 64 KiB+ chunked outgoing writes over
//! a 4 KiB WASI `check_write()` budget.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use core::alloc::{GlobalAlloc, Layout};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::alloc::System;
    use std::hint::black_box;

    use criterion::{criterion_group, BatchSize, Criterion, Throughput};
    use nve_http_wasip2::testing::MockWasiExchange;
    use nve_http_wasip2::{
        block_on, handle_exchange, translate_request_parts, WasiHttpConfig, WasiMethod,
    };
    use nve_rpc::{procedures, CborCodec, RpcCodec, CONTENT_TYPE_CBOR};
    use nve_server::{
        AnonymousAuth, CorsPolicy, CsrfPolicy, Cx, RpcRegistry, Server, ServerConfig,
    };

    struct BenchAlloc;
    static BENCH_ALLOCS: AtomicUsize = AtomicUsize::new(0);
    static BENCH_BYTES: AtomicUsize = AtomicUsize::new(0);

    // SAFETY: Forwards every allocation call directly to `System` while tracking call/byte counts.
    unsafe impl GlobalAlloc for BenchAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            BENCH_ALLOCS.fetch_add(1, Ordering::Relaxed);
            BENCH_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
            // SAFETY: `layout` is forwarded unchanged to `System`.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            BENCH_ALLOCS.fetch_add(1, Ordering::Relaxed);
            BENCH_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
            // SAFETY: `layout` is forwarded unchanged to `System`.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            BENCH_ALLOCS.fetch_add(1, Ordering::Relaxed);
            BENCH_BYTES.fetch_add(new_size, Ordering::Relaxed);
            // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static GLOBAL: BenchAlloc = BenchAlloc;

    procedures! {
        query BenchPing = "bench.v1.Wasi/Ping" (u64) -> u64, ();
        query BenchBlob = "bench.v1.Wasi/Blob" (u32) -> minicbor::bytes::ByteVec, ();
    }

    fn build_bench_server() -> Server<(), (), AnonymousAuth> {
        let mut reg = RpcRegistry::<(), ()>::builder();
        reg.register::<BenchPing, _, _>(|_cx: Cx<(), ()>, n: u64| async move {
            Ok(n.wrapping_add(1))
        });
        reg.register::<BenchBlob, _, _>(|_cx: Cx<(), ()>, len: u32| async move {
            Ok(minicbor::bytes::ByteVec::from(vec![0xABu8; len as usize]))
        });
        Server::new(
            (),
            reg.build(),
            AnonymousAuth,
            CsrfPolicy::allow_origins(["https://app.example.test"]),
            ServerConfig::default()
                .with_cors(CorsPolicy::allow_origins(["https://app.example.test"])),
        )
    }

    fn measure_one(label: &str, f: impl FnOnce()) {
        let a0 = BENCH_ALLOCS.load(Ordering::Relaxed);
        let b0 = BENCH_BYTES.load(Ordering::Relaxed);
        f();
        let allocs = BENCH_ALLOCS.load(Ordering::Relaxed).saturating_sub(a0);
        let bytes = BENCH_BYTES.load(Ordering::Relaxed).saturating_sub(b0);
        eprintln!("[nve-http-wasip2 bench] {label}: allocs={allocs}, bytes={bytes}");
    }

    fn encode_cbor<T: minicbor::Encode<()> + for<'b> minicbor::Decode<'b, ()>>(val: &T) -> Vec<u8> {
        let mut buf = Vec::new();
        CborCodec::default()
            .encode_into(val, &mut buf)
            .expect("encode cbor");
        buf
    }

    fn bench_http_wasip2(c: &mut Criterion) {
        let server = build_bench_server();
        let cfg = WasiHttpConfig::new();
        let ping_body = encode_cbor(&41u64);
        let blob_body = encode_cbor(&65_536u32);

        // Warm TLS and report one-shot allocation/size snapshots with MockWasiExchange setup
        // excluded from counted regions.
        let _ = block_on(async { 1usize });
        measure_one("block_on_ready_fast_path", || {
            let v = block_on(async { black_box(41u64) + 1 }).expect("ready");
            black_box(v);
        });
        {
            let (ex, handle) = MockWasiExchange::new(
                WasiMethod::Standard(http::Method::POST),
                Some("/rpc/bench.v1.Wasi/Ping"),
            );
            let ex = ex
                .with_header("content-type", CONTENT_TYPE_CBOR)
                .with_header("origin", "https://app.example.test")
                .with_body(ping_body.clone());
            measure_one("cbor_rpc_ping_roundtrip", || {
                handle_exchange(&server, ex, cfg).expect("ping");
                black_box(handle.body_len());
            });
        }
        {
            let (ex, handle) = MockWasiExchange::new(
                WasiMethod::Standard(http::Method::POST),
                Some("/rpc/bench.v1.Wasi/Blob"),
            );
            let ex = ex
                .with_header("content-type", CONTENT_TYPE_CBOR)
                .with_header("origin", "https://app.example.test")
                .with_body(blob_body.clone())
                .with_write_budget(4096, 0, 0);
            measure_one("cbor_rpc_64kib_chunked_4kib_budget", || {
                handle_exchange(&server, ex, cfg).expect("blob");
                black_box(handle.body_len());
            });
        }

        let mut g = c.benchmark_group("http_wasip2");

        g.bench_function("block_on_ready_fast_path", |b| {
            b.iter(|| {
                let v = block_on(async { black_box(41u64).wrapping_add(1) }).expect("ready");
                black_box(v)
            });
        });

        let (template_ex, _h) = MockWasiExchange::new(
            WasiMethod::Standard(http::Method::POST),
            Some("/rpc/bench.v1.Wasi/Ping"),
        );
        let template_ex = template_ex
            .with_header("content-type", CONTENT_TYPE_CBOR)
            .with_header("origin", "https://app.example.test")
            .with_header("sec-fetch-site", "same-origin");

        g.bench_function("translate_request_parts", |b| {
            b.iter(|| {
                let parts = translate_request_parts(black_box(&template_ex), black_box(&cfg))
                    .expect("translate");
                black_box(parts.headers.len())
            });
        });

        g.bench_function("options_cors_preflight_zero_body", |b| {
            b.iter_batched(
                || {
                    let (ex, handle) = MockWasiExchange::new(
                        WasiMethod::Standard(http::Method::OPTIONS),
                        Some("/rpc/bench.v1.Wasi/Ping"),
                    );
                    let ex = ex
                        .with_header("origin", "https://app.example.test")
                        .with_header("access-control-request-method", "POST");
                    (ex, handle)
                },
                |(ex, handle)| {
                    handle_exchange(&server, ex, cfg).expect("preflight");
                    black_box(handle.status())
                },
                BatchSize::SmallInput,
            );
        });

        g.bench_function("cbor_rpc_ping_roundtrip", |b| {
            b.iter_batched(
                || {
                    let (ex, handle) = MockWasiExchange::new(
                        WasiMethod::Standard(http::Method::POST),
                        Some("/rpc/bench.v1.Wasi/Ping"),
                    );
                    let ex = ex
                        .with_header("content-type", CONTENT_TYPE_CBOR)
                        .with_header("origin", "https://app.example.test")
                        .with_body(ping_body.clone());
                    (ex, handle)
                },
                |(ex, handle)| {
                    handle_exchange(&server, ex, cfg).expect("ping");
                    black_box(handle.body_len())
                },
                BatchSize::SmallInput,
            );
        });

        g.throughput(Throughput::Bytes(65_536));
        g.bench_function("cbor_rpc_64kib_chunked_4kib_budget", |b| {
            b.iter_batched(
                || {
                    let (ex, handle) = MockWasiExchange::new(
                        WasiMethod::Standard(http::Method::POST),
                        Some("/rpc/bench.v1.Wasi/Blob"),
                    );
                    let ex = ex
                        .with_header("content-type", CONTENT_TYPE_CBOR)
                        .with_header("origin", "https://app.example.test")
                        .with_body(blob_body.clone())
                        .with_write_budget(4096, 0, 0);
                    (ex, handle)
                },
                |(ex, handle)| {
                    handle_exchange(&server, ex, cfg).expect("blob");
                    black_box(handle.body_len())
                },
                BatchSize::SmallInput,
            );
        });

        g.finish();
    }

    criterion_group!(benches, bench_http_wasip2);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
