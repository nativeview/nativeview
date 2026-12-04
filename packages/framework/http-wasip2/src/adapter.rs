//! Core WASI Preview 2 HTTP <-> `nativeview-server` adapter routines:
//! request metadata translation, zero-body-read preflight, bounded streaming body read,
//! safe chunked outgoing response writes, and `wasi:io/poll`-driven entrypoints.

use core::time::Duration;

use bytes::Bytes;
use http::header::{HeaderName, HeaderValue};
use http::uri::{Authority, PathAndQuery, Scheme};
use http::{HeaderMap, Method, Request, Response, Uri};
use nativeview_rpc::{CodecFormat, MaybeSend, MaybeSync, RpcStatus};
use nativeview_server::{protocol_error_response, AuthResolver, PreparedCors, Server};

use crate::config::WasiHttpConfig;
use crate::error::{BodyReadError, RequestTranslationError, ResponseWriteError};
use crate::exchange::{
    ResponseOutparamGuard, WasiClock, WasiFields, WasiHttpExchange, WasiIncomingBody,
    WasiInputStream, WasiMethod, WasiOutgoingBody, WasiOutgoingResponse, WasiOutputStream,
    WasiScheme, WasiStreamError,
};
use crate::executor::{
    block_on_with_self_wake_limit, wait_either_pollable, wait_pollable, PollRace,
};

/// Converts a [`WasiMethod`] into an `http::Method` (zero-allocation for standard methods).
#[inline]
pub fn wasi_method_to_http(method: WasiMethod) -> Result<Method, RequestTranslationError> {
    match method {
        WasiMethod::Standard(m) => Ok(m),
        WasiMethod::Other(raw) => {
            Method::from_bytes(raw.as_bytes()).map_err(|_| RequestTranslationError::InvalidMethod)
        }
    }
}

/// Validates and translates incoming WASI headers into `headers` using `HeaderMap::append`
/// (NEVER `insert`), preserving duplicate security headers (`Authorization`, `Origin`,
/// `Sec-Fetch-Site`, `Content-Type`, `Cookie`) and enforcing `max_header_count`/`max_header_bytes`.
pub fn translate_headers_into<E: WasiHttpExchange>(
    exchange: &E,
    config: &WasiHttpConfig,
    headers: &mut HeaderMap,
) -> Result<(), RequestTranslationError> {
    let mut count = 0usize;
    let mut total_bytes = 0usize;
    exchange.visit_headers(|raw_name, raw_value| {
        count = count.saturating_add(1);
        if count > config.max_header_count {
            return Err(RequestTranslationError::TooManyHeaders);
        }
        total_bytes = total_bytes
            .saturating_add(raw_name.len())
            .saturating_add(raw_value.len());
        if total_bytes > config.max_header_bytes {
            return Err(RequestTranslationError::HeadersTooLarge);
        }
        let name = HeaderName::from_bytes(raw_name.as_bytes())
            .map_err(|_| RequestTranslationError::InvalidHeaderName)?;
        let value = HeaderValue::from_bytes(raw_value)
            .map_err(|_| RequestTranslationError::InvalidHeaderValue)?;
        headers.append(name, value);
        Ok(())
    })
}

/// Builds a validated `http::Uri` from WASI `scheme`, `authority`, and `path_with_query`.
///
/// Validates `scheme`, `authority`, and total URI length with saturating arithmetic; RFC 9110
/// asterisk-form (`OPTIONS *`) is emitted as path-only `"*"` since `http::Uri` rejects combining
/// scheme/authority with `"*"`.
pub fn build_request_uri(
    scheme: Option<WasiScheme>,
    authority: Option<String>,
    path_with_query: Option<String>,
    max_uri_bytes: usize,
) -> Result<Uri, RequestTranslationError> {
    let pq_raw = match path_with_query {
        Some(pq) => pq,
        None => "/".to_owned(),
    };
    if pq_raw.is_empty() {
        return Err(RequestTranslationError::InvalidUri);
    }
    if pq_raw.len() > max_uri_bytes {
        return Err(RequestTranslationError::UriTooLong);
    }
    if !(pq_raw.starts_with('/') || pq_raw == "*") {
        return Err(RequestTranslationError::InvalidUri);
    }
    let pq = PathAndQuery::try_from(pq_raw.as_str())
        .map_err(|_| RequestTranslationError::InvalidUri)?;

    let parsed_scheme = match scheme {
        None => None,
        Some(WasiScheme::Http) => Some(Scheme::HTTP),
        Some(WasiScheme::Https) => Some(Scheme::HTTPS),
        Some(WasiScheme::Other(raw)) => {
            if raw.len() > max_uri_bytes {
                return Err(RequestTranslationError::UriTooLong);
            }
            Some(
                Scheme::try_from(raw.as_str())
                    .map_err(|_| RequestTranslationError::InvalidScheme)?,
            )
        }
    };

    let parsed_authority = match authority {
        None => None,
        Some(raw) => {
            if raw.len() > max_uri_bytes {
                return Err(RequestTranslationError::UriTooLong);
            }
            Some(
                Authority::try_from(raw.as_str())
                    .map_err(|_| RequestTranslationError::InvalidAuthority)?,
            )
        }
    };

    if let (Some(sc), Some(auth)) = (parsed_scheme, parsed_authority) {
        let total_len = sc
            .as_str()
            .len()
            .saturating_add(3)
            .saturating_add(auth.as_str().len())
            .saturating_add(pq.as_str().len());
        if total_len > max_uri_bytes {
            return Err(RequestTranslationError::UriTooLong);
        }
        if pq.as_str() == "*" {
            return Uri::builder()
                .path_and_query(pq)
                .build()
                .map_err(|_| RequestTranslationError::InvalidUri);
        }
        Uri::builder()
            .scheme(sc)
            .authority(auth)
            .path_and_query(pq)
            .build()
            .map_err(|_| RequestTranslationError::InvalidUri)
    } else {
        Uri::builder()
            .path_and_query(pq)
            .build()
            .map_err(|_| RequestTranslationError::InvalidUri)
    }
}

/// Translates incoming WASI request metadata into `http::request::Parts` without consuming the
/// incoming request body.
pub fn translate_request_parts<E: WasiHttpExchange>(
    exchange: &E,
    config: &WasiHttpConfig,
) -> Result<http::request::Parts, RequestTranslationError> {
    let method = wasi_method_to_http(exchange.method())?;
    let uri = build_request_uri(
        exchange.scheme(),
        exchange.authority(),
        exchange.path_with_query(),
        config.max_uri_bytes,
    )?;

    let (mut parts, ()) = Request::new(()).into_parts();
    parts.method = method;
    parts.uri = uri;
    translate_headers_into(exchange, config, &mut parts.headers)?;
    Ok(parts)
}

/// Streams a WASI `IncomingBody` up to `max_body_bytes` (reading at most `max_body_bytes + 1`
/// bytes) with an optional `monotonic-clock` deadline, strictly dropping the child `InputStream`
/// (and any `Pollable`) before calling `IncomingBody::finish(body)`.
///
/// Must be driven inside [`crate::block_on`] when the stream suspends.
pub async fn read_bounded_body<B: WasiIncomingBody, C: WasiClock>(
    body: B,
    clock: &C,
    max_body_bytes: usize,
    read_chunk_bytes: usize,
    timeout: Option<Duration>,
) -> Result<Bytes, BodyReadError> {
    let Ok(stream) = body.stream() else {
        drop(body);
        return Err(BodyReadError::StreamUnavailable);
    };

    let deadline_ns = timeout.map(|dur| {
        let delta = u64::try_from(dur.as_nanos()).unwrap_or(u64::MAX);
        clock.now_ns().saturating_add(delta)
    });
    let chunk_cap = read_chunk_bytes.max(1);
    let limit_plus_one = max_body_bytes.saturating_add(1);

    let mut buf: Option<Vec<u8>> = None;
    let mut total_len = 0usize;

    loop {
        if let Some(deadline) = deadline_ns
            && clock.now_ns() >= deadline
        {
            drop(stream);
            drop(body);
            return Err(BodyReadError::Timeout);
        }

        let remaining_budget = limit_plus_one.saturating_sub(total_len);
        let ask = remaining_budget.min(chunk_cap).max(1) as u64;

        match stream.read(ask) {
            Ok(chunk) if !chunk.is_empty() => {
                let next_total = total_len.saturating_add(chunk.len());
                if next_total > max_body_bytes {
                    drop(stream);
                    drop(body);
                    return Err(BodyReadError::TooLarge {
                        limit: max_body_bytes,
                    });
                }
                total_len = next_total;
                match &mut buf {
                    None => buf = Some(chunk),
                    Some(acc) => acc.extend_from_slice(&chunk),
                }
            }
            Ok(_) => {
                if let Some(deadline) = deadline_ns {
                    if clock.now_ns() >= deadline {
                        drop(stream);
                        drop(body);
                        return Err(BodyReadError::Timeout);
                    }
                    let stream_poll = stream.subscribe();
                    let timer_poll = clock.subscribe_instant(deadline);
                    match wait_either_pollable(stream_poll, timer_poll).await {
                        Ok(PollRace::Second) => {
                            drop(stream);
                            drop(body);
                            return Err(BodyReadError::Timeout);
                        }
                        Ok(PollRace::Both) if clock.now_ns() >= deadline => {
                            drop(stream);
                            drop(body);
                            return Err(BodyReadError::Timeout);
                        }
                        Ok(PollRace::First | PollRace::Both) => {}
                        Err(err) => {
                            drop(stream);
                            drop(body);
                            return Err(BodyReadError::Executor(err));
                        }
                    }
                } else {
                    let pollable = stream.subscribe();
                    if let Err(err) = wait_pollable(pollable).await {
                        drop(stream);
                        drop(body);
                        return Err(BodyReadError::Executor(err));
                    }
                }
            }
            Err(WasiStreamError::Closed) => {
                // Strictly drop child `InputStream` BEFORE finalizing `IncomingBody`.
                drop(stream);
                body.finish();
                return Ok(buf.map_or_else(Bytes::new, Bytes::from));
            }
            Err(err @ WasiStreamError::LastOperationFailed(_)) => {
                drop(stream);
                drop(body);
                return Err(BodyReadError::Stream(err));
            }
        }
    }
}

/// Emits an `http::Response<Bytes>` onto `out_guard` following every WASI Preview 2 safety
/// invariant:
/// 1. Encodes all headers via `Fields::append` (preserving duplicates such as multiple `Set-Cookie`).
/// 2. Calls `ResponseOutparam::set` BEFORE writing any body bytes (avoids host backpressure deadlock).
/// 3. Chunks writes via `check_write()` + `write()` + `subscribe()` (avoids the 4 KiB trap).
/// 4. Flushes and waits for flush completion before strictly dropping `OutputStream` and calling
///    `OutgoingBody::finish(body, None)`.
///
/// Must be driven inside [`crate::block_on`] when the outgoing stream applies backpressure.
pub async fn emit_response_async<E: WasiHttpExchange>(
    out_guard: ResponseOutparamGuard<E::ResponseOutparam>,
    exchange: &E,
    response: Response<Bytes>,
) -> Result<(), ResponseWriteError> {
    let (parts, body_bytes) = response.into_parts();
    let fields = exchange.new_fields();
    for (name, value) in parts.headers.iter() {
        if let Err(err) = fields.append(name.as_str(), value.as_bytes()) {
            out_guard.set_internal_error("failed to encode outgoing WASI HTTP headers");
            return Err(ResponseWriteError::HeaderError(err));
        }
    }

    let out_resp = exchange.new_outgoing_response(fields);
    let status_u16 = parts.status.as_u16();
    if out_resp.set_status_code(status_u16).is_err() {
        out_guard.set_internal_error("invalid HTTP status code");
        return Err(ResponseWriteError::InvalidStatus(status_u16));
    }

    let Ok(out_body) = out_resp.body() else {
        out_guard.set_internal_error("outgoing WASI HTTP body unavailable");
        return Err(ResponseWriteError::BodyUnavailable);
    };

    // CRITICAL: hand response headers to the host BEFORE writing any body bytes.
    out_guard.set_ok(out_resp);

    if body_bytes.is_empty() {
        return out_body.finish().map_err(ResponseWriteError::Finish);
    }

    let Ok(out_stream) = out_body.write() else {
        drop(out_body);
        return Err(ResponseWriteError::StreamUnavailable);
    };

    let mut offset = 0usize;
    while offset < body_bytes.len() {
        let budget = match out_stream.check_write() {
            Ok(n) => n,
            Err(err) => {
                drop(out_stream);
                drop(out_body);
                return Err(ResponseWriteError::Stream(err));
            }
        };
        if budget == 0 {
            let pollable = out_stream.subscribe();
            if let Err(err) = wait_pollable(pollable).await {
                drop(out_stream);
                drop(out_body);
                return Err(ResponseWriteError::Executor(err));
            }
            continue;
        }
        let step = usize::try_from(budget)
            .unwrap_or(usize::MAX)
            .min(body_bytes.len() - offset);
        if let Err(err) = out_stream.write(&body_bytes[offset..offset + step]) {
            drop(out_stream);
            drop(out_body);
            return Err(ResponseWriteError::Stream(err));
        }
        offset += step;
    }

    if let Err(err) = out_stream.flush() {
        drop(out_stream);
        drop(out_body);
        return Err(ResponseWriteError::Stream(err));
    }

    loop {
        match out_stream.check_write() {
            Ok(0) => {
                let pollable = out_stream.subscribe();
                if let Err(err) = wait_pollable(pollable).await {
                    drop(out_stream);
                    drop(out_body);
                    return Err(ResponseWriteError::Executor(err));
                }
            }
            Ok(_) => break,
            Err(err) => {
                drop(out_stream);
                drop(out_body);
                return Err(ResponseWriteError::Stream(err));
            }
        }
    }

    // CRITICAL: strictly drop child `OutputStream` BEFORE calling `OutgoingBody::finish`.
    drop(out_stream);
    out_body.finish().map_err(ResponseWriteError::Finish)
}

async fn run_request_to_response_tracked<S, U, A, C, E>(
    server: &Server<S, U, A, C>,
    exchange: &mut E,
    config: WasiHttpConfig,
    prepared_cors_out: &mut Option<PreparedCors>,
) -> Response<Bytes>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    E: WasiHttpExchange,
{
    let mut parts = match translate_request_parts(exchange, &config) {
        Ok(p) => p,
        Err(err) => return err.to_http_response(),
    };

    let prepared = match server.preflight_request(&mut parts, config.nested_rpc).await {
        Ok(p) => p,
        Err(err) => return server.preflight_error_response(err),
    };
    *prepared_cors_out = Some(prepared.cors_token());

    let body_bytes = if prepared.needs_body() {
        let Ok(incoming_body) = exchange.consume_body() else {
            let mut resp = protocol_error_response(
                RpcStatus::Internal,
                "incoming WASI request body could not be consumed",
            );
            server.apply_prepared_cors_headers(&prepared, &mut resp);
            return resp;
        };
        let max_body_bytes = server.config().max_body_bytes;
        match read_bounded_body(
            incoming_body,
            exchange.clock(),
            max_body_bytes,
            config.read_chunk_bytes,
            config.body_read_timeout,
        )
        .await
        {
            Ok(bytes) => bytes,
            Err(BodyReadError::TooLarge { .. }) => {
                let mut resp = protocol_error_response(
                    RpcStatus::PayloadTooLarge,
                    "request body exceeds configured max_body_bytes",
                );
                server.apply_prepared_cors_headers(&prepared, &mut resp);
                return resp;
            }
            Err(BodyReadError::Timeout) => {
                let mut resp = protocol_error_response(
                    RpcStatus::RequestTimeout,
                    "request body read timed out",
                );
                server.apply_prepared_cors_headers(&prepared, &mut resp);
                return resp;
            }
            Err(BodyReadError::Stream(_)) => {
                let mut resp = protocol_error_response(
                    RpcStatus::InvalidArgument,
                    "incoming request body stream failed",
                );
                server.apply_prepared_cors_headers(&prepared, &mut resp);
                return resp;
            }
            Err(BodyReadError::StreamUnavailable) => {
                let mut resp = protocol_error_response(
                    RpcStatus::Internal,
                    "incoming WASI request body stream is unavailable",
                );
                server.apply_prepared_cors_headers(&prepared, &mut resp);
                return resp;
            }
            Err(BodyReadError::Executor(err)) => {
                let mut resp = protocol_error_response(RpcStatus::Internal, err.as_str());
                server.apply_prepared_cors_headers(&prepared, &mut resp);
                return resp;
            }
        }
    } else {
        Bytes::new()
    };

    server.execute_prepared(prepared, body_bytes).await
}

/// Runs request translation, zero-body-read `Server::preflight_request`, bounded streaming body
/// collection, and `Server::execute_prepared`, producing an `http::Response<Bytes>`.
///
/// Must be driven inside [`crate::block_on`] when body reads or handlers await WASI `Pollable`s.
pub async fn run_request_to_response<S, U, A, C, E>(
    server: &Server<S, U, A, C>,
    exchange: &mut E,
    config: WasiHttpConfig,
) -> Response<Bytes>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    E: WasiHttpExchange,
{
    let mut _cors = None;
    run_request_to_response_tracked(server, exchange, config, &mut _cors).await
}

/// Composable async WASI HTTP entrypoint over any [`WasiHttpExchange`] designed to be driven by
/// [`crate::block_on`] (for example, inside custom async middleware wrapped by `block_on`).
///
/// Streaming reads and writes never block inside `Future::poll`; polling this future outside an
/// active `nativeview_http_wasip2::block_on` reactor returns [`ResponseWriteError::Executor`] / HTTP `500`
/// with [`crate::ExecutorError::NoActiveReactor`] instead of blocking.
pub async fn handle_exchange_async<S, U, A, C, E>(
    server: &Server<S, U, A, C>,
    mut exchange: E,
    config: WasiHttpConfig,
) -> Result<(), ResponseWriteError>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    E: WasiHttpExchange,
{
    let Some(outparam) = exchange.take_response_outparam() else {
        return Err(ResponseWriteError::OutparamMissing);
    };
    let out_guard = ResponseOutparamGuard::new(outparam);
    let response = run_request_to_response(server, &mut exchange, config).await;
    emit_response_async(out_guard, &exchange, response).await
}

/// Synchronous `Guest::handle`-compatible entrypoint backed by [`crate::block_on`].
///
/// If an async handler stalls without registering a WASI `Pollable`, fails closed by emitting a
/// valid HTTP `500 Internal Server Error` protocol response via `ResponseOutparam`, preserving any
/// already-prepared CORS headers from preflight.
pub fn handle_exchange<S, U, A, C, E>(
    server: &Server<S, U, A, C>,
    mut exchange: E,
    config: WasiHttpConfig,
) -> Result<(), ResponseWriteError>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
    E: WasiHttpExchange,
{
    let Some(outparam) = exchange.take_response_outparam() else {
        return Err(ResponseWriteError::OutparamMissing);
    };
    let out_guard = ResponseOutparamGuard::new(outparam);
    let mut prepared_cors = None;
    let response = match block_on_with_self_wake_limit(
        run_request_to_response_tracked(server, &mut exchange, config, &mut prepared_cors),
        config.max_self_wakes,
    ) {
        Ok(resp) => resp,
        Err(err) => {
            let mut resp = protocol_error_response(RpcStatus::Internal, err.as_str());
            if let Some(cors) = prepared_cors {
                server.apply_prepared_cors_token(cors, &mut resp);
            }
            resp
        }
    };
    block_on_with_self_wake_limit(
        emit_response_async(out_guard, &exchange, response),
        config.max_self_wakes,
    )
    .map_err(ResponseWriteError::Executor)?
}

/// Composable async entrypoint accepting raw `wasip2::http::types::{IncomingRequest, ResponseOutparam}`,
/// intended to be driven by [`crate::block_on`].
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub async fn handle_wasi_request_async<S, U, A, C>(
    server: &Server<S, U, A, C>,
    request: wasip2::http::types::IncomingRequest,
    response_out: wasip2::http::types::ResponseOutparam,
    config: WasiHttpConfig,
) -> Result<(), ResponseWriteError>
where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    let exchange = crate::wasi_impl::RealWasiExchange::new(request, response_out);
    handle_exchange_async(server, exchange, config).await
}

/// Synchronous `wasip2::exports::http::incoming_handler::Guest::handle` entrypoint backed by
/// [`crate::block_on`]. Always delivers an HTTP response on `response_out`.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub fn handle_wasi_request<S, U, A, C>(
    server: &Server<S, U, A, C>,
    request: wasip2::http::types::IncomingRequest,
    response_out: wasip2::http::types::ResponseOutparam,
    config: WasiHttpConfig,
) where
    S: Clone + MaybeSend + MaybeSync + 'static,
    U: Clone + MaybeSend + MaybeSync + 'static,
    A: AuthResolver<S, U>,
    C: CodecFormat,
{
    let exchange = crate::wasi_impl::RealWasiExchange::new(request, response_out);
    let _ = handle_exchange(server, exchange, config);
}
