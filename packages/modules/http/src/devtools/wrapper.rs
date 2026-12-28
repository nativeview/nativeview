//! [`DevToolsHttpClient`] instrumentation wrapper for both synchronous [`crate::HttpClient`]
//! and asynchronous [`crate::HttpAsyncBackend`] implementations.

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

use nativeview_abi::NvModStatus;
use nativeview_codec::truncate_utf8;

#[cfg(not(target_arch = "wasm32"))]
use crate::client::HttpClient;
use crate::direct::{HttpAsyncBackend, HttpDoneFn};
#[cfg(not(target_arch = "wasm32"))]
use crate::error::HttpError;
use crate::spec::{HttpHeader, HttpProtocol, HttpRequest, HttpResponse};

use nativeview_abi::{DurationMs, TimestampMs};
use super::recorder::{HttpDevToolsRecorder, HttpTraceInput, MAX_PREVIEW_BYTES};

/// Instrumented HTTP client / backend wrapper that records outbound requests into an
/// [`HttpDevToolsRecorder`] and enforces its `offline`, `latency_ms`, and `force_status`
/// fault-injection controls.
///
/// Works uniformly with both:
/// - Synchronous [`crate::HttpClient`] (non-`wasm32`) via [`Self::send`] and [`Self::send_cancellable`].
/// - Asynchronous [`crate::HttpAsyncBackend`] (`DirectHttpEngine`, `WireHttpClient`, mocks) via
///   the [`HttpAsyncBackend`] trait implementation.
#[derive(Debug, Clone)]
pub struct DevToolsHttpClient<B> {
    inner: B,
    recorder: Arc<HttpDevToolsRecorder>,
}

impl<B> DevToolsHttpClient<B> {
    /// Wraps `inner` with DevTools recording and fault simulation backed by `recorder`.
    #[must_use]
    pub fn new(inner: B, recorder: Arc<HttpDevToolsRecorder>) -> Self {
        Self { inner, recorder }
    }

    /// Returns a reference to the wrapped HTTP client or backend.
    #[must_use]
    pub fn inner(&self) -> &B {
        &self.inner
    }

    /// Returns a reference to the shared [`HttpDevToolsRecorder`].
    #[must_use]
    pub fn recorder(&self) -> &Arc<HttpDevToolsRecorder> {
        &self.recorder
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl DevToolsHttpClient<HttpClient> {
    /// Executes `req` synchronously with recording and fault simulation.
    pub fn send(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let never_cancel = AtomicBool::new(false);
        self.send_cancellable(req, &never_cancel)
    }

    /// Executes `req` synchronously with recording, fault simulation, and cooperative cancellation.
    pub fn send_cancellable(
        &self,
        req: &HttpRequest,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, HttpError> {
        let started = Instant::now();
        let fault = self.recorder.fault_config();
        let kind = classify_request_kind(req);
        let method = req.method.as_str().to_owned();
        let req_bytes = req.body.len();
        let req_hdrs = summarize_headers(&req.headers);

        if fault.offline {
            if !sleep_cancellable(fault.latency_ms.0, cancel) {
                return Err(HttpError::Cancelled);
            }
            let err = HttpError::Unavailable("simulated offline (devtools)".to_owned());
            self.recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc: req.url.clone(),
                status: None,
                duration_ms: DurationMs(elapsed_ms(started)),
                req_bytes,
                resp_bytes: 0,
                headers_summary: req_hdrs,
                body_preview: String::new(),
                error: Some(err.to_string()),
                timestamp_ms: TimestampMs::ZERO,
                metrics: None,
            });
            return Err(err);
        }

        if let Some(code) = fault.force_status {
            if !sleep_cancellable(fault.latency_ms.0, cancel) {
                return Err(HttpError::Cancelled);
            }
            let resp = synthetic_response(code, &req.url);
            self.recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc: req.url.clone(),
                status: Some(resp.status),
                duration_ms: DurationMs(elapsed_ms(started)),
                req_bytes,
                resp_bytes: resp.body.len(),
                headers_summary: summarize_headers(&resp.headers),
                body_preview: preview_body(&resp.body),
                error: (resp.status >= 400)
                    .then(|| format!("simulated HTTP {} (devtools)", resp.status)),
                timestamp_ms: TimestampMs::ZERO,
                metrics: resp.metrics.clone(),
            });
            return Ok(resp);
        }

        let res = self.inner.send_cancellable(req, cancel);
        if fault.latency_ms.0 > 0 && !sleep_cancellable(fault.latency_ms.0, cancel) {
            let err = HttpError::Cancelled;
            self.recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc: req.url.clone(),
                status: None,
                duration_ms: DurationMs(elapsed_ms(started)),
                req_bytes,
                resp_bytes: 0,
                headers_summary: req_hdrs,
                body_preview: String::new(),
                error: Some(err.to_string()),
                timestamp_ms: TimestampMs::ZERO,
                metrics: None,
            });
            return Err(err);
        }

        let duration_ms = DurationMs(elapsed_ms(started));
        match &res {
            Ok(resp) => {
                let hdrs = if resp.headers.is_empty() {
                    req_hdrs
                } else {
                    summarize_headers(&resp.headers)
                };
                self.recorder.record(HttpTraceInput {
                    kind,
                    method,
                    url_or_proc: req.url.clone(),
                    status: Some(resp.status),
                    duration_ms,
                    req_bytes,
                    resp_bytes: resp.body.len(),
                    headers_summary: hdrs,
                    body_preview: preview_body(&resp.body),
                    error: (resp.status >= 400).then(|| format!("HTTP {}", resp.status)),
                    timestamp_ms: TimestampMs::ZERO,
                    metrics: resp.metrics.clone(),
                });
            }
            Err(err) => {
                self.recorder.record(HttpTraceInput {
                    kind,
                    method,
                    url_or_proc: req.url.clone(),
                    status: None,
                    duration_ms,
                    req_bytes,
                    resp_bytes: 0,
                    headers_summary: req_hdrs,
                    body_preview: String::new(),
                    error: Some(err.to_string()),
                    timestamp_ms: TimestampMs::ZERO,
                    metrics: None,
                });
            }
        }
        res
    }
}

impl<B: HttpAsyncBackend> HttpAsyncBackend for DevToolsHttpClient<B> {
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        #[cfg(not(target_arch = "wasm32"))]
        let started = Instant::now();
        let fault = self.recorder.fault_config();
        let kind = classify_request_kind(&req);
        let method = req.method.as_str().to_owned();
        let url_or_proc = req.url.clone();
        let req_bytes = req.body.len();
        let req_hdrs = summarize_headers(&req.headers);

        if fault.offline {
            sleep_plain(fault.latency_ms.0);
            self.recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc,
                status: None,
                duration_ms: DurationMs(elapsed_opt_ms(
                    #[cfg(not(target_arch = "wasm32"))]
                    started,
                    fault.latency_ms.0,
                )),
                req_bytes,
                resp_bytes: 0,
                headers_summary: req_hdrs,
                body_preview: String::new(),
                error: Some("simulated offline (devtools)".to_owned()),
                timestamp_ms: TimestampMs::ZERO,
                metrics: None,
            });
            on_done(Err(NvModStatus::IoError));
            return None;
        }

        if let Some(code) = fault.force_status {
            sleep_plain(fault.latency_ms.0);
            let resp = synthetic_response(code, &req.url);
            self.recorder.record(HttpTraceInput {
                kind,
                method,
                url_or_proc,
                status: Some(resp.status),
                duration_ms: DurationMs(elapsed_opt_ms(
                    #[cfg(not(target_arch = "wasm32"))]
                    started,
                    fault.latency_ms.0,
                )),
                req_bytes,
                resp_bytes: resp.body.len(),
                headers_summary: summarize_headers(&resp.headers),
                body_preview: preview_body(&resp.body),
                error: (resp.status >= 400)
                    .then(|| format!("simulated HTTP {} (devtools)", resp.status)),
                timestamp_ms: TimestampMs::ZERO,
                metrics: resp.metrics.clone(),
            });
            on_done(Ok(resp));
            return None;
        }

        let recorder = Arc::clone(&self.recorder);
        let latency_ms = fault.latency_ms.0;
        self.inner.send(
            req,
            Box::new(move |res| {
                sleep_plain(latency_ms);
                let duration_ms = DurationMs(elapsed_opt_ms(
                    #[cfg(not(target_arch = "wasm32"))]
                    started,
                    latency_ms,
                ));
                match &res {
                    Ok(resp) => {
                        let hdrs = if resp.headers.is_empty() {
                            req_hdrs
                        } else {
                            summarize_headers(&resp.headers)
                        };
                        recorder.record(HttpTraceInput {
                            kind,
                            method,
                            url_or_proc,
                            status: Some(resp.status),
                            duration_ms,
                            req_bytes,
                            resp_bytes: resp.body.len(),
                            headers_summary: hdrs,
                            body_preview: preview_body(&resp.body),
                            error: (resp.status >= 400).then(|| format!("HTTP {}", resp.status)),
                            timestamp_ms: TimestampMs::ZERO,
                            metrics: resp.metrics.clone(),
                        });
                    }
                    Err(status) => {
                        recorder.record(HttpTraceInput {
                            kind,
                            method,
                            url_or_proc,
                            status: None,
                            duration_ms,
                            req_bytes,
                            resp_bytes: 0,
                            headers_summary: req_hdrs,
                            body_preview: String::new(),
                            error: Some(format!("HTTP backend error ({status:?})")),
                            timestamp_ms: TimestampMs::ZERO,
                            metrics: None,
                        });
                    }
                }
                on_done(res);
            }),
        )
    }

    fn cancel(&self, request_id: u64) {
        self.inner.cancel(request_id);
    }
}

fn classify_request_kind(req: &HttpRequest) -> String {
    const CBOR: &[u8] = b"application/cbor";
    let is_cbor = req.headers.iter().any(|h| {
        h.name.eq_ignore_ascii_case("content-type")
            && h.value
                .as_bytes()
                .windows(CBOR.len())
                .any(|part| part.eq_ignore_ascii_case(CBOR))
    });
    if is_cbor || req.url.contains("/rpc/") {
        "rpc".to_owned()
    } else {
        "http".to_owned()
    }
}

fn synthetic_response(status: u16, url: &str) -> HttpResponse {
    HttpResponse {
        status,
        headers: vec![
            HttpHeader {
                name: "Content-Type".to_owned(),
                value: "text/plain; charset=utf-8".to_owned(),
            },
            HttpHeader {
                name: "X-NativeView-DevTools".to_owned(),
                value: "simulated".to_owned(),
            },
        ],
        body: format!("simulated HTTP {status} (devtools)").into_bytes(),
        final_url: url.to_owned(),
        protocol: HttpProtocol::Unknown,
        metrics: None,
    }
}

fn summarize_headers(headers: &[HttpHeader]) -> String {
    let mut out = String::new();
    for hdr in headers.iter().take(6) {
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&hdr.name);
        out.push_str(": ");
        out.push_str(&hdr.value);
        if out.len() >= MAX_PREVIEW_BYTES {
            break;
        }
    }
    truncate_utf8(&out, MAX_PREVIEW_BYTES).to_owned()
}

fn preview_body(body: &[u8]) -> String {
    if body.is_empty() {
        return String::new();
    }
    let slice = &body[..body.len().min(MAX_PREVIEW_BYTES * 2)];
    match core::str::from_utf8(slice) {
        Ok(text) => truncate_utf8(text, MAX_PREVIEW_BYTES).to_owned(),
        Err(_) => format!("<binary {} B>", body.len()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::elapsed_ms_u32 as elapsed_ms;

#[cfg(not(target_arch = "wasm32"))]
fn elapsed_opt_ms(started: Instant, _fallback: u32) -> u32 {
    elapsed_ms(started)
}

#[cfg(target_arch = "wasm32")]
fn elapsed_opt_ms(fallback: u32) -> u32 {
    fallback
}

#[cfg(not(target_arch = "wasm32"))]
fn sleep_plain(latency_ms: u32) {
    if latency_ms > 0 {
        std::thread::sleep(Duration::from_millis(u64::from(latency_ms)));
    }
}

#[cfg(target_arch = "wasm32")]
fn sleep_plain(_latency_ms: u32) {}

#[cfg(not(target_arch = "wasm32"))]
fn sleep_cancellable(latency_ms: u32, cancel: &AtomicBool) -> bool {
    if latency_ms == 0 {
        return !cancel.load(Ordering::Acquire);
    }
    let deadline = Instant::now() + Duration::from_millis(u64::from(latency_ms));
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(10)));
    }
    !cancel.load(Ordering::Acquire)
}
