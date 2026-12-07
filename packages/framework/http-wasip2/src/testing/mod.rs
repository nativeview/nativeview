//! Faithful native `MockWasiExchange` simulating exact WASI Preview 2 HTTP + I/O semantics:
//! - Small per-call `check_write()` budgets (e.g. 1 KiB / 4 KiB) and flush backpressure where
//!   replenishment and flush completion are strictly deferred until the returned `Pollable`
//!   actually becomes ready / is awaited,
//! - Chunked `InputStream` reads, pending waits, simulated clock jumps, `StreamError::Closed`,
//!   and `LastOperationFailed`,
//! - Injectable failure paths across `Fields::append`, `set_status_code`, `OutgoingResponse::body`,
//!   `OutgoingBody::write`, `check_write`, `write`, and `flush`,
//! - Runtime invariant tracking for:
//!   - `drop(pollable)` before `drop(stream)`,
//!   - `drop(stream)` before `finish(body)` / `drop(body)`,
//!   - `drop(output_stream)` / `finish(outgoing_body)` with pending flush,
//!   - `ResponseOutparam::set` called strictly once and BEFORE writing any body bytes,
//!   - `body_consumed == false` on preflight rejections and `OPTIONS`.

mod streams;

use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::exchange::{
    WasiCallFailed, WasiClock, WasiHttpExchange, WasiMethod, WasiScheme, WasiStreamError,
};
use crate::executor::Pollable;

pub use streams::{
    MockFields, MockIncomingBody, MockInputStream, MockOutgoingBody, MockOutgoingResponse,
    MockOutputStream, MockResponseOutparam,
};

pub(crate) type SharedHeaders = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// One scripted step returned by [`crate::WasiInputStream::read`] on [`MockInputStream`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockReadStep {
    /// Delivers bytes immediately.
    Chunk(Vec<u8>),
    /// Delivers bytes immediately and advances the exchange's [`MockClock`] by `advance_ns`.
    ChunkThenAdvanceClock {
        /// Chunk payload bytes returned by `read`.
        data: Vec<u8>,
        /// Simulated monotonic nanoseconds added once `data` finishes draining.
        advance_ns: u64,
    },
    /// Returns `Ok(vec![])` so the reader must subscribe and wait `polls` reactor ticks (`usize::MAX` stalls forever).
    Pending {
        /// Number of reactor poll rounds before readiness fires.
        polls: usize,
    },
    /// Signals `StreamError::LastOperationFailed`.
    Error(String),
}

/// Deterministic simulated monotonic clock for native WASI tests.
#[derive(Debug, Clone)]
pub struct MockClock {
    now_ns: Arc<AtomicU64>,
    timer_polls: usize,
}

impl MockClock {
    /// Creates a simulated monotonic clock whose deadline timers never fire prematurely unless
    /// [`Self::with_timer_polls`], [`Self::set_now_ns`], or [`MockReadStep::ChunkThenAdvanceClock`]
    /// advances time.
    pub fn new(initial_ns: u64) -> Self {
        Self {
            now_ns: Arc::new(AtomicU64::new(initial_ns)),
            timer_polls: usize::MAX,
        }
    }

    /// Configures how many reactor polls elapse before `subscribe_instant` timers fire.
    pub fn with_timer_polls(mut self, polls: usize) -> Self {
        self.timer_polls = polls;
        self
    }

    /// Sets the simulated monotonic timestamp to `ns` nanoseconds.
    pub fn set_now_ns(&self, ns: u64) {
        self.now_ns.store(ns, Ordering::Release);
    }

    /// Advances the simulated monotonic clock by `delta_ns` nanoseconds.
    pub fn advance_ns(&self, delta_ns: u64) {
        self.now_ns.fetch_add(delta_ns, Ordering::AcqRel);
    }

    pub(crate) fn raw_clock(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.now_ns)
    }
}

impl WasiClock for MockClock {
    fn now_ns(&self) -> u64 {
        self.now_ns.load(Ordering::Acquire)
    }

    fn subscribe_instant(&self, instant_ns: u64) -> Pollable {
        if self.now_ns() >= instant_ns {
            Pollable::ready_now()
        } else {
            Pollable::tracked(
                self.timer_polls,
                None,
                Some((Arc::clone(&self.now_ns), instant_ns)),
            )
        }
    }
}

/// Shared telemetry recorded by [`MockWasiExchange`] during a request/response cycle.
#[derive(Debug, Clone)]
pub struct MockExchangeReport {
    /// `true` if `IncomingRequest::consume` was invoked.
    pub body_consumed: bool,
    /// `true` if `IncomingBody::finish` was invoked.
    pub incoming_body_finished: bool,
    /// Total number of times `ResponseOutparam::set` was called.
    pub response_set_count: usize,
    /// `true` if `ResponseOutparam::set` happened strictly before any body write.
    pub response_set_before_write: bool,
    /// Internal error message if `ResponseOutparam::set_internal_error` was called.
    pub response_internal_error: Option<String>,
    /// Emitted HTTP status code, if an `Ok` response was set.
    pub status: Option<u16>,
    /// Recorded outgoing HTTP response headers in wire order.
    pub headers: Vec<(String, Vec<u8>)>,
    /// Recorded outgoing HTTP response body bytes.
    pub body: Vec<u8>,
    /// Total `OutputStream::write` calls issued.
    pub write_calls: usize,
    /// Total `OutputStream::flush` calls issued.
    pub flush_calls: usize,
    /// `true` if `OutgoingBody::finish` completed.
    pub outgoing_finished: bool,
    /// `true` if an injected stream failure aborted outgoing body emission.
    pub outgoing_write_aborted: bool,
    /// Violation flag: `InputStream` dropped while a child `Pollable` remained alive.
    pub dropped_input_stream_with_live_pollable: bool,
    /// Violation flag: `IncomingBody` finished/dropped while `InputStream` remained alive.
    pub finished_or_dropped_incoming_body_with_live_stream: bool,
    /// Violation flag: `OutputStream` dropped while a child `Pollable` remained alive.
    pub dropped_output_stream_with_live_pollable: bool,
    /// Violation flag: `OutputStream` dropped or body finished while a flush was pending.
    pub dropped_output_stream_with_pending_flush: bool,
    /// Violation flag: `OutgoingBody` finished/dropped while `OutputStream` remained alive.
    pub finished_or_dropped_outgoing_body_with_live_stream: bool,
    /// Violation flag: `OutputStream::write` exceeded `check_write()` budget.
    pub wrote_over_check_write_budget: bool,
    /// Violation flag: `OutputStream::write` was invoked while a flush was pending.
    pub wrote_while_flush_pending: bool,
}

impl MockExchangeReport {
    /// Returns all WASI Component Model invariant violations observed during this exchange.
    pub fn invariant_violations(&self) -> Vec<&'static str> {
        let mut errs = Vec::new();
        if self.response_set_count != 1 {
            errs.push("ResponseOutparam::set must be called strictly once");
        }
        if !self.response_set_before_write {
            errs.push("ResponseOutparam::set must happen BEFORE writing outgoing body bytes");
        }
        if self.dropped_input_stream_with_live_pollable {
            errs.push("InputStream dropped while child Pollable was still alive");
        }
        if self.finished_or_dropped_incoming_body_with_live_stream {
            errs.push("IncomingBody finished/dropped while child InputStream was still alive");
        }
        if self.dropped_output_stream_with_live_pollable {
            errs.push("OutputStream dropped while child Pollable was still alive");
        }
        if self.dropped_output_stream_with_pending_flush {
            errs.push("OutputStream dropped or OutgoingBody finished while flush was still pending");
        }
        if self.finished_or_dropped_outgoing_body_with_live_stream {
            errs.push("OutgoingBody finished/dropped while child OutputStream was still alive");
        }
        if self.wrote_over_check_write_budget {
            errs.push("OutputStream::write exceeded check_write() budget");
        }
        if self.wrote_while_flush_pending {
            errs.push("OutputStream::write called while flush was still pending");
        }
        if self.response_internal_error.is_none()
            && !self.outgoing_write_aborted
            && !self.outgoing_finished
        {
            errs.push("OutgoingBody::finish was not called for Ok response");
        }
        errs
    }

    /// Returns all values for an ASCII case-insensitive header name.
    pub fn header_values(&self, name: &str) -> Vec<&[u8]> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_slice())
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct FailureInjections {
    pub(crate) fail_fields_append: Option<String>,
    pub(crate) fail_set_status_code: bool,
    pub(crate) fail_outgoing_body: bool,
    pub(crate) fail_outgoing_stream: bool,
    pub(crate) fail_check_write: Option<WasiStreamError>,
    pub(crate) fail_flush: Option<WasiStreamError>,
}

pub(crate) struct SharedState {
    pub(crate) report: Mutex<MockExchangeReport>,
    pub(crate) response_is_set: AtomicBool,
    pub(crate) live_in_streams: Arc<AtomicUsize>,
    pub(crate) live_out_streams: Arc<AtomicUsize>,
    pub(crate) write_budget_per_chunk: AtomicUsize,
    pub(crate) write_wait_polls: AtomicUsize,
    pub(crate) flush_wait_polls: AtomicUsize,
    pub(crate) fail_on_write_after: AtomicUsize,
    pub(crate) injections: Mutex<FailureInjections>,
}

impl SharedState {
    pub(crate) fn lock_report(&self) -> std::sync::MutexGuard<'_, MockExchangeReport> {
        self.report.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn lock_injections(&self) -> std::sync::MutexGuard<'_, FailureInjections> {
        self.injections.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Handle cloned before running [`MockWasiExchange`] so callers can inspect the final report.
#[derive(Clone)]
pub struct MockExchangeHandle {
    shared: Arc<SharedState>,
}

impl MockExchangeHandle {
    /// Clones a snapshot of the recorded [`MockExchangeReport`].
    pub fn report(&self) -> MockExchangeReport {
        self.shared.lock_report().clone()
    }

    /// Zero-clone helper returning the emitted HTTP status code (for honest benchmarks).
    #[inline]
    pub fn status(&self) -> Option<u16> {
        self.shared.lock_report().status
    }

    /// Zero-clone helper returning the emitted outgoing body byte length (for honest benchmarks).
    #[inline]
    pub fn body_len(&self) -> usize {
        self.shared.lock_report().body.len()
    }
}

/// Faithful native mock of a full WASI Preview 2 HTTP incoming request + response outparam cycle.
pub struct MockWasiExchange {
    method: WasiMethod,
    path_with_query: Option<String>,
    scheme: Option<WasiScheme>,
    authority: Option<String>,
    headers: Vec<(String, Vec<u8>)>,
    body_steps: Option<VecDeque<MockReadStep>>,
    clock: MockClock,
    shared: Arc<SharedState>,
    outparam_taken: bool,
}

impl MockWasiExchange {
    /// Creates a new mock WASI HTTP exchange and an inspection handle for reading its telemetry.
    pub fn new(
        method: WasiMethod,
        path_with_query: Option<impl Into<String>>,
    ) -> (Self, MockExchangeHandle) {
        let shared = Arc::new(SharedState {
            report: Mutex::new(MockExchangeReport {
                body_consumed: false,
                incoming_body_finished: false,
                response_set_count: 0,
                response_set_before_write: true,
                response_internal_error: None,
                status: None,
                headers: Vec::new(),
                body: Vec::new(),
                write_calls: 0,
                flush_calls: 0,
                outgoing_finished: false,
                outgoing_write_aborted: false,
                dropped_input_stream_with_live_pollable: false,
                finished_or_dropped_incoming_body_with_live_stream: false,
                dropped_output_stream_with_live_pollable: false,
                dropped_output_stream_with_pending_flush: false,
                finished_or_dropped_outgoing_body_with_live_stream: false,
                wrote_over_check_write_budget: false,
                wrote_while_flush_pending: false,
            }),
            response_is_set: AtomicBool::new(false),
            live_in_streams: Arc::new(AtomicUsize::new(0)),
            live_out_streams: Arc::new(AtomicUsize::new(0)),
            write_budget_per_chunk: AtomicUsize::new(4096),
            write_wait_polls: AtomicUsize::new(0),
            flush_wait_polls: AtomicUsize::new(0),
            fail_on_write_after: AtomicUsize::new(usize::MAX),
            injections: Mutex::new(FailureInjections::default()),
        });
        let handle = MockExchangeHandle {
            shared: Arc::clone(&shared),
        };
        let exchange = Self {
            method,
            path_with_query: path_with_query.map(Into::into),
            scheme: Some(WasiScheme::Https),
            authority: Some("edge.example.test".to_owned()),
            headers: Vec::new(),
            body_steps: Some(VecDeque::new()),
            clock: MockClock::new(1_000_000_000),
            shared,
            outparam_taken: false,
        };
        (exchange, handle)
    }

    /// Sets the simulated incoming URI scheme.
    pub fn with_scheme(mut self, scheme: Option<WasiScheme>) -> Self {
        self.scheme = scheme;
        self
    }

    /// Sets the simulated incoming URI authority (`host[:port]`).
    pub fn with_authority(mut self, authority: Option<impl Into<String>>) -> Self {
        self.authority = authority.map(Into::into);
        self
    }

    /// Appends one incoming HTTP request header pair.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Sets a single-chunk incoming request body.
    pub fn with_body(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        let data = bytes.into();
        let mut q = VecDeque::new();
        if !data.is_empty() {
            q.push_back(MockReadStep::Chunk(data));
        }
        self.body_steps = Some(q);
        self
    }

    /// Sets a multi-step scripted incoming request body sequence.
    pub fn with_body_steps(mut self, steps: impl IntoIterator<Item = MockReadStep>) -> Self {
        self.body_steps = Some(steps.into_iter().collect());
        self
    }

    /// Replaces the simulated [`MockClock`] used for read deadlines.
    pub fn with_clock(mut self, clock: MockClock) -> Self {
        self.clock = clock;
        self
    }

    /// Configures outgoing stream `check_write` budget and simulated poll backpressure while
    /// keeping the previously returned [`MockExchangeHandle`] valid.
    pub fn with_write_budget(
        self,
        budget_bytes: usize,
        wait_polls: usize,
        flush_polls: usize,
    ) -> Self {
        self.shared
            .write_budget_per_chunk
            .store(budget_bytes.max(1), Ordering::Release);
        self.shared
            .write_wait_polls
            .store(wait_polls, Ordering::Release);
        self.shared
            .flush_wait_polls
            .store(flush_polls, Ordering::Release);
        self
    }

    /// Injects an outgoing `StreamError::LastOperationFailed` once written bytes would exceed `limit`.
    pub fn with_fail_on_write_after(self, limit: usize) -> Self {
        self.shared
            .fail_on_write_after
            .store(limit, Ordering::Release);
        self
    }

    /// Injects an error on `OutputStream::check_write`.
    pub fn with_fail_check_write(self, err: WasiStreamError) -> Self {
        self.shared.lock_injections().fail_check_write = Some(err);
        self
    }

    /// Injects an error on `OutputStream::flush`.
    pub fn with_fail_flush(self, err: WasiStreamError) -> Self {
        self.shared.lock_injections().fail_flush = Some(err);
        self
    }

    /// Injects a `HeaderError` on `Fields::append`.
    pub fn with_fail_fields_append(self, msg: impl Into<String>) -> Self {
        self.shared.lock_injections().fail_fields_append = Some(msg.into());
        self
    }

    /// Injects a failure on `OutgoingResponse::set_status_code`.
    pub fn with_fail_set_status_code(self) -> Self {
        self.shared.lock_injections().fail_set_status_code = true;
        self
    }

    /// Injects a failure on `OutgoingResponse::body`.
    pub fn with_fail_outgoing_body(self) -> Self {
        self.shared.lock_injections().fail_outgoing_body = true;
        self
    }

    /// Injects a failure on `OutgoingBody::write`.
    pub fn with_fail_outgoing_stream(self) -> Self {
        self.shared.lock_injections().fail_outgoing_stream = true;
        self
    }
}

impl WasiHttpExchange for MockWasiExchange {
    type IncomingBody = MockIncomingBody;
    type Fields = MockFields;
    type OutgoingResponse = MockOutgoingResponse;
    type ResponseOutparam = MockResponseOutparam;
    type Clock = MockClock;

    fn method(&self) -> WasiMethod {
        self.method.clone()
    }

    fn path_with_query(&self) -> Option<String> {
        self.path_with_query.clone()
    }

    fn scheme(&self) -> Option<WasiScheme> {
        self.scheme.clone()
    }

    fn authority(&self) -> Option<String> {
        self.authority.clone()
    }

    fn visit_headers<E>(&self, mut f: impl FnMut(&str, &[u8]) -> Result<(), E>) -> Result<(), E> {
        for (k, v) in &self.headers {
            f(k.as_str(), v.as_slice())?;
        }
        Ok(())
    }

    fn consume_body(&mut self) -> Result<Self::IncomingBody, WasiCallFailed> {
        let steps = self.body_steps.take().ok_or(WasiCallFailed)?;
        self.shared.lock_report().body_consumed = true;
        Ok(MockIncomingBody::new(
            Arc::clone(&self.shared),
            self.clock.raw_clock(),
            steps,
        ))
    }

    fn new_fields(&self) -> Self::Fields {
        MockFields::new(Arc::clone(&self.shared))
    }

    fn new_outgoing_response(&self, fields: Self::Fields) -> Self::OutgoingResponse {
        MockOutgoingResponse::new(Arc::clone(&self.shared), fields)
    }

    fn take_response_outparam(&mut self) -> Option<Self::ResponseOutparam> {
        if self.outparam_taken {
            None
        } else {
            self.outparam_taken = true;
            Some(MockResponseOutparam::new(Arc::clone(&self.shared)))
        }
    }

    fn clock(&self) -> &Self::Clock {
        &self.clock
    }
}
