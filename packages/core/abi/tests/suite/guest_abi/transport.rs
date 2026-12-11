//! Unit tests for non-re-entrant `WasmHostTransport` sync scratch + `BufferTooSmall` ->
//! `nv_host_take_reply`, async/cancel, push-event delivery, and `WireClientCore` interop.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportError};
use nativeview_abi::{
    HostServiceId, NvHostStatus, NvModStatus, WasmHostSyscalls, WasmHostTransport, WireClientCore,
    MAX_HOST_RPC_PAYLOAD_BYTES, METHOD_WINDOW_REQUEST_FRAME, NV_GUEST_STATUS_BUFFER_TOO_SMALL,
    NV_HOST_CLOCK_MONOTONIC, NV_HOST_CLOCK_WALL_UTC, NV_HOST_LOG_INFO, SERVICE_WINDOW,
    WASM_HOST_REQ_ID_BIT, WASM_HOST_SCRATCH_BYTES,
};
use nativeview_test_support::count_allocs;

#[derive(Default)]
struct MockHostState {
    next_sync_reply: Option<(i32, Vec<u8>)>,
    stashed_reply: Option<(i32, Vec<u8>)>,
    force_bad_len_out: Option<u32>,
    force_raw_call: Option<(i32, u32)>,
    force_take_status: Option<i32>,
    async_start_status: i32,
    calls: Vec<(u32, u64, u32, Vec<u8>, u64)>,
    take_calls: u32,
    logs: Vec<(u32, String)>,
}

struct MockHostSyscalls {
    state: Mutex<MockHostState>,
    wakes: AtomicU32,
    mono_ms: AtomicU64,
    wall_ms: AtomicU64,
}

impl MockHostSyscalls {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(MockHostState::default()),
            wakes: AtomicU32::new(0),
            mono_ms: AtomicU64::new(1234),
            wall_ms: AtomicU64::new(1_700_000_000_000),
        })
    }
}

impl WasmHostSyscalls for MockHostSyscalls {
    fn host_call(
        &self,
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req: &[u8],
        resp: &mut [u8],
        resp_len_out: &mut u32,
        async_req_id: u64,
    ) -> i32 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.calls
            .push((service_id, schema_hash, method_id, req.to_vec(), async_req_id));
        if method_id == 0 {
            *resp_len_out = 0;
            return NvModStatus::Ok.as_i32();
        }
        if let Some((forced_rc, forced_len)) = st.force_raw_call.take() {
            *resp_len_out = forced_len;
            return forced_rc;
        }
        if async_req_id != 0 {
            *resp_len_out = 0;
            return st.async_start_status;
        }
        if let Some(bad_len) = st.force_bad_len_out.take() {
            *resp_len_out = bad_len;
            return NV_GUEST_STATUS_BUFFER_TOO_SMALL;
        }
        let (status, payload) = st
            .next_sync_reply
            .take()
            .unwrap_or_else(|| (NvModStatus::Ok.as_i32(), req.to_vec()));
        if payload.len() <= resp.len() {
            resp[..payload.len()].copy_from_slice(&payload);
            *resp_len_out = payload.len() as u32;
            status
        } else {
            *resp_len_out = payload.len() as u32;
            st.stashed_reply = Some((status, payload));
            NV_GUEST_STATUS_BUFFER_TOO_SMALL
        }
    }

    fn take_reply(&self, resp: &mut [u8]) -> i32 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.take_calls += 1;
        if let Some(forced) = st.force_take_status.take() {
            st.stashed_reply = None;
            return forced;
        }
        let Some((status, payload)) = st.stashed_reply.take() else {
            return NvModStatus::InvalidArg.as_i32();
        };
        if payload.len() != resp.len() {
            return NvModStatus::InvalidArg.as_i32();
        }
        resp.copy_from_slice(&payload);
        status
    }

    fn wake(&self) {
        self.wakes.fetch_add(1, Ordering::Relaxed);
    }

    fn clock_ms(&self, kind: u32) -> u64 {
        if kind == NV_HOST_CLOCK_WALL_UTC {
            self.wall_ms.load(Ordering::Relaxed)
        } else {
            self.mono_ms.load(Ordering::Relaxed)
        }
    }

    fn log(&self, level: u32, msg: &str) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .logs
            .push((level, msg.to_owned()));
    }
}

/// Zero-alloc echo backend used to verify `WasmHostTransport::call_sync` allocates 0 bytes on the
/// `<= 4 KiB` stack-scratch fast path.
struct ZeroAllocEchoSyscalls;

impl WasmHostSyscalls for ZeroAllocEchoSyscalls {
    fn host_call(
        &self,
        _service_id: u32,
        _schema_hash: u64,
        _method_id: u32,
        req: &[u8],
        resp: &mut [u8],
        resp_len_out: &mut u32,
        _async_req_id: u64,
    ) -> i32 {
        resp[..req.len()].copy_from_slice(req);
        *resp_len_out = req.len() as u32;
        0
    }
    fn take_reply(&self, _: &mut [u8]) -> i32 {
        0
    }
    fn wake(&self) {}
    fn clock_ms(&self, _: u32) -> u64 {
        0
    }
    fn log(&self, _: u32, _: &str) {}
}

#[test]
fn wasm_host_transport_sync_scratch_buffer_too_small_and_take_reply() {
    let mock = MockHostSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&mock));
    transport.register_schema_hash(0x0010, 0xCAFE_1234_5678_9ABC);

    // 1. Fast path (<= 4 KiB): single call, 0 take_reply calls.
    let mut got = Vec::new();
    transport
        .call_sync(0x0010, 1, b"hello", &mut |r| got.extend_from_slice(r))
        .unwrap();
    assert_eq!(got, b"hello");
    assert_eq!(mock.state.lock().unwrap().take_calls, 0);
    assert_eq!(mock.state.lock().unwrap().calls[0].1, 0xCAFE_1234_5678_9ABC);

    // Zero-allocation verification on the <= 4 KiB fast path.
    let fast_transport = WasmHostTransport::with_syscalls(Arc::new(ZeroAllocEchoSyscalls));
    let mut sum = 0usize;
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            fast_transport
                .call_sync(0x0010, 1, b"zero-alloc-fast-path", &mut |r| {
                    sum += r.len();
                })
                .unwrap();
        }
    });
    assert_eq!(sum, 32 * b"zero-alloc-fast-path".len());
    assert_eq!(allocs, 0, "call_sync <= 4 KiB fast path must not allocate");

    // Exact 4 KiB scratch boundary fits inline with 0 take_reply.
    let exact = vec![0x5Au8; WASM_HOST_SCRATCH_BYTES];
    mock.state.lock().unwrap().next_sync_reply = Some((0, exact.clone()));
    let mut seen_len = 0usize;
    transport
        .call_sync(0x0010, 2, &[], &mut |r| {
            seen_len = r.len();
            assert_eq!(r, exact.as_slice());
        })
        .unwrap();
    assert_eq!(seen_len, WASM_HOST_SCRATCH_BYTES);
    assert_eq!(mock.state.lock().unwrap().take_calls, 0);

    // 2. Oversized reply (> 4 KiB): BufferTooSmall -> allocate -> take_reply -> deliver.
    let big = vec![0xA5u8; WASM_HOST_SCRATCH_BYTES + 2048];
    mock.state.lock().unwrap().next_sync_reply = Some((0, big.clone()));
    let mut got_big = Vec::new();
    transport
        .call_sync(0x0010, 3, b"big", &mut |r| got_big.extend_from_slice(r))
        .unwrap();
    assert_eq!(got_big, big);
    assert_eq!(mock.state.lock().unwrap().take_calls, 1);
    assert!(mock.state.lock().unwrap().stashed_reply.is_none());

    // 3. Oversized ErrMessage (-1) preserves full UTF-8 error message via take_reply.
    let big_err = "E".repeat(WASM_HOST_SCRATCH_BYTES + 100);
    mock.state.lock().unwrap().next_sync_reply =
        Some((NvModStatus::ErrMessage.as_i32(), big_err.as_bytes().to_vec()));
    let err = transport
        .call_sync(0x0010, 4, &[], &mut |_| panic!("unexpected reply"))
        .unwrap_err();
    assert_eq!(err, TransportError::Internal(big_err));
    assert_eq!(mock.state.lock().unwrap().take_calls, 2);

    // 4. Inline ErrMessage (-1) returns TransportError::Internal without take_reply.
    mock.state.lock().unwrap().next_sync_reply = Some((
        NvModStatus::ErrMessage.as_i32(),
        b"permission revoked".to_vec(),
    ));
    let err = transport
        .call_sync(0x0010, 5, &[], &mut |_| {})
        .unwrap_err();
    assert_eq!(err, TransportError::Internal("permission revoked".into()));
    assert_eq!(mock.state.lock().unwrap().take_calls, 2);

    // 5. Hostile BufferTooSmall lengths and reserved method_id == 0 rejected safely.
    mock.state.lock().unwrap().force_bad_len_out = Some((MAX_HOST_RPC_PAYLOAD_BYTES + 1) as u32);
    assert!(matches!(
        transport.call_sync(0x0010, 6, &[], &mut |_| {}),
        Err(TransportError::BufferOverflow { .. })
    ));
    mock.state.lock().unwrap().force_bad_len_out = Some(16);
    assert!(matches!(
        transport.call_sync(0x0010, 7, &[], &mut |_| {}),
        Err(TransportError::Codec(_))
    ));
    assert!(matches!(
        transport.call_sync(0x0010, 0, &[], &mut |_| {}),
        Err(TransportError::Invalid(_))
    ));

    // 6. WireClientCore auto-propagates compile-time SCHEMA_HASH on sync & async calls without
    //    manual register_schema_hash() boilerplate.
    const AUTO_SVC: u32 = 0x0042;
    const AUTO_HASH: u64 = 0xDEAD_BEEF_1234_5678;
    let client = WireClientCore::<WasmHostTransport, AUTO_SVC, AUTO_HASH>::new(transport.clone());
    let echoed: String = client
        .call_sync_bytes(
            9,
            b"wire-ok",
            |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
            |e| e.to_string(),
        )
        .unwrap();
    assert_eq!(echoed, "wire-ok");
    let sync_call = mock.state.lock().unwrap().calls.last().unwrap().clone();
    assert_eq!(sync_call.0, AUTO_SVC);
    assert_eq!(sync_call.1, AUTO_HASH);

    let async_wire_reply = Arc::new(Mutex::new(None));
    let awr = Arc::clone(&async_wire_reply);
    let wire_req_id = client
        .call_async_bytes(
            10,
            b"wire-async",
            Box::new(move |r: Result<String, String>| {
                *awr.lock().unwrap() = Some(r);
            }),
            |b| Ok(String::from_utf8(b.to_vec()).unwrap()),
            |e| e.to_string(),
        )
        .expect("async wire req_id");
    assert!(WasmHostTransport::is_transport_req_id(wire_req_id));
    let async_call = mock.state.lock().unwrap().calls.last().unwrap().clone();
    assert_eq!(async_call.0, AUTO_SVC);
    assert_eq!(async_call.1, AUTO_HASH);
    assert_eq!(async_call.4, wire_req_id);
    assert!(transport.deliver_async_completion(wire_req_id, 0, b"wire-async-ok"));
    assert_eq!(
        *async_wire_reply.lock().unwrap(),
        Some(Ok("wire-async-ok".to_owned()))
    );

    // 7. Wake, clock, log, and NV_IFACE_HOST invoke helpers.
    assert_eq!(transport.clock_ms(NV_HOST_CLOCK_MONOTONIC), 1234);
    assert_eq!(transport.clock_ms(NV_HOST_CLOCK_WALL_UTC), 1_700_000_000_000);
    transport.log(NV_HOST_LOG_INFO, "guest ready");
    assert_eq!(
        mock.state.lock().unwrap().logs,
        vec![(NV_HOST_LOG_INFO, "guest ready".to_owned())]
    );
    let mut out_len = 99usize;
    // SAFETY: `out_len` is writable; empty output buffer.
    let rc = unsafe {
        transport.invoke_host_service(
            SERVICE_WINDOW,
            METHOD_WINDOW_REQUEST_FRAME,
            0,
            &[],
            core::ptr::null_mut(),
            0,
            &mut out_len,
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    assert_eq!(out_len, 0);
    assert_eq!(mock.wakes.load(Ordering::Relaxed), 1);
}

#[test]
fn wasm_host_transport_take_reply_error_has_no_nul_bytes_and_invoke_host_service_bounds() {
    let mock = MockHostSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&mock));

    // 1. Non-ErrMessage failure on nv_host_take_reply must NOT turn the zero-filled buffer into
    //    a NUL-byte error message string.
    let big = vec![0x77u8; WASM_HOST_SCRATCH_BYTES + 128];
    for (forced, expected) in [
        (
            NvModStatus::InvalidArg.as_i32(),
            TransportError::Invalid("invalid_arg".into()),
        ),
        (
            NvModStatus::IoError.as_i32(),
            TransportError::Io("io_error".into()),
        ),
        (
            NvModStatus::InternalError.as_i32(),
            TransportError::Status(NvModStatus::InternalError.as_i32()),
        ),
    ] {
        {
            let mut st = mock.state.lock().unwrap();
            st.next_sync_reply = Some((0, big.clone()));
            st.force_take_status = Some(forced);
        }
        let err = transport
            .call_sync(0x0010, 1, &[], &mut |_| panic!("unexpected reply"))
            .unwrap_err();
        assert_eq!(err, expected);
        assert!(
            !err.to_string().contains('\0'),
            "error string must never contain NUL bytes: {err:?}"
        );
    }

    // 2. invoke_host_service: host reporting resp_len > out_cap on Ok returns InternalError and
    //    writes 0 to *out_len (never exposing OOB length to callers).
    mock.state.lock().unwrap().force_raw_call = Some((NvModStatus::Ok.as_i32(), 64));
    let mut out_buf = [0u8; 8];
    let mut out_len = 999usize;
    // SAFETY: `out_buf` is 8 writable bytes and `out_len` is writable.
    let rc = unsafe {
        transport.invoke_host_service(
            0x0010,
            1,
            0,
            b"req",
            out_buf.as_mut_ptr(),
            out_buf.len(),
            &mut out_len,
        )
    };
    assert_eq!(rc, NvHostStatus::InternalError.as_i32());
    assert_eq!(out_len, 0);

    // 3. invoke_host_service: async call (request_id != 0) returning rc == 1 preserves
    //    NvHostStatus::Pending instead of routing through NvModStatus::OkNone -> InternalError.
    mock.state.lock().unwrap().force_raw_call = Some((NvHostStatus::Pending.as_i32(), 0));
    let mut out_len_pending = 42usize;
    // SAFETY: `out_len_pending` is writable.
    let rc_pending = unsafe {
        transport.invoke_host_service(
            0x0010,
            2,
            7,
            b"async",
            core::ptr::null_mut(),
            0,
            &mut out_len_pending,
        )
    };
    assert_eq!(rc_pending, NvHostStatus::Pending.as_i32());
    assert_eq!(out_len_pending, 0);

    // 4. Synchronous call (request_id == 0) returning rc == 1 is NOT Pending (maps to InternalError).
    mock.state.lock().unwrap().force_raw_call = Some((1, 0));
    let mut out_len_sync = 42usize;
    // SAFETY: `out_len_sync` is writable.
    let rc_sync = unsafe {
        transport.invoke_host_service(
            0x0010,
            2,
            0,
            b"sync",
            core::ptr::null_mut(),
            0,
            &mut out_len_sync,
        )
    };
    assert_eq!(rc_sync, NvHostStatus::InternalError.as_i32());
    assert_eq!(out_len_sync, 0);
}

#[test]
fn wasm_host_transport_async_completion_cancel_and_push_events() {
    let mock = MockHostSyscalls::new();
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&mock));
    transport.register_schema_hash(0x0023, 0x1122_3344_5566_7788);

    // 1. Async call -> completion delivered once.
    let result_slot = Arc::new(Mutex::new(None));
    let slot_cb = Arc::clone(&result_slot);
    let req_id = transport
        .call_async_cancellable(
            0x0023,
            1,
            b"get",
            Box::new(move |res| {
                *slot_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
            }),
        )
        .expect("async req_id");
    assert_ne!(req_id, 0);
    assert_ne!(req_id & WASM_HOST_REQ_ID_BIT, 0);
    assert!(WasmHostTransport::is_transport_req_id(req_id));
    assert!(!transport.deliver_async_completion(req_id & !WASM_HOST_REQ_ID_BIT, 0, b"wrong-partition"));
    assert_eq!(transport.pending_async_count(), 1);
    assert!(transport.deliver_async_completion(req_id, 0, b"200 OK"));
    assert!(!transport.deliver_async_completion(req_id, 0, b"duplicate"));
    assert_eq!(*result_slot.lock().unwrap(), Some(Ok(b"200 OK".to_vec())));
    assert_eq!(transport.pending_async_count(), 0);

    // 2. Async cancel sends method_id = 0 with original (service_id, schema_hash) and drops cb.
    let cancelled_fired = Arc::new(AtomicU32::new(0));
    let cf = Arc::clone(&cancelled_fired);
    let req2 = transport
        .call_async_cancellable(
            0x0023,
            2,
            b"slow",
            Box::new(move |_| {
                cf.fetch_add(1, Ordering::Relaxed);
            }),
        )
        .expect("req2");
    transport.cancel_async(req2);
    assert_eq!(transport.pending_async_count(), 0);
    assert!(!transport.deliver_async_completion(req2, 0, b"too late"));
    assert_eq!(cancelled_fired.load(Ordering::Relaxed), 0);
    let last_call = mock.state.lock().unwrap().calls.last().unwrap().clone();
    assert_eq!(last_call.0, 0x0023);
    assert_eq!(last_call.1, 0x1122_3344_5566_7788);
    assert_eq!(last_call.2, 0);
    assert_eq!(last_call.4, req2);

    // 3. Immediate async start error delivers Err synchronously and returns None.
    mock.state.lock().unwrap().async_start_status = NvModStatus::PermissionDenied.as_i32();
    let err_slot = Arc::new(Mutex::new(None));
    let es = Arc::clone(&err_slot);
    let failed_id = transport.call_async_cancellable(
        0x0023,
        3,
        b"denied",
        Box::new(move |r| {
            *es.lock().unwrap() = Some(r.err());
        }),
    );
    assert_eq!(failed_id, None);
    assert_eq!(
        *err_slot.lock().unwrap(),
        Some(Some(TransportError::PermissionDenied))
    );
    assert_eq!(transport.pending_async_count(), 0);
    mock.state.lock().unwrap().async_start_status = 0;

    // 4. cancel_all_pending cancels remaining in-flight ops with Cancelled.
    let teardown_err = Arc::new(Mutex::new(None));
    let te = Arc::clone(&teardown_err);
    let _req3 = transport
        .call_async_cancellable(
            0x0023,
            4,
            b"pending",
            Box::new(move |r| {
                *te.lock().unwrap() = Some(r.err());
            }),
        )
        .unwrap();
    transport.cancel_all_pending();
    assert_eq!(
        *teardown_err.lock().unwrap(),
        Some(Some(TransportError::Cancelled))
    );
    assert_eq!(transport.pending_async_count(), 0);

    // 5. Push event delivery hook.
    let pushed = Arc::new(Mutex::new(Vec::new()));
    let p_clone = Arc::clone(&pushed);
    transport.set_push_event_listener(Some(Arc::new(move |svc, ev, flags, data| {
        p_clone
            .lock()
            .unwrap()
            .push((svc.0, ev, flags, data.to_vec()));
        true
    })));
    assert!(transport.deliver_push_event(HostServiceId(0x0019), 7, 1, b"qr-data"));
    assert_eq!(
        *pushed.lock().unwrap(),
        vec![(0x0019, 7, 1, b"qr-data".to_vec())]
    );
    transport.set_push_event_listener(None);
    assert!(!transport.deliver_push_event(HostServiceId(0x0019), 7, 1, b"ignored"));
}
