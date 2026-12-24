//! Zero-allocation steady-state guards (`CountingAlloc`) for `WasmGuestApp` idle tick /
//! `tick_demand` / `poll_async_work` and `Nv02Sanitizer` clean-frame fast path.

use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvEvent, RawPointerInput, SurfaceId,
    TimestampUs, NV_GUEST_ABI_VERSION, NV_POINTER_TYPE_MOUSE, NV_TABLE_INTERACTION,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::{
    GuestEngineKind, Nv02Sanitizer, Nv02SanitizerConfig, PermissionStore, WasmGuestApp,
    WasmGuestConfig,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{core_tables_schema_hash, TextContent};
use nativeview_test_support::measure_allocs;
use nv_runtime::SurfaceRuntime;

nativeview_test_support::install_counting_allocator!();

fn build_minimal_guest_wasm() -> Vec<u8> {
    build_minimal_guest_wasm_with_trap_captures(false)
}

fn build_minimal_guest_wasm_with_trap_captures(trap_on_drain_captures: bool) -> Vec<u8> {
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

    let abi_version = NV_GUEST_ABI_VERSION;
    let schema_hash = core_tables_schema_hash();
    let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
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

    let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
    let mut fs = Vec::new();
    leb_u32(fn_types.len() as u32, &mut fs);
    for &t in fn_types {
        leb_u32(t, &mut fs);
    }
    section(3, &fs, &mut out);
    section(5, &[0x01, 0x00, 0x01], &mut out);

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

    let mut b0 = vec![0x00, 0x20, 0x00, 0x41];
    leb_i64(abi_version as i64, &mut b0);
    b0.extend_from_slice(&[0x36, 0x00, 0x00, 0x20, 0x00, 0x41, 0x00, 0x36, 0x00, 0x04, 0x20, 0x00, 0x42]);
    leb_i64(schema_hash as i64, &mut b0);
    b0.extend_from_slice(&[0x37, 0x00, 0x08, 0x41, 0x10, 0x0B]);

    let mut b1 = vec![0x00, 0x41];
    leb_i64(1024, &mut b1);
    b1.push(0x0B);

    let bodies = vec![
        b0,
        b1,
        vec![0x00, 0x0B],
        vec![0x00, 0x41, 0x01, 0x0B],
        vec![0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
        if trap_on_drain_captures {
            // Allow at most 1 call (initial Viewport event during first tick_ex); trap on any
            // subsequent call (e.g. during unhandled raw PointerMove).
            // i32.const 512; i32.load 0 0; if { unreachable } end;
            // i32.const 512; i32.const 1; i32.store 0 0; i64.const 0; end
            vec![
                0x00, 0x41, 0x80, 0x04, 0x28, 0x02, 0x00, 0x04, 0x40, 0x00, 0x0B, 0x41, 0x80,
                0x04, 0x41, 0x01, 0x36, 0x02, 0x00, 0x42, 0x00, 0x0B,
            ]
        } else {
            vec![0x00, 0x42, 0x00, 0x0B]
        },
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
        vec![0x00, 0x42, 0x00, 0x0B],
        vec![0x00, 0x41, 0x00, 0x0B],
    ];
    let mut cs = Vec::new();
    leb_u32(bodies.len() as u32, &mut cs);
    for b in bodies {
        leb_u32(b.len() as u32, &mut cs);
        cs.extend_from_slice(&b);
    }
    section(10, &cs, &mut out);
    out
}

fn run_idle_guest_tick_demand_and_surface_tick_zero_alloc(engine: GuestEngineKind) {
    // Positive control: prove CountingAlloc catches real heap allocations.
    let ((), ctrl) = measure_allocs(|| {
        let b = std::hint::black_box(Box::new([1u64; 8]));
        drop(b);
    });
    assert!(ctrl.allocs >= 1, "positive control must record >= 1 alloc");

    let wasm = build_minimal_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load guest");

    // Warm up initial poll & tick.
    let _ = app.poll_async_work();
    let _ = app.tick(16);

    let ((), demand_stats) = measure_allocs(|| {
        for i in 0..100u64 {
            let d = app.tick_demand(100 + i * 16);
            assert!(d.is_idle());
            assert!(!app.poll_async_work());
        }
    });
    assert_eq!(
        demand_stats.allocs, 0,
        "steady-state tick_demand + idle poll_async_work must allocate 0 times on {engine:?} (got {demand_stats:?})"
    );

    // Attach to a real SurfaceRuntime and warm up initial attach tick.
    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt.attach_app(Box::new(app)).expect("attach WasmGuestApp");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("warmup tick 1");
    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("warmup tick 2");

    let ((), rt_stats) = measure_allocs(|| {
        for i in 0..20u64 {
            let out = rt.tick_ex(1.0 / 60.0, 48 + i * 16).expect("idle tick");
            assert!(!out.changed);
            assert!(out.demand.is_idle());
        }
    });
    assert_eq!(
        rt_stats.allocs, 0,
        "steady-state SurfaceRuntime::tick_ex with idle WasmGuestApp must allocate 0 times on {engine:?} (got {rt_stats:?})"
    );
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn idle_guest_tick_demand_and_surface_tick_are_zero_alloc() {
    run_idle_guest_tick_demand_and_surface_tick_zero_alloc(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn idle_guest_tick_demand_and_surface_tick_are_zero_alloc_jsc() {
    run_idle_guest_tick_demand_and_surface_tick_zero_alloc(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn idle_guest_tick_demand_and_surface_tick_are_zero_alloc_wasmtime() {
    run_idle_guest_tick_demand_and_surface_tick_zero_alloc(GuestEngineKind::Wasmtime);
}

fn run_unhandled_pointer_move_and_dispatch_scratch_zero_alloc(engine: GuestEngineKind) {
    // 1. Minimal guest where `nv_guest_drain_captures` traps if called while unhandled, proving
    // unhandled 120Hz raw PointerMove makes 0 WASM crossings (`dispatch`, `drain_captures`,
    // `drain_emitted`) and 0 Rust heap allocations.
    let trap_wasm = build_minimal_guest_wasm_with_trap_captures(true);
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(
        SurfaceId::new(1, 0),
        "https://nativeview.org",
        Arc::clone(&perms),
    );
    cfg.engine = engine;
    let app = WasmGuestApp::load(&trap_wasm, cfg).expect("load trap-captures guest");
    let telemetry = app.telemetry();

    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt.attach_app(Box::new(app)).expect("attach WasmGuestApp");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("warmup tick 1");
    let _ = rt.drain_emitted_events();

    let mut raw_batch = EventBatchBuf::new();
    raw_batch.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::new(1, 0),
        timestamp: TimestampUs(1000),
        event: InteractionEvent::PointerMove,
        x: 10.0,
        y: 10.0,
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
    });
    let _ = rt.dispatch_events(raw_batch.as_validated()).expect("warmup move");
    let _ = rt.drain_emitted_events();

    let ((), move_stats) = measure_allocs(|| {
        for i in 0..100u32 {
            raw_batch.clear();
            raw_batch.push_pointer_raw(RawPointerInput {
                surface: SurfaceId::new(1, 0),
                timestamp: TimestampUs(2000 + u64::from(i) * 8000),
                event: InteractionEvent::PointerMove,
                x: 20.0 + (i % 200) as f32,
                y: 20.0 + (i % 200) as f32,
                pointer_id: 1,
                flags: EventFlags::EMPTY,
                buttons: 0,
                pointer_type: NV_POINTER_TYPE_MOUSE,
            });
            let _ = rt.dispatch_events(raw_batch.as_validated()).expect("move");
            let _ = rt.drain_emitted_events();
        }
    });
    assert!(
        telemetry.trap_state().is_none(),
        "unhandled raw PointerMove must not invoke nv_guest_drain_captures on {engine:?}: {:?}",
        telemetry.trap_state()
    );
    assert_eq!(
        move_stats.allocs, 0,
        "unhandled raw PointerMove + drain_emitted_events must allocate 0 times on {engine:?} (got {move_stats:?})"
    );

    // 2. Steady-state handled dispatch_events must allocate 0 times on the Rust side (reusing
    // persistent `EventBatchBuf`, `ev_wire_buf`, and guest linear-memory scratch).
    let wasm = build_minimal_guest_wasm();
    let mut cfg2 = WasmGuestConfig::new(SurfaceId::new(2, 0), "https://nativeview.org", perms);
    cfg2.engine = engine;
    let app2 = WasmGuestApp::load(&wasm, cfg2).expect("load guest");
    let mut rt2 = SurfaceRuntime::new(
        SurfaceId::new(2, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt2.attach_app(Box::new(app2)).expect("attach guest 2");
    let _ = rt2.tick_ex(1.0 / 60.0, 16).expect("warmup tick");

    let mut click_batch = EventBatchBuf::new();
    click_batch
        .try_push_raw(
            NvEvent::new(
                NV_TABLE_INTERACTION,
                SurfaceId::new(2, 0),
                NodeId::from_raw_or_null(1),
                TimestampUs(9_000_000),
                InteractionEvent::Press.event_id(),
            ),
            &[],
        )
        .expect("push press");
    let _ = rt2.dispatch_events(click_batch.as_validated()).expect("warmup press");

    let ((), dispatch_stats) = measure_allocs(|| {
        for _ in 0..50 {
            let _ = rt2.dispatch_events(click_batch.as_validated()).expect("press");
            let _ = rt2.drain_emitted_events();
        }
    });
    assert_eq!(
        dispatch_stats.allocs, 0,
        "steady-state dispatch_events + drain_emitted_events must allocate 0 times on {engine:?} (got {dispatch_stats:?})"
    );
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn unhandled_pointer_move_and_dispatch_scratch_are_zero_alloc() {
    run_unhandled_pointer_move_and_dispatch_scratch_zero_alloc(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn unhandled_pointer_move_and_dispatch_scratch_are_zero_alloc_jsc() {
    run_unhandled_pointer_move_and_dispatch_scratch_zero_alloc(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn unhandled_pointer_move_and_dispatch_scratch_are_zero_alloc_wasmtime() {
    run_unhandled_pointer_move_and_dispatch_scratch_zero_alloc(GuestEngineKind::Wasmtime);
}

#[test]
fn sanitizer_clean_frame_fast_path_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TextContent>(root).text("Hello Native View");
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);

    let mut san = Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://nativeview.org/".into()),
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer");

    // Warm up table slot tracking.
    let _ = san.sanitize_frame(&wire).expect("warmup sanitize");

    let ((), stats) = measure_allocs(|| {
        for _ in 0..50 {
            let res = san.sanitize_frame(&wire).expect("clean frame");
            assert!(matches!(res, std::borrow::Cow::Borrowed(_)));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "clean NV02 frame sanitization must allocate 0 times (got {stats:?})"
    );
}

#[test]
fn sanitizer_https_image_src_and_font_family_fast_path_is_zero_alloc() {
    use nativeview_abi::Key64;
    use nativeview_store::{FlatResource, NvTable, Res, ValidatedWords};
    use nativeview_tables::tables::Typography;

    struct TestImgUrl(&'static str);
    impl FlatResource for TestImgUrl {
        const KIND: Key64 = Key64::of("nv.res.image_src");
        type View<'a> = &'a [u32];
        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            let bytes = self.0.as_bytes();
            out.push(0);
            out.push(bytes.len() as u32);
            for chunk in bytes.chunks(4) {
                let mut buf = [0u8; 4];
                buf[..chunk.len()].copy_from_slice(chunk);
                out.push(u32::from_le_bytes(buf));
            }
            true
        }
        fn validate(words: &[u32]) -> bool {
            words.len() >= 2
        }
        fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
            words.as_slice()
        }
    }

    #[derive(NvTable)]
    #[nv_table(name = "nv.test.zero_alloc_img", storage = "sparse", flags = "publish")]
    struct TestImgTable {
        #[effect(paint)]
        #[allow(dead_code)]
        src: Res<TestImgUrl>,
    }

    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TestImgTable>(root).src(Some(&TestImgUrl("https://cdn.example.com/hero.png")));
    tx.edit::<Typography>(root)
        .font_family(Some(&nativeview_store::TextRes::from("Inter, -apple-system, sans-serif")));
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);

    let mut san = Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://nativeview.org/".into()),
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer");

    // Warm up table slot tracking.
    let _ = san.sanitize_frame(&wire).expect("warmup image frame");

    let ((), stats) = measure_allocs(|| {
        for _ in 0..50 {
            let res = san.sanitize_frame(&wire).expect("clean https image frame");
            assert!(matches!(res, std::borrow::Cow::Borrowed(_)));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "https:// ImageSrc + plain font_family sanitization must allocate 0 times (got {stats:?})"
    );
}
