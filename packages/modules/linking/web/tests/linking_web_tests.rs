//! Zero-allocation thread-local `CountingAlloc` and Direct-FFI scheme-allowlist security tests for
//! `nativeview-linking-web`.

use std::sync::Arc;

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceError;
use nativeview_linking::spec::LinkingBackend as GeneratedLinkingBackend;
use nativeview_linking::{box_linking_backend_host_ops, DirectLinkingClient, LinkingBackend};
use nativeview_linking_web::{is_allowed_web_url_scheme, validate_web_url, WebLinking};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_probe_detects_heap_allocations() {
    let ((), allocs) = count_allocs(|| {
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
        "https://nv.dev/docs",
        "HTTP://example.com",
        "mailto:team@nv.dev",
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
    let ((), allocs) = count_allocs(|| {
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
        assert_eq!(direct.open_url(u), Err(NvModStatus::Unsupported));
    }
    for u in denied {
        assert!(!linking.can_open_url(u).unwrap());
        assert!(matches!(
            linking.open_url(u),
            Err(ServiceError::InvalidArg(_))
        ));
        assert_eq!(direct.open_url(u), Err(NvModStatus::InvalidArg));
    }
}
