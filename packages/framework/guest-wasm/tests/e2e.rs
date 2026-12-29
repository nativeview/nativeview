//! Real end-to-end tests compiling a real `wasm32-unknown-unknown` `export_nv_wasm_app!` guest
//! crate and running it inside `WasmGuestApp` on `SurfaceRuntime`, plus forwarded Direct-FFI
//! `DirectWireDispatcher` round-trips and `NV_GUEST_STATUS_BUFFER_TOO_SMALL` + `nv_host_take_reply`.

mod e2e_fixture;

use core::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{
    ColorScheme, DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, EventBatchBuf,
    EventFlags, InterfaceId, KeyEventInput, NodeId, NvAsyncBytesDone, NvDirectWireBridgeFn,
    NvHostEventBatchBuilder, NvMapEntry, NvModStatus, NvPropsRef, NvStrSlice, NvSurfaceToken,
    NvValue, SurfaceId, TimestampUs, NV_DIRECT_ABI_VERSION, NV_EVENT_WINDOW_KEYBOARD_INSETS,
    NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_GUEST_ABI_VERSION, SERVICE_WINDOW,
};
use nativeview_codec::{ByteReader, DEFAULT_MAX_BYTES};
use nativeview_engine::{RuntimeApp, Viewport};
use nativeview_guest_wasm::policy::{SVC_SECURE_STORE, SVC_VIDEO};
use nativeview_guest_wasm::{
    GuestEngineKind, GuestLoadError, GuestTrapKind, PermissionStore, WasmGuestApp, WasmGuestConfig,
    validate_guest_artifact, WasmGuestLimits, DEFAULT_MAX_TABLE_ELEMENTS,
};
use nativeview_tables::tables::core_tables_schema_hash;
use nv_runtime::SurfaceRuntime;

use e2e_fixture::{
    compile_real_guest_wasm, leb_i64, read_root_opacity, read_root_text, SyntheticGuestSpec,
};

#[cfg(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
))]
#[test]
fn guest_table_limit_matches_publication_and_runtime() {
    // The limit must accommodate guests of the published docs site's size (16,583+ elements).
    assert!(WasmGuestLimits::default().max_table_elements >= 16_583);
    let cap = u32::try_from(DEFAULT_MAX_TABLE_ELEMENTS).unwrap();

    let engines = [
        #[cfg(feature = "engine-wasmi")]
        GuestEngineKind::Wasmi,
        #[cfg(feature = "engine-wasmtime")]
        GuestEngineKind::Wasmtime,
        #[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
        GuestEngineKind::Jsc,
    ];

    for initial in [cap, cap + 1] {
        let wasm = SyntheticGuestSpec {
            table_initial: Some(initial),
            ..SyntheticGuestSpec::default()
        }
        .build();
        assert_eq!(validate_guest_artifact(&wasm).is_ok(), initial == cap);

        for &engine in &engines {
            let mut cfg = WasmGuestConfig::new(
                SurfaceId::new(1, 0),
                "https://nativeview.org",
                Arc::new(PermissionStore::in_memory()),
            );
            cfg.engine = engine;
            match WasmGuestApp::load(&wasm, cfg) {
                Ok(_) if initial == cap => {}
                Err(GuestLoadError::Instantiate(_)) if initial > cap => {}
                Ok(_) => panic!("{engine:?} admitted a table beyond the cap"),
                Err(err) => panic!("{engine:?} rejected a table at the cap: {err}"),
            }
        }
    }

    // Grow the unbounded table to the cap, then require the next growth to return -1.
    let mut create_body = vec![0x00]; // no locals
    for expected in [i64::from(cap - 1), -1] {
        create_body.extend_from_slice(&[
            0xd0, 0x70, // ref.null func
            0x41, 0x01, // i32.const 1
            0xfc, 0x0f, 0x00, // table.grow 0
            0x41, // i32.const expected
        ]);
        leb_i64(expected, &mut create_body);
        create_body.extend_from_slice(&[0x47, 0x04, 0x40, 0x00, 0x0b]); // if unequal, trap
    }
    create_body.extend_from_slice(&[0x41, 0x01, 0x0b]); // return guest handle 1
    let wasm = SyntheticGuestSpec {
        table_initial: Some(cap - 1),
        create_body,
        ..SyntheticGuestSpec::default()
    }
    .build();
    validate_guest_artifact(&wasm).expect("an unbounded table can be clamped");
    for engine in engines {
        let mut cfg = WasmGuestConfig::new(
            SurfaceId::new(1, 0),
            "https://nativeview.org",
            Arc::new(PermissionStore::in_memory()),
        );
        cfg.engine = engine;
        if let Err(err) = WasmGuestApp::load(&wasm, cfg) {
            panic!("{engine:?} did not enforce the growth cap: {err}");
        }
    }
}

fn run_incompatible_abi_is_rejected_before_guest_create(engine: GuestEngineKind) {
    let spec = SyntheticGuestSpec {
        abi_version: 999,
        schema_hash: 0xDEAD_BEEF,
        // `unreachable` proves `nv_guest_create` is never invoked when handshake rejects.
        create_body: vec![0x00, 0x00, 0x0B],
        ..SyntheticGuestSpec::default()
    };
    let wasm = spec.build();

    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    cfg.engine = engine;
    let err = match WasmGuestApp::load(&wasm, cfg) {
        Err(e) => e,
        Ok(_) => panic!("incompatible ABI must be rejected"),
    };
    assert_eq!(
        err,
        GuestLoadError::IncompatibleAbi {
            expected_version: NV_GUEST_ABI_VERSION,
            actual_version: 999,
            expected_schema_hash: core_tables_schema_hash(),
            actual_schema_hash: 0xDEAD_BEEF,
        }
    );
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn incompatible_abi_is_rejected_before_guest_create() {
    run_incompatible_abi_is_rejected_before_guest_create(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn incompatible_abi_is_rejected_before_guest_create_jsc() {
    run_incompatible_abi_is_rejected_before_guest_create(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn incompatible_abi_is_rejected_before_guest_create_wasmtime() {
    run_incompatible_abi_is_rejected_before_guest_create(GuestEngineKind::Wasmtime);
}

fn run_real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery(
    engine: GuestEngineKind,
) {
    let wasm = compile_real_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg =
        WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", Arc::clone(&perms));
    cfg.engine = engine;
    let mut trap_cfg = cfg.clone();
    trap_cfg.limits = WasmGuestLimits {
        call_fuel: 2_000_000,
        ..WasmGuestLimits::default()
    };

    let mut app = WasmGuestApp::load(wasm, cfg.clone()).expect("load real wasm32 guest");
    assert!(
        app.log_records().iter().any(|r| r.message == "guest_created"),
        "expected guest_created in nv_host_log ring buffer"
    );

    // 1. Direct RuntimeApp test: NV0V dispatch + pointer capture + close request.
    let mut ev_buf = EventBatchBuf::new();
    ev_buf.push_press(SurfaceId::new(1, 0), NodeId::NULL, TimestampUs(10_000), 10.0, 10.0);
    ev_buf.push_key_down(KeyEventInput {
        surface: SurfaceId::new(1, 0),
        node: NodeId::NULL,
        timestamp: TimestampUs(12_000),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 27,
    });
    assert!(app.dispatch_events(ev_buf.as_validated()));
    assert!(app.take_close_request());
    let mut captures = Vec::new();
    app.drain_pointer_capture_requests(&mut |c| captures.push(c));
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].key.id, 7);

    // 2. Color scheme + route + storage + 8 KiB BUFFER_TOO_SMALL/nv_host_take_reply + NVHB insets.
    assert!(app.set_color_scheme(ColorScheme::Dark));

    let route_entry = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: NvValue::from_str("/docs/modules/camera"),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&route_entry) }).expect("set route"));
    assert!(app.log_records().iter().any(|r| r.message == "route:/docs/modules/camera"));

    let storage_entry = [NvMapEntry {
        key: NvStrSlice::from_str("storage_test"),
        value: NvValue::from_str("isolated-kv-ok"),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&storage_entry) }).expect("storage Direct-FFI"));

    // 8 KiB storage reply exercises NV_GUEST_STATUS_BUFFER_TOO_SMALL + nv_host_take_reply!
    let big_entry = [NvMapEntry {
        key: NvStrSlice::from_str("large_reply_test"),
        value: NvValue::bool(true),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    let _ = app.set_props(unsafe { NvPropsRef::from_slice(&big_entry) }).expect("large reply test");
    assert!(
        app.log_records().iter().any(|r| r.message == "big_reply:8192:true"),
        "expected NV_GUEST_STATUS_BUFFER_TOO_SMALL + nv_host_take_reply round-trip, logs: {:?}",
        app.log_records()
    );

    let mut hb = NvHostEventBatchBuilder::new();
    let mut safe_payload = [0u8; 16];
    safe_payload[0..4].copy_from_slice(&44.0f32.to_le_bytes());
    hb.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe_payload)
        .expect("push safe area");
    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&300.0f32.to_le_bytes());
    hb.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_payload)
        .expect("push keyboard");
    assert!(app.dispatch_host_events(hb.as_bytes()));

    let snap = app.snapshot_state().expect("snapshot").to_vec();
    assert!(!snap.is_empty());

    // 3. Arm guest AppTickHook publish overrides (`pulse = true`).
    let pulse_entry = [NvMapEntry {
        key: NvStrSlice::from_str("pulse"),
        value: NvValue::bool(true),
    }];
    // SAFETY: entries hold valid UTF-8 string slices live for this call.
    assert!(app.set_props(unsafe { NvPropsRef::from_slice(&pulse_entry) }).expect("arm pulse"));
    assert!(app.trap_state().is_none(), "trap before attach: {:?}", app.trap_state());

    // 4. Attach to a real SurfaceRuntime and verify NV02 scene + GuestOverridesTickHook!
    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(1, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt.attach_app(Box::new(app)).expect("attach real WasmGuestApp");
    let out = rt.tick_ex(1.0 / 60.0, 16).expect("first SurfaceRuntime tick");
    assert!(out.changed);

    let scene_text = read_root_text(&rt);
    assert!(
        scene_text.contains("route=/docs/modules/camera|scheme=dark|clicks=1|insets=44,300|storage=isolated-kv-ok"),
        "unexpected rendered guest scene text: `{scene_text}`"
    );

    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("override tick");
    assert!(
        (read_root_opacity(&rt) - 0.42).abs() < 1e-3,
        "expected GuestOverridesTickHook to apply 0.42 publish-time opacity override"
    );

    // 5. Fuel-exhaustion trap recovery.
    let mut trap_app = WasmGuestApp::load(wasm, trap_cfg).expect("load trap guest");
    trap_app.restore_state(&snap).expect("restore snapshot");
    let spin_entry = [NvMapEntry {
        key: NvStrSlice::from_str("spin"),
        value: NvValue::bool(true),
    }];
    let dirty = trap_app
        // SAFETY: entries hold valid UTF-8 string slices live for this call.
        .set_props(unsafe { NvPropsRef::from_slice(&spin_entry) })
        .expect("spin call returns cleanly after trapping");
    assert!(!dirty);
    assert!(trap_app.is_trapped());
    let trap = trap_app.trap_state().expect("structured GuestTrapState");
    assert_eq!(trap.kind, GuestTrapKind::FuelExhausted);
    assert_eq!(trap.operation, "nv_guest_set_props");

    // Host recovers cleanly by attaching a brand-new guest instance onto the same SurfaceRuntime.
    let recovered = WasmGuestApp::load(wasm, cfg).expect("reload recovered guest");
    rt.attach_app(Box::new(recovered)).expect("attach recovered guest");
    let rec_out = rt.tick_ex(1.0 / 60.0, 64).expect("tick recovered guest");
    assert!(rec_out.changed);
    assert!(read_root_text(&rt).contains("route=/|scheme=light|clicks=0"));
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery() {
    run_real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery(
        GuestEngineKind::Wasmi,
    );
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery_jsc() {
    run_real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery(
        GuestEngineKind::Jsc,
    );
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery_wasmtime() {
    run_real_export_nv_wasm_app_end_to_end_on_surface_runtime_and_fuel_trap_recovery(
        GuestEngineKind::Wasmtime,
    );
}

#[repr(C)]
struct MockHostOps {
    hdr: DirectOpsHeader,
}

static RECORDED_SECURE_SERVICES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static RECORDED_VIDEO_CLOSED: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();

unsafe extern "C" fn mock_secure_store_bridge(
    _ops: *const c_void,
    _surface: NvSurfaceToken,
    call_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: `req_ptr..req_ptr+req_len` is valid for this synchronous bridge call.
    let req = if req_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(req_ptr, req_len) } };
    if method_id == 2 {
        let mut r = ByteReader::new(req);
        if let Ok(svc) = r.read_str(DEFAULT_MAX_BYTES) {
            RECORDED_SECURE_SERVICES
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .expect("lock secure services")
                .push(svc.to_owned());
        }
    }
    // SAFETY: calling dispatcher completion callback.
    unsafe { on_done(done_ctx, call_id, 0, core::ptr::null(), 0) };
    0
}

unsafe extern "C" fn mock_video_bridge(
    _ops: *const c_void,
    _surface: NvSurfaceToken,
    call_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: `req_ptr..req_ptr+req_len` is valid for this synchronous bridge call.
    let req = if req_len == 0 { &[] } else { unsafe { core::slice::from_raw_parts(req_ptr, req_len) } };
    match method_id {
        2 => {
            let sid = 77u32.to_le_bytes();
            // SAFETY: calling dispatcher completion callback with 4-byte session_id.
            unsafe { on_done(done_ctx, call_id, 0, sid.as_ptr(), sid.len()) };
            0
        }
        3 => {
            if let Some(b) = req.get(0..4) {
                let sid = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                RECORDED_VIDEO_CLOSED
                    .get_or_init(|| Mutex::new(Vec::new()))
                    .lock()
                    .expect("lock closed video")
                    .push(sid);
            }
            // SAFETY: calling dispatcher completion callback.
            unsafe { on_done(done_ctx, call_id, 0, core::ptr::null(), 0) };
            0
        }
        _ => NvModStatus::Unsupported.as_i32(),
    }
}

fn register_mock_service(
    iface: u32,
    bridge: NvDirectWireBridgeFn,
) {
    let iid = InterfaceId(iface);
    let schema = 0x1111_2222_3333_4444u64 ^ u64::from(iface);
    let ops: &'static MockHostOps = Box::leak(Box::new(MockHostOps {
        hdr: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<MockHostOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: schema,
        },
    }));
    // SAFETY: `ops` is leaked and valid for the lifetime of the test process.
    let _ = unsafe {
        DirectHostRegistry::global().register(
            iid,
            schema,
            core::ptr::from_ref(ops).cast(),
            size_of::<MockHostOps>(),
        )
    };
    let _ = DirectWireBridgeRegistry::global().register_wire_bridge(iid, schema, bridge);
}

fn run_p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher(
    engine: GuestEngineKind,
) {
    register_mock_service(SVC_SECURE_STORE, mock_secure_store_bridge);
    register_mock_service(SVC_VIDEO, mock_video_bridge);

    let wasm = compile_real_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg =
        WasmGuestConfig::new(SurfaceId::new(2, 0), "https://nativeview.org", Arc::clone(&perms));
    cfg.engine = engine;
    let mut app = WasmGuestApp::load(wasm, cfg).expect("load guest");

    let entry = [NvMapEntry {
        key: NvStrSlice::from_str("direct_forward_test"),
        value: NvValue::bool(true),
    }];
    // SAFETY: entries hold valid UTF-8 strings for this call.
    let _ = app
        .set_props(unsafe { NvPropsRef::from_slice(&entry) })
        .expect("direct_forward_test");

    let logs: Vec<String> = app.log_records().into_iter().map(|r| r.message).collect();
    assert!(
        logs.iter().any(|m| m == "ss_set:Ok(())"),
        "secure-store::set must succeed through DirectWireDispatcher; logs={logs:?}"
    );
    assert!(
        logs.iter().any(|m| m == "video:Ok(()):77:Ok(())"),
        "video::create_session + close_session must succeed without double-evaluation; logs={logs:?}"
    );

    // Verify secure-store service was single-prefixed (NEVER double-prefixed!).
    let expected_prefix = format!("nv-guest:{}:e2e_svc", app.origin_id().as_hex());
    let recorded = RECORDED_SECURE_SERVICES.get().unwrap().lock().unwrap().clone();
    assert!(
        recorded.iter().any(|s| s == &expected_prefix),
        "expected single-prefixed `{expected_prefix}`, got {recorded:?}"
    );
    assert!(
        recorded.iter().all(|s| !s.starts_with("nv-guest:") || s.matches("nv-guest:").count() == 1),
        "service name must NEVER be double-prefixed: {recorded:?}"
    );
    // Verify PermissionStore tracked exactly 1 key (not double-recorded!).
    assert_eq!(perms.tracked_secure_keys(app.origin_id()).len(), 1);

    // Verify video::close_session reached the mock host bridge with session_id 77!
    let closed = RECORDED_VIDEO_CLOSED.get().unwrap().lock().unwrap().clone();
    assert!(closed.contains(&77), "expected video session 77 closed, got {closed:?}");
}

#[cfg(feature = "engine-wasmi")]
#[test]
fn p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher() {
    run_p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher(GuestEngineKind::Wasmi);
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher_jsc() {
    run_p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher(GuestEngineKind::Jsc);
}

#[cfg(feature = "engine-wasmtime")]
#[test]
fn p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher_wasmtime() {
    run_p0_2_forwarded_direct_ffi_calls_work_through_direct_wire_dispatcher(
        GuestEngineKind::Wasmtime,
    );
}

#[cfg(all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos")))]
#[test]
fn primed_initial_frame_survives_color_scheme_mutation_before_first_render_jsc() {
    let wasm = compile_real_guest_wasm();
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(3, 0), "https://nativeview.org", perms);
    cfg.engine = GuestEngineKind::Jsc;
    let mut app = WasmGuestApp::load(wasm, cfg).expect("load guest");

    let route_entry = [NvMapEntry {
        key: NvStrSlice::from_str("route"),
        value: NvValue::from_str("/primed"),
    }];
    // SAFETY: static string slices live for this synchronous call.
    app.prime_initial_frame(Some(unsafe { NvPropsRef::from_slice(&route_entry) }));
    assert!(app.set_color_scheme(ColorScheme::Dark));

    let mut rt = SurfaceRuntime::new(
        SurfaceId::new(3, 0),
        Viewport {
            width: 400.0,
            height: 800.0,
            scale_factor: 2.0,
        },
    );
    rt.attach_app(Box::new(app)).expect("attach primed guest");
    let out1 = rt.tick_ex(1.0 / 60.0, 16).expect("tick 1 (keyframe)");
    assert!(out1.changed);
    let out2 = rt.tick_ex(1.0 / 60.0, 32).expect("tick 2 (dark delta)");
    assert!(out2.changed);
    let text = read_root_text(&rt);
    assert!(
        text.contains("route=/primed") && text.contains("scheme=dark"),
        "primed guest must deliver keyframe and then dark delta, got: `{text}`"
    );
}
