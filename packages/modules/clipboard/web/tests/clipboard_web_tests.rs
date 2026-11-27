//! Zero-allocation `CountingAlloc` and async lifecycle tests for `nve-clipboard-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use nve_clipboard::{
    decode_has_text_response, decode_read_text_response, encode_write_text_request, METHOD_CLEAR,
    METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
};
use nve_clipboard_web::WebClipboard;
use nve_host_services::{CompletionSink, HandlerReply, HostServiceHandler};

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to `System` while incrementing an atomic allocation counter.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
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

#[test]
fn web_clipboard_has_text_is_zero_alloc_and_shadow_roundtrips() {
    let clip = WebClipboard::headless();
    let sink = CompletionSink::new();

    let req = encode_write_text_request("hello-web").expect("encode write");
    assert_eq!(
        clip.handle(METHOD_WRITE_TEXT, 1, &req, &sink).unwrap(),
        HandlerReply::empty()
    );

    let before = ALLOC_COUNT.load(Ordering::SeqCst);
    let reply = clip.handle(METHOD_HAS_TEXT, 2, &[], &sink).unwrap();
    let after = ALLOC_COUNT.load(Ordering::SeqCst);
    assert_eq!(after - before, 0, "METHOD_HAS_TEXT must do zero heap allocs");

    let HandlerReply::Ready(buf) = reply else {
        panic!("expected Ready");
    };
    assert!(buf.is_inline());
    assert!(decode_has_text_response(&buf).unwrap());

    let HandlerReply::Ready(read_buf) = clip.handle(METHOD_READ_TEXT, 3, &[], &sink).unwrap()
    else {
        panic!("expected Ready");
    };
    assert_eq!(
        decode_read_text_response(&read_buf).unwrap().as_deref(),
        Some("hello-web")
    );

    clip.set_force_async_read(true);
    assert_eq!(
        clip.handle(METHOD_READ_TEXT, 4, &[], &sink).unwrap(),
        HandlerReply::Pending
    );

    assert_eq!(
        clip.handle(METHOD_CLEAR, 5, &[], &sink).unwrap(),
        HandlerReply::empty()
    );
    assert!(!clip.has_shadow_text());
}
