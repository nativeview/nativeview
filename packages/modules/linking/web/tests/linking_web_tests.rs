//! Zero-allocation thread-local `CountingAlloc` and Direct-FFI scheme-allowlist security tests for
//! `nve-linking-web`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use nve_abi::{NveModStatus, SurfaceToken};
use nve_host_services::ServiceError;
use nve_linking::generated::LinkingBackend as GeneratedLinkingBackend;
use nve_linking::{box_linking_backend_host_ops, DirectLinkingClient, LinkingBackend};
use nve_linking_web::{is_allowed_web_url_scheme, validate_web_url, WebLinking};

struct CountingAlloc;

thread_local! {
    static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
    static THREAD_ALLOCS: Cell<usize> = const { Cell::new(0) };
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

#[test]
fn counting_alloc_positive_probe_detects_heap_allocations() {
    let allocs = count_thread_allocs(|| {
        let v = std::hint::black_box(vec![0x55u8; 64]);
        assert_eq!(v.len(), 64);
    });
    assert!(
        allocs >= 1,
        "positive CountingAlloc probe must observe at least 1 heap allocation"
    );
}

#[test]
fn web_linking_allowlist_and_direct_ops_are_zero_alloc_and_reject_dangerous_schemes() {
    let allowed = [
        "https://nve.dev/docs",
        "HTTP://example.com",
        "mailto:team@nve.dev",
        "tel:+15551234567",
    ];
    let denied = [
        "javascript:alert(1)",
        "JAVASCRIPT:void(0)",
        "data:text/html,<script>alert(1)</script>",
        "file:///etc/passwd",
        "vbscript:msgbox(1)",
        "blob:https://example.com/123",
    ];

    let linking = Arc::new(WebLinking::new());
    let owned_ops = box_linking_backend_host_ops(Arc::clone(&linking));
    let direct = DirectLinkingClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");

    // Warm-up: the first lock of the queue's `std::sync::Mutex` may lazily allocate on macOS.
    assert_eq!(direct.take_pending_url().unwrap(), None);
    let allocs = count_thread_allocs(|| {
        for u in allowed {
            assert!(is_allowed_web_url_scheme(u), "must allow {u}");
            assert!(validate_web_url(u).is_ok(), "must validate {u}");
            assert!(direct.can_open_url(u).unwrap());
        }
        for u in denied {
            assert!(!is_allowed_web_url_scheme(u), "must reject {u}");
            assert!(!direct.can_open_url(u).unwrap());
        }
        assert_eq!(direct.take_pending_url().unwrap(), None);
    });
    assert_eq!(
        allocs, 0,
        "allowlist validation and DirectLinkingClient queries must perform 0 heap allocations"
    );

    for u in allowed {
        assert!(linking.can_open_url(u).unwrap());
        assert_eq!(direct.open_url(u), Err(NveModStatus::Unsupported));
    }
    for u in denied {
        assert!(!linking.can_open_url(u).unwrap());
        assert!(matches!(
            linking.open_url(u),
            Err(ServiceError::InvalidArg(_))
        ));
        assert_eq!(direct.open_url(u), Err(NveModStatus::InvalidArg));
    }
}
