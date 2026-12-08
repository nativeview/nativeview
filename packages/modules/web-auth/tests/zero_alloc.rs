//! Per-thread `CountingAlloc` zero-allocation guard for `nativeview-web-auth` hot paths:
//! - Validation (`validate_auth_url`, `validate_callback_scheme`, `validate_callback_url`,
//!   `validate_web_auth_request`) on both valid and error paths
//! - `can_authenticate` and `cancel_session` across `ServiceSlots`, Direct C-ABI, and Wire

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceSlotsBuilder;
use nativeview_web_auth::spec::wire::{dispatch_web_auth_wire, WireWebAuthClient};
use nativeview_web_auth::{
    box_web_auth_host_ops, validate_auth_url, validate_callback_scheme, validate_callback_url,
    validate_web_auth_request, DirectWebAuthClient, WebAuthAsyncBackend, WebAuthBackend,
    WebAuthOutcome, WebAuthRequest, WebAuthResult, WebAuthService,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[derive(Default)]
struct NoAllocWebAuth {
    calls: AtomicUsize,
}

impl WebAuthBackend for NoAllocWebAuth {
    fn can_authenticate(&self) -> Result<bool, NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }

    fn cancel_session(&self) -> Result<(), NvModStatus> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

impl WebAuthAsyncBackend for NoAllocWebAuth {
    fn authenticate(
        &self,
        _request: WebAuthRequest,
        on_done: Box<dyn FnOnce(Result<WebAuthResult, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Ok(WebAuthResult {
            outcome: WebAuthOutcome::Cancelled,
            callback_url: None,
        }));
        None
    }
}

struct InlineWireTransport(Arc<NoAllocWebAuth>);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_web_auth_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn web_auth_validation_and_steady_state_dispatch_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(42u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let valid_req = WebAuthRequest::new("https://accounts.example.com/authorize?state=1", "nvauth");
    let invalid_req = WebAuthRequest::new("http://evil.example.com/authorize", "javascript");

    let (_, val_allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(validate_auth_url(black_box("https://idp.example.com/auth")).is_ok());
            assert!(validate_auth_url(black_box("http://127.0.0.1:8080/auth")).is_ok());
            assert!(validate_auth_url(black_box("http://[::1]:8080/auth")).is_ok());
            assert!(validate_auth_url(black_box("javascript:alert(1)")).is_err());
            assert!(validate_callback_scheme(black_box("nvauth")).is_ok());
            assert!(validate_callback_scheme(black_box("file")).is_err());
            assert!(validate_callback_url(black_box("nvauth://cb?code=1"), "nvauth").is_ok());
            assert!(validate_callback_url(black_box("https://evil.com"), "nvauth").is_err());
            assert!(validate_web_auth_request(black_box(&valid_req)).is_ok());
            assert!(validate_web_auth_request(black_box(&invalid_req)).is_err());
        }
    });
    assert_eq!(val_allocs, 0, "web-auth validation must perform 0 heap allocations");

    let backend = Arc::new(NoAllocWebAuth::default());
    let slots = ServiceSlotsBuilder::new()
        .set::<WebAuthService>(Arc::new(WebAuthService::new(Arc::clone(&backend))))
        .build();
    let owned_ops = box_web_auth_host_ops(Arc::clone(&backend));
    let direct =
        DirectWebAuthClient::from_owned_ops(&owned_ops, SurfaceToken::NULL).expect("host ops");
    let wire = WireWebAuthClient::new(InlineWireTransport(backend));

    let (_, dispatch_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<WebAuthService>().unwrap();
            assert!(black_box(svc.can_authenticate().unwrap()));
            svc.cancel_session().unwrap();

            assert!(black_box(direct.can_authenticate().unwrap()));
            direct.cancel_session().unwrap();

            assert!(black_box(wire.can_authenticate().unwrap()));
            wire.cancel_session().unwrap();
        }
    });
    assert_eq!(
        dispatch_allocs, 0,
        "steady-state ServiceSlots/Direct/Wire web-auth dispatch must perform 0 heap allocations"
    );
}
