//! Adversarial runner E2E regression tests for P0 #3, P0 #9, P1 #1, P1 #4, P1 #5, and P2
//! (`last_now_ms` before first `tick()` and corrupt `GuestOverridesTickHook` payload trapping).

#![cfg(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
))]

mod e2e_fixture;

use core::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, EventBatchBuf, EventFlags,
    GuestTickResult, InteractionEvent, InterfaceId, NodeId, NvAsyncBytesDone,
    NvHostCallbacks, NvMapEntry, NvModStatus, NvPropsRef, NvStrSlice, NvSurfaceToken, NvValue,
    PointerEventInput, SurfaceId, TimestampUs, METHOD_WINDOW_SET_INSPECTOR, NV_DIRECT_ABI_VERSION,
    NV_POINTER_TYPE_MOUSE, NV_GUEST_TICK_PHASE_POLL_ASYNC, SERVICE_WINDOW,
};
use nativeview_engine::{RuntimeApp, TickDemand, Viewport};
use nativeview_guest_wasm::policy::SVC_HAPTICS;
use nativeview_guest_wasm::{GuestEngineKind, GuestExecutionMode, PermissionStore, WasmGuestApp, WasmGuestConfig};
use nv_runtime::SurfaceRuntime;

use e2e_fixture::{compile_real_guest_wasm, leb_i64, SyntheticGuestSpec};

/// Emits a WASM `call 0` (`nv_host_call`) instruction with constant arguments.
#[allow(clippy::too_many_arguments)]
fn emit_host_call(
    out: &mut Vec<u8>,
    service_id: u32,
    schema_hash: i64,
    method_id: u32,
    req_ptr: u32,
    req_len: u32,
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
    async_req_id: i64,
) {
    out.push(0x41);
    leb_i64(service_id as i32 as i64, out);
    out.push(0x42);
    leb_i64(schema_hash, out);
    out.push(0x41);
    leb_i64(method_id as i32 as i64, out);
    out.push(0x41);
    leb_i64(req_ptr as i32 as i64, out);
    out.push(0x41);
    leb_i64(req_len as i32 as i64, out);
    out.push(0x41);
    leb_i64(resp_ptr as i32 as i64, out);
    out.push(0x41);
    leb_i64(resp_cap as i32 as i64, out);
    out.push(0x41);
    leb_i64(resp_len_out as i32 as i64, out);
    out.push(0x42);
    leb_i64(async_req_id, out);
    out.extend_from_slice(&[0x10, 0x00]); // call 0 (nv_host_call)
}

fn run_p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap(
    engine: GuestEngineKind,
) {
    // 1. `nv_guest_set_props` traps (`unreachable`); `nv_hybrid_free` logs "FREE_AFTER_TRAP".
    // Verify `nv_hybrid_free` is NEVER invoked after `nv_guest_set_props` traps!
    let mut free_logs = vec![0x00]; // 0 locals
    free_logs.extend_from_slice(&[0x41, 0x02]); // level = INFO
    free_logs.push(0x41);
    leb_i64(512, &mut free_logs); // ptr = 512
    free_logs.push(0x41);
    leb_i64(15, &mut free_logs); // len = 15 ("FREE_AFTER_TRAP")
    free_logs.extend_from_slice(&[0x10, 0x01, 0x0B]); // call 1 (nv_host_log), end

    let spec1 = SyntheticGuestSpec {
        free_body: free_logs,
        set_props_body: vec![0x00, 0x00, 0x0B], // unreachable trap!
        data_segments: vec![(512, b"FREE_AFTER_TRAP".to_vec())],
        ..SyntheticGuestSpec::default()
    };
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg =
        WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", Arc::clone(&perms));
    cfg.engine = engine;
    let mut app1 = WasmGuestApp::load(&spec1.build(), cfg.clone()).expect("load spec1");
    // `validate_abi_handshake` legitimately called `free(ptr, 16)` once during load.
    let free_logs_before_trap = app1
        .log_records()
        .iter()
        .filter(|r| r.message == "FREE_AFTER_TRAP")
        .count();
    let entry = [NvMapEntry {
        key: NvStrSlice::from_str("k"),
        value: NvValue::from_str("v"),
    }];
    // SAFETY: valid slice for this call.
    let _ = app1.set_props(unsafe { NvPropsRef::from_slice(&entry) });
    assert!(app1.is_trapped());
    assert_eq!(app1.trap_state().expect("guest trapped").operation, "nv_guest_set_props");
    let free_logs_after_trap = app1
        .log_records()
        .iter()
        .filter(|r| r.message == "FREE_AFTER_TRAP")
        .count();
    assert_eq!(
        free_logs_after_trap, free_logs_before_trap,
        "free_in_guest must NEVER be called after a trap!"
    );

    // 2. `nv_guest_set_props` succeeds, but `nv_hybrid_free` traps when `len != 16`
    // (allowing `validate_abi_handshake`'s 16-byte free to pass during load) -> must record trap!
    // WASM: local.get 1 (len); i32.const 16; i32.ne; if { unreachable } end; end
    let free_trap_non16 = vec![0x00, 0x20, 0x01, 0x41, 0x10, 0x47, 0x04, 0x40, 0x00, 0x0B, 0x0B];
    let spec2 = SyntheticGuestSpec {
        free_body: free_trap_non16,
        set_props_body: vec![0x00, 0x41, 0x01, 0x0B], // returns 1 (dirty)
        ..SyntheticGuestSpec::default()
    };
    let mut app2 = WasmGuestApp::load(&spec2.build(), cfg).expect("load spec2");
    // SAFETY: valid slice for this call.
    let dirty = app2
        .set_props(unsafe { NvPropsRef::from_slice(&entry) })
        .expect("returns cleanly after free trap");
    assert!(!dirty);
    assert!(app2.is_trapped());
    assert_eq!(app2.trap_state().expect("guest trapped").operation, "nv_hybrid_free");
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap() {
    run_p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap(
        GuestEngineKind::Wasmi,
    );
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap_jsc() {
    run_p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap(
        GuestEngineKind::Jsc,
    );
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap_wasmtime() {
    run_p0_9_never_reenters_trapped_vm_via_free_in_guest_and_traps_on_free_trap(
        GuestEngineKind::Wasmtime,
    );
}

fn run_p1_1_user_gesture_granted_only_on_explicit_activation_events(engine: GuestEngineKind) {
    let wasm = compile_real_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(4, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    let mut app = WasmGuestApp::load(wasm, cfg).expect("load guest");

    // 1. Dispatch passive PointerMove & Focus -> clipboard write MUST be denied with PermissionDenied!
    let mut passive = EventBatchBuf::new();
    passive.push_pointer(PointerEventInput {
        surface: SurfaceId::new(4, 0),
        node: NodeId::NULL,
        timestamp: TimestampUs(1_000),
        event: InteractionEvent::PointerMove,
        x: 10.0,
        y: 20.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    });
    passive.push_focus(SurfaceId::new(4, 0), NodeId::NULL, TimestampUs(2_000));
    let _ = app.dispatch_events(passive.as_validated());

    let logs_passive: Vec<String> = app.log_records().into_iter().map(|r| r.message).collect();
    assert!(
        logs_passive.iter().any(|m| m.starts_with("clip_passive:Err(") && m.contains("PermissionDenied")),
        "passive PointerMove/Focus MUST NOT grant user_gesture; logs={logs_passive:?}"
    );

    // 2. Dispatch explicit Press -> clipboard write passes policy gate (returns Unsupported because no
    // clipboard host is registered in this headless unit test, NOT PermissionDenied!).
    let mut press = EventBatchBuf::new();
    press.push_press(SurfaceId::new(4, 0), NodeId::NULL, TimestampUs(3_000), 10.0, 20.0);
    let _ = app.dispatch_events(press.as_validated());

    let logs_press: Vec<String> = app.log_records().into_iter().map(|r| r.message).collect();
    assert!(
        logs_press.iter().any(|m| m.starts_with("clip_press:") && !m.contains("PermissionDenied")),
        "explicit Press MUST grant user_gesture; logs={logs_press:?}"
    );
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p1_1_user_gesture_granted_only_on_explicit_activation_events() {
    run_p1_1_user_gesture_granted_only_on_explicit_activation_events(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p1_1_user_gesture_granted_only_on_explicit_activation_events_jsc() {
    run_p1_1_user_gesture_granted_only_on_explicit_activation_events(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p1_1_user_gesture_granted_only_on_explicit_activation_events_wasmtime() {
    run_p1_1_user_gesture_granted_only_on_explicit_activation_events(GuestEngineKind::Wasmtime);
}

fn run_p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected(
    engine: GuestEngineKind,
) {
    // Guest calls SERVICE_WINDOW METHOD_WINDOW_SET_INSPECTOR in set_props and returns the status!
    // Pass resp_ptr=0, resp_cap=16*1024*1024 (way beyond 64 KiB linear memory).
    let mut body = vec![0x00]; // 0 locals
    emit_host_call(
        &mut body,
        SERVICE_WINDOW,
        0,
        METHOD_WINDOW_SET_INSPECTOR,
        0,
        0,
        0,
        16 * 1024 * 1024,
        0,
        0,
    );
    // Log whether rc == PermissionDenied (-2) or InvalidArg (-3)
    // Return `(rc == -2) ? 2 : (rc == -3) ? 3 : 9`? Actually `set_props` returns bool (`!= 0`), so
    // let's store `rc` in memory[0..4] and log it? Even simpler: return `rc == expected`!
    // Let's compare `rc` against `-2` (PermissionDenied) or `-3` (InvalidArg):
    // In fact, we can store a 4-byte marker or branch on `rc` to log `"DENIED"` vs `"INVALID"`!
    let mut full_body = vec![0x01, 0x01, 0x7F]; // 1 local i32 (index 4)
    emit_host_call(
        &mut full_body,
        SERVICE_WINDOW,
        0,
        METHOD_WINDOW_SET_INSPECTOR,
        0,
        0,
        0,
        16 * 1024 * 1024,
        0,
        0,
    );
    full_body.extend_from_slice(&[0x21, 0x04]); // local.set 4
    // if local4 == -2 (PermissionDenied) -> log "DENIED" (offset 600, len 6)
    full_body.extend_from_slice(&[0x20, 0x04, 0x41]);
    leb_i64(NvModStatus::PermissionDenied.as_i32() as i64, &mut full_body);
    full_body.extend_from_slice(&[0x46, 0x04, 0x40]); // i32.eq; if void
    full_body.extend_from_slice(&[0x41, 0x02, 0x41]);
    leb_i64(600, &mut full_body);
    full_body.extend_from_slice(&[0x41, 0x06, 0x10, 0x01, 0x0B]); // call nv_host_log; end
    // if local4 == -3 (InvalidArg) -> log "INVALD" (offset 616, len 6)
    full_body.extend_from_slice(&[0x20, 0x04, 0x41]);
    leb_i64(NvModStatus::InvalidArg.as_i32() as i64, &mut full_body);
    full_body.extend_from_slice(&[0x46, 0x04, 0x40]); // i32.eq; if void
    full_body.extend_from_slice(&[0x41, 0x02, 0x41]);
    leb_i64(616, &mut full_body);
    full_body.extend_from_slice(&[0x41, 0x06, 0x10, 0x01, 0x0B]); // call nv_host_log; end
    full_body.extend_from_slice(&[0x41, 0x00, 0x0B]); // return 0; end

    let wasm = SyntheticGuestSpec {
        set_props_body: full_body,
        data_segments: vec![(600, b"DENIED".to_vec()), (616, b"INVALD".to_vec())],
        ..SyntheticGuestSpec::default()
    }
    .build();

    let perms = Arc::new(PermissionStore::in_memory());
    let entry = [NvMapEntry {
        key: NvStrSlice::from_str("x"),
        value: NvValue::bool(true),
    }];

    // 1. Non-dev mode: METHOD_WINDOW_SET_INSPECTOR MUST return PermissionDenied.
    let mut cfg_prod =
        WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", Arc::clone(&perms));
    cfg_prod.engine = engine;
    let mut app_prod = WasmGuestApp::load(&wasm, cfg_prod).expect("load guest");
    // SAFETY: valid slice for this call.
    let _ = app_prod.set_props(unsafe { NvPropsRef::from_slice(&entry) });
    assert!(
        app_prod.log_records().iter().any(|r| r.message == "DENIED"),
        "expected PermissionDenied for SET_INSPECTOR in prod mode: {:?}",
        app_prod.log_records()
    );

    // 2. Local dev mode with host_callbacks bound: oversized resp_cap (> linear memory) MUST return
    // InvalidArg BEFORE allocating 16 MiB scratch!
    let mut cfg_dev = WasmGuestConfig::new(SurfaceId::new(1, 0), "http://127.0.0.1:8080", perms);
    cfg_dev.engine = engine;
    cfg_dev.policy.allow_local_dev = true;
    cfg_dev.sanitizer.allow_local_dev = true;
    let mut app_dev = WasmGuestApp::load(&wasm, cfg_dev).expect("load guest");
    app_dev.bind_host(Some(NvHostCallbacks {
        host_ctx: core::ptr::null_mut(),
        invoke: None,
        channel_publish: None,
    }));
    // SAFETY: valid slice for this call.
    let _ = app_dev.set_props(unsafe { NvPropsRef::from_slice(&entry) });
    assert!(
        app_dev.log_records().iter().any(|r| r.message == "INVALD"),
        "expected InvalidArg for OOB resp_cap in dev mode: {:?}",
        app_dev.log_records()
    );
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected() {
    run_p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected(
        GuestEngineKind::Wasmi,
    );
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected_jsc() {
    run_p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected_wasmtime() {
    run_p1_4_service_window_inspector_gated_and_oversized_resp_cap_rejected(
        GuestEngineKind::Wasmtime,
    );
}

fn run_p1_5_wasm_start_section_host_call_blocked_before_abi_handshake(engine: GuestEngineKind) {
    // WASM `start` section attempts `nv_host_call(0x0016, ...)` (auto-granted haptics!) BEFORE
    // `nv_guest_abi_info` runs. If `rc != PermissionDenied (-2)`, it executes `unreachable`!
    let mut start_body = vec![0x00]; // 0 locals
    emit_host_call(&mut start_body, SVC_HAPTICS, 0, 1, 0, 0, 0, 0, 0, 0);
    start_body.push(0x41);
    leb_i64(NvModStatus::PermissionDenied.as_i32() as i64, &mut start_body);
    start_body.extend_from_slice(&[0x47, 0x04, 0x40, 0x00, 0x0B, 0x0B]); // i32.ne -> if { unreachable } end

    let wasm = SyntheticGuestSpec {
        start_body: Some(start_body),
        ..SyntheticGuestSpec::default()
    }
    .build();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    // Loads cleanly ONLY because `start` observed `PermissionDenied`!
    let app = WasmGuestApp::load(&wasm, cfg).expect("start must receive PermissionDenied");
    assert!(!app.is_trapped());
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p1_5_wasm_start_section_host_call_blocked_before_abi_handshake() {
    run_p1_5_wasm_start_section_host_call_blocked_before_abi_handshake(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p1_5_wasm_start_section_host_call_blocked_before_abi_handshake_jsc() {
    run_p1_5_wasm_start_section_host_call_blocked_before_abi_handshake(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p1_5_wasm_start_section_host_call_blocked_before_abi_handshake_wasmtime() {
    run_p1_5_wasm_start_section_host_call_blocked_before_abi_handshake(GuestEngineKind::Wasmtime);
}

fn run_p2_after_ms_before_first_tick_and_corrupt_overrides_trap(engine: GuestEngineKind) {
    // 1. Guest returns `AfterMs(500)` from `nv_guest_tick` BEFORE any host `tick()` call.
    let tick_after_500 = GuestTickResult {
        dirty: false,
        has_overrides: false,
        demand: TickDemand::AfterMs(500),
    }
    .pack();
    let mut tick_body = vec![0x00, 0x42];
    leb_i64(tick_after_500 as i64, &mut tick_body);
    tick_body.push(0x0B);

    let wasm1 = SyntheticGuestSpec {
        tick_body,
        ..SyntheticGuestSpec::default()
    }
    .build();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg =
        WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", Arc::clone(&perms));
    cfg.engine = engine;
    let mut app1 = WasmGuestApp::load(&wasm1, cfg.clone()).expect("load guest");
    // `render_frame` refreshes demand before any `tick()` has established `last_now_ms`.
    let _ = app1.render_frame(nativeview_abi::FrameId(1));
    assert_eq!(
        app1.tick_demand(100_000),
        TickDemand::AfterMs(500),
        "AfterMs before first tick() must not skew against 0ms epoch"
    );

    // 2. Guest reports `has_overrides = true` and returns corrupt bytes from `nv_guest_collect_overrides`.
    let tick_ov = GuestTickResult {
        dirty: false,
        has_overrides: true,
        demand: TickDemand::NextFrame,
    }
    .pack();
    let mut tick_ov_body = vec![0x00, 0x42];
    leb_i64(tick_ov as i64, &mut tick_ov_body);
    tick_ov_body.push(0x0B);

    // Pack (ptr=700, len=5) -> corrupt override payload!
    let packed_corrupt = 700u64 | (5u64 << 32);
    let mut ov_body = vec![0x00, 0x42];
    leb_i64(packed_corrupt as i64, &mut ov_body);
    ov_body.push(0x0B);

    let wasm2 = SyntheticGuestSpec {
        tick_body: tick_ov_body,
        collect_overrides_body: ov_body,
        data_segments: vec![(700, vec![0xFF, 0xFE, 0xFD, 0xFC, 0xFB])],
        ..SyntheticGuestSpec::default()
    }
    .build();
    let app2 = WasmGuestApp::load(&wasm2, cfg).expect("load guest");
    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 300.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    rt.attach_app(Box::new(app2)).expect("attach guest to surface");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("tick guest surface");
    let out2 = rt.tick_ex(1.0 / 60.0, 32).expect("tick guest surface");
    // After corrupt overrides trap, hook cleared `has_overrides` and demand dropped to Idle!
    assert!(out2.demand.is_idle(), "expected Idle demand after corrupt overrides trap: {out2:?}");
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p2_after_ms_before_first_tick_and_corrupt_overrides_trap() {
    run_p2_after_ms_before_first_tick_and_corrupt_overrides_trap(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p2_after_ms_before_first_tick_and_corrupt_overrides_trap_jsc() {
    run_p2_after_ms_before_first_tick_and_corrupt_overrides_trap(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p2_after_ms_before_first_tick_and_corrupt_overrides_trap_wasmtime() {
    run_p2_after_ms_before_first_tick_and_corrupt_overrides_trap(GuestEngineKind::Wasmtime);
}

/// A guest that wants every frame and traps in its async poll.
fn run_trap_in_async_poll_parks_the_inline_guest(engine: GuestEngineKind) {
    let demand = GuestTickResult { dirty: false, has_overrides: false, demand: TickDemand::NextFrame }.pack();
    // local.get 2 (phase flags); i32.const POLL_ASYNC; i32.and; if { unreachable } end; i64.const demand
    let mut tick_body = vec![0x00, 0x20, 0x02, 0x41, NV_GUEST_TICK_PHASE_POLL_ASYNC as u8, 0x71, 0x04, 0x40, 0x00, 0x0B, 0x42];
    leb_i64(demand as i64, &mut tick_body);
    tick_body.push(0x0B);
    let wasm = SyntheticGuestSpec { tick_body, ..SyntheticGuestSpec::default() }.build();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    cfg.execution_mode = GuestExecutionMode::Inline;
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load");
    let _ = app.render_frame(nativeview_abi::FrameId(1));
    assert_eq!(app.tick_demand(0), TickDemand::NextFrame);
    assert!(!app.poll_async_work(), "a trapped guest has nothing to render");
    assert!(app.is_trapped());
    assert_eq!(app.tick_demand(0), TickDemand::Idle);
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn trap_in_async_poll_parks_the_inline_guest() {
    run_trap_in_async_poll_parks_the_inline_guest(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn trap_in_async_poll_parks_the_inline_guest_jsc() {
    run_trap_in_async_poll_parks_the_inline_guest(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn trap_in_async_poll_parks_the_inline_guest_wasmtime() {
    run_trap_in_async_poll_parks_the_inline_guest(GuestEngineKind::Wasmtime);
}

#[repr(C)]
struct AsyncMockOps {
    hdr: DirectOpsHeader,
}

struct PendingAsyncSlot {
    call_id: u64,
    on_done: NvAsyncBytesDone,
    done_ctx: usize,
}

static ASYNC_PENDING: Mutex<Vec<PendingAsyncSlot>> = Mutex::new(Vec::new());
static P0_3_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" fn mock_async_haptics_bridge(
    _ops: *const c_void,
    _surface: NvSurfaceToken,
    call_id: u64,
    method_id: u32,
    _req_ptr: *const u8,
    _req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    if method_id == 0 {
        return 0;
    }
    // Defer completion asynchronously so both calls stay in flight simultaneously!
    ASYNC_PENDING
        .lock()
        .expect("lock async pending")
        .push(PendingAsyncSlot {
            call_id,
            on_done,
            done_ctx: done_ctx as usize,
        });
    0
}

fn run_p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id(engine: GuestEngineKind) {
    let _guard = P0_3_LOCK
        .lock()
        .expect("lock p0_3");
    // Register an async mock bridge on haptics (auto-granted).
    let iid = InterfaceId(SVC_HAPTICS);
    let schema = 0xCAFE_BABE_0016u64;
    let ops: &'static AsyncMockOps = Box::leak(Box::new(AsyncMockOps {
        hdr: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<AsyncMockOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: schema,
        },
    }));
    // SAFETY: `ops` is leaked for the duration of the test process.
    let _ = unsafe {
        DirectHostRegistry::global().register(
            iid,
            schema,
            core::ptr::from_ref(ops).cast(),
            size_of::<AsyncMockOps>(),
        )
    };
    let _ = DirectWireBridgeRegistry::global()
        .register_wire_bridge(iid, schema, mock_async_haptics_bridge);

    // Guest submits TWO concurrent async calls reusing the EXACT SAME guest `async_req_id = 42`!
    let mut body = vec![0x00];
    emit_host_call(&mut body, SVC_HAPTICS, 0, 1, 0, 0, 0, 0, 0, 42);
    body.push(0x1A); // drop
    emit_host_call(&mut body, SVC_HAPTICS, 0, 1, 0, 0, 0, 0, 0, 42);
    body.push(0x1A); // drop
    body.extend_from_slice(&[0x41, 0x00, 0x0B]);

    let wasm = SyntheticGuestSpec {
        set_props_body: body,
        ..SyntheticGuestSpec::default()
    }
    .build();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(8, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    let mut app = WasmGuestApp::load(&wasm, cfg).expect("load guest");

    let entry = [NvMapEntry {
        key: NvStrSlice::from_str("go"),
        value: NvValue::bool(true),
    }];
    // SAFETY: valid slice for this call.
    let _ = app.set_props(unsafe { NvPropsRef::from_slice(&entry) });

    let pending = std::mem::take(&mut *ASYNC_PENDING.lock().expect("lock async pending"));
    assert_eq!(pending.len(), 2, "both concurrent calls must be in flight");
    assert_ne!(
        pending[0].call_id, pending[1].call_id,
        "host must assign distinct monotonic internal call_ids even when guest reuses async_req_id=42"
    );

    // Complete both calls — neither collides or loses tracking!
    for slot in pending {
        // SAFETY: invoking dispatcher completion callback.
        unsafe { (slot.on_done)(slot.done_ctx as *mut c_void, slot.call_id, 0, core::ptr::null(), 0) };
    }
    let _ = app.poll_async_work();
    assert!(!app.is_trapped());
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id() {
    run_p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id_jsc() {
    run_p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id_wasmtime() {
    run_p0_3_async_req_id_collision_isolated_by_host_monotonic_call_id(GuestEngineKind::Wasmtime);
}
