use std::sync::{Arc, Mutex};

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_clipboard::spec::wire::{
    dispatch_clipboard_wire, dispatch_clipboard_wire_async, WireClipboardClient,
};
use nativeview_clipboard::{
    box_clipboard_host_ops, ClipboardAsyncBackend, ClipboardBackend, ClipboardFormat,
    ClipboardService, DirectClipboardClient, FallbackClipboard, MemoryClipboard,
    RichClipboardPayload, METHOD_CLEAR,
    METHOD_HAS_FORMAT, METHOD_HAS_TEXT, METHOD_READ_FILES, METHOD_READ_FILES_ASYNC,
    METHOD_READ_IMAGE_PNG, METHOD_READ_IMAGE_PNG_ASYNC, METHOD_READ_RICH, METHOD_READ_RICH_ASYNC,
    METHOD_READ_TEXT, METHOD_READ_TEXT_ASYNC, METHOD_WRITE_FILES, METHOD_WRITE_FILES_ASYNC,
    METHOD_WRITE_IMAGE_PNG, METHOD_WRITE_IMAGE_PNG_ASYNC, METHOD_WRITE_RICH,
    METHOD_WRITE_RICH_ASYNC, METHOD_WRITE_TEXT, METHOD_WRITE_TEXT_ASYNC,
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
        fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn write_rich(&self, _: RichClipboardPayload) -> Result<(), NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn has_format(&self, _: ClipboardFormat) -> Result<bool, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn write_image_png(&self, _: &[u8]) -> Result<(), NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
            Err(NvModStatus::PermissionDenied)
        }
        fn write_files(&self, _: Vec<String>) -> Result<(), NvModStatus> {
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
            METHOD_READ_RICH,
            METHOD_WRITE_RICH,
            METHOD_HAS_FORMAT,
            METHOD_READ_IMAGE_PNG,
            METHOD_WRITE_IMAGE_PNG,
            METHOD_READ_FILES,
            METHOD_WRITE_FILES,
            99,
        ] {
            let _ = dispatch_clipboard_wire(&adapter, method, &buf, |_| {});
        }
        for async_method in [
            METHOD_READ_TEXT_ASYNC,
            METHOD_WRITE_TEXT_ASYNC,
            METHOD_READ_RICH_ASYNC,
            METHOD_WRITE_RICH_ASYNC,
            METHOD_READ_IMAGE_PNG_ASYNC,
            METHOD_WRITE_IMAGE_PNG_ASYNC,
            METHOD_READ_FILES_ASYNC,
            METHOD_WRITE_FILES_ASYNC,
            99,
        ] {
            dispatch_clipboard_wire_async(&adapter, async_method, &buf, Box::new(|_| {}));
        }
    }
}

#[test]
fn clipboard_rich_multiformat_direct_slots_and_wire() {
    let backend = Arc::new(MemoryClipboard::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(ClipboardService::new(backend.clone()))
        .build();
    let svc = slots.get::<ClipboardService>().expect("clipboard slot");
    let owned_ops = svc.host_ops();
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireClipboardClient::new(DirectWireLoopback(backend));

    assert_eq!(svc.read_rich().unwrap(), None);
    assert!(!svc.has_format(ClipboardFormat::PlainText).unwrap());
    assert!(!svc.has_format(ClipboardFormat::Html).unwrap());
    assert!(!svc.has_format(ClipboardFormat::Rtf).unwrap());

    // Empty payload rejected by contract across ServiceSlots, Direct, and Wire.
    let empty = RichClipboardPayload { plain_text: None, html: None, rtf: None };
    assert_eq!(svc.write_rich(empty.clone()), Err(NvModStatus::InvalidArg));
    assert_eq!(direct.write_rich(empty.clone()), Err(NvModStatus::InvalidArg));
    assert_eq!(wire.write_rich(empty), Err(NvModStatus::InvalidArg));

    // Embedded NUL in HTML or RTF rejected by contract.
    let bad_html = RichClipboardPayload {
        plain_text: Some("ok".to_owned()),
        html: Some("<b>bad\0</b>".to_owned()),
        rtf: None,
    };
    assert_eq!(svc.write_rich(bad_html), Err(NvModStatus::InvalidArg));
    let bad_rtf = RichClipboardPayload {
        plain_text: None,
        html: None,
        rtf: Some("{\\rtf1 bad\0}".to_owned()),
    };
    assert_eq!(direct.write_rich(bad_rtf), Err(NvModStatus::InvalidArg));

    // Full multi-format roundtrip through Direct C-ABI and Wire.
    let payload = RichClipboardPayload {
        plain_text: Some("Plain café 🚀".to_owned()),
        html: Some("<p>Rich <strong>café 🚀</strong></p>".to_owned()),
        rtf: Some(r"{\rtf1\ansi Rich text}".to_owned()),
    };
    direct.write_rich(payload.clone()).unwrap();
    assert!(wire.has_format(ClipboardFormat::PlainText).unwrap());
    assert!(wire.has_format(ClipboardFormat::Html).unwrap());
    assert!(wire.has_format(ClipboardFormat::Rtf).unwrap());
    assert_eq!(wire.read_rich().unwrap(), Some(payload.clone()));
    assert_eq!(svc.read_text().unwrap().as_deref(), Some("Plain café 🚀"));

    // Async rich write + read via Direct client.
    let partial = RichClipboardPayload {
        plain_text: None,
        html: Some("<em>HTML only</em>".to_owned()),
        rtf: None,
    };
    let w_done = Arc::new(Mutex::new(None));
    let w_done_c = Arc::clone(&w_done);
    let _ = direct.write_rich_async(partial.clone(), Box::new(move |r| {
        *w_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(w_done.lock().unwrap().take(), Some(Ok(())));
    assert!(!direct.has_format(ClipboardFormat::PlainText).unwrap());
    assert!(direct.has_format(ClipboardFormat::Html).unwrap());
    assert!(!direct.has_format(ClipboardFormat::Rtf).unwrap());

    let r_done = Arc::new(Mutex::new(None));
    let r_done_c = Arc::clone(&r_done);
    let _ = wire.read_rich_async(Box::new(move |r| {
        *r_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(r_done.lock().unwrap().take(), Some(Ok(Some(partial))));

    svc.clear().unwrap();
    assert_eq!(direct.read_rich().unwrap(), None);
}

#[test]
fn clipboard_image_png_and_file_list_direct_slots_and_wire() {
    let backend = Arc::new(MemoryClipboard::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(ClipboardService::new(backend.clone()))
        .build();
    let svc = slots.get::<ClipboardService>().expect("clipboard slot");
    let owned_ops = svc.host_ops();
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireClipboardClient::new(DirectWireLoopback(backend));

    let sample_png: Vec<u8> = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A,
        0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R',
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
    ];

    // Invalid PNG signature / truncated buffer rejected across all layers.
    assert_eq!(svc.write_image_png(b"not-a-png"), Err(NvModStatus::InvalidArg));
    assert_eq!(direct.write_image_png(b"\x89PNG"), Err(NvModStatus::InvalidArg));
    assert_eq!(wire.write_image_png(&[]), Err(NvModStatus::InvalidArg));

    // Sync PNG round-trip across Direct -> Wire -> ServiceSlots.
    direct.write_image_png(&sample_png).unwrap();
    assert!(wire.has_format(ClipboardFormat::ImagePng).unwrap());
    assert!(!wire.has_format(ClipboardFormat::FileList).unwrap());
    assert!(!wire.has_format(ClipboardFormat::PlainText).unwrap());
    assert_eq!(wire.read_image_png().unwrap().as_deref(), Some(sample_png.as_slice()));
    assert_eq!(svc.read_image_png().unwrap().as_deref(), Some(sample_png.as_slice()));

    // Async PNG write & read.
    let mut png2 = sample_png.clone();
    png2.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
    let w_done = Arc::new(Mutex::new(None));
    let w_done_c = Arc::clone(&w_done);
    let _ = wire.write_image_png_async(&png2, Box::new(move |r| {
        *w_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(w_done.lock().unwrap().take(), Some(Ok(())));
    let r_done = Arc::new(Mutex::new(None));
    let r_done_c = Arc::clone(&r_done);
    let _ = direct.read_image_png_async(Box::new(move |r| {
        *r_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(r_done.lock().unwrap().take(), Some(Ok(Some(png2))));

    // File list validation edge cases: empty list, empty path, embedded NUL, >4096 entries.
    assert_eq!(svc.write_files(vec![]), Err(NvModStatus::InvalidArg));
    assert_eq!(direct.write_files(vec![String::new()]), Err(NvModStatus::InvalidArg));
    assert_eq!(wire.write_files(vec!["/tmp/a\0b".to_owned()]), Err(NvModStatus::InvalidArg));
    let too_many: Vec<String> = (0..4097).map(|i| format!("/tmp/f_{i}.txt")).collect();
    assert_eq!(svc.write_files(too_many), Err(NvModStatus::InvalidArg));

    // Sync & async file-list round-trip (spaces + Unicode).
    let files = vec![
        "/tmp/hello world.txt".to_owned(),
        "/tmp/café/report 🚀.pdf".to_owned(),
    ];
    direct.write_files(files.clone()).unwrap();
    assert!(wire.has_format(ClipboardFormat::FileList).unwrap());
    assert!(!wire.has_format(ClipboardFormat::ImagePng).unwrap());
    assert_eq!(wire.read_files().unwrap(), Some(files.clone()));
    assert_eq!(svc.read_files().unwrap(), Some(files));

    let files2 = vec!["/var/tmp/one.png".to_owned(), "/var/tmp/two.png".to_owned()];
    let fw_done = Arc::new(Mutex::new(None));
    let fw_done_c = Arc::clone(&fw_done);
    let _ = wire.write_files_async(files2.clone(), Box::new(move |r| {
        *fw_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(fw_done.lock().unwrap().take(), Some(Ok(())));
    let fr_done = Arc::new(Mutex::new(None));
    let fr_done_c = Arc::clone(&fr_done);
    let _ = direct.read_files_async(Box::new(move |r| {
        *fr_done_c.lock().unwrap() = Some(r);
    }));
    assert_eq!(fr_done.lock().unwrap().take(), Some(Ok(Some(files2))));

    svc.clear().unwrap();
    assert!(!direct.has_format(ClipboardFormat::ImagePng).unwrap());
    assert!(!direct.has_format(ClipboardFormat::FileList).unwrap());
    assert_eq!(direct.read_image_png().unwrap(), None);
    assert_eq!(direct.read_files().unwrap(), None);
}

#[test]
fn fallback_clipboard_clears_stale_fallback_when_primary_writes_or_clears() {
    struct TextOnlyPrimary(Mutex<Option<String>>);
    impl ClipboardBackend for TextOnlyPrimary {
        fn read_text(&self) -> Result<Option<String>, NvModStatus> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn write_text(&self, text: &str) -> Result<(), NvModStatus> {
            *self.0.lock().unwrap() = Some(text.to_owned());
            Ok(())
        }
        fn has_text(&self) -> Result<bool, NvModStatus> {
            Ok(self.0.lock().unwrap().as_deref().is_some_and(|s| !s.is_empty()))
        }
        fn clear(&self) -> Result<(), NvModStatus> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
        fn read_rich(&self) -> Result<Option<RichClipboardPayload>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn write_rich(&self, _: RichClipboardPayload) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn has_format(&self, format: ClipboardFormat) -> Result<bool, NvModStatus> {
            if format == ClipboardFormat::PlainText {
                self.has_text()
            } else {
                Err(NvModStatus::Unsupported)
            }
        }
        fn read_image_png(&self) -> Result<Option<Vec<u8>>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn write_image_png(&self, _: &[u8]) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn read_files(&self) -> Result<Option<Vec<String>>, NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
        fn write_files(&self, _: Vec<String>) -> Result<(), NvModStatus> {
            Err(NvModStatus::Unsupported)
        }
    }

    let cb = FallbackClipboard::new(TextOnlyPrimary(Mutex::new(None)));
    let png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1, 2, 3];
    cb.write_image_png(&png).unwrap();
    assert_eq!(cb.read_image_png().unwrap().as_deref(), Some(png.as_slice()));

    // Primary write_text succeeds -> stale fallback PNG must be cleared.
    cb.write_text("fresh text").unwrap();
    assert_eq!(cb.read_text().unwrap().as_deref(), Some("fresh text"));
    assert_eq!(cb.read_image_png().unwrap(), None);
    assert!(!cb.has_format(ClipboardFormat::ImagePng).unwrap());

    // Primary clear succeeds -> stale fallback file list must be cleared.
    cb.write_files(vec!["/tmp/a.txt".to_owned()]).unwrap();
    assert_eq!(cb.read_files().unwrap(), Some(vec!["/tmp/a.txt".to_owned()]));
    cb.clear().unwrap();
    assert_eq!(cb.read_files().unwrap(), None);
}

#[test]
fn direct_clipboard_from_env_binds_and_rejects_empty_env() {
    use core::ffi::c_void;
    use core::mem::size_of;
    use nativeview_abi::{
        DirectHostRegistry, InterfaceId, LocalAsyncTable, NvDirectHostEnv, NV_DIRECT_ABI_VERSION,
    };

    unsafe extern "C" fn resolve_from_reg(
        ctx: *mut c_void,
        interface_id: InterfaceId,
        schema_hash: u64,
        struct_size: usize,
    ) -> *const c_void {
        // SAFETY: `ctx` points to a live `DirectHostRegistry` for the duration of this test.
        let reg = unsafe { &*(ctx as *const DirectHostRegistry) };
        reg.get_raw(interface_id, schema_hash, struct_size)
    }

    // SAFETY: Every env below points at `reg`, which outlives each client.
    let connect = |env| unsafe { DirectClipboardClient::from_env(env, Arc::new(LocalAsyncTable::new())) };
    assert!(connect(NvDirectHostEnv::EMPTY).is_none());

    let backend = Arc::new(MemoryClipboard::new());
    let owned = box_clipboard_host_ops(Arc::clone(&backend));
    let reg = DirectHostRegistry::new();
    assert_eq!(reg.register_owned(&owned), NvModStatus::Ok);

    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: size_of::<NvDirectHostEnv>() as u32,
        surface: SurfaceToken::NULL,
        env_ctx: (&reg as *const DirectHostRegistry) as *mut c_void,
        get_host_ops: Some(resolve_from_reg),
        ..NvDirectHostEnv::EMPTY
    };

    let client = connect(env).expect("valid host env binds clipboard");
    assert!(!client.has_text().unwrap());
    client.write_text("safe-cdylib-clipboard").unwrap();
    assert!(client.has_text().unwrap());
    assert_eq!(client.read_text().unwrap().as_deref(), Some("safe-cdylib-clipboard"));
    client.clear().unwrap();
    assert_eq!(client.read_text().unwrap(), None);

    assert!(reg.unregister(
        InterfaceId(NV_MOD_CLIPBOARD_SERVICE_ID.0),
        nativeview_clipboard::NV_MOD_CLIPBOARD_SCHEMA_HASH,
        owned.as_ptr().cast(),
    ));
    drop(client);
    assert!(connect(env).is_none());
}

#[test]
fn generated_wire_clipboard_client_auto_propagates_schema_hash_over_wasm_host_transport() {
    use nativeview_abi::{WasmHostSyscalls, WasmHostTransport};

    struct CapturingSyscalls {
        seen_hashes: Mutex<Vec<(u32, u64, u32)>>,
    }

    impl WasmHostSyscalls for CapturingSyscalls {
        fn host_call(
            &self,
            service_id: u32,
            schema_hash: u64,
            method_id: u32,
            _req: &[u8],
            resp: &mut [u8],
            resp_len_out: &mut u32,
            async_req_id: u64,
        ) -> i32 {
            self.seen_hashes
                .lock()
                .unwrap()
                .push((service_id, schema_hash, method_id));
            if async_req_id != 0 {
                *resp_len_out = 0;
                return NvModStatus::Ok.as_i32();
            }
            if method_id == METHOD_HAS_TEXT {
                resp[0] = 1;
                *resp_len_out = 1;
                return NvModStatus::Ok.as_i32();
            }
            *resp_len_out = 0;
            NvModStatus::Ok.as_i32()
        }
        fn take_reply(&self, _resp: &mut [u8]) -> i32 {
            NvModStatus::Ok.as_i32()
        }
        fn wake(&self) {}
        fn clock_ms(&self, _kind: u32) -> u64 {
            0
        }
        fn log(&self, _level: u32, _msg: &str) {}
    }

    let syscalls = Arc::new(CapturingSyscalls {
        seen_hashes: Mutex::new(Vec::new()),
    });
    // Zero manual `register_schema_hash` calls: generated `WireClipboardClient` carries the exact hash.
    let transport = WasmHostTransport::with_syscalls(Arc::clone(&syscalls));
    let wire = WireClipboardClient::new(transport.clone());

    assert!(wire.has_text().unwrap());
    let req_id = wire
        .write_text_async("hello", Box::new(|_| {}))
        .expect("async req_id");
    assert!(transport.deliver_async_completion(req_id, 0, &[]));

    let seen = syscalls.seen_hashes.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![
            (
                NV_MOD_CLIPBOARD_SERVICE_ID.0,
                nativeview_clipboard::NV_MOD_CLIPBOARD_SCHEMA_HASH,
                METHOD_HAS_TEXT,
            ),
            (
                NV_MOD_CLIPBOARD_SERVICE_ID.0,
                nativeview_clipboard::NV_MOD_CLIPBOARD_SCHEMA_HASH,
                METHOD_WRITE_TEXT_ASYNC,
            ),
        ]
    );
}
