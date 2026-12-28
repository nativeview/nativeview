//! Reusable WASI Preview 2 streaming HTTP response opening and backpressure-safe chunked
//! `OutputStream` write/flush helpers shared by [`crate::adapter::emit_response_async`] and
//! downstream streaming SSR adapters (`nativeview-ssr`).

use http::StatusCode;

use crate::error::ResponseWriteError;
use crate::exchange::{
    ResponseOutparamGuard, WasiClock, WasiFields, WasiHttpExchange, WasiOutgoingBody,
    WasiOutgoingResponse, WasiOutputStream,
};
use crate::executor::{PollRace, wait_either_pollable, wait_pollable};

/// Type alias for an exchange's outgoing body resource.
pub type ExchangeOutgoingBody<E> =
    <<E as WasiHttpExchange>::OutgoingResponse as WasiOutgoingResponse>::Body;

/// Type alias for an exchange's outgoing byte stream resource.
pub type ExchangeOutputStream<E> = <ExchangeOutgoingBody<E> as WasiOutgoingBody>::Stream;

/// Encodes `status` and `headers`, delivers the `OutgoingResponse` to `out_guard` BEFORE any body
/// bytes are written, and opens the streaming `(OutgoingBody, OutputStream)` pair.
///
/// Callers MUST drop the returned `OutputStream` (after waiting for any pending `flush()`) BEFORE
/// calling `WasiOutgoingBody::finish`.
pub fn open_streaming_response<E: WasiHttpExchange>(
    out_guard: ResponseOutparamGuard<E::ResponseOutparam>,
    exchange: &E,
    status: StatusCode,
    headers: &[(&str, &str)],
) -> Result<(ExchangeOutgoingBody<E>, ExchangeOutputStream<E>), ResponseWriteError> {
    open_fields(
        out_guard,
        exchange,
        status,
        headers.iter().map(|&(k, v)| (k, v.as_bytes())),
    )
}

/// Open a response with validated, potentially repeated binary HTTP fields.
pub fn open_response<E: WasiHttpExchange>(
    out_guard: ResponseOutparamGuard<E::ResponseOutparam>,
    exchange: &E,
    response: &http::Response<()>,
) -> Result<(ExchangeOutgoingBody<E>, ExchangeOutputStream<E>), ResponseWriteError> {
    open_fields(
        out_guard,
        exchange,
        response.status(),
        response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_bytes())),
    )
}

fn open_fields<'a, E: WasiHttpExchange>(
    out_guard: ResponseOutparamGuard<E::ResponseOutparam>,
    exchange: &E,
    status: StatusCode,
    headers: impl Iterator<Item = (&'a str, &'a [u8])>,
) -> Result<(ExchangeOutgoingBody<E>, ExchangeOutputStream<E>), ResponseWriteError> {
    let out_body = commit_fields(out_guard, exchange, status, headers)?;
    let Ok(out_stream) = out_body.write() else {
        drop(out_body);
        return Err(ResponseWriteError::StreamUnavailable);
    };
    Ok((out_body, out_stream))
}

pub(crate) fn commit_fields<'a, E: WasiHttpExchange>(
    out_guard: ResponseOutparamGuard<E::ResponseOutparam>,
    exchange: &E,
    status: StatusCode,
    headers: impl Iterator<Item = (&'a str, &'a [u8])>,
) -> Result<ExchangeOutgoingBody<E>, ResponseWriteError> {
    let fields = exchange.new_fields();
    for (name, value) in headers {
        if let Err(err) = fields.append(name, value) {
            out_guard.set_internal_error("failed to encode outgoing WASI HTTP headers");
            return Err(ResponseWriteError::HeaderError(err));
        }
    }

    let out_resp = exchange.new_outgoing_response(fields);
    let status_u16 = status.as_u16();
    if out_resp.set_status_code(status_u16).is_err() {
        out_guard.set_internal_error("invalid HTTP status code");
        return Err(ResponseWriteError::InvalidStatus(status_u16));
    }

    let Ok(out_body) = out_resp.body() else {
        out_guard.set_internal_error("outgoing WASI HTTP body unavailable");
        return Err(ResponseWriteError::BodyUnavailable);
    };

    // CRITICAL: hand response headers to the host BEFORE opening/writing any body bytes.
    out_guard.set_ok(out_resp);

    Ok(out_body)
}

/// Waits for `out_stream.flush()` to complete so the stream is never left with a pending flush.
async fn await_flush_complete<S: WasiOutputStream>(
    out_stream: &S,
) -> Result<(), ResponseWriteError> {
    out_stream.flush().map_err(ResponseWriteError::Stream)?;
    loop {
        match out_stream.check_write() {
            Ok(0) => {
                let pollable = out_stream.subscribe();
                wait_pollable(pollable)
                    .await
                    .map_err(ResponseWriteError::Executor)?;
            }
            Ok(_) => return Ok(()),
            Err(err) => return Err(ResponseWriteError::Stream(err)),
        }
    }
}

struct NoDeadlineClock;

impl WasiClock for NoDeadlineClock {
    fn now_ns(&self) -> u64 {
        0
    }

    fn subscribe_instant(&self, _instant_ns: u64) -> crate::executor::Pollable {
        unreachable!("NoDeadlineClock is never polled when deadline_ns is None")
    }
}

/// Writes `bytes` to `out_stream` respecting every WASI Preview 2 `check_write()` budget (avoiding
/// the 4 KiB trap), calls `flush()`, and waits until the flush completes.
///
/// Must be driven inside [`crate::block_on`] when the outgoing stream applies backpressure.
pub async fn write_stream_chunk_and_flush<S: WasiOutputStream>(
    out_stream: &S,
    bytes: &[u8],
) -> Result<(), ResponseWriteError> {
    write_stream_chunk_until_deadline(out_stream, bytes, &NoDeadlineClock, None)
        .await
        .map(|_| ())
}

/// Writes `bytes` to `out_stream` and flushes, racing backpressure waits against an optional
/// monotonic `deadline_ns`.
///
/// Returns `Ok(true)` once all bytes are written and flushed, or `Ok(false)` if `deadline_ns`
/// expired before the chunk could finish writing (leaving `out_stream` with no pending flush).
///
/// Must be driven inside [`crate::block_on`].
pub async fn write_stream_chunk_until_deadline<S: WasiOutputStream, C: WasiClock>(
    out_stream: &S,
    bytes: &[u8],
    clock: &C,
    deadline_ns: Option<u64>,
) -> Result<bool, ResponseWriteError> {
    if bytes.is_empty() {
        return Ok(true);
    }
    let mut offset = 0usize;
    while offset < bytes.len() {
        if let Some(deadline) = deadline_ns
            && clock.now_ns() >= deadline
        {
            return Ok(false);
        }
        let budget = out_stream
            .check_write()
            .map_err(ResponseWriteError::Stream)?;
        if budget == 0 {
            if let Some(deadline) = deadline_ns {
                if clock.now_ns() >= deadline {
                    return Ok(false);
                }
                let stream_poll = out_stream.subscribe();
                let timer_poll = clock.subscribe_instant(deadline);
                match wait_either_pollable(stream_poll, timer_poll)
                    .await
                    .map_err(ResponseWriteError::Executor)?
                {
                    PollRace::Second => return Ok(false),
                    PollRace::Both if clock.now_ns() >= deadline => return Ok(false),
                    PollRace::First | PollRace::Both => continue,
                }
            }
            let pollable = out_stream.subscribe();
            wait_pollable(pollable)
                .await
                .map_err(ResponseWriteError::Executor)?;
            continue;
        }
        let step = usize::try_from(budget)
            .unwrap_or(usize::MAX)
            .min(bytes.len() - offset);
        out_stream
            .write(&bytes[offset..offset + step])
            .map_err(ResponseWriteError::Stream)?;
        offset += step;
    }
    await_flush_complete(out_stream).await?;
    Ok(true)
}
