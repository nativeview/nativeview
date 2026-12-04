//! Zero-allocation `CountingAlloc` and shadow-buffer lifecycle tests for `nativeview-clipboard-web`.

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_clipboard::spec::{ClipboardAsyncBackend, ClipboardBackend as GeneratedClipboardBackend};
use nativeview_clipboard::{box_clipboard_host_ops, ClipboardBackend, DirectClipboardClient};
use nativeview_clipboard_web::WebClipboard;

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn web_clipboard_direct_ops_and_has_text_zero_alloc_shadow_roundtrip() {
    let (_, probe_allocs) = count_allocs(|| std::hint::black_box(Box::new(1u8)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control must observe at least 1 allocation"
    );

    let clip = Arc::new(WebClipboard::headless());
    let owned_ops = box_clipboard_host_ops(Arc::clone(&clip));
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    direct.write_text("hello-web").unwrap();

    let (has, allocs) = count_allocs(|| direct.has_text().unwrap());
    assert!(has);
    assert_eq!(allocs, 0, "DirectClipboardClient::has_text must do zero heap allocs");

    assert_eq!(direct.read_text().unwrap().as_deref(), Some("hello-web"));
    assert_eq!(direct.write_text("bad\0nul"), Err(NvModStatus::InvalidArg));

    let async_out = Arc::new(Mutex::new(None));
    let async_out_c = Arc::clone(&async_out);
    let _ = direct.read_text_async(Box::new(move |res| {
        *async_out_c.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        async_out.lock().unwrap().take().unwrap().unwrap().as_deref(),
        Some("hello-web")
    );

    let async_write = Arc::new(Mutex::new(None));
    let async_write_c = Arc::clone(&async_write);
    let _ = direct.write_text_async(
        "async-web-write",
        Box::new(move |res| {
            *async_write_c.lock().unwrap() = Some(res);
        }),
    );
    assert_eq!(async_write.lock().unwrap().take(), Some(Ok(())));
    assert_eq!(direct.read_text().unwrap().as_deref(), Some("async-web-write"));

    direct.clear().unwrap();
    assert!(!clip.has_shadow_text());
    assert!(!<WebClipboard as ClipboardBackend>::has_text(&clip).unwrap());
    assert_eq!(WebClipboard::debug_slab_counts().pending_reads, 0);
}
