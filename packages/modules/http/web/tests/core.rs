//! Host integration tests for `nativeview-http-browser`.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    HttpAsyncBackend, HttpHeader, HttpRequest, HttpResponse, MAX_RESPONSE_BYTES,
};
use nativeview_http_browser::{BrowserHttpClient, validate_browser_request};

#[test]
fn browser_http_client_validates_and_dispatches_via_driver() {
    let client = BrowserHttpClient::new();
    client.mock_driver().push_response(Ok(HttpResponse {
        status: 200,
        headers: vec![HttpHeader {
            name: "Content-Type".into(),
            value: "application/json".into(),
        }],
        body: br#"{"ok":true}"#.to_vec(),
        final_url: "https://example.com/api".into(),
        protocol: nativeview_http::HttpProtocol::Http11,
        metrics: None,
    }));

    let out = Arc::new(Mutex::new(None));
    let out_cb = Arc::clone(&out);
    let mut req = HttpRequest::get("https://example.com/api#ignored");
    req.max_response_bytes = MAX_RESPONSE_BYTES * 2;
    let id = client.send(
        req,
        Box::new(move |res| {
            *out_cb.lock().expect("lock") = Some(res);
        }),
    );
    assert!(id.is_some());
    let resp = out
        .lock()
        .expect("lock")
        .take()
        .expect("callback fired")
        .expect("ok response");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, br#"{"ok":true}"#);

    let recorded = client.mock_driver().recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].url, "https://example.com/api");
    assert_eq!(recorded[0].max_response_bytes, MAX_RESPONSE_BYTES);
}

#[test]
fn browser_http_client_rejects_bad_scheme_and_crlf_headers() {
    let bad_scheme = HttpRequest::get("file:///etc/passwd");
    assert_eq!(
        validate_browser_request(&bad_scheme),
        Err(NvModStatus::PermissionDenied)
    );

    let mut bad_hdr = HttpRequest::get("https://example.com/");
    bad_hdr.headers.push(HttpHeader {
        name: "X-Test".into(),
        value: "ok\r\nEvil: injected".into(),
    });
    assert_eq!(
        validate_browser_request(&bad_hdr),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn browser_http_client_validates_v2_custom_methods_and_file_body_rejection() {
    let mut propfind = HttpRequest::get("https://example.com/dav");
    propfind.custom_method = Some("PROPFIND".into());
    assert!(validate_browser_request(&propfind).is_ok());

    let mut forbidden = HttpRequest::get("https://example.com/");
    forbidden.custom_method = Some("TRACE".into());
    assert_eq!(
        validate_browser_request(&forbidden),
        Err(NvModStatus::InvalidArg)
    );

    let file_req = HttpRequest::post("https://example.com/upload", Vec::new()).with_body_source(
        nativeview_http::HttpBodySource::File {
            path: "/etc/passwd".into(),
            offset: 0,
            length: None,
        },
    );
    assert_eq!(
        validate_browser_request(&file_req),
        Err(NvModStatus::Unsupported)
    );

    let stream_req = HttpRequest::post("https://example.com/upload", Vec::new())
        .with_body_source(nativeview_http::HttpBodySource::Stream);
    assert_eq!(
        validate_browser_request(&stream_req),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn browser_http_client_forwards_cancel_and_defaults_zero_max_response_bytes() {
    let client = BrowserHttpClient::new();
    client.mock_driver().push_response(Ok(HttpResponse {
        status: 204,
        headers: Vec::new(),
        body: Vec::new(),
        final_url: "https://example.com/empty".into(),
        protocol: nativeview_http::HttpProtocol::Http2,
        metrics: None,
    }));

    let mut req = HttpRequest::get("https://example.com/empty");
    req.max_response_bytes = 0;
    let id = client.send(req, Box::new(|_| {})).expect("request id");
    client.cancel(id);

    assert_eq!(client.mock_driver().cancelled_ids(), vec![id]);
    let recorded = client.mock_driver().recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].max_response_bytes, MAX_RESPONSE_BYTES);
}

#[test]
fn https_only_rejects_plaintext_before_dispatch() {
    let client = BrowserHttpClient::with_scheme_policy(nativeview_http::SchemePolicy::HttpsOnly);
    let id = client.send(
        HttpRequest::get("http://localhost/"),
        Box::new(|result| assert_eq!(result, Err(NvModStatus::PermissionDenied))),
    );
    assert!(id.is_none());
    assert!(client.mock_driver().recorded_requests().is_empty());
}
