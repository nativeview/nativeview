//! `CountingAlloc` zero-allocation guards for zero-cost audit #8 (`FfiHostServices`,
//! `ResponseBuf`, `ingest_batch`, `poll_host_events`) and #19 (`TypedEventBus`, `CompletionSink`,
//! `NvChannelBus`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvHostEventBatchBuilder, NvHostStatus};
use nativeview_host_services::{
    CompletionSink, FfiHostServices, HandlerReply, HostCallbackBridge, HostEvent,
    HostServiceHandler, HostServiceProvider, HostServiceRegistry, ResponseBuf, ServiceError,
    TypedEventBus, FFI_STACK_BUF_SIZE,
};
use nativeview_interop::{ChannelPayload, NvChannelBus, PayloadEncoding};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

const TEST_SVC_ECHO: u32 = 0x1001;
const TEST_SVC_PUSH: u32 = 0x1002;

struct EchoAndPendingHandler;

impl HostServiceHandler for EchoAndPendingHandler {
    fn service_id(&self) -> u32 {
        TEST_SVC_ECHO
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
            2 => Ok(HandlerReply::Pending),
            _ => Err(ServiceError::Unsupported),
        }
    }
}

#[test]
fn response_buf_inline_uninit_and_sync_invoke_exact_4kb_are_zero_alloc() {
    let reg = HostServiceRegistry::new().with_handler(EchoAndPendingHandler);
    let bridge = HostCallbackBridge::new(reg);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let full_4kb = [0x5Au8; FFI_STACK_BUF_SIZE];

    let ((), allocs) = count_allocs(|| {
        let mut raw = ResponseBuf::new_inline_uninit();
        assert!(raw.is_inline());
        assert!(raw.as_slice().is_empty());
        let slice = raw.as_uninit_mut().expect("inline uninit slice");
        assert_eq!(slice.len(), FFI_STACK_BUF_SIZE);
        slice[0].write(0xDE);
        slice[1].write(0xAD);
        // SAFETY: First 2 bytes were just initialized above.
        unsafe { raw.set_inline_len(2) };
        assert_eq!(raw.as_slice(), &[0xDE, 0xAD]);

        // Full 4 KiB synchronous invoke stays inline with 0 heap allocations.
        let reply = ffi
            .invoke_sync(TEST_SVC_ECHO, 1, &full_4kb)
            .expect("4 KiB sync invoke");
        assert!(reply.is_inline());
        assert_eq!(reply.as_slice(), &full_4kb[..]);
    });
    assert_eq!(
        allocs, 0,
        "in-place ResponseBuf::new_inline_uninit and 4 KiB sync invoke must perform 0 heap allocs"
    );
}

#[test]
fn ingest_batch_with_borrowed_handlers_and_unknown_responses_is_zero_alloc() {
    let reg = Arc::new(HostServiceRegistry::new().with_handler(EchoAndPendingHandler));
    let bridge = HostCallbackBridge::new(Arc::clone(&reg));
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());

    let channel_bus = Arc::new(Mutex::new(NvChannelBus::new()));
    let chan_id = channel_bus.lock().unwrap().ensure_channel("silent.chan").unwrap();
    ffi.attach_channel_bus(Arc::clone(&channel_bus));

    let push_bytes = Arc::new(AtomicUsize::new(0));
    let push_bytes_c = Arc::clone(&push_bytes);
    ffi.set_sync_push_handler(Some(Arc::new(move |svc, ev, payload| {
        if svc == TEST_SVC_PUSH && ev == 1 {
            push_bytes_c.fetch_add(payload.len(), Ordering::Relaxed);
            true
        } else {
            false
        }
    })));

    // Register one pending request with a borrowed callback before measuring steady-state ingest.
    let cb_bytes = Arc::new(AtomicUsize::new(0));
    let cb_bytes_c = Arc::clone(&cb_bytes);
    let req_id = ffi
        .invoke_with_borrowed_callback(TEST_SVC_ECHO, 2, &[], move |res| {
            let slice = res.expect("borrowed callback ok");
            cb_bytes_c.fetch_add(slice.len(), Ordering::Relaxed);
        })
        .expect("invoke ok")
        .expect("pending req_id");

    let mut builder = NvHostEventBatchBuilder::with_capacity(512);
    builder
        .push_response(TEST_SVC_ECHO, 2, req_id, NvHostStatus::Ok, b"borrowed-reply-bytes")
        .unwrap();
    // Unknown response ID + error response ID must never allocate payload copies.
    builder
        .push_response(TEST_SVC_ECHO, 2, 999_999, NvHostStatus::Ok, b"stale-unknown")
        .unwrap();
    builder
        .push_push(TEST_SVC_PUSH, 1, b"sync-push-payload")
        .unwrap();
    // Unretained channel message with no subscribers skips payload allocation cleanly.
    builder
        .push_channel(chan_id, false, b"unsubscribed-channel")
        .unwrap();
    let batch = builder.into_bytes();

    let (stats, allocs) = count_allocs(|| ffi.ingest_batch(&batch).expect("ingest batch"));
    assert_eq!(stats.responses, 2);
    assert_eq!(stats.pushes, 1);
    assert_eq!(stats.channels, 1);
    assert_eq!(cb_bytes.load(Ordering::Relaxed), b"borrowed-reply-bytes".len());
    assert_eq!(push_bytes.load(Ordering::Relaxed), b"sync-push-payload".len());
    assert_eq!(
        allocs, 0,
        "ingest_batch with borrowed callback, sync push handler, unknown response, and unsubscribed channel must do 0 allocs"
    );
}

#[test]
fn poll_host_events_into_unwraps_arc_without_cloning_payload() {
    let ffi = FfiHostServices::new();
    let payload = vec![0x7Eu8; 4096];
    let original_ptr = payload.as_ptr();
    ffi.push_host_event(TEST_SVC_PUSH, 9, payload);

    let mut out = Vec::with_capacity(4);
    let (drained, allocs) = count_allocs(|| ffi.poll_host_events_into(&mut out));
    assert_eq!(drained, 1);
    assert_eq!(
        allocs, 0,
        "poll_host_events_into must unwrap unique Arc without allocating or cloning payload"
    );
    match out.pop() {
        Some(HostEvent::Push(p)) => {
            assert_eq!(p.payload.len(), 4096);
            assert_eq!(
                p.payload.as_ptr(),
                original_ptr,
                "Arc::unwrap_or_clone must preserve the exact Vec buffer without copying"
            );
        }
        other => panic!("expected HostEvent::Push, got {other:?}"),
    }
}

#[test]
fn typed_event_bus_inline_subscribers_and_in_place_drain_are_zero_alloc() {
    let bus = TypedEventBus::new();
    let seen = Arc::new(AtomicUsize::new(0));
    for _ in 0..4 {
        let s = Arc::clone(&seen);
        let _ = bus.subscribe::<u64, _>(false, move |v| {
            s.fetch_add(*v as usize, Ordering::Relaxed);
        });
    }
    // Pre-populate queue capacity and leave non-matching u32 events queued to force partitioning.
    for i in 0..8u32 {
        bus.publish(i);
    }
    let shared = Arc::new(7u64);
    let mut drained = Vec::with_capacity(4);
    // Warm up the queue ring buffer once.
    bus.publish_arc(Arc::clone(&shared), false);
    assert_eq!(bus.drain_typed_where_into::<u64, _>(|v| *v == 7, &mut drained), 1);
    drained.clear();

    let ((), allocs) = count_allocs(|| {
        for _ in 0..16 {
            let notified = bus.publish_arc(Arc::clone(&shared), false);
            assert_eq!(notified, 4);
            let n = bus.drain_typed_where_into::<u64, _>(|v| *v == 7, &mut drained);
            assert_eq!(n, 1);
            drained.clear();
        }
    });
    assert_eq!(
        allocs, 0,
        "TypedEventBus publish_arc (<=8 subscribers) + in-place drain_typed_where_into must do 0 allocs"
    );
    assert_eq!(bus.queued_len(), 8, "non-matching u32 events must remain untouched");
}

#[test]
fn completion_sink_borrowed_and_multi_direct_completers_are_zero_alloc() {
    let sink = CompletionSink::new();
    let borrowed_seen = Arc::new(AtomicUsize::new(0));
    let bs = Arc::clone(&borrowed_seen);
    let b_tok = sink.add_borrowed_completer(Arc::new(move |_id, status, bytes| {
        if status.is_ok() {
            bs.fetch_add(bytes.len(), Ordering::Relaxed);
            true
        } else {
            false
        }
    }));

    let direct_seen = Arc::new(AtomicUsize::new(0));
    let ds = Arc::clone(&direct_seen);
    let d1 = sink.add_direct_completer(Arc::new(|_id, _st, buf| Some(buf)));
    let d2 = sink.add_direct_completer(Arc::new(move |_id, _st, buf| {
        ds.fetch_add(1, Ordering::Relaxed);
        // SAFETY: Claimed by this direct completer; release immediately.
        unsafe { buf.release_now() };
        None
    }));

    let payload = [0x33u8; 128];
    let direct_id = (1u64 << 62) | 42;
    let ((), allocs) = count_allocs(|| {
        for i in 1..=8u64 {
            assert!(sink.register_in_flight(i, TEST_SVC_ECHO, 1));
            assert!(sink.complete_ok_borrowed(i, &payload));
        }
        // Unknown request_id stays 0-alloc.
        assert!(!sink.complete_ok_borrowed(999_999, &payload));

        // Direct completion with 2 registered direct completers stays inline (0 allocs).
        sink.remove_borrowed_completer(b_tok);
        for _ in 0..8 {
            assert!(sink.register_in_flight(direct_id, TEST_SVC_ECHO, 1));
            assert!(sink.complete_ok(direct_id, Vec::new()));
        }
    });
    sink.remove_direct_completer(d1);
    sink.remove_direct_completer(d2);

    assert_eq!(borrowed_seen.load(Ordering::Relaxed), 8 * payload.len());
    assert_eq!(direct_seen.load(Ordering::Relaxed), 8);
    assert_eq!(
        allocs, 0,
        "CompletionSink::complete_ok_borrowed and multi-direct complete_ok must perform 0 heap allocs"
    );
}

#[test]
fn channel_bus_unsubscribed_publish_slice_is_zero_alloc_and_from_vec_is_single_alloc() {
    let mut bus = NvChannelBus::new();
    let chan_id = bus.ensure_channel("bench.zero").unwrap();
    let bytes = [0x42u8; 256];

    let (notified, allocs) = count_allocs(|| {
        bus.publish_slice_by_id(chan_id, None, PayloadEncoding::Binary, &bytes, false)
            .expect("publish slice")
    });
    assert_eq!(notified, 0);
    assert_eq!(
        allocs, 0,
        "unretained publish_slice_by_id with 0 subscribers must perform 0 heap allocs"
    );

    let vec_in = vec![0x11u8; 256];
    let (payload, from_vec_allocs) = count_allocs(|| ChannelPayload::from_vec(vec_in));
    assert_eq!(payload.len(), 256);
    assert_eq!(
        from_vec_allocs, 1,
        "ChannelPayload::from_vec must perform exactly 1 Arc<[u8]> allocation (not into_boxed_slice + Arc)"
    );
}
