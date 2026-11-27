//! Zero-allocation `CountingAlloc` and async lifecycle tests for `nve-clipboard-web`.

use std::alloc::{GlobalAlloc, Layout, System};

use nve_clipboard::{
    decode_has_text_response, decode_read_text_response, encode_write_text_request, METHOD_CLEAR,
    METHOD_HAS_TEXT, METHOD_READ_TEXT, METHOD_WRITE_TEXT,
};
use nve_clipboard_web::WebClipboard;
use nve_host_services::{CompletionSink, HandlerReply, HostServiceHandler};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static THREAD_ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// SAFETY: Delegates directly to `System` while counting allocations on the tracked test thread.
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

fn count_thread_allocs<F: FnOnce() -> R, R>(f: F) -> (R, usize) {
    THREAD_ALLOCS.with(|c| c.set(0));
    TRACK_THREAD.with(|flag| flag.set(true));
    let out = f();
    TRACK_THREAD.with(|flag| flag.set(false));
    (out, THREAD_ALLOCS.with(|c| c.get()))
}

#[test]
fn web_clipboard_has_text_is_zero_alloc_and_shadow_roundtrips() {
    let clip = WebClipboard::headless();
    let sink = CompletionSink::new();

    let req = encode_write_text_request("hello-web").expect("encode write");
    assert_eq!(
        clip.handle(METHOD_WRITE_TEXT, 1, &req, &sink).unwrap(),
        HandlerReply::empty()
    );

    let (reply, allocs) = count_thread_allocs(|| clip.handle(METHOD_HAS_TEXT, 2, &[], &sink).unwrap());
    assert_eq!(allocs, 0, "METHOD_HAS_TEXT must do zero heap allocs");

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

#[test]
fn multi_surface_web_clipboard_same_request_id_uses_distinct_tokens_and_handles_reentrant_cancel() {
    use std::sync::Arc;

    let clip_a = Arc::new(WebClipboard::headless());
    let clip_b = Arc::new(WebClipboard::headless());
    clip_a.set_force_async_read(true);
    clip_b.set_force_async_read(true);

    let sink_a = CompletionSink::new();
    let sink_b = CompletionSink::new();

    // Both mounted surfaces issue request_id = 1 concurrently.
    assert!(sink_a.register_in_flight(1, 0x0010, METHOD_READ_TEXT));
    assert!(sink_b.register_in_flight(1, 0x0010, METHOD_READ_TEXT));
    assert_eq!(
        clip_a.handle(METHOD_READ_TEXT, 1, &[], &sink_a).unwrap(),
        HandlerReply::Pending
    );
    assert_eq!(
        clip_b.handle(METHOD_READ_TEXT, 1, &[], &sink_b).unwrap(),
        HandlerReply::Pending
    );

    let toks_a = clip_a.pending_read_tokens();
    let toks_b = clip_b.pending_read_tokens();
    assert_eq!(toks_a.len(), 1);
    assert_eq!(toks_b.len(), 1);
    assert_ne!(
        toks_a[0], toks_b[0],
        "two surfaces reading with request_id=1 must receive distinct global tokens"
    );

    // Re-entrant cancel_pending() inside sink_a's on_ready callback must not panic or affect surface B.
    let clip_a_reentrant = Arc::clone(&clip_a);
    sink_a.set_on_ready(Some(Arc::new(move || {
        clip_a_reentrant.cancel_pending();
    })));

    assert!(WebClipboard::resolve_pending_read_token(toks_a[0], Ok("from-surface-A")));
    assert!(WebClipboard::resolve_pending_read_token(toks_b[0], Ok("from-surface-B")));

    let res_a = sink_a.take_completed_response(1).unwrap().unwrap();
    let res_b = sink_b.take_completed_response(1).unwrap().unwrap();
    assert_eq!(
        decode_read_text_response(&res_a).unwrap().as_deref(),
        Some("from-surface-A")
    );
    assert_eq!(
        decode_read_text_response(&res_b).unwrap().as_deref(),
        Some("from-surface-B")
    );
    assert!(clip_a.pending_read_tokens().is_empty());
    assert!(clip_b.pending_read_tokens().is_empty());
    assert_eq!(WebClipboard::debug_slab_counts().pending_reads, 0);
}
