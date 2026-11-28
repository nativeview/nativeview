//! Zero-allocation `CountingAlloc` and shadow-buffer lifecycle tests for `nve-clipboard-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::{Arc, Mutex};

use nve_abi::SurfaceToken;
use nve_clipboard::generated::{ClipboardAsyncBackend, ClipboardBackend as GeneratedClipboardBackend};
use nve_clipboard::{box_clipboard_host_ops, ClipboardBackend, DirectClipboardClient};
use nve_clipboard_web::WebClipboard;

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
fn web_clipboard_direct_ops_and_has_text_zero_alloc_shadow_roundtrip() {
    let (_, probe_allocs) = count_thread_allocs(|| std::hint::black_box(Box::new(1u8)));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control must observe at least 1 allocation"
    );

    let clip = Arc::new(WebClipboard::headless());
    let owned_ops = box_clipboard_host_ops(Arc::clone(&clip));
    let direct = DirectClipboardClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    direct.write_text("hello-web").unwrap();

    let (has, allocs) = count_thread_allocs(|| direct.has_text().unwrap());
    assert!(has);
    assert_eq!(allocs, 0, "DirectClipboardClient::has_text must do zero heap allocs");

    assert_eq!(direct.read_text().unwrap().as_deref(), Some("hello-web"));

    let async_out = Arc::new(Mutex::new(None));
    let async_out_c = Arc::clone(&async_out);
    let _ = direct.read_text_async(Box::new(move |res| {
        *async_out_c.lock().unwrap() = Some(res);
    }));
    assert_eq!(
        async_out.lock().unwrap().take().unwrap().unwrap().as_deref(),
        Some("hello-web")
    );

    direct.clear().unwrap();
    assert!(!clip.has_shadow_text());
    assert!(!<WebClipboard as ClipboardBackend>::has_text(&clip).unwrap());
    assert_eq!(WebClipboard::debug_slab_counts().pending_reads, 0);
}
