use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::codec::{ByteTransport, TransportError};
use nve_abi::{NveBufferSlice, NveHostCallbacks, NveHostStatus, SurfaceToken};
use nve_clipboard::generated::ClipboardBackend as GeneratedClipboardBackend;
use nve_clipboard::{
    box_clipboard_backend_host_ops, decode_read_text_wire_reply, dispatch_host_service,
    encode_read_text_wire_reply, ClipboardBackend, ClipboardClient, DirectClipboardClient,
    MemoryClipboard, METHOD_CLEAR, METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
    SERVICE_CLIPBOARD,
};
use nve_host_services::{
    FfiHostServices, HandlerReply, HostCallbackBridge, HostEvent, HostServiceByteTransport,
    HostServiceProvider, InvokeResult, MemoryHostServices, ServiceError, ServiceSlotsBuilder,
    FFI_MAX_RESPONSE_BYTES, FFI_STACK_BUF_SIZE,
};

#[test]
fn clipboard_memory_roundtrip_c_abi_large_retry_and_fault_injection() {
    let mem = MemoryHostServices::new().with_handler(MemoryClipboard::new());
    let clip = ClipboardClient::new(&mem);

    assert!(!clip.has_text().unwrap());
    assert_eq!(clip.read_text().unwrap(), None);
    clip.write_text("Hello NVE 🚀").unwrap();
    assert!(clip.has_text().unwrap());
    assert_eq!(clip.read_text().unwrap().as_deref(), Some("Hello NVE 🚀"));
    clip.clear().unwrap();
    assert!(!clip.has_text().unwrap());
    assert_eq!(clip.read_text().unwrap(), None);

    mem.inject_status(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        NveHostStatus::PermissionDenied,
    );
    assert_eq!(clip.read_text(), Err(ServiceError::PermissionDenied));

    // >4 KiB payload across C-ABI HostCallbackBridge triggers automatic BufferTooSmall retry.
    let big = "NVE-CLIPBOARD-".repeat(FFI_STACK_BUF_SIZE / 8);
    let bridge = HostCallbackBridge::new(mem);
    let ffi = FfiHostServices::with_callbacks(bridge.callbacks());
    let ffi_clip = ClipboardClient::new(&ffi);
    ffi_clip.write_text(&big).unwrap();
    assert_eq!(ffi_clip.read_text().unwrap().as_deref(), Some(big.as_str()));
}

#[test]
fn clipboard_direct_host_ops_service_slots_and_wire_fuzz() {
    let backend = Arc::new(MemoryClipboard::new());

    // ServiceSlots lock-free single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn ClipboardBackend>(backend.clone())
        .build();
    let handle = slots.get::<dyn ClipboardBackend>().expect("clipboard slot");
    handle.write_text("via-slot").unwrap();
    assert_eq!(handle.read_text().unwrap().as_deref(), Some("via-slot"));

    // Wire-free Direct C-ABI client over boxed host ops.
    let owned_ops = box_clipboard_backend_host_ops(backend.clone());
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert!(direct.has_text().unwrap());
    assert_eq!(direct.read_text().unwrap().as_deref(), Some("via-slot"));
    direct.write_text("via-direct-abi").unwrap();
    assert_eq!(
        direct.read_text().unwrap().as_deref(),
        Some("via-direct-abi")
    );
    direct.clear().unwrap();
    assert!(!direct.has_text().unwrap());
    assert_eq!(direct.read_text().unwrap(), None);

    // Async reply wire roundtrip.
    let encoded = encode_read_text_wire_reply(Some("async-text")).unwrap();
    assert_eq!(
        decode_read_text_wire_reply(&encoded).unwrap().as_deref(),
        Some("async-text")
    );
    let encoded_none = encode_read_text_wire_reply(None).unwrap();
    assert_eq!(decode_read_text_wire_reply(&encoded_none).unwrap(), None);

    // Adversarial wire fuzz across all methods and reply decoding never panics.
    let mut seed: u64 = 0xC11B_0A4D_5EED_0001;
    let mut next_u8 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed & 0xFF) as u8
    };
    for i in 0..512 {
        let len = i % 64;
        let buf: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        let _ = decode_read_text_wire_reply(&buf);
        for method in [
            METHOD_READ_TEXT,
            METHOD_WRITE_TEXT,
            METHOD_HAS_TEXT,
            METHOD_CLEAR,
            99,
        ] {
            let _ = dispatch_host_service(backend.as_ref(), method, &buf);
        }
    }
}

#[test]
fn clipboard_client_over_ffi_preserves_pending_buffer_too_small_and_async_callbacks() {
    struct Ctx {
        last_pending_id: AtomicU64,
    }

    unsafe extern "C" fn mock_invoke(
        host_ctx: *mut c_void,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        _request: NveBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if service_id != SERVICE_CLIPBOARD {
            return NveHostStatus::Unsupported.as_i32();
        }
        // SAFETY: `host_ctx` points to a live `Ctx` pinned for the duration of the test.
        let ctx = unsafe { &*(host_ctx as *const Ctx) };
        match method_id {
            METHOD_READ_TEXT => {
                ctx.last_pending_id.store(request_id, Ordering::Release);
                NveHostStatus::Pending.as_i32()
            }
            METHOD_HAS_TEXT => {
                if !out_len.is_null() {
                    // SAFETY: `FfiHostServices` passes a valid writable `out_len`.
                    unsafe { *out_len = FFI_MAX_RESPONSE_BYTES + 77 };
                }
                NveHostStatus::BufferTooSmall.as_i32()
            }
            _ => NveHostStatus::Unsupported.as_i32(),
        }
    }

    let ctx = Box::new(Ctx {
        last_pending_id: AtomicU64::new(0),
    });
    let callbacks = NveHostCallbacks {
        host_ctx: (&*ctx as *const Ctx).cast_mut().cast(),
        invoke: Some(mock_invoke),
        channel_publish: None,
    };
    let ffi = FfiHostServices::with_callbacks(callbacks);
    let client = ClipboardClient::new(&ffi);

    // 1. Sync fallback preserves exact `ServiceError::Pending { request_id }` and allows resolution.
    let pending_err = client
        .read_text()
        .expect_err("Pending host reply must return Err(ServiceError::Pending)");
    let ServiceError::Pending { request_id } = pending_err else {
        panic!("expected ServiceError::Pending, got {pending_err:?}");
    };
    assert_eq!(request_id, ctx.last_pending_id.load(Ordering::Acquire));
    assert!(request_id > 0);
    assert_eq!(ffi.pending_request_count(), 1);
    assert_eq!(ffi.total_request_slot_count(), 1);

    ffi.resolve_async_response(
        request_id,
        NveHostStatus::Ok,
        encode_read_text_wire_reply(Some("from-pending")).unwrap(),
    );
    let completed = ffi
        .take_async_response(request_id)
        .expect("resolved response must be available")
        .expect("Ok async response");
    assert_eq!(
        decode_read_text_wire_reply(&completed).unwrap().as_deref(),
        Some("from-pending")
    );
    assert_eq!(ffi.total_request_slot_count(), 0);

    // 2. Sync fallback preserves exact `ServiceError::BufferTooSmall { required }`.
    let too_small = client
        .has_text()
        .expect_err("oversized host response must fail with BufferTooSmall");
    assert_eq!(
        too_small,
        ServiceError::BufferTooSmall {
            required: FFI_MAX_RESPONSE_BYTES + 77,
        }
    );
    assert_eq!(ffi.total_request_slot_count(), 0);

    // 3. `HostServiceByteTransport::call_async` bridges onto `invoke_with_callback`:
    //    (a) completion resolves callback and reclaims slot.
    let transport = HostServiceByteTransport::new(&ffi);
    let done_ok = Arc::new(Mutex::new(None::<Result<Vec<u8>, TransportError>>));
    let done_ok_cb = Arc::clone(&done_ok);
    transport.call_async(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        &[],
        Box::new(move |res| {
            *done_ok_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
        }),
    );
    let async_id = ctx.last_pending_id.load(Ordering::Acquire);
    assert_eq!(ffi.pending_request_count(), 1);
    ffi.resolve_async_response(
        async_id,
        NveHostStatus::Ok,
        encode_read_text_wire_reply(Some("async-done")).unwrap(),
    );
    let payload = done_ok
        .lock()
        .unwrap()
        .take()
        .expect("call_async completion callback must fire")
        .expect("call_async Ok payload");
    assert_eq!(
        decode_read_text_wire_reply(&payload).unwrap().as_deref(),
        Some("async-done")
    );
    assert_eq!(ffi.total_request_slot_count(), 0);

    //    (b) cancellation delivers `TransportError::Cancelled` and reclaims slot.
    let done_cancel = Arc::new(Mutex::new(None::<Result<Vec<u8>, TransportError>>));
    let done_cancel_cb = Arc::clone(&done_cancel);
    transport.call_async(
        SERVICE_CLIPBOARD,
        METHOD_READ_TEXT,
        &[],
        Box::new(move |res| {
            *done_cancel_cb.lock().unwrap() = Some(res.map(|b| b.to_vec()));
        }),
    );
    assert_eq!(ffi.pending_request_count(), 1);
    assert_eq!(ffi.cancel_all_pending(), 1);
    assert_eq!(
        done_cancel.lock().unwrap().take(),
        Some(Err(TransportError::Cancelled))
    );
    assert_eq!(ffi.total_request_slot_count(), 0);

    // 4. Diagnostic messages on InvalidArg / IoError / InternalError / Codec / small BufferTooSmall
    //    survive `HostServiceByteTransport::finish` verbatim.
    struct ErrorProvider(ServiceError);
    impl HostServiceProvider for ErrorProvider {
        fn invoke_raw_with_id(
            &self,
            _: u32,
            _: u32,
            _: u64,
            _: &[u8],
        ) -> Result<InvokeResult, ServiceError> {
            Err(self.0.clone())
        }
        fn channel_publish(&self, _: u32, _: bool, _: &[u8]) -> Result<(), ServiceError> {
            Ok(())
        }
        fn poll_host_events(&self) -> Vec<HostEvent> {
            Vec::new()
        }
    }
    for expected in [
        ServiceError::BufferTooSmall { required: 128 },
        ServiceError::InvalidArg("exact-arg-detail".into()),
        ServiceError::IoError("exact-io-detail".into()),
        ServiceError::InternalError("exact-internal-detail".into()),
        ServiceError::Codec("exact-codec-detail".into()),
    ] {
        let prov = ErrorProvider(expected.clone());
        let err = ClipboardClient::new(&prov)
            .read_text()
            .expect_err("provider error must propagate");
        assert_eq!(err, expected);
    }
}

#[test]
fn clipboard_read_text_wire_reply_preserves_codec_errors_and_matches_dispatcher() {
    let mem = MemoryClipboard::new();
    for sample in [None, Some(""), Some("hello"), Some(&"x".repeat(2048))] {
        mem.set_text(sample.map(str::to_owned));
        let HandlerReply::Ready(dispatched) =
            dispatch_host_service(&mem, METHOD_READ_TEXT, &[]).unwrap()
        else {
            panic!("expected Ready");
        };
        let encoded = encode_read_text_wire_reply(sample).unwrap();
        assert_eq!(encoded.as_slice(), dispatched.as_slice());
        assert_eq!(
            decode_read_text_wire_reply(&encoded).unwrap().as_deref(),
            sample
        );
    }

    assert!(matches!(
        decode_read_text_wire_reply(&[]),
        Err(ServiceError::Codec(msg)) if msg.contains("truncated")
    ));
    assert!(matches!(
        decode_read_text_wire_reply(&[0, 0xAA]),
        Err(ServiceError::Codec(msg)) if msg.contains("trailing")
    ));
    assert!(matches!(
        decode_read_text_wire_reply(&[1, 0xFF, 0xFE]),
        Err(ServiceError::Codec(msg)) if msg.contains("UTF-8")
    ));
    assert!(matches!(
        decode_read_text_wire_reply(&[2]),
        Err(ServiceError::Codec(msg)) if msg.contains("bool")
    ));
}
