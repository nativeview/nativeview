//! Criterion benchmarks for `nativeview-companion`: canonical URI parsing, zero-alloc scheme
//! classification, binary `NvCodec` persistence round-trip, Dev Sheet snapshot collection, and
//! idle Launcher tick latency.

use std::hint::black_box;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::SurfaceId;
use nativeview_codec::{NvDecode, NvEncode};
use nativeview_companion::{
    classify_uri_scheme, CompanionConfig, CompanionController, CompanionUri, RecentAppEntry,
};
use nativeview_engine::Viewport;
use nv_runtime::SurfaceRuntime;

nativeview_test_support::install_counting_allocator!();

fn bench_companion(c: &mut Criterion) {
    let open_uri = "nv://open?url=https%3A%2F%2Fnativeview.org%2Fdocs%2Fmodules%2Fcamera%3Ftab%3Dapi";
    let pair_uri = "nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=0123456789abcdef&w=390&h=844&cert_hash=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let https_uri = "https://nativeview.org/docs/modules/camera";

    c.bench_function("companion/classify_uri_scheme", |b| {
        b.iter(|| {
            let k1 = classify_uri_scheme(black_box(open_uri));
            let k2 = classify_uri_scheme(black_box(pair_uri));
            let k3 = classify_uri_scheme(black_box(https_uri));
            black_box((k1, k2, k3));
        });
    });

    c.bench_function("companion/parse_nv_open", |b| {
        b.iter(|| {
            let parsed = CompanionUri::parse(black_box(open_uri), false).expect("parse open");
            black_box(parsed);
        });
    });

    c.bench_function("companion/parse_nv_pair", |b| {
        b.iter(|| {
            let parsed = CompanionUri::parse(black_box(pair_uri), false).expect("parse pair");
            black_box(parsed);
        });
    });

    c.bench_function("companion/parse_universal_link", |b| {
        b.iter(|| {
            let parsed = CompanionUri::parse(black_box(https_uri), false).expect("parse https");
            black_box(parsed);
        });
    });

    let sample_entry = RecentAppEntry {
        url: https_uri.to_owned(),
        canonical_origin: "https://nativeview.org".to_owned(),
        origin_id: "0123456789abcdef0123456789abcdef".to_owned(),
        name: "Native View Docs".to_owned(),
        route: "/docs/modules/camera".to_owned(),
        last_opened_ms: 1_700_000_000_000,
        wasm_size_bytes: 284_120,
        trust_tier: 0,
    };

    c.bench_function("companion/recent_entry_codec_roundtrip", |b| {
        b.iter(|| {
            let bytes = black_box(&sample_entry).encode_to_vec().expect("encode");
            let decoded = RecentAppEntry::decode_exact(black_box(&bytes)).expect("decode");
            black_box(decoded);
        });
    });

    let controller = CompanionController::in_memory();
    let mut primary = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 480.0,
            height: 840.0,
            scale_factor: 2.0,
        },
    );
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("warmup 1");
    let _ = primary.tick_ex(1.0 / 60.0, 32).expect("warmup 2");

    // Keep an origin listening without answering so guest I/O cannot complete
    // inside the measured owner-thread operation.
    let origin = TcpListener::bind("127.0.0.1:0").expect("bind stalled origin");
    let target = format!("http://{}/docs", origin.local_addr().unwrap());
    let loading = CompanionController::new(CompanionConfig {
        allow_local_dev: true,
        ..CompanionConfig::default()
    });
    let mut surface = SurfaceRuntime::new(
        SurfaceId::new(2, 0),
        Viewport { width: 480.0, height: 840.0, scale_factor: 2.0 },
    );
    loading.attach_primary(surface.weak_ref()).unwrap();
    surface.tick_ex(1.0 / 60.0, 16).unwrap();
    let ((), allocs) = nativeview_test_support::count_allocs(|| {
        loading.open_url(&target).unwrap();
        surface.tick_ex(1.0 / 60.0, 32).unwrap();
    });
    loading.go_home().unwrap();
    eprintln!("Companion open-to-loading-frame owner-thread allocations: {allocs}");

    c.bench_function("companion/open_to_loading_frame", |b| {
        let mut now_ms = 48;
        b.iter_custom(|iterations| {
            let mut duration = Duration::ZERO;
            for _ in 0..iterations {
                let started = Instant::now();
                loading.open_url(black_box(&target)).unwrap();
                black_box(surface.tick_ex(1.0 / 60.0, now_ms).unwrap().changed);
                duration += started.elapsed();
                loading.go_home().unwrap();
                now_ms += 16;
            }
            duration
        });
    });

    c.bench_function("companion/dev_sheet_snapshot", |b| {
        b.iter(|| {
            let snap = controller.dev_sheet_snapshot();
            black_box(snap.frame_count);
        });
    });

    c.bench_function("companion/launcher_idle_tick", |b| {
        let mut now = 64u64;
        b.iter(|| {
            now += 16;
            let out = primary.tick_ex(1.0 / 60.0, black_box(now)).expect("tick");
            black_box(out.changed);
        });
    });
}

criterion_group!(benches, bench_companion);
criterion_main!(benches);
