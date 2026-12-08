//! Integration tests for `nativeview-web-auth`:
//! - `MemoryWebAuth` immediate completion, immediate cancel, deferred completion, `cancel_session`,
//!   async `cancel(request_id)`, and single-active-session rejection (`NvModStatus::InvalidArg`).
//! - `WebAuthRules` URL & callback-scheme contract enforcement across `WebAuthService` and
//!   `DirectWebAuthClient`.
//! - `extract_query_param` percent-decoding and fragment handling.
//! - `NativeWebAuth` safe probe & validation on the host OS.

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{ServiceSlotsBuilder, SLOT_WEB_AUTH};
use nativeview_web_auth::{
    box_web_auth_host_ops, extract_query_param, DirectWebAuthClient, MemoryAuthMode, MemoryWebAuth,
    NativeWebAuth, WebAuthBackend, WebAuthError, WebAuthOutcome, WebAuthRequest, WebAuthResult,
    WebAuthService,
};

#[test]
fn service_slot_and_direct_client_immediate_roundtrip() {
    let mem = Arc::new(MemoryWebAuth::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(WebAuthService::new(Arc::clone(&mem)))
        .build();
    assert!(slots.contains(SLOT_WEB_AUTH));
    let svc = slots.get::<WebAuthService>().expect("slot");
    assert!(svc.can_authenticate().expect("can_auth"));

    let out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let out_cb = Arc::clone(&out);
    let req = WebAuthRequest::new("https://idp.example.com/authorize?state=42", "nvauth")
        .with_ephemeral_session(true);
    let pending = svc.authenticate(
        req.clone(),
        Box::new(move |res| {
            *out_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(pending.is_none());
    let res = out
        .lock()
        .expect("lock")
        .take()
        .expect("completed")
        .expect("ok");
    assert_eq!(res.outcome, WebAuthOutcome::Completed);
    let cb_url = res.callback_url.expect("callback url");
    assert!(cb_url.starts_with("nvauth://"));
    assert_eq!(extract_query_param(&cb_url, "code").as_deref(), Some("nv-demo-code"));
    assert_eq!(extract_query_param(&cb_url, "state").as_deref(), Some("nv-demo-state"));

    let owned = box_web_auth_host_ops(Arc::clone(&mem));
    let direct =
        DirectWebAuthClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid ops");
    assert!(direct.can_authenticate().expect("direct can_auth"));
    direct.cancel_session().expect("cancel_session");
    assert_eq!(mem.cancel_session_count(), 1);
}

#[test]
fn deferred_session_enforces_single_active_session_and_supports_cancel() {
    let mem = Arc::new(MemoryWebAuth::with_mode(MemoryAuthMode::Deferred));
    let svc = WebAuthService::new(Arc::clone(&mem));

    let first_out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let first_cb = Arc::clone(&first_out);
    let req_id = svc.authenticate(
        WebAuthRequest::new("https://idp.example.com/login", "nvauth"),
        Box::new(move |res| {
            *first_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(req_id.is_some());
    assert!(mem.has_active_session());

    // Starting a second concurrent authenticate must fail with InvalidArg without disturbing session 1.
    let second_out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let second_cb = Arc::clone(&second_out);
    let second_id = svc.authenticate(
        WebAuthRequest::new("https://idp.example.com/login2", "nvauth"),
        Box::new(move |res| {
            *second_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(second_id.is_none());
    assert_eq!(
        second_out.lock().expect("lock").take(),
        Some(Err(NvModStatus::InvalidArg))
    );
    assert!(mem.has_active_session());

    // Cancelling via `cancel_session()` resolves session 1 as Cancelled.
    svc.cancel_session().expect("cancel_session");
    assert!(!mem.has_active_session());
    assert_eq!(
        first_out.lock().expect("lock").take(),
        Some(Ok(WebAuthResult {
            outcome: WebAuthOutcome::Cancelled,
            callback_url: None,
        }))
    );

    // Start another deferred session and complete it with a callback URL.
    let third_out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let third_cb = Arc::clone(&third_out);
    let third_id = svc.authenticate(
        WebAuthRequest::new("http://127.0.0.1:8080/oauth", "http"),
        Box::new(move |res| {
            *third_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(third_id.is_some());
    mem.complete_pending("http://127.0.0.1:8080/callback?code=hello%20world&state=s1#frag")
        .expect("complete");
    let third_res = third_out
        .lock()
        .expect("lock")
        .take()
        .expect("completed")
        .expect("ok");
    assert_eq!(third_res.outcome, WebAuthOutcome::Completed);
    let cb = third_res.callback_url.expect("cb");
    assert_eq!(extract_query_param(&cb, "code").as_deref(), Some("hello world"));
    assert_eq!(extract_query_param(&cb, "state").as_deref(), Some("s1"));

    // Start another deferred session and cancel by async request_id.
    let fourth_out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let fourth_cb = Arc::clone(&fourth_out);
    let fourth_id = svc
        .authenticate(
            WebAuthRequest::new("https://idp.example.com/login4", "nvauth"),
            Box::new(move |res| {
                *fourth_cb.lock().expect("lock") = Some(res);
            }),
        )
        .expect("pending id");
    svc.cancel(fourth_id);
    assert!(!mem.has_active_session());
    assert_eq!(
        fourth_out.lock().expect("lock").take(),
        Some(Ok(WebAuthResult {
            outcome: WebAuthOutcome::Cancelled,
            callback_url: None,
        }))
    );
}

#[test]
fn contract_rejects_unsafe_urls_and_schemes_before_reaching_backend() {
    let mem = Arc::new(MemoryWebAuth::new());
    let svc = WebAuthService::new(Arc::clone(&mem));

    for (url, scheme) in [
        ("javascript:alert(1)", "nvauth"),
        ("file:///etc/passwd", "nvauth"),
        ("data:text/html,hi", "nvauth"),
        ("http://evil.example.com/oauth", "nvauth"),
        ("http://localhost.evil.com/oauth", "nvauth"),
        ("https://idp.example.com/oauth", "javascript"),
        ("https://idp.example.com/oauth", "file"),
        ("https://idp.example.com/oauth", "1bad"),
    ] {
        let out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
        let out_cb = Arc::clone(&out);
        let id = svc.authenticate(
            WebAuthRequest::new(url, scheme),
            Box::new(move |res| {
                *out_cb.lock().expect("lock") = Some(res);
            }),
        );
        assert!(id.is_none());
        assert_eq!(
            out.lock().expect("lock").take(),
            Some(Err(NvModStatus::InvalidArg)),
            "expected ({url}, {scheme}) to be rejected"
        );
    }
    assert!(
        mem.recorded_requests().is_empty(),
        "rejected requests must never reach backend"
    );
}

#[test]
fn web_auth_error_roundtrip_and_query_param_edge_cases() {
    for status in [
        NvModStatus::Unsupported,
        NvModStatus::PermissionDenied,
        NvModStatus::InvalidArg,
        NvModStatus::Cancelled,
        NvModStatus::IoError,
        NvModStatus::InternalError,
    ] {
        let err = WebAuthError::from(status);
        assert_eq!(err.to_status(), status);
        assert!(!err.to_string().is_empty());
    }

    assert_eq!(
        extract_query_param("nvauth://cb?a=1&code=foo%2Bbar+baz&b=2#ignored=9", "code").as_deref(),
        Some("foo+bar baz")
    );
    assert_eq!(extract_query_param("nvauth://cb?a=1#code=nope", "code"), None);
    assert_eq!(extract_query_param("nvauth://cb?code=%ZZ", "code"), None);
    assert_eq!(extract_query_param("nvauth://cb", "code"), None);
    assert_eq!(extract_query_param("nvauth://cb?a=1", ""), None);
}

#[test]
fn native_web_auth_probes_and_rejects_invalid_args_safely() {
    let native = Arc::new(NativeWebAuth::new());
    let _can = native.can_authenticate().expect("can_authenticate");
    native.cancel_session().expect("idle cancel_session");

    let svc = WebAuthService::new(native);
    let out = Arc::new(Mutex::new(None::<Result<WebAuthResult, NvModStatus>>));
    let out_cb = Arc::clone(&out);
    let id = svc.authenticate(
        WebAuthRequest::new("javascript:alert(1)", "nvauth"),
        Box::new(move |res| {
            *out_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(id.is_none());
    assert_eq!(
        out.lock().expect("lock").take(),
        Some(Err(NvModStatus::InvalidArg))
    );
}
