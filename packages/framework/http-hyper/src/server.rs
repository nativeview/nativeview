//! Hyper HTTP/1.1 + HTTP/2 server adapter and `tower_service::Service` wrapper for `nativeview-server`.

use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};
use core::time::Duration;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use crate::HttpBody;
use bytes::Bytes;
use http::{Request, Response};
use hyper::body::Body;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use nativeview_rpc::{CborCodec, CodecFormat, RpcStatus};
use nativeview_server::{AuthResolver, Server};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};

use crate::body::{BodyReadError, collect_body_limited_timeout};
use crate::linger::Lingering;
use crate::{DEFAULT_HTTP2_KEEP_ALIVE_INTERVAL, DEFAULT_HTTP2_KEEP_ALIVE_TIMEOUT};

/// Default HTTP/1.1 header read timeout protecting against slowloris connections.
pub const DEFAULT_HEADER_READ_TIMEOUT: Duration = Duration::from_secs(15);

/// Default HTTP/1.1 body read timeout protecting against slow-body / stalled-chunked attacks.
pub const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Default concurrent TCP connection limit guarding FD and task exhaustion.
pub const DEFAULT_MAX_CONNECTIONS: usize = 4096;

/// Default maximum concurrent HTTP/2 streams accepted per TCP connection.
pub const DEFAULT_HTTP2_MAX_CONCURRENT_STREAMS: u32 = 256;

/// Default graceful shutdown drain timeout waiting for in-flight connections to close.
pub const DEFAULT_GRACEFUL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

/// Default backoff after transient resource-exhaustion `accept()` errors (`EMFILE`/`ENFILE`).
pub const DEFAULT_ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(250);

/// Operational limits and timeouts for [`serve_service_with_config`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServeConfig {
    /// Maximum duration allowed to read HTTP/1.1 request headers before closing the socket.
    pub header_read_timeout: Duration,
    /// Maximum number of concurrent accepted TCP connections.
    pub max_connections: usize,
    /// Maximum time to wait for active connections to drain during graceful shutdown.
    pub graceful_shutdown_timeout: Duration,
    /// Backoff duration after resource-exhaustion `accept()` errors (`EMFILE`/`ENFILE`).
    pub accept_error_backoff: Duration,
    /// Maximum concurrent HTTP/2 streams permitted per connection (`SETTINGS_MAX_CONCURRENT_STREAMS`).
    pub http2_max_concurrent_streams: u32,
    /// Optional interval between server-initiated HTTP/2 keep-alive `PING` frames.
    pub http2_keep_alive_interval: Option<Duration>,
    /// Timeout waiting for an HTTP/2 keep-alive `PING` ACK before closing the connection.
    pub http2_keep_alive_timeout: Duration,
    /// Enables Hyper's adaptive HTTP/2 flow-control window sizing (recommended for streaming SSR).
    pub http2_adaptive_window: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            header_read_timeout: DEFAULT_HEADER_READ_TIMEOUT,
            max_connections: DEFAULT_MAX_CONNECTIONS,
            graceful_shutdown_timeout: DEFAULT_GRACEFUL_SHUTDOWN_TIMEOUT,
            accept_error_backoff: DEFAULT_ACCEPT_ERROR_BACKOFF,
            http2_max_concurrent_streams: DEFAULT_HTTP2_MAX_CONCURRENT_STREAMS,
            http2_keep_alive_interval: Some(DEFAULT_HTTP2_KEEP_ALIVE_INTERVAL),
            http2_keep_alive_timeout: DEFAULT_HTTP2_KEEP_ALIVE_TIMEOUT,
            http2_adaptive_window: true,
        }
    }
}

/// `Clone + Send + Sync + 'static` adapter wrapping [`nativeview_server::Server`] for both
/// `hyper::service::Service` and `tower_service::Service` (mountable in Axum via
/// `Router::route_service` or `Router::nest_service`).
///
/// Runs route, method, CSRF, `Content-Type`, and auth preflight BEFORE reading any body frames.
///
/// # Examples
///
/// ```rust
/// use core::time::Duration;
/// use nativeview_http_hyper::NvHyperService;
/// use nativeview_server::{AnonymousAuth, CsrfPolicy, RpcRegistry, Server, ServerConfig};
///
/// let server = Server::new(
///     (),
///     RpcRegistry::<(), ()>::builder().build(),
///     AnonymousAuth,
///     CsrfPolicy::allow_origins(["http://127.0.0.1:8080"]),
///     ServerConfig::default(),
/// );
/// let svc = NvHyperService::new(server).with_body_read_timeout(Duration::from_secs(10));
/// assert_eq!(svc.server().config().rpc_prefix, "/rpc");
/// ```
pub struct NvHyperService<S, U, A, C = CborCodec> {
    server: Server<S, U, A, C>,
    nested_rpc: bool,
    body_read_timeout: Duration,
}

impl<S, U, A, C> Clone for NvHyperService<S, U, A, C> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            server: self.server.clone(),
            nested_rpc: self.nested_rpc,
            body_read_timeout: self.body_read_timeout,
        }
    }
}

impl<S, U, A, C> NvHyperService<S, U, A, C> {
    /// Creates a top-level service matching both `<rpc_prefix>/<Procedure::NAME>` and any
    /// server-configured [`nativeview_server::FormRoute`]s.
    #[inline]
    pub fn new(server: Server<S, U, A, C>) -> Self {
        Self {
            server,
            nested_rpc: false,
            body_read_timeout: DEFAULT_BODY_READ_TIMEOUT,
        }
    }

    /// Creates a prefix-stripped RPC service designed for `axum::Router::nest_service("/rpc", ...)`
    /// where the outer router strips the `/rpc` prefix before forwarding the URI.
    #[inline]
    pub fn nested(server: Server<S, U, A, C>) -> Self {
        Self {
            server,
            nested_rpc: true,
            body_read_timeout: DEFAULT_BODY_READ_TIMEOUT,
        }
    }

    /// Overrides the per-request body read deadline (default: 30s).
    #[inline]
    pub fn with_body_read_timeout(mut self, timeout: Duration) -> Self {
        self.body_read_timeout = timeout;
        self
    }

    /// Returns a reference to the wrapped [`nativeview_server::Server`].
    #[inline]
    pub fn server(&self) -> &Server<S, U, A, C> {
        &self.server
    }
}

/// Maps a [`BodyReadError`] into a Connect-compatible JSON protocol error HTTP response (`413` /
/// `408` / `400`) and applies any validated [`nativeview_server::PreparedCors`] headers.
pub fn body_read_error_response<S, U, A, C>(
    server: &Server<S, U, A, C>,
    cors: nativeview_server::PreparedCors,
    err: BodyReadError,
) -> Response<Bytes>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + Send + Sync + 'static,
{
    let mut resp = read_error(server, err);
    server.apply_prepared_cors_token(cors, &mut resp);
    resp
}

fn read_error<S, U, A, C>(server: &Server<S, U, A, C>, err: BodyReadError) -> Response<Bytes>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: Clone + Send + Sync + 'static,
{
    match err {
        BodyReadError::TooLarge { .. } => server.protocol_error_response(
            RpcStatus::PayloadTooLarge,
            "request body exceeds configured max_body_bytes",
        ),
        BodyReadError::Timeout { .. } => {
            server.protocol_error_response(RpcStatus::RequestTimeout, "request body read timed out")
        }
        BodyReadError::Stream(msg) => {
            server.protocol_error_response(RpcStatus::InvalidArgument, &msg)
        }
    }
}

/// Zero-`unsafe` panic-isolation wrapper around an `Unpin` future (e.g. `Pin<Box<...>>`).
struct CatchUnwindFuture<F>(F);

impl<F: Future + Unpin> Future for CatchUnwindFuture<F> {
    type Output = Result<F::Output, Box<dyn std::any::Any + Send>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Pin::new(&mut self.0).poll(cx)
        })) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(val)) => Poll::Ready(Ok(val)),
            Err(payload) => Poll::Ready(Err(payload)),
        }
    }
}

async fn dispatch_streaming_request_isolated<S, U, A, C, B>(
    server: Server<S, U, A, C>,
    nested_rpc: bool,
    body_read_timeout: Duration,
    req: Request<B>,
) -> Result<Response<HttpBody>, Infallible>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{
    let server_for_panic = server.clone();
    let inner = Box::pin(dispatch_streaming_request(
        server,
        nested_rpc,
        body_read_timeout,
        req,
    ));
    match CatchUnwindFuture(inner).await {
        Ok(res) => res,
        Err(_panic_payload) => Ok(server_for_panic
            .protocol_error_response(RpcStatus::Internal, "internal server error")
            .map(HttpBody::full)),
    }
}

async fn dispatch_streaming_request<S, U, A, C, B>(
    server: Server<S, U, A, C>,
    nested_rpc: bool,
    body_read_timeout: Duration,
    req: Request<B>,
) -> Result<Response<HttpBody>, Infallible>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{
    let (parts, body) = req.into_parts();
    let read = async {
        collect_body_limited_timeout(body, server.config().max_body_bytes, body_read_timeout)
            .await
            .map_err(|err| read_error(&server, err))
    };
    Ok(server
        .dispatch_http(
            parts,
            nativeview_server::DispatchOptions {
                nested_rpc,
                supports_upgrade: true,
            },
            &mut None,
            read,
        )
        .await
        .map(HttpBody::from))
}

impl<S, U, A, C, B> hyper::service::Service<Request<B>> for NvHyperService<S, U, A, C>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn call(&self, req: Request<B>) -> Self::Future {
        Box::pin(dispatch_streaming_request_isolated(
            self.server.clone(),
            self.nested_rpc,
            self.body_read_timeout,
            req,
        ))
    }
}

impl<S, U, A, C, B> tower_service::Service<Request<B>> for NvHyperService<S, U, A, C>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    B: Body<Data = Bytes> + Unpin + Send + 'static,
    B::Error: core::fmt::Display,
{
    type Response = Response<HttpBody>;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    #[inline]
    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: Request<B>) -> Self::Future {
        Box::pin(dispatch_streaming_request_isolated(
            self.server.clone(),
            self.nested_rpc,
            self.body_read_timeout,
            req,
        ))
    }
}

/// Classifies `TcpListener::accept` errors: per-connection resets can be retried immediately,
/// while resource-exhaustion errors (`EMFILE`/`ENFILE`) require a short backoff so the server
/// never crashes on a transient accept spike.
pub fn is_transient_connection_accept_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

/// Serves any `hyper::service::Service` (including streaming response bodies) over BOTH HTTP/1.1
/// and HTTP/2 (`hyper_util::server::conn::auto::Builder`) until `shutdown` resolves, then
/// gracefully drains active connections up to `config.graceful_shutdown_timeout`.
///
/// Every connection gets a clone of `service`. A service that needs the address of the other end
/// is made per connection by [`serve_connections_with_config`].
pub async fn serve_service_with_config<Svc, ResBody, F>(
    listener: TcpListener,
    service: Svc,
    config: ServeConfig,
    shutdown: F,
) -> io::Result<()>
where
    ResBody: Body + Send + 'static,
    ResBody::Data: Send,
    ResBody::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    Svc: hyper::service::Service<
            Request<hyper::body::Incoming>,
            Response = Response<ResBody>,
            Error = Infallible,
        > + Clone
        + Send
        + 'static,
    Svc::Future: Send + 'static,
    F: Future<Output = ()>,
{
    serve_connections_with_config(listener, move |_| service.clone(), config, shutdown).await
}

/// Like [`serve_service_with_config`], with a service made for each accepted connection from the
/// address of its other end, for limits, logs, and access rules that depend on who connects.
///
/// Behind a reverse proxy that is the address of the proxy. A forwarded address in a header can be
/// written by any client: believe it only on a connection that comes from the proxy itself.
///
/// A service may answer before it has read the body. The connection then drops the rest of the body
/// for up to 30 seconds (5 without a byte), so that the answer arrives and not a reset.
pub async fn serve_connections_with_config<M, Svc, ResBody, F>(
    listener: TcpListener,
    mut service_for: M,
    config: ServeConfig,
    shutdown: F,
) -> io::Result<()>
where
    ResBody: Body + Send + 'static,
    ResBody::Data: Send,
    ResBody::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    Svc: hyper::service::Service<
            Request<hyper::body::Incoming>,
            Response = Response<ResBody>,
            Error = Infallible,
        > + Send
        + 'static,
    M: FnMut(SocketAddr) -> Svc,
    Svc::Future: Send + 'static,
    F: Future<Output = ()>,
{
    let permits = Arc::new(Semaphore::new(config.max_connections.max(1)));
    let graceful = GracefulShutdown::new();
    let (stop, stopping) = watch::channel(false);
    tokio::pin!(shutdown);

    loop {
        let permit = tokio::select! {
            _ = &mut shutdown => break,
            res = Arc::clone(&permits).acquire_owned() => match res {
                Ok(p) => p,
                Err(_) => break,
            },
        };

        let accepted = tokio::select! {
            _ = &mut shutdown => {
                drop(permit);
                break;
            }
            res = listener.accept() => res,
        };

        let (stream, peer) = match accepted {
            Ok(pair) => pair,
            Err(err) => {
                drop(permit);
                if is_transient_connection_accept_error(&err) {
                    continue;
                }
                tokio::select! {
                    _ = &mut shutdown => break,
                    _ = tokio::time::sleep(config.accept_error_backoff) => continue,
                }
            }
        };

        let _ = stream.set_nodelay(true);
        let io = TokioIo::new(Lingering::new(stream, stopping.clone()));
        let svc = service_for(peer);
        let watcher = graceful.watcher();

        tokio::spawn(async move {
            let _permit = permit;
            let mut builder = auto::Builder::new(TokioExecutor::new());
            builder
                .http1()
                .timer(TokioTimer::new())
                .header_read_timeout(config.header_read_timeout);
            builder
                .http2()
                .timer(TokioTimer::new())
                .adaptive_window(config.http2_adaptive_window)
                .max_concurrent_streams(config.http2_max_concurrent_streams.max(1))
                .keep_alive_interval(config.http2_keep_alive_interval)
                .keep_alive_timeout(config.http2_keep_alive_timeout);
            let conn = builder.serve_connection_with_upgrades(io, svc);
            let _ = watcher.watch(conn).await;
        });
    }

    let _ = stop.send(true);
    let _ = tokio::time::timeout(config.graceful_shutdown_timeout, graceful.shutdown()).await;
    Ok(())
}

/// Serves any `hyper::service::Service` over HTTP/1.1 + HTTP/2 with [`ServeConfig::default`] until
/// `shutdown` resolves, then gracefully drains active connections.
pub async fn serve_service_with_shutdown<Svc, ResBody, F>(
    listener: TcpListener,
    service: Svc,
    shutdown: F,
) -> io::Result<()>
where
    ResBody: Body + Send + 'static,
    ResBody::Data: Send,
    ResBody::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    Svc: hyper::service::Service<
            Request<hyper::body::Incoming>,
            Response = Response<ResBody>,
            Error = Infallible,
        > + Clone
        + Send
        + 'static,
    Svc::Future: Send + 'static,
    F: Future<Output = ()>,
{
    serve_service_with_config(listener, service, ServeConfig::default(), shutdown).await
}

/// Convenience wrapper serving [`NvHyperService`] directly on `listener` until `shutdown`.
pub async fn serve_rpc_with_shutdown<S, U, A, C, F>(
    listener: TcpListener,
    server: Server<S, U, A, C>,
    shutdown: F,
) -> io::Result<()>
where
    S: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    F: Future<Output = ()>,
{
    serve_service_with_shutdown(listener, NvHyperService::new(server), shutdown).await
}

/// Complete an HTTP/1.1 WebSocket handshake and run the supplied protocol handler on
/// the upgraded connection. Authenticate the request before calling this hook.
/// Malformed or duplicate handshake fields and transports without upgrade support fail closed.
pub fn websocket_upgrade<F>(
    mut request: Request<Bytes>,
    handler: impl FnOnce(TokioIo<hyper::upgrade::Upgraded>) -> F + Send + 'static,
) -> Result<Response<Bytes>, http::StatusCode>
where
    F: Future<Output = ()> + Send + 'static,
{
    use http::StatusCode;
    if request.version() != http::Version::HTTP_11
        || ["sec-websocket-key", "sec-websocket-version", "upgrade"]
            .iter()
            .any(|&name| request.headers().get_all(name).iter().count() != 1)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    // Connection is a list field. Tungstenite checks only its first line.
    let mut upgrade_token = false;
    for line in request.headers().get_all(http::header::CONNECTION) {
        let line = line.to_str().map_err(|_| StatusCode::BAD_REQUEST)?;
        upgrade_token |= line
            .split(',')
            .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
    }
    if !upgrade_token {
        return Err(StatusCode::BAD_REQUEST);
    }
    request.headers_mut().insert(
        http::header::CONNECTION,
        http::HeaderValue::from_static("Upgrade"),
    );
    let response = tungstenite::handshake::server::create_response_with_body(&request, Bytes::new)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let upgrade = request
        .extensions_mut()
        .remove::<hyper::upgrade::OnUpgrade>()
        .ok_or(StatusCode::NOT_IMPLEMENTED)?;
    tokio::spawn(async move {
        if let Ok(socket) = upgrade.await {
            handler(TokioIo::new(socket)).await;
        }
    });
    Ok(response)
}
