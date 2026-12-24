//! Portable `FetchDriver` abstraction and deterministic [`MockFetchDriver`] for host tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
use nativeview_http::{
    HttpAsyncBackend, HttpBodySource, HttpDoneFn, HttpRequest, HttpResponse, MAX_RESPONSE_BYTES,
    MAX_URL_BYTES, parse_url, validate_header_name, validate_header_value,
};

/// Low-level driver bridging [`BrowserHttpBackend`] to `globalThis.fetch` on `wasm32` or a
/// deterministic mock driver on native targets.
pub trait FetchDriver: Send + Sync {
    /// Initiates a validated browser HTTP request and invokes `on_done` once upon completion.
    fn start(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64>;

    /// Cancels a previously started request handle, if still in flight.
    fn cancel(&self, _request_id: u64) {}
}

fn is_valid_http_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// Validates and normalizes `req` against single-sourced `nativeview-http` rules before passing
/// it to the browser `fetch()` bridge.
pub fn validate_browser_request(req: &HttpRequest) -> Result<HttpRequest, NvModStatus> {
    let parsed = parse_url(&req.url, MAX_URL_BYTES as usize)
        .map_err(|e| nativeview_http::http_error_to_status(&e))?;
    if let Some(ref custom) = req.custom_method {
        let trimmed = custom.trim();
        if !is_valid_http_token(trimmed)
            || matches!(
                trimmed.to_ascii_uppercase().as_str(),
                "CONNECT" | "TRACE" | "TRACK"
            )
        {
            return Err(NvModStatus::InvalidArg);
        }
    }
    match &req.body_source {
        None | Some(HttpBodySource::Empty | HttpBodySource::Bytes(_)) => {}
        // Its body would be missing.
        Some(HttpBodySource::File { .. } | HttpBodySource::Multipart { .. }) => {
            return Err(NvModStatus::Unsupported);
        }
        Some(HttpBodySource::Stream) => return Err(NvModStatus::InvalidArg),
    }
    for h in &req.headers {
        validate_header_name(&h.name).map_err(|e| nativeview_http::http_error_to_status(&e))?;
        validate_header_value(&h.value).map_err(|e| nativeview_http::http_error_to_status(&e))?;
    }
    let mut normalized = req.clone();
    normalized.url = parsed.to_url_string();
    normalized.max_response_bytes = if req.max_response_bytes == 0 {
        MAX_RESPONSE_BYTES
    } else {
        req.max_response_bytes.min(MAX_RESPONSE_BYTES)
    };
    Ok(normalized)
}

/// Generic browser HTTP backend wrapping any [`FetchDriver`].
pub struct BrowserHttpBackend<D: FetchDriver> {
    driver: D,
}

impl<D: FetchDriver> BrowserHttpBackend<D> {
    /// Wraps `driver` in a validated [`BrowserHttpBackend`].
    #[must_use]
    pub const fn with_driver(driver: D) -> Self {
        Self { driver }
    }

    /// Returns a reference to the underlying driver.
    #[must_use]
    pub const fn driver(&self) -> &D {
        &self.driver
    }
}

impl<D: FetchDriver> HttpAsyncBackend for BrowserHttpBackend<D> {
    fn send(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        let normalized = match validate_browser_request(&req) {
            Ok(v) => v,
            Err(status) => {
                on_done(Err(status));
                return None;
            }
        };
        self.driver.start(normalized, on_done)
    }

    fn cancel(&self, request_id: u64) {
        self.driver.cancel(request_id);
    }
}

type MockHandler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NvModStatus> + Send + Sync>;

/// Deterministic in-memory [`FetchDriver`] for native host tests.
#[derive(Default)]
pub struct MockFetchDriver {
    next_id: AtomicU64,
    recorded: Arc<Mutex<Vec<HttpRequest>>>,
    cancelled: Arc<Mutex<Vec<u64>>>,
    responses: Arc<Mutex<VecDeque<Result<HttpResponse, NvModStatus>>>>,
    handler: Arc<Mutex<Option<MockHandler>>>,
}

impl MockFetchDriver {
    /// Creates an empty [`MockFetchDriver`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a canned response (FIFO) for the next request.
    pub fn push_response(&self, resp: Result<HttpResponse, NvModStatus>) {
        self.responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(resp);
    }

    /// Sets a dynamic response handler used when the FIFO queue is empty.
    pub fn set_handler(
        &self,
        handler: impl Fn(&HttpRequest) -> Result<HttpResponse, NvModStatus> + Send + Sync + 'static,
    ) {
        *self.handler.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
    }

    /// Returns a snapshot of every validated request received so far.
    #[must_use]
    pub fn recorded_requests(&self) -> Vec<HttpRequest> {
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Returns the list of cancelled request IDs.
    #[must_use]
    pub fn cancelled_ids(&self) -> Vec<u64> {
        self.cancelled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl FetchDriver for MockFetchDriver {
    fn start(&self, req: HttpRequest, on_done: HttpDoneFn) -> Option<u64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        self.recorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(req.clone());

        let queued = self
            .responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        let outcome = if let Some(res) = queued {
            res
        } else if let Some(ref h) = *self.handler.lock().unwrap_or_else(|e| e.into_inner()) {
            h(&req)
        } else {
            Err(NvModStatus::Unsupported)
        };
        on_done(outcome);
        Some(id)
    }

    fn cancel(&self, request_id: u64) {
        self.cancelled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request_id);
    }
}
