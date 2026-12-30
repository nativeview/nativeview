//! Criterion benchmarks for `nativeview-guest-wasm`: instantiate, render, dispatch, and idle tick.

#[path = "../tests/e2e_fixture/synthetic.rs"]
mod synthetic;

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{EventBatchBuf, FrameId, Key64, SurfaceId};
use nativeview_engine::RuntimeApp;
use nativeview_guest_wasm::{
    GuestEngineKind, Nv02Sanitizer, Nv02SanitizerConfig, OriginId, PermissionStore, WasmGuestApp,
    WasmGuestConfig,
};
use synthetic::SyntheticGuestSpec;

fn bench_engine(
    c: &mut Criterion,
    prefix: &str,
    engine: GuestEngineKind,
    wasm: &[u8],
    perms: &Arc<PermissionStore>,
) {
    c.bench_function(&format!("{prefix}/instantiate"), |b| {
        b.iter(|| {
            let mut cfg = WasmGuestConfig::new(
                SurfaceId::new(1, 0),
                "https://nativeview.org",
                Arc::clone(perms),
            );
            cfg.engine = engine;
            let app = WasmGuestApp::load(black_box(wasm), cfg).expect("load guest");
            black_box(app.origin_id().as_hex().len());
        });
    });

    let mut cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://nativeview.org",
        Arc::clone(perms),
    );
    cfg.engine = engine;
    let mut app = WasmGuestApp::load(wasm, cfg).expect("load guest");

    c.bench_function(&format!("{prefix}/render_clean"), |b| {
        let mut frame = 1u64;
        b.iter(|| {
            frame += 1;
            let f = app.render_frame(FrameId(black_box(frame)));
            black_box(matches!(f, nativeview_engine::AppFrame::Clean));
        });
    });

    c.bench_function(&format!("{prefix}/dispatch_empty"), |b| {
        let empty = EventBatchBuf::new();
        b.iter(|| {
            let dirty = app.dispatch_events(black_box(empty.as_validated()));
            black_box(dirty);
        });
    });

    c.bench_function(&format!("{prefix}/idle_tick_demand"), |b| {
        let mut now = 1000u64;
        b.iter(|| {
            now += 16;
            let d = app.tick_demand(black_box(now));
            let polled = app.poll_async_work();
            black_box((d, polled));
        });
    });
}

fn bench_guest_wasm(c: &mut Criterion) {
    let engines: &[(&str, GuestEngineKind)] = &[
        #[cfg(feature = "engine-wasmi")]
        ("guest_wasm/wasmi", GuestEngineKind::Wasmi),
        #[cfg(feature = "engine-wasmtime")]
        ("guest_wasm/wasmtime", GuestEngineKind::Wasmtime),
        #[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
        ("guest_wasm/jsc", GuestEngineKind::Jsc),
    ];
    for &(prefix, engine) in engines {
        let wasm = SyntheticGuestSpec { host_imports: false, ..Default::default() }.build();
        let perms = Arc::new(PermissionStore::in_memory());
        bench_engine(c, prefix, engine, &wasm, &perms);
    }

    c.bench_function("guest_wasm/origin_id_sha256", |b| {
        b.iter(|| {
            let id = OriginId::from_canonical_origin(black_box("https://nativeview.org"));
            black_box(id);
        });
    });

    c.bench_function("guest_wasm/sanitize_uri_https", |b| {
        let san = Nv02Sanitizer::new(Nv02SanitizerConfig {
            asset_base: Some("https://nativeview.org/".into()),
            ..Nv02SanitizerConfig::default()
        })
        .expect("sanitizer");
        let _ = Key64::of("nv.res.image_src");
        b.iter(|| {
            let res = san.sanitize_uri("nv.res.image_src", black_box("https://nativeview.org/img/a.png"));
            black_box(res.is_ok());
        });
    });
}

criterion_group!(benches, bench_guest_wasm);
criterion_main!(benches);
