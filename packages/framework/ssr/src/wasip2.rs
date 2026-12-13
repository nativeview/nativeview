//! WASI Preview 2 (`wasm32-wasip2`) edge streaming SSR adapter driving [`PreparedSsr`] directly on
//! [`nativeview_http_wasip2`]'s single-threaded `wasi:io/poll` reactor without `tokio` or `hyper`.
//!
//! Preserves every `nativeview-ssr` invariant on edge/serverless runtimes:
//! - **Adaptive Light-DOM fast path**: buffered HTML5 `200 OK` when zero slots suspend.
//! - **Out-of-order Declarative Shadow DOM streaming**: flushes the DSD shell + `seq=0` `NV0Q` v2
//!   payload immediately, then streams `<div slot>` + per-slot `NV0Q` + `StateSlab` chunks as async
//!   resources and `QueryClient` fetches resolve via `wasi:io/poll`.
//! - **Deadlines, keepalives, and client-disconnect cancellation**: honors `StreamPlan::total_deadline`
//!   and `keepalive_interval` using `WasiClock`, and drops the `ReactiveSurface` immediately when
//!   the outgoing stream closes or errors.

use core::fmt;
use core::future::{poll_fn, Future};
use core::pin::pin;
use core::task::Poll;
use core::time::Duration;

use nativeview_backend_web::{streaming_http_headers, NV_STREAM_KEEPALIVE_COMMENT};
use nativeview_http_wasip2::{
    block_on, open_streaming_response, wait_pollable, write_stream_chunk_and_flush,
    write_stream_chunk_until_deadline, ExecutorError, ResponseOutparamGuard, ResponseWriteError,
    WasiClock, WasiHttpExchange, WasiOutgoingBody,
};
use nativeview_query_view::ErasedQueryClient;
use nativeview_view::ReactiveSurface;

use crate::options::{SsrPageOptions, StreamPlan, FAST_PATH_HTTP_HEADERS};
use crate::reactive::stream_core::{PreparedSsr, SsrStreamState, FINAL_TRAILER_GRACE};
use crate::SsrError;

/// Error produced by the WASI Preview 2 streaming SSR adapter.
#[derive(Debug)]
pub enum SsrWasiError {
    /// Pre-headers rendering, DSD placement hygiene, or `NV0Q` dehydration error.
    Ssr(SsrError),
    /// Outgoing WASI HTTP response header/body write error (including client disconnect).
    Write(ResponseWriteError),
    /// Single-threaded `wasi:io/poll` reactor error (`StalledFuture`, `ReentrantBlockOn`, etc.).
    Executor(ExecutorError),
}

impl fmt::Display for SsrWasiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ssr(err) => write!(f, "WASI SSR error: {err}"),
            Self::Write(err) => write!(f, "WASI SSR response write error: {err}"),
            Self::Executor(err) => write!(f, "WASI SSR reactor error: {err}"),
        }
    }
}

impl std::error::Error for SsrWasiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ssr(err) => Some(err),
            Self::Write(err) => Some(err),
            Self::Executor(err) => Some(err),
        }
    }
}

impl From<SsrError> for SsrWasiError {
    #[inline]
    fn from(err: SsrError) -> Self {
        Self::Ssr(err)
    }
}

impl From<ResponseWriteError> for SsrWasiError {
    #[inline]
    fn from(err: ResponseWriteError) -> Self {
        Self::Write(err)
    }
}

impl From<ExecutorError> for SsrWasiError {
    #[inline]
    fn from(err: ExecutorError) -> Self {
        Self::Executor(err)
    }
}

#[inline]
fn duration_to_ns(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

enum NextStreamEvent {
    Deadline,
    Keepalive,
    Work,
    ReactorErr(ExecutorError),
}

async fn wait_next_event<C: WasiClock>(
    state: &SsrStreamState,
    clock: &C,
    deadline_ns: u64,
    next_keepalive_ns: Option<u64>,
) -> NextStreamEvent {
    if clock.now_ns() >= deadline_ns {
        return NextStreamEvent::Deadline;
    }
    let (timer_ns, is_keepalive) = match next_keepalive_ns {
        Some(ka) if ka < deadline_ns => (ka, true),
        _ => (deadline_ns, false),
    };
    let mut timer_fut = pin!(wait_pollable(clock.subscribe_instant(timer_ns)));
    let mut work_fut = pin!(state.wait_for_work());

    poll_fn(|cx| {
        if clock.now_ns() >= deadline_ns {
            return Poll::Ready(NextStreamEvent::Deadline);
        }
        match timer_fut.as_mut().poll(cx) {
            Poll::Ready(Ok(())) => {
                if is_keepalive && clock.now_ns() < deadline_ns {
                    return Poll::Ready(NextStreamEvent::Keepalive);
                }
                return Poll::Ready(NextStreamEvent::Deadline);
            }
            Poll::Ready(Err(err)) => return Poll::Ready(NextStreamEvent::ReactorErr(err)),
            Poll::Pending => {}
        }
        if work_fut.as_mut().poll(cx).is_ready() {
            return Poll::Ready(NextStreamEvent::Work);
        }
        Poll::Pending
    })
    .await
}

async fn emit_prepared_ssr_async<E: WasiHttpExchange>(
    exchange: &mut E,
    plan: StreamPlan,
    prepared: Result<PreparedSsr, SsrError>,
) -> Result<(), SsrWasiError> {
    let Some(raw_out) = exchange.take_response_outparam() else {
        return Err(SsrWasiError::Write(ResponseWriteError::StreamUnavailable));
    };
    let out_guard = ResponseOutparamGuard::new(raw_out);

    let prepared = match prepared {
        Ok(p) => p,
        Err(err) => {
            out_guard.set_internal_error("SSR pre-headers render failed");
            return Err(SsrWasiError::Ssr(err));
        }
    };

    match prepared {
        PreparedSsr::FastPath {
            status,
            link_header,
            body,
        } => {
            let mut headers = FAST_PATH_HTTP_HEADERS.to_vec();
            if let Some(link) = link_header.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                headers.push(("Link", link));
            }
            let (out_body, out_stream) =
                open_streaming_response(out_guard, exchange, status, &headers)?;
            if let Err(err) = write_stream_chunk_and_flush(&out_stream, &body).await {
                drop(out_stream);
                drop(out_body);
                return Err(SsrWasiError::Write(err));
            }
            drop(out_stream);
            out_body
                .finish()
                .map_err(|e| SsrWasiError::Write(ResponseWriteError::Finish(e)))
        }
        PreparedSsr::Streaming(mut state) => {
            let base_headers = streaming_http_headers();
            let mut headers: Vec<(&str, &str)> = base_headers.to_vec();
            if let Some(link) = state.link_header().map(str::trim).filter(|s| !s.is_empty()) {
                headers.push(("Link", link));
            }
            let (out_body, out_stream) =
                open_streaming_response(out_guard, exchange, state.status(), &headers)?;

            let initial = state.take_initial_bytes();
            if let Err(err) = write_stream_chunk_and_flush(&out_stream, &initial).await {
                drop(out_stream);
                drop(out_body);
                return Err(SsrWasiError::Write(err));
            }

            let clock = exchange.clock();
            let start_ns = clock.now_ns();
            let deadline_ns = start_ns.saturating_add(duration_to_ns(plan.total_deadline));
            let keepalive_step_ns = (!plan.keepalive_interval.is_zero())
                .then(|| duration_to_ns(plan.keepalive_interval));
            let mut next_keepalive_ns = keepalive_step_ns.map(|d| start_ns.saturating_add(d));

            let mut aborted_err: Option<SsrWasiError> = None;

            while !state.is_done() {
                match wait_next_event(&state, clock, deadline_ns, next_keepalive_ns).await {
                    NextStreamEvent::Deadline => break,
                    NextStreamEvent::ReactorErr(err) => {
                        aborted_err = Some(SsrWasiError::Executor(err));
                        break;
                    }
                    NextStreamEvent::Keepalive => {
                        match write_stream_chunk_until_deadline(
                            &out_stream,
                            NV_STREAM_KEEPALIVE_COMMENT.as_bytes(),
                            clock,
                            Some(deadline_ns),
                        )
                        .await
                        {
                            Ok(true) => {
                                next_keepalive_ns =
                                    keepalive_step_ns.map(|d| clock.now_ns().saturating_add(d));
                            }
                            Ok(false) => break,
                            Err(err) => {
                                aborted_err = Some(SsrWasiError::Write(err));
                                break;
                            }
                        }
                    }
                    NextStreamEvent::Work => {
                        if state.flush_quiescent().is_err() {
                            break;
                        }
                        let mut should_break = false;
                        loop {
                            match state.next_ready_chunk() {
                                Ok(Some(chunk)) => {
                                    match write_stream_chunk_until_deadline(
                                        &out_stream,
                                        &chunk.bytes,
                                        clock,
                                        Some(deadline_ns),
                                    )
                                    .await
                                    {
                                        Ok(true) => state.ack_chunk(chunk.snapshot),
                                        Ok(false) => {
                                            should_break = true;
                                            break;
                                        }
                                        Err(err) => {
                                            aborted_err = Some(SsrWasiError::Write(err));
                                            should_break = true;
                                            break;
                                        }
                                    }
                                }
                                Ok(None) => break,
                                Err(_) => {
                                    should_break = true;
                                    break;
                                }
                            }
                        }
                        if should_break {
                            break;
                        }
                    }
                }
            }

            if let Some(err) = aborted_err {
                drop(out_stream);
                drop(out_body);
                return Err(err);
            }

            if let Some(trailer) = state.finish_trailer() {
                let grace_ns = deadline_ns
                    .max(clock.now_ns().saturating_add(duration_to_ns(FINAL_TRAILER_GRACE)));
                if let Err(err) =
                    write_stream_chunk_until_deadline(&out_stream, &trailer, clock, Some(grace_ns))
                        .await
                {
                    drop(out_stream);
                    drop(out_body);
                    return Err(SsrWasiError::Write(err));
                }
            }

            drop(out_stream);
            out_body
                .finish()
                .map_err(|e| SsrWasiError::Write(ResponseWriteError::Finish(e)))
        }
    }
}

/// Async WASI Preview 2 streaming SSR entrypoint for a [`ReactiveSurface`] (must be driven inside
/// [`nativeview_http_wasip2::block_on`]).
pub async fn handle_ssr_exchange_async<E, F>(
    exchange: &mut E,
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    E: WasiHttpExchange,
    F: FnOnce() -> ReactiveSurface,
{
    let prepared = PreparedSsr::prepare_reactive(&page, build_surface);
    emit_prepared_ssr_async(exchange, plan, prepared).await
}

/// Synchronous WASI Preview 2 streaming SSR entrypoint driving [`handle_ssr_exchange_async`] on
/// the single-threaded `wasi:io/poll` reactor.
pub fn handle_ssr_exchange<E, F>(
    exchange: &mut E,
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    E: WasiHttpExchange,
    F: FnOnce() -> ReactiveSurface,
{
    block_on(handle_ssr_exchange_async(exchange, page, plan, build_surface))?
}

/// Async WASI Preview 2 streaming SSR entrypoint uniting [`ReactiveSurface`] and
/// [`ErasedQueryClient`] `<QuerySuspense>` + atomic per-slot `NV0Q` v2 chunks.
pub async fn handle_ssr_query_exchange_async<E, F>(
    exchange: &mut E,
    page: SsrPageOptions,
    plan: StreamPlan,
    client: ErasedQueryClient,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    E: WasiHttpExchange,
    F: FnOnce(ErasedQueryClient) -> ReactiveSurface,
{
    let prepared = PreparedSsr::prepare_reactive_query(&page, client, build_surface);
    emit_prepared_ssr_async(exchange, plan, prepared).await
}

/// Synchronous WASI Preview 2 streaming SSR entrypoint driving [`handle_ssr_query_exchange_async`]
/// on the single-threaded `wasi:io/poll` reactor.
pub fn handle_ssr_query_exchange<E, F>(
    exchange: &mut E,
    page: SsrPageOptions,
    plan: StreamPlan,
    client: ErasedQueryClient,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    E: WasiHttpExchange,
    F: FnOnce(ErasedQueryClient) -> ReactiveSurface,
{
    block_on(handle_ssr_query_exchange_async(
        exchange,
        page,
        plan,
        client,
        build_surface,
    ))?
}

/// Real `wasm32-wasip2` entrypoint handling an incoming `wasi:http/types.incoming-request` with
/// adaptive Light-DOM / DSD streaming SSR.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub fn handle_wasi_ssr_request<F>(
    request: nativeview_http_wasip2::__private::wasip2::http::types::IncomingRequest,
    response_out: nativeview_http_wasip2::__private::wasip2::http::types::ResponseOutparam,
    page: SsrPageOptions,
    plan: StreamPlan,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    F: FnOnce() -> ReactiveSurface,
{
    let mut exchange = nativeview_http_wasip2::wasi_impl::RealWasiExchange::new(request, response_out);
    handle_ssr_exchange(&mut exchange, page, plan, build_surface)
}

/// Real `wasm32-wasip2` entrypoint handling an incoming `wasi:http/types.incoming-request` with
/// `<QuerySuspense>` + atomic per-slot `NV0Q` v2 streaming SSR.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
pub fn handle_wasi_ssr_query_request<F>(
    request: nativeview_http_wasip2::__private::wasip2::http::types::IncomingRequest,
    response_out: nativeview_http_wasip2::__private::wasip2::http::types::ResponseOutparam,
    page: SsrPageOptions,
    plan: StreamPlan,
    client: ErasedQueryClient,
    build_surface: F,
) -> Result<(), SsrWasiError>
where
    F: FnOnce(ErasedQueryClient) -> ReactiveSurface,
{
    let mut exchange = nativeview_http_wasip2::wasi_impl::RealWasiExchange::new(request, response_out);
    handle_ssr_query_exchange(&mut exchange, page, plan, client, build_surface)
}

/// Declaratively exports a `wasi:http/incoming-handler` Component Model streaming SSR entrypoint
/// backed by `handle_wasi_ssr_request` / [`handle_ssr_exchange`] without requiring a direct
/// `wasip2` dependency in the caller crate.
///
/// The handler closure receives `(path_with_query: Option<String>)` and returns
/// `(SsrPageOptions, StreamPlan, ReactiveSurface)`.
///
/// On non-WASI targets this expands a compile-time signature check so native `cargo check` and
/// `cargo clippy` validate the handler function without emitting WASI exports.
#[macro_export]
macro_rules! export_nv_wasip2_ssr_handler {
    ($handler_fn:path $(,)?) => {
        #[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
        const _: () = {
            struct __NvWasiP2SsrComponent;

            impl $crate::__private::http_wasip2::__private::wasip2::exports::http::incoming_handler::Guest
                for __NvWasiP2SsrComponent
            {
                fn handle(
                    request: $crate::__private::http_wasip2::__private::wasip2::http::types::IncomingRequest,
                    response_out: $crate::__private::http_wasip2::__private::wasip2::http::types::ResponseOutparam,
                ) {
                    let path = request.path_with_query();
                    let (page, plan, surface) = $handler_fn(path);
                    let _ = $crate::wasip2::handle_wasi_ssr_request(
                        request,
                        response_out,
                        page,
                        plan,
                        move || surface,
                    );
                }
            }

            $crate::__private::http_wasip2::__private::wasip2::http::proxy::export!(
                __NvWasiP2SsrComponent
                    with_types_in $crate::__private::http_wasip2::__private::wasip2
            );
        };

        #[cfg(not(all(target_arch = "wasm32", target_os = "wasi")))]
        #[allow(dead_code)]
        const _: fn(Option<String>) -> (
            $crate::SsrPageOptions,
            $crate::StreamPlan,
            $crate::__private::ReactiveSurface,
        ) = $handler_fn;
    };
}
