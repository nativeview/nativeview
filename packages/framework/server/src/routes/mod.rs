//! HTTP routes beside reserved RPC and progressive form paths.
mod body;
mod download;
mod multipart;
use crate::prepared::check_body_size;
use crate::{AuthResolver, PreparedCors, Server, ServerConfig};
pub use body::{ResponseBody, SseEvent};
use bytes::Bytes;
use core::time::Duration;
pub use download::{attachment, byte_range_response};
use http::{Method, Request, Response, StatusCode, Uri, header, request::Parts};
pub use multipart::{FormPart, multipart};
use nativeview_rpc::{BoxFuture, CodecFormat, MaybeSend, MaybeSync, RpcStatus};
use std::sync::Arc;

/// How an adapter mounts the dispatcher. By default RPC paths retain their prefix
/// and the transport can only deliver ordinary HTTP responses.
#[derive(Clone, Copy, Debug, Default)]
pub struct DispatchOptions {
    /// An outer RPC mount already removed the configured path prefix.
    pub nested_rpc: bool,
    /// The transport can hand the upgraded connection to the application.
    pub supports_upgrade: bool,
}

/// Detect a WebSocket handshake attempt. The adapter validates the remaining
/// handshake fields before it hands over any socket.
fn is_websocket_upgrade(parts: &Parts) -> bool {
    parts.method == Method::GET
        && parts
            .headers
            .get_all(header::UPGRADE)
            .iter()
            .any(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"))
}

type Reply = Response<ResponseBody>;
type Handler = dyn Fn(Request<Bytes>) -> BoxFuture<'static, Reply> + Send + Sync;
type Before = dyn for<'a> Fn(&'a mut Parts) -> BoxFuture<'a, Option<Reply>> + Send + Sync;
type After = dyn Fn(&mut Reply) + Send + Sync;
type Observer<T> = Arc<dyn Fn(&Method, &Uri, T) + Send + Sync>;
type StartHook = Arc<dyn Fn(&Method, &str) + Send + Sync>;
type EndHook = Arc<dyn Fn(RequestMetrics<'_>) + Send + Sync>;

/// Request progress up to response handoff. Cancelled includes pre-header disconnects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestEvent {
    /// The request head is available.
    Started,
    /// Response headers are ready for delivery.
    Responded(StatusCode),
    /// The dispatch future was dropped before returning headers.
    Cancelled,
}

/// Request completion telemetry delivered to [`ServerConfig::on_request_end`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestMetrics<'a> {
    /// HTTP method (`GET`, `POST`, `PROPFIND`, etc.).
    pub method: &'a Method,
    /// Request URI path (without query string).
    pub path: &'a str,
    /// Full request URI (including any query string).
    pub uri: &'a Uri,
    /// Committed HTTP response status, or `None` when cancelled before headers.
    pub status: Option<StatusCode>,
    /// Elapsed wall-clock duration from request start to response handoff (or cancellation).
    pub duration: Duration,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Clone, Copy)]
struct ClockStamp(std::time::Instant);

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Clone, Copy)]
struct ClockStamp;

impl ClockStamp {
    #[inline]
    fn now() -> Self {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            Self(std::time::Instant::now())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            Self
        }
    }

    #[inline]
    fn elapsed(self) -> Duration {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.0.elapsed()
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            Duration::ZERO
        }
    }
}

#[derive(Clone)]
struct Route {
    method: Method,
    path: String,
    handler: Arc<Handler>,
}

/// Exact paths and trailing `/*` subtree mounts. More specific routes win.
/// Raw handlers own authentication. Browser CSRF checks run before unsafe requests.
/// RPC and form paths are reserved. A method mismatch on the most specific path
/// returns 405, even if a broader mount would otherwise accept the method.
///
/// ```
/// use bytes::Bytes;
/// use http::{Method,Response};
/// use nativeview_server::{HttpRouter,ServerConfig};
///
/// let router=HttpRouter::default().route(Method::GET, "/.well-known/calendar", |_| async {
///     Response::builder().header("content-type","text/calendar")
///         .body(Bytes::from_static(b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n")).unwrap()
/// });
/// let config=ServerConfig::default().with_http_router(router);
/// ```
#[derive(Clone, Default)]
pub struct HttpRouter {
    routes: Vec<Route>,
    before: Vec<Arc<Before>>,
    after: Vec<Arc<After>>,
    observer: Option<Observer<RequestEvent>>,
    on_start: Option<StartHook>,
    on_end: Option<EndHook>,
    error: Option<Observer<StatusCode>>,
}

impl HttpRouter {
    /// Install a route, including extension methods such as PROPFIND or REPORT.
    /// The request retains its URI, headers and transport extensions (including Hyper upgrades).
    pub fn route<F, B>(
        mut self,
        method: Method,
        path: impl Into<String>,
        handler: impl Fn(Request<Bytes>) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = Response<B>> + MaybeSend + 'static,
        B: Into<ResponseBody> + 'static,
    {
        let path = path.into();
        assert!(
            path.starts_with('/')
                && !path
                    .strip_suffix("/*")
                    .unwrap_or(&path)
                    .contains(['*', '?', '#']),
            "invalid route"
        );
        assert!(
            !self
                .routes
                .iter()
                .any(|r| r.method == method && r.path == path),
            "duplicate HTTP route"
        );
        self.routes.push(Route {
            method,
            path,
            handler: Arc::new(move |req| {
                let fut = handler(req);
                Box::pin(async move { fut.await.map(Into::into) })
            }),
        });
        self.routes
            .sort_by_key(|r| (r.path.ends_with("/*"), std::cmp::Reverse(r.path.len())));
        self
    }

    /// Run before reading a body, including RPC and form requests. Return a response to stop.
    pub fn before(
        mut self,
        f: impl for<'a> Fn(&'a mut Parts) -> BoxFuture<'a, Option<Reply>> + Send + Sync + 'static,
    ) -> Self {
        self.before.push(Arc::new(f));
        self
    }
    /// Edit all responses, including early exits, in reverse registration order.
    pub fn after(mut self, f: impl Fn(&mut Reply) + Send + Sync + 'static) -> Self {
        self.after.push(Arc::new(f));
        self
    }
}

impl ServerConfig {
    /// Install raw routes and middleware.
    pub fn with_http_router(mut self, mut router: HttpRouter) -> Self {
        router.observer = self.http.observer.take();
        router.on_start = self.http.on_start.take();
        router.on_end = self.http.on_end.take();
        router.error = self.http.error.take();
        self.http = router;
        self
    }
    /// Observe request start, response status and cancellation.
    pub fn on_request(
        mut self,
        hook: impl Fn(&Method, &Uri, RequestEvent) + Send + Sync + 'static,
    ) -> Self {
        self.http.observer = Some(Arc::new(hook));
        self
    }
    /// Observe request start with the HTTP method and path.
    pub fn on_request_start(
        mut self,
        hook: impl Fn(&Method, &str) + Send + Sync + 'static,
    ) -> Self {
        self.http.on_start = Some(Arc::new(hook));
        self
    }
    /// Observe request completion (or cancellation) with method, path, status, and duration.
    pub fn on_request_end(
        mut self,
        hook: impl Fn(RequestMetrics<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.http.on_end = Some(Arc::new(hook));
        self
    }
    /// Observe client and server error responses, including preflight and body failures.
    /// After response handoff, stream consumption and I/O errors belong to the adapter.
    pub fn on_request_error(
        mut self,
        hook: impl Fn(&Method, &Uri, StatusCode) + Send + Sync + 'static,
    ) -> Self {
        self.http.error = Some(Arc::new(hook));
        self
    }
}

struct Lifecycle<'a> {
    router: &'a HttpRouter,
    method: Method,
    uri: Uri,
    started_at: Option<ClockStamp>,
    status: Option<StatusCode>,
}
impl Drop for Lifecycle<'_> {
    fn drop(&mut self) {
        if self.status.is_none() && std::thread::panicking() {
            self.status = Some(StatusCode::INTERNAL_SERVER_ERROR);
        }
        if let Some(hook) = &self.router.observer {
            let event = self
                .status
                .map_or(RequestEvent::Cancelled, RequestEvent::Responded);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                hook(&self.method, &self.uri, event);
            }));
        }
        if let Some(hook) = &self.router.on_end {
            let duration = self.started_at.map_or(Duration::ZERO, ClockStamp::elapsed);
            let metrics = RequestMetrics {
                method: &self.method,
                path: self.uri.path(),
                uri: &self.uri,
                status: self.status,
                duration,
            };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                hook(metrics);
            }));
        }
        if let Some(status) = self.status
            && (status.is_client_error() || status.is_server_error())
            && let Some(hook) = &self.router.error
        {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                hook(&self.method, &self.uri, status);
            }));
        }
    }
}

impl<S, U, A, C> Server<S, U, A, C>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    /// Route an in-memory request, retaining backpressure on streaming responses.
    pub async fn handle_http(&self, req: Request<Bytes>) -> Reply {
        let (parts, body) = req.into_parts();
        self.dispatch_http(
            parts,
            DispatchOptions::default(),
            &mut None,
            std::future::ready(Ok(body)),
        )
        .await
    }

    /// Adapter entry point. The provided bounded body future is polled only after admission.
    /// A captured CORS token remains usable for executor failures after preflight.
    pub async fn dispatch_http(
        &self,
        parts: Parts,
        options: DispatchOptions,
        cors: &mut Option<PreparedCors>,
        read: impl Future<Output = Result<Bytes, Response<Bytes>>>,
    ) -> Reply {
        *cors = None;
        let router = &self.config().http;
        let mut lifecycle = (router.observer.is_some()
            || router.on_start.is_some()
            || router.on_end.is_some()
            || router.error.is_some())
        .then(|| Lifecycle {
            router,
            method: parts.method.clone(),
            uri: parts.uri.clone(),
            started_at: router.on_end.is_some().then(ClockStamp::now),
            status: None,
        });
        if let Some(hook) = &router.on_start {
            hook(&parts.method, parts.uri.path());
        }
        if let Some(hook) = &router.observer {
            hook(&parts.method, &parts.uri, RequestEvent::Started);
        }
        let head = parts.method == Method::HEAD;
        let mut response = self.route_http(parts, options, cors, read).await;
        // Only the route's decision to switch protocols requires socket access.
        // An Upgrade hint on an ordinary GET must not replace its response.
        if !options.supports_upgrade && response.status() == StatusCode::SWITCHING_PROTOCOLS {
            let mut not_impl = Response::new(ResponseBody::default());
            *not_impl.status_mut() = StatusCode::NOT_IMPLEMENTED;
            response = not_impl;
        }
        for after in router.after.iter().rev() {
            after(&mut response);
        }
        let status = response.status();
        if status.is_informational() || matches!(status.as_u16(), 204 | 205) {
            response.headers_mut().remove(header::CONTENT_LENGTH);
            response.headers_mut().remove(header::TRANSFER_ENCODING);
            *response.body_mut() = ResponseBody::default();
        } else if head || status == StatusCode::NOT_MODIFIED {
            // HEAD and 304 can describe the corresponding GET representation.
            *response.body_mut() = ResponseBody::default();
        }
        if let Some(life) = &mut lifecycle {
            life.status = Some(response.status());
        }
        response
    }

    async fn route_http(
        &self,
        mut parts: Parts,
        options: DispatchOptions,
        cors: &mut Option<PreparedCors>,
        read: impl Future<Output = Result<Bytes, Response<Bytes>>>,
    ) -> Reply {
        let router = &self.config().http;
        for before in &router.before {
            if let Some(response) = before(&mut parts).await {
                return response;
            }
        }
        let path = parts.uri.path();
        let reserved = options.nested_rpc
            || crate::config::strip_rpc_prefix(path, self.rpc_prefix()).is_some()
            || self.config().form_routes.iter().any(|r| r.path() == path);
        if !reserved {
            let matched = router.routes.iter().find(|r| {
                r.path == path
                    || r.path
                        .strip_suffix('*')
                        .is_some_and(|p| path.starts_with(p))
            });
            if let Some(matched) = matched {
                let mut candidates = router.routes.iter().filter(|r| r.path == matched.path);
                let Some(route) = candidates
                    .clone()
                    .find(|r| r.method == parts.method)
                    .or_else(|| {
                        (parts.method == Method::HEAD)
                            .then(|| candidates.clone().find(|r| r.method == Method::GET))
                            .flatten()
                    })
                else {
                    let mut allow = String::new();
                    let mut has_get = false;
                    let mut has_head = false;
                    for entry in &mut candidates {
                        has_get |= entry.method == Method::GET;
                        has_head |= entry.method == Method::HEAD;
                        if !allow.is_empty() {
                            allow.push_str(", ");
                        }
                        allow.push_str(entry.method.as_str());
                    }
                    if has_get && !has_head {
                        allow.push_str(", HEAD");
                    }
                    let mut resp = Response::new(ResponseBody::default());
                    *resp.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
                    if let Ok(val) = http::HeaderValue::from_str(&allow) {
                        resp.headers_mut().insert(header::ALLOW, val);
                    }
                    return resp;
                };
                let upgrade = options.supports_upgrade && is_websocket_upgrade(&parts);
                if upgrade
                    && parts.headers.contains_key(header::COOKIE)
                    && !parts.headers.contains_key(header::ORIGIN)
                {
                    return self
                        .protocol_error_response(
                            RpcStatus::PermissionDenied,
                            "upgrade requires Origin",
                        )
                        .map(Into::into);
                }
                if !parts.method.is_safe() || upgrade {
                    if crate::cache::has_early_data_header(&parts.headers) {
                        let mut resp = Response::new(ResponseBody::default());
                        *resp.status_mut() = StatusCode::from_u16(425).unwrap_or(StatusCode::BAD_REQUEST);
                        return resp;
                    }
                    match self.csrf().check_for_request(&parts, upgrade).await {
                        Err(e) => {
                            return self
                                .protocol_error_response(e.status, e.reason)
                                .map(Into::into);
                        }
                        Ok(v) if v.bypassed_via_bearer => {
                            parts.headers.remove(header::COOKIE);
                        }
                        _ => {}
                    }
                } else if let Err(e) = crate::cache::strip_cookie_for_auth(
                    &mut parts.headers,
                    self.csrf().allows_cookies(),
                ) {
                    return self.preflight_error_response(e).map(Into::into);
                }
                let bytes = if matches!(parts.method, Method::GET | Method::HEAD) {
                    Bytes::new()
                } else {
                    let limit = self.config().max_body_bytes;
                    if let Err(err) = check_body_size(&parts.headers, limit, None) {
                        return self.preflight_error_response(err).map(Into::into);
                    }
                    let body = match read.await {
                        Ok(bytes) => bytes,
                        Err(resp) => return resp.map(Into::into),
                    };
                    if let Err(err) = check_body_size(&parts.headers, limit, Some(body.len())) {
                        return self.preflight_error_response(err).map(Into::into);
                    }
                    body
                };
                return (route.handler)(Request::from_parts(parts, bytes)).await;
            }
        }
        let prepared = match self.preflight_request(&mut parts, options.nested_rpc).await {
            Ok(p) => p,
            Err(e) => return self.preflight_error_response(e).map(Into::into),
        };
        *cors = Some(prepared.cors_token());
        let bytes = if prepared.needs_body() {
            match read.await {
                Ok(b) => b,
                Err(mut resp) => {
                    self.apply_prepared_cors_headers(&prepared, &mut resp);
                    return resp.map(Into::into);
                }
            }
        } else {
            Bytes::new()
        };
        self.execute_prepared(prepared, bytes).await.map(Into::into)
    }
}
