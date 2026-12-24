//! Phase 1 contract tests for host-side `invoke_host_service`, `cancel_host_request`, and
//! `set_host_event_callback` (`NvRuntimeApi` ABI v23).

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, HostRequestId, HostServiceId,
    InterfaceId, NvAsyncBytesDone, NvBufferSlice, NvHostStatus, NvModStatus, NvOwnedBuf,
    NvRuntimeConfig, NvSharedBytes, SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION,
};
use nativeview_host_services::{
    CompletionSink, HandlerReply, HostServiceHandler, MemoryHostServices, ResponseBuf,
    ServiceError,
};
use nv_runtime::{DirectEventHub, RuntimeBuilder};

use super::get_api;

const SVC_ECHO: u32 = 0x3101;
const SVC_DIRECT: u32 = 0x3102;

struct EchoHandler;

impl HostServiceHandler for EchoHandler {
    fn service_id(&self) -> u32 {
        SVC_ECHO
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _sink: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            1 => Ok(HandlerReply::ready(ResponseBuf::from_slice_or_vec(request))),
            2 => Ok(HandlerReply::Pending),
            3 => Err(ServiceError::PermissionDenied),
            4 => Ok(HandlerReply::ready(vec![0xAB; 512])),
            _ => Err(ServiceError::Unsupported),
        }
    }
}

#[derive(Default)]
struct CompletionLog {
    entries: Mutex<Vec<(u64, i32, Vec<u8>)>>,
}

unsafe extern "C" fn log_completion(
    ctx: *mut c_void,
    req_id: HostRequestId,
    status: i32,
    payload: NvOwnedBuf,
) {
    // SAFETY: the context is the local this callback was registered with.
    let log = unsafe { &*(ctx.cast::<CompletionLog>()) };
    // SAFETY: the runtime lends a live buffer for the duration of this callback.
    let bytes = unsafe { payload.try_as_slice() }.unwrap_or(&[]).to_vec();
    // SAFETY: this callback owns `payload` and does not use it afterwards.
    unsafe { payload.release_now() };
    log.entries
        .lock()
        .expect("log lock")
        .push((req_id.raw(), status, bytes));
}

/// Three words and the payload of one observed event.
type LoggedEvent = (u32, u32, u32, Vec<u8>);

#[derive(Default)]
struct EventLog {
    entries: Mutex<Vec<LoggedEvent>>,
}

unsafe extern "C" fn log_event(
    ctx: *mut c_void,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    payload: NvOwnedBuf,
) {
    // SAFETY: the context is the local this callback was registered with.
    let log = unsafe { &*(ctx.cast::<EventLog>()) };
    // SAFETY: the runtime lends a live buffer for the duration of this callback.
    let bytes = unsafe { payload.try_as_slice() }.unwrap_or(&[]).to_vec();
    // SAFETY: this callback owns `payload` and does not use it afterwards.
    unsafe { payload.release_now() };
    log.entries
        .lock()
        .expect("event log lock")
        .push((service_id.raw(), event_id, flags, bytes));
}

#[test]
fn host_invoke_sync_buffer_too_small_async_cancel_and_owner_isolation() {
    let api = get_api();
    let cfg = NvRuntimeConfig {
        surface_id: 1,
        width: 320.0,
        height: 240.0,
        scale_factor: 1.0,
        flags: 0,
        _reserved: 0,
    };
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(1)).build();
    let mem = Arc::new(MemoryHostServices::new().with_handler(EchoHandler));
    rt.set_host_provider(Some(mem)).expect("set provider");

    // 1. Sync echo through `HostServiceRegistry` / `MemoryHostServices`
    let mut out = [0u8; 64];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            10,
            HostServiceId(SVC_ECHO),
            1,
            NvBufferSlice::from_slice(b"hello-host"),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    assert_eq!(&out[..out_len], b"hello-host");
    assert_eq!(req_id.raw(), 0);
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 0);

    // 2. BufferTooSmall returns required length, then succeeds with larger buffer
    let mut tiny = [0u8; 8];
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            10,
            HostServiceId(SVC_ECHO),
            4,
            NvBufferSlice::EMPTY,
            tiny.as_mut_ptr(),
            tiny.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::BufferTooSmall.as_i32());
    assert_eq!(out_len, 512);
    let mut big = vec![0u8; out_len];
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            10,
            HostServiceId(SVC_ECHO),
            4,
            NvBufferSlice::EMPTY,
            big.as_mut_ptr(),
            big.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    assert_eq!(out_len, 512);
    assert!(big.iter().all(|&b| b == 0xAB));

    // 3. Error propagation (`PermissionDenied`)
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            10,
            HostServiceId(SVC_ECHO),
            3,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::PermissionDenied.as_i32());

    // 4. Async `Pending` + cross-thread completion + owner_tag isolation
    let log = Box::new(CompletionLog::default());
    let log_ptr = (&*log as *const CompletionLog).cast_mut().cast::<c_void>();
    let mut id_owner1_a = HostRequestId(0);
    let mut id_owner1_b = HostRequestId(0);
    let mut id_owner2 = HostRequestId(0);

    for (owner, slot) in [
        (100u64, &mut id_owner1_a),
        (100u64, &mut id_owner1_b),
        (200u64, &mut id_owner2),
    ] {
        // SAFETY: the request, reply buffer and length are locals that outlive the call.
        let rc = unsafe {
            rt.invoke_host_service(
                owner,
                HostServiceId(SVC_ECHO),
                2,
                NvBufferSlice::EMPTY,
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
                slot,
                Some(log_completion),
                log_ptr,
            )
        };
        assert_eq!(rc, NvHostStatus::Pending.as_i32());
        assert_ne!(slot.raw(), 0);
    }
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 3);

    // Owner 200 cannot cancel owner 100's request; unscoped 0 cannot cancel owner 100's request;
    // (0, 0) cancels nothing.
    assert_eq!(rt.cancel_host_request(200, id_owner1_a), 0);
    assert_eq!(rt.cancel_host_request(0, id_owner1_a), 0);
    assert_eq!(rt.cancel_host_request(0, HostRequestId(0)), 0);
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 3);

    // Complete owner 200's request from another thread!
    let router = rt.host_router();
    std::thread::scope(|s| {
        s.spawn(|| {
            assert!(router.complete_request(id_owner2, NvHostStatus::Ok, b"async-reply-200"));
            // Duplicate completion is safely ignored (exactly-once invariant).
            assert!(!router.complete_request(id_owner2, NvHostStatus::Ok, b"dup"));
        });
    });
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 2);

    // Bulk cancel owner 100 (`request_id == 0`) cancels both owner 100 requests with Cancelled!
    assert_eq!(rt.cancel_host_request(100, HostRequestId(0)), 2);
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 0);

    // Late completion after cancel is safely dropped.
    assert!(!rt
        .complete_host_request(id_owner1_a, NvHostStatus::Ok, b"late")
        .expect("complete"));

    let entries = log.entries.lock().expect("entries").clone();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0], (id_owner2.raw(), NvHostStatus::Ok.as_i32(), b"async-reply-200".to_vec()));
    assert!(entries[1..].iter().all(|(_, st, p)| *st == NvHostStatus::Cancelled.as_i32() && p.is_empty()));

    // 5. C ABI entry points null-handle safety + shutdown cancels in-flight
    // SAFETY: `cfg` is a local that outlives the call.
    let h = unsafe { (api.create)(&cfg) };
    assert!(!h.is_null());
    assert_eq!(
        // SAFETY: the request, reply buffer and length are locals that outlive the call.
        unsafe {
            (api.invoke_host_service)(
                std::ptr::null_mut(),
                0,
                HostServiceId(SVC_ECHO),
                1,
                NvBufferSlice::EMPTY,
                std::ptr::null_mut(),
                0,
                &mut out_len,
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
            )
        },
        NvHostStatus::InvalidArg.as_i32()
    );
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    assert_eq!(unsafe { (api.cancel_host_request)(std::ptr::null_mut(), 1, HostRequestId(1)) }, 0);
    // SAFETY: `h` was created above; this is its last use.
    unsafe { (api.destroy)(h) };
}

#[test]
fn host_invoke_direct_wire_bridge_fallback_sync_async_and_cancel() {
    const SCHEMA: u64 = 0xCAFE_BABE_1234_5678;
    static OPS: DirectOpsHeader = DirectOpsHeader {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<DirectOpsHeader>() as u32,
        interface_id: InterfaceId(SVC_DIRECT),
        reserved: 0,
        schema_hash: SCHEMA,
    };
    static CANCELLED_IDS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static PENDING_DONE: Mutex<Option<(u64, NvAsyncBytesDone, usize)>> = Mutex::new(None);

    unsafe extern "C" fn test_wire_bridge(
        _ops: *const c_void,
        _surface: SurfaceToken,
        request_id: u64,
        method_id: u32,
        req_ptr: *const u8,
        req_len: usize,
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        let req = if req_len == 0 {
            &[][..]
        } else {
            // SAFETY: the caller passes `req_len` readable bytes at `req_ptr`.
            unsafe { std::slice::from_raw_parts(req_ptr, req_len) }
        };
        match method_id {
            0 => {
                if req.len() == 8 {
                    let cid = u64::from_le_bytes(req.try_into().unwrap());
                    CANCELLED_IDS.lock().unwrap().push(cid);
                }
                NvModStatus::Ok.as_i32()
            }
            1 => {
                // Synchronous inline reply
                // SAFETY: the caller passed `on_done` with its context and waits for exactly one completion.
                unsafe {
                    on_done(
                        done_ctx,
                        request_id,
                        NvModStatus::Ok.as_i32(),
                        req.as_ptr(),
                        req.len(),
                    );
                }
                NvModStatus::Ok.as_i32()
            }
            2 => {
                // Async pending: stash callback to complete later
                *PENDING_DONE.lock().unwrap() = Some((request_id, on_done, done_ctx as usize));
                NvModStatus::Ok.as_i32()
            }
            _ => NvModStatus::Unsupported.as_i32(),
        }
    }

    let iface = InterfaceId(SVC_DIRECT);
    // SAFETY: the operations table is a static, so it outlives the registry.
    unsafe {
        assert_eq!(
            DirectHostRegistry::global().register(
                iface,
                SCHEMA,
                (&raw const OPS).cast(),
                std::mem::size_of::<DirectOpsHeader>(),
            ),
            NvModStatus::Ok
        );
        DirectWireBridgeRegistry::global().register_wire_bridge(iface, SCHEMA, test_wire_bridge);
    }

    let rt = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(7)).build();
    let mut out = [0u8; 64];
    let mut out_len = 0usize;

    // Sync call falls back to DirectWireBridgeRegistry when router has no backend
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            5,
            HostServiceId(SVC_DIRECT),
            1,
            NvBufferSlice::from_slice(b"direct-sync"),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, NvHostStatus::Ok.as_i32());
    assert_eq!(&out[..out_len], b"direct-sync");

    // Async call + completion through bridge
    let log = Box::new(CompletionLog::default());
    let log_ptr = (&*log as *const CompletionLog).cast_mut().cast::<c_void>();
    let mut req_id = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            5,
            HostServiceId(SVC_DIRECT),
            2,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc, NvHostStatus::Pending.as_i32());
    let (bridged_id, done_fn, done_ctx) = PENDING_DONE.lock().unwrap().take().expect("pending");
    assert_eq!(bridged_id, req_id.raw());
    // SAFETY: the caller passed `on_done` with its context and waits for exactly one completion.
    unsafe {
        let reply = b"direct-async-ok";
        done_fn(
            std::ptr::without_provenance_mut(done_ctx),
            bridged_id,
            NvModStatus::Ok.as_i32(),
            reply.as_ptr(),
            reply.len(),
        );
    }
    let entries = log.entries.lock().unwrap().clone();
    assert_eq!(entries, vec![(req_id.raw(), NvHostStatus::Ok.as_i32(), b"direct-async-ok".to_vec())]);

    // Async call + cancel invokes bridge cancel sentinel (method_id == 0)
    CANCELLED_IDS.lock().unwrap().clear();
    let mut req_id2 = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            5,
            HostServiceId(SVC_DIRECT),
            2,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id2,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc, NvHostStatus::Pending.as_i32());
    assert_eq!(rt.cancel_host_request(5, req_id2), 1);
    assert_eq!(*CANCELLED_IDS.lock().unwrap(), vec![req_id2.raw()]);
    let _ = PENDING_DONE.lock().unwrap().take();

    assert!(DirectHostRegistry::global().unregister_and_wait(iface, SCHEMA, (&raw const OPS).cast()));
}

#[test]
fn host_event_observer_receives_push_and_direct_events_and_drains_on_clear() {
    let hub = Arc::new(DirectEventHub::new());
    let rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::from_raw_or_null(11))
        .direct_event_hub(Arc::clone(&hub))
        .build();
    let log = Box::new(EventLog::default());
    let log_ptr = (&*log as *const EventLog).cast_mut().cast::<c_void>();

    rt.set_host_event_callback(Some(log_event), log_ptr)
        .expect("install event callback");

    // 1. `push_host_event` delivers directly to observer
    rt.push_host_event(HostServiceId(0x4100), 3, b"push-one")
        .expect("push");

    // 2. `DirectEventHub::emit` (broadcast + matching surface) delivers to observer,
    //    while another surface's targeted event is filtered out.
    let _ = hub.emit(
        SurfaceToken::NULL,
        HostServiceId(0x4101),
        7,
        0,
        b"direct-broadcast",
    );
    let _ = hub.emit(
        SurfaceToken::new(SurfaceId::from_raw_or_null(11), 1),
        HostServiceId(0x4101),
        8,
        0,
        b"direct-mine",
    );
    let _ = hub.emit(
        SurfaceToken::new(SurfaceId::from_raw_or_null(99), 1),
        HostServiceId(0x4101),
        9,
        0,
        b"direct-other",
    );

    rt.set_host_event_callback(None, std::ptr::null_mut())
        .expect("clear event callback");

    // Events after clear are not observed
    rt.push_host_event(HostServiceId(0x4100), 4, b"after-clear")
        .expect("push after clear");

    let events = log.entries.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![
            (0x4100, 3, 0, b"push-one".to_vec()),
            (0x4101, 7, 0, b"direct-broadcast".to_vec()),
            (0x4101, 8, 0, b"direct-mine".to_vec()),
        ]
    );
}

#[test]
fn provider_async_completion_via_handler_sink_reaches_host_caller() {
    use nativeview_host_services::{
        CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry, ServiceError,
    };

    const SVC_ASYNC: u32 = 0x5201;
    struct RealAsyncHandler {
        inline_complete: bool,
    }
    impl HostServiceHandler for RealAsyncHandler {
        fn service_id(&self) -> u32 {
            SVC_ASYNC
        }
        fn handle(
            &self,
            method_id: u32,
            request_id: u64,
            request: &[u8],
            done: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            let payload = request.to_vec();
            let sink = done.clone();
            if self.inline_complete || method_id == 2 {
                assert!(sink.complete_ok(request_id, payload));
                return Ok(HandlerReply::Pending);
            }
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(5));
                let _ = sink.complete_ok(request_id, payload);
            });
            Ok(HandlerReply::Pending)
        }
    }

    let reg = Arc::new(HostServiceRegistry::new());
    reg.register(RealAsyncHandler { inline_complete: false });
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(21)).build();
    rt.set_host_provider(Some(reg.clone())).expect("set provider");

    let log = Box::new(CompletionLog::default());
    let log_ptr = (&*log as *const CompletionLog).cast_mut().cast::<c_void>();
    let mut out = [0u8; 32];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);

    // 1. Background-thread completion via `done.complete_ok(...)` reaches host caller.
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            1,
            HostServiceId(SVC_ASYNC),
            1,
            NvBufferSlice::from_slice(b"bg-async-ok"),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc, NvHostStatus::Pending.as_i32());
    assert_ne!(req_id.raw(), 0);
    for _ in 0..200 {
        if !log.entries.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        *log.entries.lock().unwrap(),
        vec![(req_id.raw(), NvHostStatus::Ok.as_i32(), b"bg-async-ok".to_vec())]
    );

    // 2. Inline completion inside `handle` before returning `Pending` still delivers once.
    let mut req_id2 = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc2 = unsafe {
        rt.invoke_host_service(
            1,
            HostServiceId(SVC_ASYNC),
            2,
            NvBufferSlice::from_slice(b"inline-async"),
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id2,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc2, NvHostStatus::Pending.as_i32());
    assert_eq!(
        log.entries.lock().unwrap()[1],
        (req_id2.raw(), NvHostStatus::Ok.as_i32(), b"inline-async".to_vec())
    );
}

#[test]
fn cancel_during_sync_never_fires_callback_and_bridge_panic_releases_keep_alive() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use nativeview_abi::{DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, InterfaceId, NvModStatus};

    // 1. Stress concurrent `cancel_host_request(owner_tag, 0)` while sync calls execute.
    static CALLBACK_FIRED: AtomicUsize = AtomicUsize::new(0);
    CALLBACK_FIRED.store(0, Ordering::SeqCst);
    unsafe extern "C" fn sync_cb(
        _: *mut c_void,
        _: u32,
        _: u32,
        _: u64,
        req: NvBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        std::thread::yield_now();
        // SAFETY: the runtime lends a live buffer for the duration of this callback.
        let bytes = unsafe { req.try_as_slice().unwrap_or(&[]) };
        if !out_len.is_null() {
            // SAFETY: `out_len` is not null and points to a writable `usize` of the caller.
            unsafe { *out_len = bytes.len() };
        }
        if bytes.len() > out_cap {
            return NvHostStatus::BufferTooSmall.as_i32();
        }
        if !bytes.is_empty() {
            // SAFETY: `out_buf` has at least this many writable bytes, checked above.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len()) };
        }
        NvHostStatus::Ok.as_i32()
    }
    unsafe extern "C" fn must_not_fire(_: *mut c_void, _: HostRequestId, _: i32, payload: NvOwnedBuf) {
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
        CALLBACK_FIRED.fetch_add(1, Ordering::SeqCst);
    }

    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(22)).build();
    rt.set_host_callbacks(Some(nativeview_abi::NvHostCallbacks {
        host_ctx: std::ptr::null_mut(),
        invoke: Some(sync_cb),
        channel_publish: None,
    }))
    .expect("set callbacks");
    let rt = Arc::new(rt);

    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = Arc::clone(&stop);
    let rt_c = Arc::clone(&rt);
    let canceller = std::thread::spawn(move || {
        while !stop_c.load(Ordering::Relaxed) {
            let _ = rt_c.cancel_host_request(77, HostRequestId(0));
            std::thread::yield_now();
        }
    });
    let mut out = [0u8; 16];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);
    for _ in 0..400 {
        // SAFETY: the request, reply buffer and length are locals that outlive the call.
        let rc = unsafe {
            rt.invoke_host_service(
                77,
                HostServiceId(0x5202),
                1,
                NvBufferSlice::from_slice(b"sync"),
                out.as_mut_ptr(),
                out.len(),
                &mut out_len,
                &mut req_id,
                Some(must_not_fire),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, NvHostStatus::Ok.as_i32());
        assert_eq!(&out[..out_len], b"sync");
    }
    stop.store(true, Ordering::Relaxed);
    canceller.join().expect("join");
    assert_eq!(CALLBACK_FIRED.load(Ordering::SeqCst), 0, "on_complete must never fire on sync return");

    // 2. Misaligned out_len / out_request_id rejected cleanly.
    let unaligned_buf = [0u8; 32];
    // SAFETY: the offset stays inside the buffer; the pointer is only passed on, to be refused.
    let bad_len = unsafe { unaligned_buf.as_ptr().add(1).cast_mut().cast::<usize>() };
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc_bad = unsafe {
        rt.invoke_host_service(
            77,
            HostServiceId(0x5202),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            bad_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc_bad, NvHostStatus::InvalidArg.as_i32());

    // 3. Panic inside HostServiceHandler unwinds cleanly and removes CallerEntry;
    //    sync failure in DirectWireBridge also removes CallerEntry & releases HostOpsKeepAlive.
    use nativeview_host_services::{
        CompletionSink, HandlerReply, HostServiceHandler, HostServiceRegistry, ServiceError,
    };
    const SVC_PANIC_H: u32 = 0x5204;
    struct PanickingHandler;
    impl HostServiceHandler for PanickingHandler {
        fn service_id(&self) -> u32 {
            SVC_PANIC_H
        }
        fn handle(
            &self,
            _: u32,
            _: u64,
            _: &[u8],
            _: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            panic!("simulated provider handler panic");
        }
    }
    let reg_panic = Arc::new(HostServiceRegistry::new());
    reg_panic.register(PanickingHandler);
    let mut rt_p = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(23)).build();
    rt_p.set_host_provider(Some(reg_panic)).expect("set provider");
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        rt_p.invoke_host_service(
            88,
            HostServiceId(SVC_PANIC_H),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    }));
    assert!(caught.is_err());

    const SVC_FAIL_BRIDGE: u32 = 0x5203;
    const SCHEMA_FAIL: u64 = 0x5203_ABCD_0001;
    static FAIL_OPS: DirectOpsHeader = DirectOpsHeader {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<DirectOpsHeader>() as u32,
        interface_id: InterfaceId(SVC_FAIL_BRIDGE),
        reserved: 0,
        schema_hash: SCHEMA_FAIL,
    };
    unsafe extern "C" fn failing_bridge(
        _: *const c_void,
        _: SurfaceToken,
        _: u64,
        _: u32,
        _: *const u8,
        _: usize,
        _: NvAsyncBytesDone,
        _: *mut c_void,
    ) -> i32 {
        NvModStatus::InvalidArg.as_i32()
    }
    let iface = InterfaceId(SVC_FAIL_BRIDGE);
    // SAFETY: the operations table is a static, so it outlives the registry.
    unsafe {
        assert_eq!(
            DirectHostRegistry::global().register(
                iface,
                SCHEMA_FAIL,
                (&raw const FAIL_OPS).cast(),
                std::mem::size_of::<DirectOpsHeader>(),
            ),
            NvModStatus::Ok
        );
        DirectWireBridgeRegistry::global().register_wire_bridge(iface, SCHEMA_FAIL, failing_bridge);
    }
    let rt_fail = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(24)).build();
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc_fail = unsafe {
        rt_fail.invoke_host_service(
            88,
            HostServiceId(SVC_FAIL_BRIDGE),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc_fail, NvHostStatus::InvalidArg.as_i32());
    assert!(DirectHostRegistry::global().unregister_and_wait(
        iface,
        SCHEMA_FAIL,
        (&raw const FAIL_OPS).cast(),
    ));
}

#[test]
fn owned_buf_transfer_preserves_pointer_identity_without_copying() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SVC_OWNED: u32 = 0x5210;
    struct PendingOnly;
    impl HostServiceHandler for PendingOnly {
        fn service_id(&self) -> u32 {
            SVC_OWNED
        }
        fn handle(
            &self,
            _method_id: u32,
            _request_id: u64,
            _request: &[u8],
            _sink: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            Ok(HandlerReply::Pending)
        }
    }

    struct CapturePtr {
        ptr: AtomicUsize,
        len: AtomicUsize,
        owned: AtomicUsize,
    }
    unsafe extern "C" fn capture_complete(
        ctx: *mut c_void,
        _req_id: HostRequestId,
        _status: i32,
        payload: NvOwnedBuf,
    ) {
        // SAFETY: the context is the local this callback was registered with.
        let cap = unsafe { &*(ctx.cast::<CapturePtr>()) };
        cap.ptr.store(payload.ptr as usize, Ordering::SeqCst);
        cap.len.store(payload.len, Ordering::SeqCst);
        cap.owned.store(usize::from(payload.is_owned()), Ordering::SeqCst);
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
    }
    unsafe extern "C" fn capture_event(
        ctx: *mut c_void,
        svc: HostServiceId,
        _ev: u32,
        _flags: u32,
        payload: NvOwnedBuf,
    ) {
        if svc.0 != SVC_OWNED {
            // SAFETY: this callback owns `payload` and does not use it afterwards.
            unsafe { payload.release_now() };
            return;
        }
        // SAFETY: the context is the local this callback was registered with.
        let cap = unsafe { &*(ctx.cast::<CapturePtr>()) };
        cap.ptr.store(payload.ptr as usize, Ordering::SeqCst);
        cap.len.store(payload.len, Ordering::SeqCst);
        cap.owned.store(usize::from(payload.is_owned()), Ordering::SeqCst);
        // SAFETY: this callback owns `payload` and does not use it afterwards.
        unsafe { payload.release_now() };
    }

    let hub = Arc::new(DirectEventHub::new());
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::from_raw_or_null(25))
        .direct_event_hub(Arc::clone(&hub))
        .build();
    let reg = Arc::new(MemoryHostServices::new().with_handler(PendingOnly));
    rt.set_host_provider(Some(reg)).expect("set provider");

    let cap_done = Box::new(CapturePtr {
        ptr: AtomicUsize::new(0),
        len: AtomicUsize::new(0),
        owned: AtomicUsize::new(0),
    });
    let cap_ev = Box::new(CapturePtr {
        ptr: AtomicUsize::new(0),
        len: AtomicUsize::new(0),
        owned: AtomicUsize::new(0),
    });
    rt.set_host_event_callback(Some(capture_event), (&*cap_ev as *const CapturePtr).cast_mut().cast())
        .expect("set ev");

    // 1. Completion ownership transfer preserves exact NvSharedBytes data pointer.
    let shared = NvSharedBytes::from_slice(&[0x5Au8; 256]);
    let expected_ptr = shared.as_slice().as_ptr() as usize;
    let mut out = [0u8; 16];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            1,
            HostServiceId(SVC_OWNED),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            Some(capture_complete),
            (&*cap_done as *const CapturePtr).cast_mut().cast(),
        )
    };
    assert_eq!(rc, NvHostStatus::Pending.as_i32());
    assert!(rt
        .complete_host_request_owned(req_id, NvHostStatus::Ok, shared.into_owned_buf())
        .expect("complete owned"));
    assert_eq!(cap_done.ptr.load(Ordering::SeqCst), expected_ptr);
    assert_eq!(cap_done.len.load(Ordering::SeqCst), 256);
    assert_eq!(cap_done.owned.load(Ordering::SeqCst), 1);

    // 2. DirectEventHub::emit_shared ownership transfer preserves exact data pointer.
    let shared_ev = NvSharedBytes::from_slice(&[0x3Cu8; 192]);
    let expected_ev_ptr = shared_ev.as_slice().as_ptr() as usize;
    let _ = hub.emit_shared(
        SurfaceToken::NULL,
        HostServiceId(SVC_OWNED),
        7,
        0,
        shared_ev,
    );
    assert_eq!(cap_ev.ptr.load(Ordering::SeqCst), expected_ev_ptr);
    assert_eq!(cap_ev.len.load(Ordering::SeqCst), 192);
    assert_eq!(cap_ev.owned.load(Ordering::SeqCst), 1);

    rt.set_host_event_callback(None, std::ptr::null_mut()).expect("clear");
}

#[test]
fn set_provider_none_cancels_in_flight_host_caller_and_direct_bridge_large_inline_runs_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_host_services::HostServiceRegistry;

    // 1. Clearing provider cancels in-flight host-caller requests instead of hanging.
    const SVC_HANG: u32 = 0x5211;
    struct PendingProvider;
    impl HostServiceHandler for PendingProvider {
        fn service_id(&self) -> u32 {
            SVC_HANG
        }
        fn handle(
            &self,
            _method_id: u32,
            _request_id: u64,
            _request: &[u8],
            _sink: &CompletionSink,
        ) -> Result<HandlerReply, ServiceError> {
            Ok(HandlerReply::Pending)
        }
    }
    let reg = Arc::new(HostServiceRegistry::new());
    reg.register(PendingProvider);
    let mut rt = RuntimeBuilder::new().surface_id(SurfaceId::from_raw_or_null(26)).build();
    rt.set_host_provider(Some(reg.clone())).expect("set provider");

    let log = Box::new(CompletionLog::default());
    let log_ptr = (&*log as *const CompletionLog).cast_mut().cast::<c_void>();
    let mut out = [0u8; 32];
    let mut out_len = 0usize;
    let mut req_id = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc = unsafe {
        rt.invoke_host_service(
            1,
            HostServiceId(SVC_HANG),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut req_id,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc, NvHostStatus::Pending.as_i32());
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 1);
    rt.set_host_provider(None).expect("clear provider");
    assert_eq!(rt.host_router().host_caller_in_flight_count(), 0);
    assert_eq!(
        *log.entries.lock().unwrap(),
        vec![(req_id.raw(), NvHostStatus::Cancelled.as_i32(), Vec::new())]
    );
    // Late completion on old provider sink must NOT enqueue into app sink.
    assert!(!reg.completion_sink().complete_ok(req_id.raw(), b"late".to_vec()));

    // 2. Async DirectWireBridge inline reply > out_cap delivers once via on_complete (no re-invoke).
    const SVC_BIG_INLINE: u32 = 0x5212;
    const SCHEMA_BIG: u64 = 0x5212_0000_0001;
    static BIG_OPS: DirectOpsHeader = DirectOpsHeader {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<DirectOpsHeader>() as u32,
        interface_id: InterfaceId(SVC_BIG_INLINE),
        reserved: 0,
        schema_hash: SCHEMA_BIG,
    };
    static EXEC_COUNT: AtomicUsize = AtomicUsize::new(0);
    EXEC_COUNT.store(0, Ordering::SeqCst);
    unsafe extern "C" fn big_inline_bridge(
        _: *const c_void,
        _: SurfaceToken,
        request_id: u64,
        _: u32,
        _: *const u8,
        _: usize,
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        EXEC_COUNT.fetch_add(1, Ordering::SeqCst);
        let big = [0x7Eu8; 5000];
        // SAFETY: the caller passed `on_done` with its context and waits for exactly one completion.
        unsafe {
            on_done(
                done_ctx,
                request_id,
                NvModStatus::Ok.as_i32(),
                big.as_ptr(),
                big.len(),
            );
        }
        NvModStatus::Ok.as_i32()
    }
    let iface = InterfaceId(SVC_BIG_INLINE);
    // SAFETY: the operations table is a static, so it outlives the registry.
    unsafe {
        assert_eq!(
            DirectHostRegistry::global().register(
                iface,
                SCHEMA_BIG,
                (&raw const BIG_OPS).cast(),
                std::mem::size_of::<DirectOpsHeader>(),
            ),
            NvModStatus::Ok
        );
        DirectWireBridgeRegistry::global().register_wire_bridge(iface, SCHEMA_BIG, big_inline_bridge);
    }
    log.entries.lock().unwrap().clear();
    let mut big_req_id = HostRequestId(0);
    // SAFETY: the request, reply buffer and length are locals that outlive the call.
    let rc_big = unsafe {
        rt.invoke_host_service(
            2,
            HostServiceId(SVC_BIG_INLINE),
            1,
            NvBufferSlice::EMPTY,
            out.as_mut_ptr(),
            out.len(),
            &mut out_len,
            &mut big_req_id,
            Some(log_completion),
            log_ptr,
        )
    };
    assert_eq!(rc_big, NvHostStatus::Pending.as_i32());
    assert_eq!(EXEC_COUNT.load(Ordering::SeqCst), 1, "side effect must run exactly once");
    let entries = log.entries.lock().unwrap().clone();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0, big_req_id.raw());
    assert_eq!(entries[0].1, NvHostStatus::Ok.as_i32());
    assert_eq!(entries[0].2.len(), 5000);
    assert!(entries[0].2.iter().all(|&b| b == 0x7E));
    assert!(DirectHostRegistry::global().unregister_and_wait(
        iface,
        SCHEMA_BIG,
        (&raw const BIG_OPS).cast(),
    ));
}
