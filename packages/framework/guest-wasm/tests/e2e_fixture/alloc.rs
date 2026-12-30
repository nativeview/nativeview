//! Allocation checks that require a live guest engine.

#[path = "synthetic.rs"]
mod synthetic;

use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvEvent, RawPointerInput, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_MOUSE, NV_TABLE_INTERACTION,
};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::{GuestEngineKind, PermissionStore, WasmGuestApp, WasmGuestConfig};
use nativeview_test_support::measure_allocs;
use nv_runtime::SurfaceRuntime;
use synthetic::SyntheticGuestSpec;

fn minimal_guest() -> SyntheticGuestSpec {
    SyntheticGuestSpec { host_imports: false, ..Default::default() }
}

fn run_idle_guest_tick_demand_and_surface_tick_zero_alloc(engine: GuestEngineKind) {
    // Positive control: prove CountingAlloc catches real heap allocations.
    let ((), ctrl) = measure_allocs(|| {
        let b = std::hint::black_box(Box::new([1u64; 8]));
        drop(b);
    });
    assert!(ctrl.allocs >= 1, "positive control must record >= 1 alloc");

    let wasm = minimal_guest().build();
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
    let trap_wasm = SyntheticGuestSpec {
        // Allow at most 1 call (initial Viewport event during first tick_ex); trap on any
        // subsequent call (e.g. during unhandled raw PointerMove).
        // i32.const 512; i32.load 0 0; if { unreachable } end;
        // i32.const 512; i32.const 1; i32.store 0 0; i64.const 0; end
        drain_captures_body: vec![
            0x00, 0x41, 0x80, 0x04, 0x28, 0x02, 0x00, 0x04, 0x40, 0x00, 0x0B, 0x41, 0x80,
            0x04, 0x41, 0x01, 0x36, 0x02, 0x00, 0x42, 0x00, 0x0B,
        ],
        ..minimal_guest()
    }
    .build();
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
    let wasm = minimal_guest().build();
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
