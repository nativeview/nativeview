//! Integration tests for `export_nv_wasm_app!`, `WasmGuestApp`, and `WasmGuestHandleTable`
//! covering handle lifecycle, invalid-handle guards, env seeding, `NV0V` v2 event dispatch,
//! pointer captures, `nv_guest_tick` + guest timers + `AppTickHook` publish overrides,
//! `NvBinValue` props, state snapshots, Direct-FFI completions/events, and `NVHB` v1 window insets.

mod fixture;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::ByteTransport;
use nativeview_abi::{
    clear_guest_timer_driver, clear_runtime_color_scheme, clear_runtime_dpr,
    clear_runtime_platform_kind_raw, clear_runtime_platform_os_raw, decode_publish_overrides,
    register_guest_timer_driver, runtime_color_scheme, runtime_dpr, runtime_platform_kind_raw,
    runtime_platform_os_raw, BinWriter, ColorScheme, DispatchResult, EventBatchBuf, EventFlags,
    FrameId, GuestTickDemand, GuestTickResult, GuestTimerDriver, KeyEventInput, KeyOutcome,
    LocalAsyncTable, NodeId, NvBufferSlice, NvGuestAbiInfo, NvHostEventBatchBuilder, NvHostStatus,
    SurfaceId, TimestampUs, WasmHostTransport, METHOD_WINDOW_REQUEST_FRAME,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_SAFE_AREA_INSETS, NV_GUEST_ABI_INFO_BYTES,
    NV_GUEST_ABI_VERSION, NV_GUEST_DIRECT_MSG_COMPLETION, NV_GUEST_DIRECT_MSG_EVENT,
    NV_GUEST_DIRECT_MSG_HOST_BATCH, NV_GUEST_PROPS_BIN_MAP, NV_GUEST_PROPS_COLOR_SCHEME,
    NV_GUEST_PROPS_RESTORE_STATE, NV_GUEST_TICK_PHASE_FRAME, NV_GUEST_TICK_PHASE_POLL_ASYNC,
    PasteEventInput, NV_KEYBOARD_INSET_FLAG_VISIBLE, NV_OVERRIDE_OPACITY, NV_OVERRIDE_TRANSLATE_X,
    NV_SETTLED_TRANSFORM, NV_SETTLED_VISUAL, RUNTIME_ENV_UNSET, SERVICE_WINDOW,
    WASM_HOST_REQ_ID_BIT,
};
use nativeview_engine::app::wasm_export::{
    decode_guest_captures, guest_abi_info, write_guest_abi_info, WasmGuestApp,
    WasmGuestHandleTable,
};
use nativeview_tables::tables::core_tables_schema_hash;

use fixture::{FullGuestTestApp, MotionValueSettleTestApp, TestSyscalls};

// Verify `export_nv_wasm_app!` expands cleanly on native targets as well as `wasm32`.
nativeview_engine::export_nv_wasm_app!(FullGuestTestApp);

static ENV_TEST_LOCK: Mutex<()> = Mutex::new(());

struct EnvTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl EnvTestGuard {
    fn lock() -> Self {
        Self(ENV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for EnvTestGuard {
    fn drop(&mut self) {
        clear_guest_timer_driver();
        clear_runtime_platform_os_raw();
        clear_runtime_platform_kind_raw();
        clear_runtime_color_scheme();
        clear_runtime_dpr();
    }
}

#[test]
fn guest_abi_info_and_handle_table_lifecycle_and_invalid_guards() {
    let _env_guard = EnvTestGuard::lock();
    // SAFETY: Null pointer returns 0 without dereferencing.
    assert_eq!(unsafe { write_guest_abi_info(core::ptr::null_mut()) }, 0);

    let mut raw = [0u8; NV_GUEST_ABI_INFO_BYTES];
    // SAFETY: `raw` is 16 writable bytes.
    let written = unsafe { write_guest_abi_info(raw.as_mut_ptr()) };
    assert_eq!(written, NV_GUEST_ABI_INFO_BYTES as u32);
    let parsed = NvGuestAbiInfo::from_le_bytes(&raw).expect("parse header");
    assert_eq!(parsed, guest_abi_info());
    assert_eq!(parsed.abi_version, NV_GUEST_ABI_VERSION);
    assert_eq!(parsed.table_schema_hash, core_tables_schema_hash());

    let syscalls = TestSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&syscalls));
    let mut table = WasmGuestHandleTable::<FullGuestTestApp>::new();

    assert_eq!(table.with_mut(0, 777, |_| 1), 777);
    assert_eq!(table.with_mut(0x0001_0001, 777, |_| 1), 777);
    assert_eq!(table.with_mut(0x0000_0001, 777, |_| 1), 777);
    assert!(table.destroy(0).is_none());
    assert!(table.destroy(0x0001_0001).is_none());

    let guest = WasmGuestApp::<FullGuestTestApp>::create_with_transport(
        SurfaceId::new(1, 0),
        1,
        0,
        ColorScheme::Dark as u32,
        3.0f32.to_bits(),
        transport.clone(),
    );
    let log = Arc::clone(&guest.app().lifecycle_log);
    let h1 = table.insert(guest);
    assert_ne!(h1, 0);
    assert_eq!(table.live_count(), 1);

    let removed = table.destroy(h1).expect("live handle removed");
    assert_eq!(table.live_count(), 0);
    // Slot generation is already advanced and handle invalidated BEFORE dropping `removed`.
    assert!(table.destroy(h1).is_none());
    assert_eq!(table.with_mut(h1, 999, |_| 1), 999);
    assert!(
        log.lock().unwrap().is_empty(),
        "app must not drop inside table.destroy borrow"
    );
    drop(removed);
    assert_eq!(
        *log.lock().unwrap(),
        vec!["hook_drop", "unbind_direct_host", "unbind_host", "app_drop"]
    );

    let h2 = table.insert(WasmGuestApp::<FullGuestTestApp>::create_with_transport(
        SurfaceId::new(2, 0),
        0,
        2,
        ColorScheme::Light as u32,
        2.0f32.to_bits(),
        transport,
    ));
    assert_ne!(h2, h1);
    assert_eq!(table.with_mut(h1, 555, |_| 1), 555);
    assert_eq!(
        table.with_mut(h2, 555, |g| g.app().surface_id.raw()),
        SurfaceId::new(2, 0).raw()
    );
    assert!(table.destroy(h2).is_some());
}

#[test]
fn guest_end_to_end_env_render_dispatch_captures_props_tick_overrides_and_nvhb() {
    let _env_guard = EnvTestGuard::lock();
    let syscalls = TestSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&syscalls));
    let surface_id = SurfaceId::new(7, 1);

    let mut guest = WasmGuestApp::<FullGuestTestApp>::create_with_transport(
        surface_id,
        1,
        0,
        ColorScheme::Dark as u32,
        3.0f32.to_bits(),
        transport.clone(),
    );

    // 1. Runtime env & app traits seeded cleanly.
    assert_eq!(runtime_platform_os_raw(), 1);
    assert_eq!(runtime_platform_kind_raw(), 0);
    assert_eq!(runtime_color_scheme(), Some(ColorScheme::Dark));
    assert_eq!(runtime_dpr(), Some(3.0));
    assert_eq!(guest.app().color_scheme, Some(ColorScheme::Dark));
    assert_eq!(guest.app().scale_factor, Some(3.0));

    let host_cb = guest.app().host_cbs.expect("NV_IFACE_HOST bound");
    let mut out_len = 0usize;
    // SAFETY: `host_cb` is bound to `guest`'s live pinned transport.
    let host_rc = unsafe {
        (host_cb.invoke.unwrap())(
            host_cb.host_ctx,
            SERVICE_WINDOW,
            METHOD_WINDOW_REQUEST_FRAME,
            0,
            NvBufferSlice::EMPTY,
            core::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(host_rc, NvHostStatus::Ok.as_i32());
    let direct_env = guest.app().direct_env.expect("NV_IFACE_DIRECT_HOST bound");
    // SAFETY: `direct_env` is bound to `guest`'s live pinned transport.
    unsafe { direct_env.wake_host() };
    assert_eq!(syscalls.wakes.load(Ordering::Relaxed), 2);

    // 2. Render dirty -> bytes, clean -> empty.
    assert_eq!(guest.render(FrameId(1)), b"NV02:1");
    assert!(guest.render(FrameId(2)).is_empty());

    // 3. Dispatch NV0V v2 batch -> DispatchResult flags + captures + emitted events.
    let mut batch = EventBatchBuf::new();
    batch.push_press(surface_id, NodeId::new(5, 1), TimestampUs(100), 12.0, 24.0);
    batch.push_key_down(KeyEventInput {
        surface: surface_id,
        node: NodeId::new(5, 1),
        timestamp: TimestampUs(101),
        key: "Escape",
        code: "Escape",
        flags: EventFlags::EMPTY,
        key_code: 27,
    });
    let bits = guest.dispatch(&batch.to_wire_bytes());
    let res = DispatchResult::from_bits_retain(bits);
    assert!(res.is_dirty());
    assert!(res.is_close_request());
    assert_eq!(res.key_outcome(), KeyOutcome::Unconsumed);
    assert!(!res.contains(DispatchResult::DEFAULT_PREVENTED));
    assert_eq!(guest.dispatch(b"BAD!"), 0);
    let mut paste = EventBatchBuf::new();
    assert!(paste.push_paste(PasteEventInput::text(surface_id, NodeId::new(5, 1), TimestampUs(102), "text")));
    assert_eq!(guest.dispatch(&paste.to_wire_bytes()), DispatchResult::DEFAULT_PREVENTED.bits());

    let cap_bytes = guest.drain_captures().to_vec();
    let decoded_caps = decode_guest_captures(&cap_bytes).expect("decode captures");
    assert_eq!(decoded_caps.len(), 1);
    assert_eq!(decoded_caps[0].node, NodeId::new(5, 1));
    assert_eq!(decoded_caps[0].id, 2);
    assert_eq!(decoded_caps[0].capture, 1);
    assert!(guest.drain_captures().is_empty());

    let emitted_wire = guest.drain_emitted().to_vec();
    let emitted_batch = EventBatchBuf::decode_wire(&emitted_wire).expect("decode emitted NV0V");
    assert_eq!(emitted_batch.len(), 1);
    assert_eq!(
        emitted_batch.as_validated().get(0).unwrap().custom_name(),
        "clicked"
    );

    // 4. set_props (BinMap, ColorScheme, RestoreState) + snapshot.
    let mut bw = BinWriter::new();
    bw.map(|map| {
        map.key("route").str("/docs/camera");
        map.key("count").i64(42);
    });
    let map_bytes = bw.finish().expect("encode props map");
    assert_eq!(guest.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &map_bytes), 1);
    assert_eq!(guest.app().route_prop.as_deref(), Some("/docs/camera"));
    assert_eq!(guest.app().count_prop, Some(42));

    let mut scalar_bw = BinWriter::new();
    scalar_bw.i64(7);
    assert_eq!(
        guest.set_props(NV_GUEST_PROPS_BIN_MAP, 0, &scalar_bw.finish().unwrap()),
        0
    );

    assert_eq!(
        guest.set_props(NV_GUEST_PROPS_COLOR_SCHEME, ColorScheme::Light as u32, &[]),
        1
    );
    assert_eq!(guest.app().color_scheme, Some(ColorScheme::Light));
    assert_eq!(runtime_color_scheme(), Some(ColorScheme::Light));
    assert_eq!(guest.set_props(NV_GUEST_PROPS_COLOR_SCHEME, 99, &[]), 0);

    assert_eq!(guest.snapshot(), b"SNAP-V1");
    assert_eq!(
        guest.set_props(NV_GUEST_PROPS_RESTORE_STATE, 0, b"RESTORED-BLOB"),
        1
    );
    assert_eq!(guest.app().restored_bytes, b"RESTORED-BLOB");

    // 5. Tick (timer wheel + poll_work + app.tick + AppTickHook) + collect_overrides.
    static TIMER_POLL_NOW: AtomicU64 = AtomicU64::new(0);
    TIMER_POLL_NOW.store(0, Ordering::Relaxed);
    register_guest_timer_driver(GuestTimerDriver {
        poll: |now_ms| {
            TIMER_POLL_NOW.store(now_ms, Ordering::Relaxed);
            Some(50)
        },
        next_delay: |_| Some(50),
    });

    let tick_raw = guest.tick(
        1000,
        NV_GUEST_TICK_PHASE_POLL_ASYNC | NV_GUEST_TICK_PHASE_FRAME,
    );
    let tick_res = GuestTickResult::unpack(tick_raw).expect("unpack tick result");
    assert_eq!(TIMER_POLL_NOW.load(Ordering::Relaxed), 1000);
    assert!(tick_res.dirty);
    assert!(tick_res.has_overrides);
    assert_eq!(tick_res.demand, GuestTickDemand::NextFrame);
    assert_eq!(guest.app().poll_count, 1);
    assert_eq!(guest.app().tick_count, 1);
    assert_eq!(guest.app().hook_ticks.load(Ordering::Relaxed), 1);

    let ov_bytes = guest.collect_overrides(1000).to_vec();
    assert_eq!(guest.app().hook_ticks.load(Ordering::Relaxed), 1);
    let ov_batch = decode_publish_overrides(&ov_bytes).expect("decode overrides");
    assert_eq!(ov_batch.overrides.len(), 1);
    assert_eq!(ov_batch.overrides[0].node_id, NodeId::new(42, 1));
    assert_eq!(
        ov_batch.overrides[0].mask,
        NV_OVERRIDE_OPACITY | NV_OVERRIDE_TRANSLATE_X
    );
    assert_eq!(
        ov_batch.settled,
        vec![(NodeId::new(99, 1), NV_SETTLED_VISUAL | NV_SETTLED_TRANSFORM)]
    );

    let ov_bytes2 = guest.collect_overrides(1016).to_vec();
    assert_eq!(guest.app().hook_ticks.load(Ordering::Relaxed), 2);
    assert_eq!(guest.app().hook_last_dt_ms.load(Ordering::Relaxed), 16);
    let ov_batch2 = decode_publish_overrides(&ov_bytes2).expect("decode overrides 2");
    assert!(ov_batch2.overrides[0].translate_x > 1.0);
    assert!(ov_batch2.settled.is_empty());

    clear_guest_timer_driver();

    // 6. direct_msg: partitioned async completion (0), push event (1), NVHB v1 window insets (2).
    let got_async = Arc::new(Mutex::new(None));
    let ga = Arc::clone(&got_async);
    let req_id = transport
        .call_async_cancellable(
            0x0010,
            1,
            b"req",
            Box::new(move |r| {
                *ga.lock().unwrap() = Some(r.map(|b| b.to_vec()));
            }),
        )
        .unwrap();
    assert_ne!(req_id & WASM_HOST_REQ_ID_BIT, 0);
    // High-bit WasmHostTransport ID routes strictly to transport — never double-dispatched to app.
    assert_eq!(
        guest.direct_msg(NV_GUEST_DIRECT_MSG_COMPLETION, req_id, 0, 0, b"async-reply"),
        1
    );
    assert_eq!(
        *got_async.lock().unwrap(),
        Some(Ok(b"async-reply".to_vec()))
    );
    assert!(
        guest.app().completions.is_empty(),
        "WasmHostTransport completion must not double-dispatch into app LocalAsyncTable"
    );

    // Low-half LocalAsyncTable ID routes strictly to app — never to WasmHostTransport.
    let local_table = LocalAsyncTable::new();
    let local_id = local_table.insert(Box::new(|_, _| {}));
    assert_eq!(local_id & WASM_HOST_REQ_ID_BIT, 0);
    assert_eq!(
        guest.direct_msg(
            NV_GUEST_DIRECT_MSG_COMPLETION,
            local_id,
            0,
            0,
            b"local-reply"
        ),
        1
    );
    assert_eq!(guest.app().completions.len(), 1);
    assert_eq!(guest.app().completions[0].0, local_id);
    assert_eq!(guest.app().completions[0].2, b"local-reply");
    assert_eq!(
        guest.direct_msg(NV_GUEST_DIRECT_MSG_COMPLETION, 0, 0, 0, b"zero-id"),
        0
    );

    assert_eq!(
        guest.direct_msg(NV_GUEST_DIRECT_MSG_EVENT, 0x0019, 3, 1, b"frame-ready"),
        1
    );
    assert_eq!(
        guest.app().push_events,
        vec![(0x0019, 3, 1, b"frame-ready".to_vec())]
    );

    let mut sa_payload = [0u8; 16];
    for (i, v) in [47.0f32, 0.0, 34.0, 0.0].into_iter().enumerate() {
        sa_payload[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let mut kb_payload = [0u8; 8];
    kb_payload[0..4].copy_from_slice(&310.0f32.to_le_bytes());
    kb_payload[4..6].copy_from_slice(&250u16.to_le_bytes());
    kb_payload[6..8].copy_from_slice(&(NV_KEYBOARD_INSET_FLAG_VISIBLE as u16).to_le_bytes());

    let mut host_batch = NvHostEventBatchBuilder::new();
    host_batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &sa_payload)
        .unwrap();
    host_batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb_payload)
        .unwrap();
    let nvhb_bytes = host_batch.into_bytes();
    assert_eq!(
        guest.direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, &nvhb_bytes),
        1
    );
    assert_eq!(guest.app().safe_area_insets, [47.0, 0.0, 34.0, 0.0]);
    assert_eq!(guest.app().keyboard_height, 310.0);
    assert_eq!(
        guest.app().keyboard_flags,
        NV_KEYBOARD_INSET_FLAG_VISIBLE as u16
    );
    assert_eq!(
        guest.direct_msg(NV_GUEST_DIRECT_MSG_HOST_BATCH, 0, 0, 0, b"NOT-NVHB"),
        0
    );
}

#[test]
fn motion_value_style_hook_settles_to_idle_and_resets_frame_clock() {
    let _env_guard = EnvTestGuard::lock();
    let syscalls = TestSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&syscalls));
    let mut guest = WasmGuestApp::<MotionValueSettleTestApp>::create_with_transport(
        SurfaceId::new(3, 0),
        0,
        0,
        ColorScheme::Light as u32,
        1.0f32.to_bits(),
        transport,
    );

    // Frame 0: animation runs its single frame and finishes with `publish_dirty = true`.
    let r0 = GuestTickResult::unpack(guest.tick(1000, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(r0.demand, GuestTickDemand::NextFrame);
    assert!(r0.has_overrides);
    assert_eq!(guest.app().state.lock().unwrap().dt_log, vec![0.0]);

    // Collecting overrides invokes `take_publish_dirty()`, clearing `publish_dirty`.
    let ov_bytes = guest.collect_overrides(1000).to_vec();
    assert!(!ov_bytes.is_empty());
    assert!(!guest.app().state.lock().unwrap().publish_dirty);

    // Next tick must return `Idle` (no infinite 60/120 Hz spin!).
    let r1 = GuestTickResult::unpack(guest.tick(1016, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(r1.demand, GuestTickDemand::Idle);
    assert!(!r1.has_overrides);

    // After a long idle gap (10s), triggering a new animation must start frame 0 with dt == 0.0
    // (NOT MAX_DT_S), and frame 1 at +16ms must get dt == 0.016.
    {
        let mut st = guest.app().state.lock().unwrap();
        st.dt_log.clear();
        st.frames_remaining = 2;
        st.publish_dirty = true;
    }
    let r2 = GuestTickResult::unpack(guest.tick(11_000, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(r2.demand, GuestTickDemand::NextFrame);
    let r3 = GuestTickResult::unpack(guest.tick(11_016, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(r3.demand, GuestTickDemand::NextFrame);
    let _ = guest.collect_overrides(11_016);
    let r4 = GuestTickResult::unpack(guest.tick(11_032, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(r4.demand, GuestTickDemand::Idle);

    let dts = guest.app().state.lock().unwrap().dt_log.clone();
    assert_eq!(dts.len(), 3);
    assert_eq!(dts[0], 0.0, "frame 0 after idle must have dt == 0.0");
    assert!((dts[1] - 0.016).abs() < 1e-5, "frame 1 must have dt == 0.016, got {}", dts[1]);
}

#[test]
fn stale_env_cleared_color_scheme_rejects_payload_multi_instance_and_pending_wake() {
    let _env_guard = EnvTestGuard::lock();
    let syscalls = TestSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&syscalls));

    // Seed valid env first.
    let g1 = WasmGuestApp::<FullGuestTestApp>::create_with_transport(
        SurfaceId::new(10, 0),
        1,
        2,
        ColorScheme::Dark as u32,
        2.5f32.to_bits(),
        transport.clone(),
    );
    assert_eq!(runtime_platform_os_raw(), 1);
    assert_eq!(runtime_platform_kind_raw(), 2);
    assert_eq!(runtime_color_scheme(), Some(ColorScheme::Dark));
    assert_eq!(runtime_dpr(), Some(2.5));

    // Creating a guest with invalid args must clear stale env slots instead of retaining old values.
    let mut g2 = WasmGuestApp::<FullGuestTestApp>::create_with_transport(
        SurfaceId::new(11, 0),
        999,
        999,
        99,
        f32::NAN.to_bits(),
        transport.clone(),
    );
    assert_eq!(runtime_platform_os_raw(), RUNTIME_ENV_UNSET);
    assert_eq!(runtime_platform_kind_raw(), RUNTIME_ENV_UNSET);
    assert_eq!(runtime_color_scheme(), None);
    assert_eq!(runtime_dpr(), None);

    // Non-empty payload on NV_GUEST_PROPS_COLOR_SCHEME is rejected.
    assert_eq!(
        g2.set_props(NV_GUEST_PROPS_COLOR_SCHEME, ColorScheme::Dark as u32, b"bad"),
        0
    );
    assert_eq!(g2.app().color_scheme, None);

    // Dropping g1 while g2 is live must NOT cancel pending async ops on the shared transport.
    let completed = Arc::new(Mutex::new(None));
    let c = Arc::clone(&completed);
    let req_id = transport
        .call_async_cancellable(
            0x0010,
            1,
            b"g2-op",
            Box::new(move |r| {
                *c.lock().unwrap() = Some(r.map(|b| b.to_vec()));
            }),
        )
        .unwrap();
    drop(g1);
    assert_eq!(transport.pending_async_count(), 1);
    assert_eq!(
        g2.direct_msg(NV_GUEST_DIRECT_MSG_COMPLETION, req_id, 0, 0, b"still-alive"),
        1
    );
    assert_eq!(*completed.lock().unwrap(), Some(Ok(b"still-alive".to_vec())));

    // Pending wake (e.g., timer fired during FRAME-only tick) merges NextFrame into tick demand.
    let mut g_idle = WasmGuestApp::<MotionValueSettleTestApp>::create_with_transport(
        SurfaceId::new(12, 0),
        0,
        0,
        ColorScheme::Light as u32,
        1.0f32.to_bits(),
        transport,
    );
    // Settle initial frame so hook is idle.
    let _ = g_idle.tick(100, NV_GUEST_TICK_PHASE_FRAME);
    let _ = g_idle.collect_overrides(100);
    // Capture app waker via a POLL_ASYNC tick.
    let _ = g_idle.tick(100, NV_GUEST_TICK_PHASE_POLL_ASYNC);
    let captured = g_idle
        .app()
        .captured_waker
        .lock()
        .unwrap()
        .clone()
        .expect("waker captured");
    // Wake the app waker before a FRAME-only tick (no POLL_ASYNC).
    captured.wake_by_ref();
    let res = GuestTickResult::unpack(g_idle.tick(116, NV_GUEST_TICK_PHASE_FRAME)).unwrap();
    assert_eq!(
        res.demand,
        GuestTickDemand::NextFrame,
        "pending wake bridge must merge NextFrame when POLL_ASYNC did not run"
    );
    // Running POLL_ASYNC drains the pending wake and returns Idle.
    let res2 = GuestTickResult::unpack(g_idle.tick(116, NV_GUEST_TICK_PHASE_POLL_ASYNC)).unwrap();
    assert_eq!(res2.demand, GuestTickDemand::Idle);
}
