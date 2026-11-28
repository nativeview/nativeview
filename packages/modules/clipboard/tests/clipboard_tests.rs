use std::sync::Arc;

use nve_abi::{NveHostStatus, SurfaceToken};
use nve_clipboard::generated::ClipboardBackend as GeneratedClipboardBackend;
use nve_clipboard::{
    box_clipboard_backend_host_ops, decode_read_text_wire_reply, dispatch_host_service,
    encode_read_text_wire_reply, ClipboardBackend, ClipboardClient, DirectClipboardClient,
    MemoryClipboard, METHOD_CLEAR, METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
    SERVICE_CLIPBOARD,
};
use nve_host_services::{
    FfiHostServices, HostCallbackBridge, MemoryHostServices, ServiceError, ServiceSlotsBuilder,
    FFI_STACK_BUF_SIZE,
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
