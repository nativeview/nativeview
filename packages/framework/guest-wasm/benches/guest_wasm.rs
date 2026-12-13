//! Criterion benchmarks for `nativeview-guest-wasm`: instantiate, render, dispatch, and idle tick.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::{
    EventBatchBuf, FrameId, Key64, SurfaceId, NV_GUEST_ABI_VERSION,
};
use nativeview_engine::RuntimeApp;
use nativeview_guest_wasm::{
    GuestEngineKind, Nv02Sanitizer, Nv02SanitizerConfig, OriginId, PermissionStore, WasmGuestApp,
    WasmGuestConfig,
};
use nativeview_tables::tables::core_tables_schema_hash;

/// Builds a minimal valid `nv_guest` v1 `.wasm` module binary (no `wat` dependency) that
/// implements the full ABI handshake and clean render/dispatch/tick exports.
fn build_minimal_guest_wasm(abi_version: u32, schema_hash: u64) -> Vec<u8> {
    fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }
    fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
        loop {
            let byte = (v & 0x7F) as u8;
            v >>= 7;
            let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
            out.push(if done { byte } else { byte | 0x80 });
            if done {
                break;
            }
        }
    }
    fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
        out.push(id);
        leb_u32(body.len() as u32, out);
        out.extend_from_slice(body);
    }

    let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

    // Type section:
    // 0: (i32) -> i32                  [abi_info, alloc]
    // 1: (i32, i32) -> ()              [free]
    // 2: (i32, i32, i32, i32, i32)->i32 [create]
    // 3: (i32) -> ()                   [destroy]
    // 4: (i32, i64) -> i64             [render, collect_overrides]
    // 5: (i32, i32, i32) -> i32        [dispatch]
    // 6: (i32) -> i64                  [drain_captures, snapshot]
    // 7: (i32, i64, i32) -> i64        [tick]
    // 8: (i32, i32, i32, i32) -> i32   [set_props]
    // 9: (i32, i32, i64, i32, i32, i32, i32) -> i32 [direct_msg]
    let types: &[(&[u8], &[u8])] = &[
        (&[0x7F], &[0x7F]),
        (&[0x7F, 0x7F], &[]),
        (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[]),
        (&[0x7F, 0x7E], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F], &[0x7E]),
        (&[0x7F, 0x7E, 0x7F], &[0x7E]),
        (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
        (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
    ];
    let mut ts = Vec::new();
    leb_u32(types.len() as u32, &mut ts);
    for (p, r) in types {
        ts.push(0x60);
        leb_u32(p.len() as u32, &mut ts);
        ts.extend_from_slice(p);
        leb_u32(r.len() as u32, &mut ts);
        ts.extend_from_slice(r);
    }
    section(1, &ts, &mut out);

    // Function section (13 functions):
    // 0: abi_info (type 0)
    // 1: alloc (type 0)
    // 2: free (type 1)
    // 3: create (type 2)
    // 4: destroy (type 3)
    // 5: render (type 4)
    // 6: dispatch (type 5)
    // 7: drain_captures (type 6)
    // 8: tick (type 7)
    // 9: collect_overrides (type 4)
    // 10: set_props (type 8)
    // 11: snapshot (type 6)
    // 12: direct_msg (type 9)
    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    section(3, &fs, &mut out);

    // Memory section: 1 memory, min 1 page (64 KiB)
    section(5, &[0x01, 0x00, 0x01], &mut out);

    // Export section: memory + 13 functions
    let exports: &[(&str, u8, u32)] = &[
        ("memory", 0x02, 0),
        ("nv_guest_abi_info", 0x00, 0),
        ("nv_hybrid_alloc", 0x00, 1),
        ("nv_hybrid_free", 0x00, 2),
        ("nv_guest_create", 0x00, 3),
        ("nv_guest_destroy", 0x00, 4),
        ("nv_guest_render", 0x00, 5),
        ("nv_guest_dispatch", 0x00, 6),
        ("nv_guest_drain_captures", 0x00, 7),
        ("nv_guest_tick", 0x00, 8),
        ("nv_guest_collect_overrides", 0x00, 9),
        ("nv_guest_set_props", 0x00, 10),
        ("nv_guest_snapshot", 0x00, 11),
        ("nv_guest_direct_msg", 0x00, 12),
    ];
    let mut es = Vec::new();
    leb_u32(exports.len() as u32, &mut es);
    for &(name, kind, idx) in exports {
        leb_u32(name.len() as u32, &mut es);
        es.extend_from_slice(name.as_bytes());
        es.push(kind);
        leb_u32(idx, &mut es);
    }
    section(7, &es, &mut out);

    // Code section (13 bodies)
    let mut bodies: Vec<Vec<u8>> = Vec::new();

    // 0: abi_info(out_ptr): store abi_version at out_ptr+0, flags=0 at +4, schema_hash at +8; return 16
    let mut b0 = vec![0x00]; // 0 locals
    // i32.store offset=0: local.get 0, i32.const abi_version, i32.store align=0 offset=0
    b0.extend_from_slice(&[0x20, 0x00, 0x41]);
    leb_i64(abi_version as i64, &mut b0);
    b0.extend_from_slice(&[0x36, 0x00, 0x00]);
    // flags = 0 at offset=4
    b0.extend_from_slice(&[0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04]);
    // schema_hash at offset=8
    b0.extend_from_slice(&[0x20, 0x00, 0x42]);
    leb_i64(schema_hash as i64, &mut b0);
    b0.extend_from_slice(&[0x37, 0x00, 0x08]);
    // return 16
    b0.extend_from_slice(&[0x41, 0x10, 0x0B]);
    bodies.push(b0);

    // 1: alloc(len) -> return 1024 (bump-free fixed scratch ptr in page 0)
    let mut b1 = vec![0x00, 0x41];
    leb_i64(1024, &mut b1);
    b1.push(0x0B);
    bodies.push(b1);

    // 2: free(ptr, len) -> nop
    bodies.push(vec![0x00, 0x0B]);
    // 3: create(...) -> return 1
    bodies.push(vec![0x00, 0x41, 0x01, 0x0B]);
    // 4: destroy(handle) -> nop
    bodies.push(vec![0x00, 0x0B]);
    // 5: render(handle, frame) -> return 0 (Clean)
    bodies.push(vec![0x00, 0x42, 0x00, 0x0B]);
    // 6: dispatch(handle, ptr, len) -> return 0
    bodies.push(vec![0x00, 0x41, 0x00, 0x0B]);
    // 7: drain_captures(handle) -> return 0
    bodies.push(vec![0x00, 0x42, 0x00, 0x0B]);
    // 8: tick(handle, now_ms, phase) -> return 0 (Idle, clean, no overrides)
    bodies.push(vec![0x00, 0x42, 0x00, 0x0B]);
    // 9: collect_overrides(handle, now_ms) -> return 0
    bodies.push(vec![0x00, 0x42, 0x00, 0x0B]);
    // 10: set_props(...) -> return 0
    bodies.push(vec![0x00, 0x41, 0x00, 0x0B]);
    // 11: snapshot(handle) -> return 0
    bodies.push(vec![0x00, 0x42, 0x00, 0x0B]);
    // 12: direct_msg(...) -> return 0
    bodies.push(vec![0x00, 0x41, 0x00, 0x0B]);

    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    section(10, &cs, &mut out);
    out
}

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
    let wasm = build_minimal_guest_wasm(NV_GUEST_ABI_VERSION, core_tables_schema_hash());
    let perms = Arc::new(PermissionStore::in_memory());

    #[cfg(feature = "engine-wasmi")]
    bench_engine(c, "guest_wasm/wasmi", GuestEngineKind::Wasmi, &wasm, &perms);

    #[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
    bench_engine(c, "guest_wasm/jsc", GuestEngineKind::Jsc, &wasm, &perms);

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
