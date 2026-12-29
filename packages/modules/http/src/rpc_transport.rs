//! Optional [`nativeview_rpc::Transport`] adapter backed by any [`HttpAsyncBackend`]
//! (e.g. [`crate::DirectHttpEngine`], [`crate::spec::wire::WireHttpClient`], or browser fetch).

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use nativeview_abi::{DurationMs, NvModStatus};
use nativeview_rpc::{
    BoxFuture, DEFAULT_MAX_GET_QUERY_BYTES, DEFAULT_RPC_PREFIX, Effect, RawCall, RawReply,
    Transport, TransportError, classify_http_reply, format_rpc_get_url, format_rpc_path_into,
    validate_bearer_token,
};

use crate::direct::HttpAsyncBackend;
use crate::policy::{DEFAULT_TIMEOUT_MS, MAX_RESPONSE_BYTES};
use crate::spec::{HttpHeader, HttpMethod, HttpRequest, HttpResponse};

/// Configuration for [`HttpRpcTransport`].
///
/// Its [`core::fmt::Debug`] implementation redacts [`Self::auth_header`] and sensitive entries in
/// [`Self::extra_headers`] (`Authorization`, `Proxy-Authorization`, `Cookie`, `X-Api-Key`) so
/// bearer tokens never leak into diagnostic logs.
#[derive(Clone)]
pub struct HttpRpcConfig {
    /// Base origin/URL without trailing slash (e.g. `"https://api.example.com"`).
    pub base_url: String,
    /// RPC route prefix (default `"/rpc"`).
    pub rpc_prefix: String,
    /// Per-call timeout in milliseconds (`0` uses [`DEFAULT_TIMEOUT_MS`]).
    pub timeout_ms: DurationMs,
    /// Maximum RPC response size in bytes (`0` uses [`MAX_RESPONSE_BYTES`]).
    pub max_response_bytes: u32,
    /// When `true` (default), sends small read-only `Query` RPCs via `GET ?q=<base64url(cbor)>`.
    pub use_get_for_queries: bool,
    /// Raw CBOR byte threshold above which `Query` RPCs fall back from `GET` to `POST`
    /// (default: [`DEFAULT_MAX_GET_QUERY_BYTES`]).
    pub max_get_query_bytes: usize,
    /// Optional `Authorization` header value (e.g. `"Bearer <token>"`).
    pub auth_header: Option<String>,
    /// Additional headers attached to every RPC request.
    pub extra_headers: Vec<HttpHeader>,
}

impl core::fmt::Debug for HttpRpcConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        struct RedactedHeaders<'a>(&'a [HttpHeader]);
        impl core::fmt::Debug for RedactedHeaders<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                let mut list = f.debug_list();
                for h in self.0 {
                    let sensitive = h.name.eq_ignore_ascii_case("authorization")
                        || h.name.eq_ignore_ascii_case("proxy-authorization")
                        || h.name.eq_ignore_ascii_case("cookie")
                        || h.name.eq_ignore_ascii_case("x-api-key");
                    if sensitive {
                        list.entry(&(&h.name, "<redacted>"));
                    } else {
                        list.entry(&(&h.name, &h.value));
                    }
                }
                list.finish()
            }
        }
        f.debug_struct("HttpRpcConfig")
            .field("base_url", &self.base_url)
            .field("rpc_prefix", &self.rpc_prefix)
            .field("timeout_ms", &self.timeout_ms)
            .field("max_response_bytes", &self.max_response_bytes)
            .field("use_get_for_queries", &self.use_get_for_queries)
            .field("max_get_query_bytes", &self.max_get_query_bytes)
            .field(
                "auth_header",
                &self.auth_header.as_ref().map(|_| "<redacted>"),
            )
            .field("extra_headers", &RedactedHeaders(&self.extra_headers))
            .finish()
    }
}

impl HttpRpcConfig {
    /// Creates an [`HttpRpcConfig`] targeting `base_url` with default prefix, timeout, and size cap.
    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            rpc_prefix: DEFAULT_RPC_PREFIX.to_owned(),
            timeout_ms: DurationMs(DEFAULT_TIMEOUT_MS),
            max_response_bytes: MAX_RESPONSE_BYTES,
            use_get_for_queries: true,
            max_get_query_bytes: DEFAULT_MAX_GET_QUERY_BYTES,
            auth_header: None,
            extra_headers: Vec::new(),
        }
    }

    /// Overrides the RPC path prefix (e.g. `"/api/rpc"`).
    #[must_use]
    pub fn with_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.rpc_prefix = prefix.into();
        self
    }

    /// Overrides the per-call timeout in milliseconds.
    #[must_use]
    pub const fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.timeout_ms = DurationMs(timeout_ms);
        self
    }

    /// Overrides the maximum response size in bytes (clamped to [`MAX_RESPONSE_BYTES`]).
    #[must_use]
    pub const fn with_max_response_bytes(mut self, max_response_bytes: u32) -> Self {
        self.max_response_bytes = if max_response_bytes > MAX_RESPONSE_BYTES {
            MAX_RESPONSE_BYTES
        } else {
            max_response_bytes
        };
        self
    }

    /// Configures a validated `Authorization: Bearer <token>` header.
    pub fn with_bearer_token(mut self, token: &str) -> Result<Self, TransportError> {
        validate_bearer_token(token)?;
        self.auth_header = Some(format!("Bearer {token}"));
        Ok(self)
    }

    /// Enables or disables `GET ?q=<base64url(cbor)>` transport for read-only `Query` RPCs
    /// (default: `true`).
    #[must_use]
    pub const fn with_get_for_queries(mut self, enabled: bool) -> Self {
        self.use_get_for_queries = enabled;
        self
    }

    /// Sets the raw CBOR byte threshold above which `Query` RPCs fall back from `GET` to `POST`
    /// (default: [`DEFAULT_MAX_GET_QUERY_BYTES`]).
    #[must_use]
    pub const fn with_max_get_query_bytes(mut self, max_bytes: usize) -> Self {
        self.max_get_query_bytes = max_bytes;
        self
    }

    /// Formats the full target URL for procedure `proc_name`.
    #[must_use]
    pub fn build_url(&self, proc_name: &str) -> String {
        let mut out = String::with_capacity(
            self.base_url.len() + self.rpc_prefix.len() + proc_name.len() + 2,
        );
        out.push_str(self.base_url.trim_end_matches('/'));
        format_rpc_path_into(&self.rpc_prefix, proc_name, &mut out);
        out
    }
}

/// [`nativeview_rpc::Transport`] implemented over any [`HttpAsyncBackend`].
///
/// Enables `nativeview-rpc` and `nativeview-query` over `DirectHttpEngine` (native),
/// `WireHttpClient<WasmHostTransport>` (WASM guests & `nv://pair`), and browser fetch leaves,
/// with automatic cooperative cancellation when an in-flight RPC future is dropped.
pub struct HttpRpcTransport<B: HttpAsyncBackend + 'static> {
    backend: Arc<B>,
    config: HttpRpcConfig,
}

impl<B: HttpAsyncBackend + 'static> Clone for HttpRpcTransport<B> {
    fn clone(&self) -> Self {
        Self {
            backend: Arc::clone(&self.backend),
            config: self.config.clone(),
        }
    }
}

impl<B: HttpAsyncBackend + 'static> HttpRpcTransport<B> {
    /// Creates an [`HttpRpcTransport`] wrapping `backend` and `config`.
    #[must_use]
    pub fn new(backend: Arc<B>, config: HttpRpcConfig) -> Self {
        Self { backend, config }
    }

    /// Returns a reference to the underlying [`HttpAsyncBackend`].
    #[must_use]
    pub fn backend(&self) -> &Arc<B> {
        &self.backend
    }

    /// Returns a reference to the active [`HttpRpcConfig`].
    #[must_use]
    pub fn config(&self) -> &HttpRpcConfig {
        &self.config
    }
}

struct PendingRpcState {
    result: Option<Result<HttpResponse, NvModStatus>>,
    waker: Option<Waker>,
}

struct HttpRpcFuture<B: HttpAsyncBackend + 'static> {
    backend: Arc<B>,
    request_id: Option<u64>,
    state: Arc<Mutex<PendingRpcState>>,
    completed: bool,
}

impl<B: HttpAsyncBackend + 'static> Drop for HttpRpcFuture<B> {
    fn drop(&mut self) {
        if !self.completed
            && let Some(req_id) = self.request_id.take()
        {
            self.backend.cancel(req_id);
        }
        if let Ok(mut st) = self.state.lock() {
            st.waker = None;
        }
    }
}

impl<B: HttpAsyncBackend + 'static> Future for HttpRpcFuture<B> {
    type Output = Result<RawReply, TransportError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let maybe_res = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(res) = st.result.take() {
                Some(res)
            } else {
                st.waker = Some(cx.waker().clone());
                None
            }
        };
        let Some(res) = maybe_res else {
            return Poll::Pending;
        };
        self.completed = true;
        self.request_id = None;
        Poll::Ready(map_http_response_to_rpc(res))
    }
}

fn map_http_response_to_rpc(
    res: Result<HttpResponse, NvModStatus>,
) -> Result<RawReply, TransportError> {
    match res {
        Ok(HttpResponse {
            status,
            headers,
            body,
            ..
        }) => {
            if crate::policy::is_redirect(status) {
                return Err(TransportError::redirect(format!(
                    "unexpected HTTP {status} redirect during RPC call",
                )));
            }
            let err_kind = headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("nv-error-kind"))
                .map(|h| h.value.as_bytes());
            let inv_headers: Vec<&[u8]> = headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case("nv-invalidate"))
                .map(|h| h.value.as_bytes())
                .collect();
            Ok(classify_http_reply(
                status,
                err_kind,
                inv_headers,
                Bytes::from(body),
            ))
        }
        Err(NvModStatus::Cancelled) => Err(TransportError::cancelled("HTTP RPC call cancelled")),
        Err(NvModStatus::PermissionDenied) => {
            Err(TransportError::config("HTTP RPC request blocked by policy"))
        }
        Err(NvModStatus::InvalidArg) => Err(TransportError::config(
            "invalid HTTP RPC request URL or header",
        )),
        Err(NvModStatus::Unsupported) => Err(TransportError::config(
            "HTTP backend does not support this request",
        )),
        Err(status) => Err(TransportError::network(format!(
            "HTTP RPC transport error ({status:?})"
        ))),
    }
}

impl<B: HttpAsyncBackend + 'static> Transport for HttpRpcTransport<B> {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        let use_get = self.config.use_get_for_queries
            && req.effect == Effect::Query
            && req.body.len() <= self.config.max_get_query_bytes;
        let (method, url, body) = if use_get {
            (
                HttpMethod::Get,
                format_rpc_get_url(
                    &self.config.base_url,
                    &self.config.rpc_prefix,
                    req.name,
                    &req.body,
                ),
                Vec::new(),
            )
        } else {
            (
                HttpMethod::Post,
                self.config.build_url(req.name),
                req.body.to_vec(),
            )
        };
        let mut headers = Vec::with_capacity(self.config.extra_headers.len() + 3);
        if !use_get {
            headers.push(HttpHeader {
                name: "Content-Type".to_owned(),
                value: req.content_type.to_owned(),
            });
        }
        headers.push(HttpHeader {
            name: "Accept".to_owned(),
            value: req.content_type.to_owned(),
        });
        if let Some(ref auth) = self.config.auth_header {
            headers.push(HttpHeader {
                name: "Authorization".to_owned(),
                value: auth.clone(),
            });
        }
        headers.extend(self.config.extra_headers.iter().cloned());

        let mut http_req = HttpRequest::get(url);
        http_req.method = method;
        http_req.headers = headers;
        http_req.body = body;
        http_req.timeout_ms = self.config.timeout_ms.0;
        http_req.max_response_bytes = self.config.max_response_bytes;
        http_req.follow_redirects = false;

        let state = Arc::new(Mutex::new(PendingRpcState {
            result: None,
            waker: None,
        }));
        let cb_state = Arc::clone(&state);
        let request_id = self.backend.send(
            http_req,
            Box::new(move |res| {
                let waker = {
                    let mut st = cb_state.lock().unwrap_or_else(|e| e.into_inner());
                    st.result = Some(res);
                    st.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            }),
        );

        Box::pin(HttpRpcFuture {
            backend: Arc::clone(&self.backend),
            request_id,
            state,
            completed: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_rpc_config_debug_redacts_bearer_and_sensitive_headers() {
        let mut cfg = HttpRpcConfig::new("https://api.example.com")
            .with_bearer_token("tok_secret_value_123456")
            .expect("valid bearer token");
        cfg.extra_headers.push(HttpHeader {
            name: "X-Trace-Id".to_owned(),
            value: "trace-42".to_owned(),
        });
        cfg.extra_headers.push(HttpHeader {
            name: "Cookie".to_owned(),
            value: "sid=secret_cookie_999".to_owned(),
        });
        let dbg = format!("{cfg:?}");
        assert!(
            !dbg.contains("tok_secret_value_123456"),
            "bearer leaked: {dbg}"
        );
        assert!(!dbg.contains("secret_cookie_999"), "cookie leaked: {dbg}");
        assert!(
            dbg.contains("<redacted>"),
            "expected redaction marker: {dbg}"
        );
        assert!(
            dbg.contains("trace-42"),
            "non-sensitive header missing: {dbg}"
        );
    }
}
