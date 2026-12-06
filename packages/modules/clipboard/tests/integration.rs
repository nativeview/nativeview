use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_clipboard::spec::wire::{
    dispatch_clipboard_wire, dispatch_clipboard_wire_async, WireClipboardClient,
};
use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardService,
    DirectClipboardClient, MemoryClipboard, METHOD_CLEAR, METHOD_HAS_TEXT, METHOD_READ_TEXT,
    METHOD_READ_TEXT_ASYNC, METHOD_WRITE_TEXT, METHOD_WRITE_TEXT_ASYNC,
    NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_host_services::ServiceSlotsBuilder;

struct DirectWireLoopback(Arc<MemoryClipboard>);

impl ByteTransport for DirectWireLoopback {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if service_id != NV_MOD_CLIPBOARD_SERVICE_ID.0 {
            return Err(TransportError::Unsupported);
        }
        dispatch_clipboard_wire(&*self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) {
        if service_id != NV_MOD_CLIPBOARD_SERVICE_ID.0 {
            on_done(Err(TransportError::Unsupported));
            return;
        }
        dispatch_clipboard_wire_async(&*self.0, method_id, req, on_done);
    }
}

#[test]
fn clipboard_direct_host_ops_large_payload_async_and_service_slots() {
    let backend = Arc::new(MemoryClipboard::new());

    // ServiceSlots lock-free single-binary dispatch.
    let slots = ServiceSlotsBuilder::new()
        .set_value(ClipboardService::new(backend.clone()))
        .build();
    let handle = slots.get::<ClipboardService>().expect("clipboard slot");
    assert!(!handle.has_text().unwrap());
    assert_eq!(handle.read_text().unwrap(), None);
    handle.write_text("Hello NV 🚀").unwrap();
    assert!(handle.has_text().unwrap());
    assert_eq!(handle.read_text().unwrap().as_deref(), Some("Hello NV 🚀"));
    assert_eq!(handle.write_text("bad\0nul"), Err(NvModStatus::InvalidArg));

    // Wire-free Direct C-ABI client over boxed host ops (handles >256 KiB in single pass!).
    let owned_ops = handle.host_ops();
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    assert!(direct.has_text().unwrap());
    assert_eq!(direct.read_text().unwrap().as_deref(), Some("Hello NV 🚀"));

    let big = "NV-DIRECT-CLIPBOARD-".repeat(16_384);
    direct.write_text(&big).unwrap();
    assert_eq!(direct.read_text().unwrap().as_deref(), Some(big.as_str()));

    // Async read_text_async & write_text_async complete inline via DirectClipboardClient (zero thread spawn).
    let async_out = Arc::new(Mutex::new(None));
    let async_out_c = Arc::clone(&async_out);
    let _ = direct.read_text_async(Box::new(move |res| {
        *async_out_c.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        async_out.lock().unwrap().take().unwrap().unwrap().as_deref(),
        Some(big.as_str())
    );

    let async_write = Arc::new(Mutex::new(None));
    let async_write_c = Arc::clone(&async_write);
    let _ = direct.write_text_async(
        "async-direct-🚀",
        Box::new(move |res| {
            *async_write_c.lock().unwrap() = Some(res);
        }),
    );
    assert_eq!(async_write.lock().unwrap().take(), Some(Ok(())));
    assert_eq!(
        direct.read_text().unwrap().as_deref(),
        Some("async-direct-🚀")
    );
    assert_eq!(
        direct.write_text("bad\0nul"),
        Err(NvModStatus::InvalidArg)
    );

    direct.clear().unwrap();
    assert!(!direct.has_text().unwrap());
    assert_eq!(direct.read_text().unwrap(), None);
}

#[test]
fn clipboard_wire_roundtrip_async_and_adversarial_fuzz() {
    let backend = Arc::new(MemoryClipboard::new());
    let wire = WireClipboardClient::new(DirectWireLoopback(backend.clone()));

    wire.write_text("via-remote-wire").unwrap();
    assert!(wire.has_text().unwrap());
    assert_eq!(
        wire.read_text().unwrap().as_deref(),
        Some("via-remote-wire")
    );

    let async_res = Arc::new(Mutex::new(None));
    let async_res_c = Arc::clone(&async_res);
    let _ = wire.read_text_async(Box::new(move |res| {
        *async_res_c.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        async_res.lock().unwrap().take().unwrap().unwrap().as_deref(),
        Some("via-remote-wire")
    );

    let async_write_res = Arc::new(Mutex::new(None));
    let async_write_res_c = Arc::clone(&async_write_res);
    let _ = wire.write_text_async(
        "via-remote-wire-async",
        Box::new(move |res| {
            *async_write_res_c.lock().unwrap() = Some(res);
        }),
    );
    assert_eq!(async_write_res.lock().unwrap().take(), Some(Ok(())));
    assert_eq!(
        wire.read_text().unwrap().as_deref(),
        Some("via-remote-wire-async")
    );

    // Error propagation across Direct C-ABI.
    struct DeniedClipboard;
    impl ClipboardBackend for DeniedClipboard {
        fn read_text(&self) -> Result<Option<String>, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn write_text(&self, _: &str) -> Result<(), NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn has_text(&self) -> Result<bool, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn clear(&self) -> Result<(), NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
    }
    impl ClipboardAsyncBackend for DeniedClipboard {}
    let denied_ops = box_clipboard_host_ops(Arc::new(DeniedClipboard));
    let denied = DirectClipboardClient::from_owned_ops(&denied_ops, SurfaceToken::NULL).unwrap();
    assert_eq!(denied.read_text(), Err(NvModStatus::PermissionDenied));
    let async_err = Arc::new(Mutex::new(None));
    let async_err_c = Arc::clone(&async_err);
    let _ = denied.read_text_async(Box::new(move |res| {
        *async_err_c.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        async_err.lock().unwrap().take(),
        Some(Err(NvModStatus::PermissionDenied))
    );
    let async_write_err = Arc::new(Mutex::new(None));
    let async_write_err_c = Arc::clone(&async_write_err);
    let _ = denied.write_text_async(
        "denied",
        Box::new(move |res| {
            *async_write_err_c.lock().unwrap() = Some(res);
        }),
    );
    assert_eq!(
        async_write_err.lock().unwrap().take(),
        Some(Err(NvModStatus::PermissionDenied))
    );

    // Adversarial wire fuzz across all sync + async methods never panics.
    let adapter = backend;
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
        for method in [
            METHOD_READ_TEXT,
            METHOD_WRITE_TEXT,
            METHOD_HAS_TEXT,
            METHOD_CLEAR,
            99,
        ] {
            let _ = dispatch_clipboard_wire(&adapter, method, &buf, |_| {});
        }
        for async_method in [METHOD_READ_TEXT_ASYNC, METHOD_WRITE_TEXT_ASYNC, 99] {
            dispatch_clipboard_wire_async(&adapter, async_method, &buf, Box::new(|_| {}));
        }
    }
}
