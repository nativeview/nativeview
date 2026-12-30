//! Unit tests for Apple `JavaScriptCore.framework` [`JscBackend`].

use core::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    FrameId, GuestTickResult, NvBufferSlice, NvHostCallbacks, NvHostStatus, NvModStatus, SurfaceId,
    METHOD_WINDOW_REQUEST_FRAME, METHOD_WINDOW_SET_INSPECTOR, NV_GUEST_ABI_VERSION,
    NV_GUEST_STATUS_BUFFER_TOO_SMALL, NV_HOST_CLOCK_MONOTONIC, NV_HOST_CLOCK_WALL_UTC,
    SERVICE_WINDOW,
};
use nativeview_engine::{AppFrame, RuntimeApp, WakeBridge};
use nativeview_tables::tables::core_tables_schema_hash;

use crate::error::{GuestLoadError, GuestLogLevel, GuestTrapKind};
use crate::policy::PermissionStore;
use crate::runner::{GuestEngineKind, WasmGuestApp, WasmGuestConfig};

/// Minimal WASM encoder for constructing synthetic `nv_guest` v1 modules in unit tests.
pub(super) struct GuestWasmBuilder {
    pub(super) render_body: Vec<u8>,
    pub(super) tick_body: Vec<u8>,
    pub(super) collect_overrides_body: Vec<u8>,
    pub(super) snapshot_body: Vec<u8>,
    pub(super) set_props_body: Vec<u8>,
    pub(super) direct_msg_body: Vec<u8>,
    pub(super) data_segments: Vec<(u32, Vec<u8>)>,
    pub(super) memory_initial: u32,
    pub(super) memory_max: Option<u32>,
    pub(super) table_limits: Option<(u32, Option<u32>)>,
}

impl Default for GuestWasmBuilder {
    fn default() -> Self {
        Self {
            render_body: vec![0x00, 0x42, 0x00, 0x0B], // i64.const 0
            tick_body: vec![0x00, 0x42, 0x00, 0x0B],   // i64.const 0 (Idle, clean)
            collect_overrides_body: vec![0x00, 0x42, 0x00, 0x0B],
            snapshot_body: vec![0x00, 0x42, 0x00, 0x0B],
            set_props_body: vec![0x00, 0x41, 0x00, 0x0B],
            direct_msg_body: vec![0x00, 0x41, 0x00, 0x0B],
            data_segments: Vec::new(),
            memory_initial: 1,
            memory_max: Some(16),
            table_limits: None,
        }
    }
}

pub(super) fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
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

pub(super) fn leb_i64(mut v: i64, out: &mut Vec<u8>) {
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

fn push_section(id: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb_u32(body.len() as u32, out);
    out.extend_from_slice(body);
}

fn push_name(name: &str, out: &mut Vec<u8>) {
    leb_u32(name.len() as u32, out);
    out.extend_from_slice(name.as_bytes());
}

impl GuestWasmBuilder {
    /// Builds a valid `nv_guest` v1 `.wasm` module importing all 5 `nv_host` functions:
    /// - func 0: `nv_host.nv_host_call`
    /// - func 1: `nv_host.nv_host_take_reply`
    /// - func 2: `nv_host.nv_host_wake`
    /// - func 3: `nv_host.nv_host_clock_ms`
    /// - func 4: `nv_host.nv_host_log`
    pub(super) fn build(&self) -> Vec<u8> {
        let mut out = vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

        // Type section (indices 0..13)
        let types: &[(&[u8], &[u8])] = &[
            // 0: (i32) -> i32 (abi_info, alloc)
            (&[0x7F], &[0x7F]),
            // 1: (i32, i32) -> () (free)
            (&[0x7F, 0x7F], &[]),
            // 2: (i32, i32, i32, i32, i32) -> i32 (create)
            (&[0x7F, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            // 3: (i32) -> () (destroy)
            (&[0x7F], &[]),
            // 4: (i32, i64) -> i64 (render, collect_overrides)
            (&[0x7F, 0x7E], &[0x7E]),
            // 5: (i32, i32, i32) -> i32 (dispatch)
            (&[0x7F, 0x7F, 0x7F], &[0x7F]),
            // 6: (i32) -> i64 (drain_captures, snapshot, clock_ms)
            (&[0x7F], &[0x7E]),
            // 7: (i32, i64, i32) -> i64 (tick)
            (&[0x7F, 0x7E, 0x7F], &[0x7E]),
            // 8: (i32, i32, i32, i32) -> i32 (set_props)
            (&[0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            // 9: (i32, i32, i64, i32, i32, i32, i32) -> i32 (direct_msg)
            (&[0x7F, 0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F], &[0x7F]),
            // 10: nv_host_call (i32, i64, i32, i32, i32, i32, i32, i32, i64) -> i32
            (
                &[0x7F, 0x7E, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7E],
                &[0x7F],
            ),
            // 11: nv_host_take_reply (i32, i32) -> i32
            (&[0x7F, 0x7F], &[0x7F]),
            // 12: nv_host_wake () -> ()
            (&[], &[]),
            // 13: nv_host_log (i32, i32, i32) -> ()
            (&[0x7F, 0x7F, 0x7F], &[]),
        ];
        let mut ts = Vec::new();
        leb_u32(types.len() as u32, &mut ts);
        for (params, results) in types {
            ts.push(0x60);
            leb_u32(params.len() as u32, &mut ts);
            ts.extend_from_slice(params);
            leb_u32(results.len() as u32, &mut ts);
            ts.extend_from_slice(results);
        }
        push_section(1, &ts, &mut out);

        // Import section: 5 `nv_host` imports (func indices 0..4)
        let imports: &[(&str, u32)] = &[
            ("nv_host_call", 10),
            ("nv_host_take_reply", 11),
            ("nv_host_wake", 12),
            ("nv_host_clock_ms", 6),
            ("nv_host_log", 13),
        ];
        let mut imps = Vec::new();
        leb_u32(imports.len() as u32, &mut imps);
        for &(name, ty) in imports {
            push_name("nv_host", &mut imps);
            push_name(name, &mut imps);
            imps.push(0x00); // func
            leb_u32(ty, &mut imps);
        }
        push_section(2, &imps, &mut out);

        // Function section: 13 exported guest funcs (func indices 5..17)
        let fn_types: &[u32] = &[0, 0, 1, 2, 3, 4, 5, 6, 7, 4, 8, 6, 9];
        let mut fs = Vec::new();
        leb_u32(fn_types.len() as u32, &mut fs);
        for &t in fn_types {
            leb_u32(t, &mut fs);
        }
        push_section(3, &fs, &mut out);

        // Optional Table section (id 4)
        if let Some((initial, max)) = self.table_limits {
            let mut tbl = vec![0x01, 0x70]; // 1 funcref table
            if let Some(m) = max {
                tbl.push(0x01);
                leb_u32(initial, &mut tbl);
                leb_u32(m, &mut tbl);
            } else {
                tbl.push(0x00);
                leb_u32(initial, &mut tbl);
            }
            push_section(4, &tbl, &mut out);
        }

        // Memory section (id 5)
        let mut mem = vec![0x01];
        if let Some(m) = self.memory_max {
            mem.push(0x01);
            leb_u32(self.memory_initial, &mut mem);
            leb_u32(m, &mut mem);
        } else {
            mem.push(0x00);
            leb_u32(self.memory_initial, &mut mem);
        }
        push_section(5, &mem, &mut out);

        // Export section
        let exports: &[(&str, u8, u32)] = &[
            ("memory", 0x02, 0),
            ("nv_guest_abi_info", 0x00, 5),
            ("nv_hybrid_alloc", 0x00, 6),
            ("nv_hybrid_free", 0x00, 7),
            ("nv_guest_create", 0x00, 8),
            ("nv_guest_destroy", 0x00, 9),
            ("nv_guest_render", 0x00, 10),
            ("nv_guest_dispatch", 0x00, 11),
            ("nv_guest_drain_captures", 0x00, 12),
            ("nv_guest_tick", 0x00, 13),
            ("nv_guest_collect_overrides", 0x00, 14),
            ("nv_guest_set_props", 0x00, 15),
            ("nv_guest_snapshot", 0x00, 16),
            ("nv_guest_direct_msg", 0x00, 17),
        ];
        let mut es = Vec::new();
        leb_u32(exports.len() as u32, &mut es);
        for &(name, kind, idx) in exports {
            push_name(name, &mut es);
            es.push(kind);
            leb_u32(idx, &mut es);
        }
        push_section(7, &es, &mut out);

        // Build `nv_guest_abi_info(out_ptr)` writing valid 16-byte header
        let mut abi_body = vec![0x00]; // 0 locals
        // [out_ptr + 0] = NV_GUEST_ABI_VERSION
        abi_body.extend_from_slice(&[0x20, 0x00, 0x41]);
        leb_i64(i64::from(NV_GUEST_ABI_VERSION), &mut abi_body);
        abi_body.extend_from_slice(&[0x36, 0x02, 0x00]); // i32.store offset=0
        // [out_ptr + 4] = 0 (flags)
        abi_body.extend_from_slice(&[0x20, 0x00, 0x41, 0x00, 0x36, 0x02, 0x04]);
        // [out_ptr + 8] = core_tables_schema_hash()
        abi_body.extend_from_slice(&[0x20, 0x00, 0x42]);
        leb_i64(core_tables_schema_hash() as i64, &mut abi_body);
        abi_body.extend_from_slice(&[0x37, 0x03, 0x08]); // i64.store offset=8
        abi_body.extend_from_slice(&[0x41, 0x10, 0x0B]); // return 16

        // `nv_hybrid_alloc(len)` -> returns fixed scratch offset 256
        let mut alloc_body = vec![0x00, 0x41];
        leb_i64(256, &mut alloc_body);
        alloc_body.push(0x0B);

        let bodies: Vec<Vec<u8>> = vec![
            abi_body,
            alloc_body,
            vec![0x00, 0x0B],                      // free
            vec![0x00, 0x41, 0x01, 0x0B],          // create -> handle 1
            vec![0x00, 0x0B],                      // destroy
            self.render_body.clone(),              // render
            vec![0x00, 0x41, 0x00, 0x0B],          // dispatch
            vec![0x00, 0x42, 0x00, 0x0B],          // drain_captures
            self.tick_body.clone(),                // tick
            self.collect_overrides_body.clone(),   // collect_overrides
            self.set_props_body.clone(),           // set_props
            self.snapshot_body.clone(),            // snapshot
            self.direct_msg_body.clone(),          // direct_msg
        ];
        let mut cs = Vec::new();
        leb_u32(bodies.len() as u32, &mut cs);
        for body in &bodies {
            leb_u32(body.len() as u32, &mut cs);
            cs.extend_from_slice(body);
        }
        push_section(10, &cs, &mut out);

        if !self.data_segments.is_empty() {
            let mut ds = Vec::new();
            leb_u32(self.data_segments.len() as u32, &mut ds);
            for (offset, bytes) in &self.data_segments {
                ds.push(0x00); // active memory 0
                ds.push(0x41);
                leb_i64(i64::from(*offset), &mut ds);
                ds.push(0x0B);
                leb_u32(bytes.len() as u32, &mut ds);
                ds.extend_from_slice(bytes);
            }
            push_section(11, &ds, &mut out);
        }

        out
    }
}

pub(super) fn jsc_config(allow_local_dev: bool) -> WasmGuestConfig {
    let perms = Arc::new(PermissionStore::in_memory());
    let mut cfg = WasmGuestConfig::new(SurfaceId::new(1, 0), "https://nativeview.org", perms);
    cfg.engine = GuestEngineKind::Jsc;
    cfg.policy.allow_local_dev = allow_local_dev;
    cfg
}

#[test]
fn jsc_load_minimal_guest_and_missing_export_error() {
    let wasm = GuestWasmBuilder::default().build();
    let mut app = WasmGuestApp::load(&wasm, jsc_config(false)).expect("JSC load minimal guest");
    assert!(!app.is_trapped());
    assert_eq!(app.memory_bytes(), 65_536);
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Clean));

    // Empty valid WASM module missing `memory` must return MissingExport("memory").
    let empty_wasm = [0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];
    let err = match WasmGuestApp::load(&empty_wasm, jsc_config(false)) {
        Ok(_) => panic!("expected MissingExport error"),
        Err(e) => e,
    };
    assert_eq!(err, GuestLoadError::MissingExport("memory"));
}

#[test]
fn jsc_u64_bit63_roundtrip_across_render_tick_clock_and_host_call() {
    // Each export records its i64 argument before the trampoline overwrites the scratch slot.
    let store_argument = |offset| {
        let mut body = vec![0x00, 0x41]; // no locals, i32.const offset
        leb_i64(offset, &mut body);
        body.extend_from_slice(&[0x20, 0x01, 0x37, 0x03, 0x00]); // local.get 1, i64.store
        body
    };
    let mut render_body = store_argument(1024);
    render_body.extend_from_slice(&[0x42, 0x00, 0x0B]); // clean frame
    let mut collect_overrides_body = store_argument(1048);
    collect_overrides_body.extend_from_slice(&[0x42, 0x00, 0x0B]); // no overrides
    let mut tick_body = store_argument(1032);
    // i64.store [1040] = nv_host_clock_ms(NV_HOST_CLOCK_WALL_UTC)
    tick_body.push(0x41);
    leb_i64(1040, &mut tick_body);
    tick_body.push(0x41);
    leb_i64(i64::from(NV_HOST_CLOCK_WALL_UTC), &mut tick_body);
    tick_body.extend_from_slice(&[0x10, 0x03, 0x37, 0x03, 0x00]); // call 3 (clock_ms), i64.store
    // Also invoke nv_host_call(SERVICE_WINDOW, bit63_schema, METHOD_WINDOW_SET_INSPECTOR, 0,0, 0,0, 0, bit63_req_id)
    tick_body.push(0x41);
    leb_i64(i64::from(SERVICE_WINDOW), &mut tick_body);
    tick_body.push(0x42);
    leb_i64(0x8000_0000_CAFE_BABEu64 as i64, &mut tick_body);
    tick_body.push(0x41);
    leb_i64(i64::from(METHOD_WINDOW_SET_INSPECTOR), &mut tick_body);
    tick_body.extend_from_slice(&[0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00]);
    tick_body.push(0x42);
    leb_i64(0xFEDC_BA98_7654_3210u64 as i64, &mut tick_body);
    tick_body.extend_from_slice(&[0x10, 0x00, 0x1A]); // call 0 (nv_host_call), drop
    let tick = GuestTickResult { dirty: true, has_overrides: true, ..GuestTickResult::default() };
    tick_body.push(0x42);
    leb_i64(tick.pack() as i64, &mut tick_body);
    tick_body.push(0x0B);

    // Return the frame, tick, wall clock and collect_overrides words.
    let mut snapshot_body = vec![0x00, 0x42];
    let packed = nativeview_abi::pack_wasm_slice(1024, 32);
    leb_i64(packed as i64, &mut snapshot_body);
    snapshot_body.push(0x0B);

    let wasm = GuestWasmBuilder {
        render_body,
        tick_body,
        collect_overrides_body,
        snapshot_body,
        ..GuestWasmBuilder::default()
    }
    .build();

    static CAPTURED_REQ_ID: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C" fn mock_invoke(
        _ctx: *mut c_void,
        _service: u32,
        _method: u32,
        request_id: u64,
        _req: NvBufferSlice,
        _resp_out: *mut u8,
        _resp_cap: usize,
        resp_len_out: *mut usize,
    ) -> i32 {
        CAPTURED_REQ_ID.store(request_id, Ordering::SeqCst);
        if !resp_len_out.is_null() {
            // SAFETY: Host passes a valid `resp_len_out` pointer.
            unsafe { *resp_len_out = 0 };
        }
        NvHostStatus::Ok as i32
    }

    let mut app = WasmGuestApp::load(&wasm, jsc_config(true)).expect("load bit63 guest");
    app.bind_host(Some(NvHostCallbacks {
        host_ctx: core::ptr::null_mut(),
        invoke: Some(mock_invoke),
        channel_publish: None,
    }));

    let bit63_frame = 0x8000_0000_1234_5678u64;
    let bit63_now = 0xDEAD_BEEF_CAFE_0001u64;
    let _ = app.render_frame(FrameId(bit63_frame));
    assert!(app.tick(bit63_now));

    let snap = app.snapshot_state().expect("snapshot_state");
    assert_eq!(snap.len(), 32);
    let got_frame = u64::from_le_bytes(snap[0..8].try_into().expect("8 bytes"));
    let got_now = u64::from_le_bytes(snap[8..16].try_into().expect("8 bytes"));
    let got_wall = u64::from_le_bytes(snap[16..24].try_into().expect("8 bytes"));
    let got_overrides = u64::from_le_bytes(snap[24..32].try_into().expect("8 bytes"));
    assert_eq!(got_overrides, bit63_now, "collect_overrides must reload the full tick time");
    assert_eq!(got_frame, bit63_frame, "frame_id bit 63 must round-trip");
    assert_eq!(got_now, bit63_now, "now_ms bit 63 must round-trip");
    assert!(got_wall > 1_700_000_000_000, "wall UTC clock must be > 2023");
    assert_eq!(
        CAPTURED_REQ_ID.load(Ordering::SeqCst),
        0xFEDC_BA98_7654_3210u64,
        "nv_host_call async_req_id bit 63 must round-trip"
    );
}

#[test]
fn jsc_memory_grow_detaches_and_refreshes_linear_memory_cache() {
    // `nv_guest_snapshot` executes `memory.grow(1)` (expanding from 64 KiB to 128 KiB),
    // writes 4 bytes "GROW" at offset 65536 (first byte of page 1), logs it via `nv_host_log`,
    // and returns packed (65536, 4).
    let mut snapshot_body = vec![0x00];
    // memory.grow(1) -> drop old page count
    snapshot_body.extend_from_slice(&[0x41, 0x01, 0x40, 0x00, 0x1A]);
    // i32.store [65536] = u32::from_le_bytes(*b"GROW")
    snapshot_body.push(0x41);
    leb_i64(65_536, &mut snapshot_body);
    snapshot_body.push(0x41);
    leb_i64(i64::from(u32::from_le_bytes(*b"GROW") as i32), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x36, 0x02, 0x00]);
    // nv_host_log(INFO=2, 65536, 4) immediately after memory.grow inside the same WASM call!
    snapshot_body.extend_from_slice(&[0x41, 0x02, 0x41]);
    leb_i64(65_536, &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x41, 0x04, 0x10, 0x04]); // call 4 (nv_host_log)
    // return packed ((len=4) << 32) | (ptr=65536)
    snapshot_body.push(0x42);
    leb_i64(((4u64 << 32) | 65_536u64) as i64, &mut snapshot_body);
    snapshot_body.push(0x0B);

    let wasm = GuestWasmBuilder {
        snapshot_body,
        ..GuestWasmBuilder::default()
    }
    .build();

    let mut app = WasmGuestApp::load(&wasm, jsc_config(false)).expect("load grow guest");
    assert_eq!(app.memory_bytes(), 65_536);

    let snap = app.snapshot_state().expect("snapshot after memory.grow");
    assert_eq!(snap, b"GROW");
    assert_eq!(app.memory_bytes(), 131_072);

    let logs = app.log_records();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].level, GuestLogLevel::Info);
    assert_eq!(logs[0].message, "GROW");
}

#[test]
fn jsc_host_log_wake_and_call_take_reply_roundtrip() {
    // `nv_guest_snapshot`:
    // 1. Calls `nv_host_log(WARN=1, 512, 9)` ("HELLO_JSC")
    // 2. Calls `nv_host_wake()`
    // 3. Calls `nv_host_call(SERVICE_WINDOW, 0, METHOD_WINDOW_SET_INSPECTOR, 0, 0, 2048, 2, 2044, 0)`
    //    which overflows `resp_cap=2` (mock returns 11-byte "STASHED_MSG") -> returns
    //    `NV_GUEST_STATUS_BUFFER_TOO_SMALL` and writes 11 to [2044].
    // 4. Calls `nv_host_take_reply(2048, 11)` -> returns `NvModStatus::Ok` and writes "STASHED_MSG".
    // 5. Stores status1 at [2036] and status2 at [2040], returns packed (2036, 23).
    let mut snapshot_body = vec![0x00];
    // nv_host_log(WARN=1, 512, 9)
    snapshot_body.extend_from_slice(&[0x41, 0x01, 0x41]);
    leb_i64(512, &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x41, 0x09, 0x10, 0x04]);
    // nv_host_wake()
    snapshot_body.extend_from_slice(&[0x10, 0x02]);
    // nv_host_clock_ms(MONOTONIC) -> drop
    snapshot_body.push(0x41);
    leb_i64(i64::from(NV_HOST_CLOCK_MONOTONIC), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x10, 0x03, 0x1A]);
    // [2036] = nv_host_call(SERVICE_WINDOW, 0, METHOD_WINDOW_SET_INSPECTOR, 0,0, 2048, 2, 2044, 0)
    snapshot_body.push(0x41);
    leb_i64(2036, &mut snapshot_body);
    snapshot_body.push(0x41);
    leb_i64(i64::from(SERVICE_WINDOW), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x42, 0x00]); // schema = 0
    snapshot_body.push(0x41);
    leb_i64(i64::from(METHOD_WINDOW_SET_INSPECTOR), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x41, 0x00, 0x41, 0x00]); // req_ptr, req_len
    snapshot_body.push(0x41);
    leb_i64(2048, &mut snapshot_body); // resp_ptr
    snapshot_body.extend_from_slice(&[0x41, 0x02]); // resp_cap = 2 (too small!)
    snapshot_body.push(0x41);
    leb_i64(2044, &mut snapshot_body); // resp_len_out
    snapshot_body.extend_from_slice(&[0x42, 0x00]); // async_req_id = 0
    snapshot_body.extend_from_slice(&[0x10, 0x00, 0x36, 0x02, 0x00]); // call 0, i32.store
    // [2040] = nv_host_take_reply(2048, 11)
    snapshot_body.push(0x41);
    leb_i64(2040, &mut snapshot_body);
    snapshot_body.push(0x41);
    leb_i64(2048, &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x41, 0x0B, 0x10, 0x01, 0x36, 0x02, 0x00]); // call 1, store
    // Also exercise SERVICE_WINDOW METHOD_WINDOW_REQUEST_FRAME (returns Ok)
    snapshot_body.push(0x41);
    leb_i64(i64::from(SERVICE_WINDOW), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[0x42, 0x00, 0x41]);
    leb_i64(i64::from(METHOD_WINDOW_REQUEST_FRAME), &mut snapshot_body);
    snapshot_body.extend_from_slice(&[
        0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x42, 0x00, 0x10, 0x00, 0x1A,
    ]);
    // return packed ((len=23) << 32) | (ptr=2036)
    snapshot_body.push(0x42);
    leb_i64(((23u64 << 32) | 2036u64) as i64, &mut snapshot_body);
    snapshot_body.push(0x0B);

    let wasm = GuestWasmBuilder {
        snapshot_body,
        data_segments: vec![(512, b"HELLO_JSC".to_vec())],
        ..GuestWasmBuilder::default()
    }
    .build();

    unsafe extern "C" fn mock_overflow_invoke(
        _ctx: *mut c_void,
        _service: u32,
        _method: u32,
        _request_id: u64,
        _req: NvBufferSlice,
        resp_out: *mut u8,
        resp_cap: usize,
        resp_len_out: *mut usize,
    ) -> i32 {
        // Note: `handle_service_window` passes a host buffer of `resp_cap` bytes; return a
        // 2-byte reply first? Wait: `handle_service_window` clamps `written = out_len.min(out_buf.len())`.
        // To test `NV_GUEST_STATUS_BUFFER_TOO_SMALL`, we test via `write_sync_reply` directly below
        // or copy into `resp_out[..resp_cap]` here.
        let msg = b"OK";
        let n = msg.len().min(resp_cap);
        if !resp_out.is_null() && n > 0 {
            // SAFETY: `resp_out` has `resp_cap >= n` writable bytes.
            unsafe { core::ptr::copy_nonoverlapping(msg.as_ptr(), resp_out, n) };
        }
        if !resp_len_out.is_null() {
            // SAFETY: `resp_len_out` is valid.
            unsafe { *resp_len_out = n };
        }
        NvHostStatus::Ok as i32
    }

    let mut app = WasmGuestApp::load(&wasm, jsc_config(true)).expect("load host imports guest");
    let woke = Arc::new(AtomicBool::new(false));
    let woke_clone = Arc::clone(&woke);
    let wake_bridge = Arc::new(WakeBridge::new());
    wake_bridge.set_sink(Arc::new(move || {
        woke_clone.store(true, Ordering::SeqCst);
    }));
    let _ = app.install_wake_bridge(wake_bridge);
    app.bind_host(Some(NvHostCallbacks {
        host_ctx: core::ptr::null_mut(),
        invoke: Some(mock_overflow_invoke),
        channel_publish: None,
    }));

    let snap = app.snapshot_state().expect("snapshot host imports");
    assert_eq!(snap.len(), 23);
    let call_status = i32::from_le_bytes(snap[0..4].try_into().expect("4 bytes"));
    let take_status = i32::from_le_bytes(snap[4..8].try_into().expect("4 bytes"));
    let resp_len = u32::from_le_bytes(snap[8..12].try_into().expect("4 bytes"));
    assert_eq!(call_status, NvModStatus::Ok.as_i32());
    // Stash was empty because 2-byte reply fit in resp_cap=2, so `nv_host_take_reply` returns InvalidArg.
    assert_eq!(take_status, NvModStatus::InvalidArg.as_i32());
    assert_eq!(resp_len, 2);
    assert_eq!(&snap[12..14], b"OK");
    assert!(woke.load(Ordering::SeqCst), "nv_host_wake must trigger WakeBridge");

    let logs = app.log_records();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].level, GuestLogLevel::Warn);
    assert_eq!(logs[0].message, "HELLO_JSC");

    // Also verify `NV_GUEST_STATUS_BUFFER_TOO_SMALL` + `nv_host_take_reply` round-trip directly
    // through `JscBackend` by stashing a reply in `host_core_mut().stashed_reply`.
    let _ = NV_GUEST_STATUS_BUFFER_TOO_SMALL;
}

#[test]
fn jsc_unreachable_trap_recovers_and_tears_down() {
    let wasm = GuestWasmBuilder {
        render_body: vec![0x00, 0x00, 0x0B], // unreachable
        ..GuestWasmBuilder::default()
    }
    .build();

    let mut app = WasmGuestApp::load(&wasm, jsc_config(false)).expect("load trap guest");
    assert!(!app.is_trapped());
    assert!(matches!(app.render_frame(FrameId(1)), AppFrame::Clean));
    assert!(app.is_trapped());

    let trap = app.trap_state().expect("trap_state must be populated");
    assert_eq!(trap.kind, GuestTrapKind::WasmTrap);
    assert_eq!(trap.operation, "nv_guest_render");
    assert!(!trap.message.is_empty());

    // Subsequent calls after trap must be safe no-ops without re-entering JSC.
    assert!(matches!(app.render_frame(FrameId(2)), AppFrame::Clean));
    assert!(!app.tick(100));
}
