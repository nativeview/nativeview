//! `CountingAlloc` zero-allocation synchronous C-ABI bridge guard + canonical `NveHostEventBatch`
//! ingestion, exactly-once `Pending` resolution across unbind/reload/drop, and drop-ordering tests.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    encode_single_push_into, NveHostEventBatchBuilder, NveHostEventBatchRef, NveHostStatus,
    SERVICE_CLIPBOARD, SERVICE_SYSTEM_ENV,
};
use nve_host_services::{
    CompletionSink, FfiHostServices, HandlerReply, HostCallbackBridge, HostPushEvent,
    HostServiceHandler, HostServiceProvider, HostServiceRegistry, InvokeResult, ResponseBuf,
    ServiceError,
};
use nve_interop::NveChannelBus;

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static THREAD_ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting heap allocations on the tracked thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = TRACK_THREAD.try_with(|flag| {
            if flag.get() {
                let _ = THREAD_ALLOCS.try_with(|c| c.set(c.get() + 1));
            }
        });
        // SAFETY: Forwarded unchanged to the global `System` allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` came from `System::alloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn count_thread_allocs<F: FnOnce()>(f: F) -> usize {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    f();
    TRACK_THREAD.with(|flag| flag.set(false));
    THREAD_ALLOCS.with(|c| c.get())
}

struct InlineSyncHandler;

impl HostServiceHandler for InlineSyncHandler {
    fn service_id(&self) -> u32 {
        SERVICE_CLIPBOARD
    }

    fn handle(
        &self,
        method_id: u32,
        _request_id: u64,
        request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            1 => Ok(HandlerReply::Ready(ResponseBuf::from_slice_or_vec(request))),
            _ => Err(ServiceError::Unsupported),
        }
    }
}

struct AsyncPendingHandler {
    pending_ids: Mutex<Vec<u64>>,
}

impl AsyncPendingHandler {
    fn new() -> Self {
        Self {
            pending_ids: Mutex::new(Vec::new()),
        }
    }
}

impl HostServiceHandler for AsyncPendingHandler {
    fn service_id(&self) -> u32 {
        SERVICE_CLIPBOARD
    }

    fn handle(
        &self,
        method_id: u32,
        request_id: u64,
        _request: &[u8],
        _done: &CompletionSink,
    ) -> Result<HandlerReply, ServiceError> {
        match method_id {
            1 => {
                self.pending_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(request_id);
                Ok(HandlerReply::Pending)
            }
            _ => Err(ServiceError::Unsupported),
        }
    }
}

#[test]
fn sync_host_callback_bridge_and_stack_batch_encode_are_zero_alloc() {
    let reg = HostServiceRegistry::new().with_handler(InlineSyncHandler);
    let bridge = HostCallbackBridge::new(reg);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());

    let req = b"zero-alloc-c-abi-payload";
    let allocs = count_thread_allocs(|| {
        for _ in 0..32 {
            let resp = ffi
                .invoke_sync(SERVICE_CLIPBOARD, 1, req)
                .expect("sync bridge invoke");
            assert!(resp.is_inline());
            assert_eq!(resp.as_slice(), req);
        }
        let mut stack = [0u8; 56];
        let theme = [1u8; 12];
        for _ in 0..32 {
            let encoded = encode_single_push_into(&mut stack, SERVICE_SYSTEM_ENV, 1, &theme)
                .expect("stack encode");
            let parsed = NveHostEventBatchRef::parse(encoded).expect("zero-alloc parse");
            assert_eq!(parsed.count(), 1);
            let rec = parsed.iter().next().expect("record");
            assert_eq!(rec.payload, &theme);
        }
    });
    assert_eq!(
        allocs,
        0,
        "sync C-ABI bridge round-trip and stack batch encode/parse must perform 0 heap allocs"
    );
}

#[test]
fn ingest_batch_routes_response_push_and_channel_with_exactly_once_semantics() {
    let async_handler = Arc::new(AsyncPendingHandler::new());
    let reg = Arc::new(HostServiceRegistry::new().with_handler_arc(async_handler.clone()));
    let bridge = HostCallbackBridge::new(Arc::clone(&reg));
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());

    let channel_bus = Arc::new(Mutex::new(NveChannelBus::new()));
    let chan_id = {
        let mut bus = channel_bus.lock().unwrap();
        bus.ensure_channel("host.test").unwrap()
    };
    let received_chan = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let rx_chan = Arc::clone(&received_chan);
    channel_bus
        .lock()
        .unwrap()
        .subscribe_by_id(chan_id, None, false, move |msg| {
            rx_chan.lock().unwrap().push(msg.as_bytes().to_vec());
        })
        .unwrap();
    ffi.attach_channel_bus(Arc::clone(&channel_bus));

    // Fire an async Pending call over C ABI bridge; callback must fire EXACTLY ONCE.
    let cb_fires = Arc::new(AtomicUsize::new(0));
    let cb_payload = Arc::new(Mutex::new(None));
    let fires_c = Arc::clone(&cb_fires);
    let payload_c = Arc::clone(&cb_payload);
    let req_id = ffi
        .invoke_with_callback(SERVICE_CLIPBOARD, 1, &[], move |res| {
            fires_c.fetch_add(1, Ordering::SeqCst);
            *payload_c.lock().unwrap() = Some(res);
        })
        .expect("invoke_with_callback ok")
        .expect("must return Pending req_id");
    assert_eq!(reg.completion_sink().in_flight_count(), 1);
    assert_eq!(ffi.pending_request_count(), 1);

    // Complete request twice on host side: second completion MUST be rejected (at-most-once).
    assert!(reg.completion_sink().complete_ok(req_id, b"clipboard-async".to_vec()));
    assert!(!reg.completion_sink().complete_ok(req_id, b"duplicate-ignored".to_vec()));
    reg.completion_sink()
        .push_event(SERVICE_SYSTEM_ENV, 1, vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    reg.completion_sink()
        .push_channel(chan_id, true, b"chan-bytes".to_vec());

    let batch = reg.drain_host_event_batch().expect("non-empty batch");
    let stats = ffi.ingest_batch(&batch).expect("ingest valid batch");
    assert_eq!(stats.responses, 1);
    assert_eq!(stats.pushes, 1);
    assert_eq!(stats.channels, 1);
    assert_eq!(cb_fires.load(Ordering::SeqCst), 1);
    assert_eq!(
        *cb_payload.lock().unwrap(),
        Some(Ok(b"clipboard-async".to_vec()))
    );
    assert_eq!(ffi.pending_request_count(), 0);

    // Re-ingesting a forged duplicate Response for the same req_id MUST NOT double-fire.
    let mut dup_builder = NveHostEventBatchBuilder::new();
    dup_builder
        .push_response(SERVICE_CLIPBOARD, 1, req_id, NveHostStatus::Ok, b"forged")
        .unwrap();
    let _ = ffi.ingest_batch(&dup_builder.into_bytes()).unwrap();
    assert_eq!(cb_fires.load(Ordering::SeqCst), 1);
    assert_eq!(ffi.take_async_response(req_id), None);

    // Push event landed on TypedEventBus as HostPushEvent.
    let pushes = ffi.typed_events().drain_typed::<HostPushEvent>();
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].service_id, SERVICE_SYSTEM_ENV);
    assert_eq!(pushes[0].event_id, 1);

    // Channel message landed on NveChannelBus.
    assert_eq!(
        received_chan.lock().unwrap().as_slice(),
        &[b"chan-bytes".to_vec()]
    );
}

#[test]
fn pending_requests_resolve_as_cancelled_exactly_once_on_unbind_reload_and_drop() {
    let reg = Arc::new(HostServiceRegistry::new().with_handler(AsyncPendingHandler::new()));
    let bridge = HostCallbackBridge::new(Arc::clone(&reg));
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());

    // 1. Unbind cancels both callback-based and polled Pending requests cleanly.
    let cb_res = Arc::new(Mutex::new(Vec::<Result<Vec<u8>, ServiceError>>::new()));
    let cb_clone = Arc::clone(&cb_res);
    let _req_cb = ffi
        .invoke_with_callback(SERVICE_CLIPBOARD, 1, &[], move |res| {
            cb_clone.lock().unwrap().push(res);
        })
        .unwrap()
        .expect("pending cb");
    let InvokeResult::Pending {
        request_id: req_poll,
    } = ffi.invoke_raw(SERVICE_CLIPBOARD, 1, &[]).unwrap()
    else {
        panic!("expected Pending");
    };
    assert_eq!(ffi.pending_request_count(), 2);

    // Host-side cancel flushes Cancelled batch for all in-flight entries.
    assert_eq!(reg.cancel_pending(), 2);
    assert_eq!(reg.completion_sink().in_flight_count(), 0);
    let cancel_batch = reg.drain_host_event_batch().expect("cancel batch");
    let _ = ffi.ingest_batch(&cancel_batch).unwrap();

    assert_eq!(
        cb_res.lock().unwrap().as_slice(),
        &[Err(ServiceError::Cancelled)]
    );
    assert_eq!(
        ffi.take_async_response(req_poll),
        Some(Err(ServiceError::Cancelled))
    );
    assert_eq!(ffi.pending_request_count(), 0);

    // 2. Unbind directly on FfiHostServices (hot-reload / teardown without host cancel batch)
    // still resolves pending callbacks as Cancelled exactly once.
    let unbind_res = Arc::new(Mutex::new(Vec::<Result<Vec<u8>, ServiceError>>::new()));
    let u_clone = Arc::clone(&unbind_res);
    let _ = ffi
        .invoke_with_callback(SERVICE_CLIPBOARD, 1, &[], move |res| {
            u_clone.lock().unwrap().push(res);
        })
        .unwrap()
        .expect("pending before unbind");
    ffi.bind(None);
    assert_eq!(
        unbind_res.lock().unwrap().as_slice(),
        &[Err(ServiceError::Cancelled)]
    );
    assert_eq!(ffi.pending_request_count(), 0);

    // 3. Dropping FfiHostServices while a request is Pending cancels its callback cleanly.
    let drop_res = Arc::new(Mutex::new(Vec::<Result<Vec<u8>, ServiceError>>::new()));
    let d_clone = Arc::clone(&drop_res);
    {
        let temp_ffi = FfiHostServices::with_callbacks(bridge.callbacks());
        let _ = temp_ffi
            .invoke_with_callback(SERVICE_CLIPBOARD, 1, &[], move |res| {
                d_clone.lock().unwrap().push(res);
            })
            .unwrap()
            .expect("pending before drop");
    }
    assert_eq!(
        drop_res.lock().unwrap().as_slice(),
        &[Err(ServiceError::Cancelled)]
    );
}
