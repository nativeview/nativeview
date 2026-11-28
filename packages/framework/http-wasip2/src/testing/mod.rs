//! Faithful native `MockWasiExchange` simulating exact WASI Preview 2 HTTP + I/O semantics:
//! - Small per-call `check_write()` budgets (e.g. 1 KiB / 4 KiB) and flush backpressure,
//! - Chunked `InputStream` reads, pending waits, `StreamError::Closed`, and `LastOperationFailed`,
//! - Runtime invariant tracking for:
//!   - `drop(pollable)` before `drop(stream)`,
//!   - `drop(stream)` before `finish(body)` / `drop(body)`,
//!   - `ResponseOutparam::set` called strictly once and BEFORE writing any body bytes,
//!   - `body_consumed == false` on preflight rejections and `OPTIONS`.

mod streams;

use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::exchange::{WasiCallFailed, WasiClock, WasiHttpExchange, WasiMethod, WasiScheme};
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
    /// Returns `Ok(vec![])` so the reader must subscribe and wait `polls` reactor ticks (`usize::MAX` stalls forever).
    Pending { polls: usize },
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
    /// [`Self::with_timer_polls`] or [`Self::set_now_ns`] is configured.
    pub fn new(initial_ns: u64) -> Self {
        Self {
            now_ns: Arc::new(AtomicU64::new(initial_ns)),
            timer_polls: usize::MAX,
        }
    }

    pub fn with_timer_polls(mut self, polls: usize) -> Self {
        self.timer_polls = polls;
        self
    }

    pub fn set_now_ns(&self, ns: u64) {
        self.now_ns.store(ns, Ordering::Release);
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
    pub body_consumed: bool,
    pub incoming_body_finished: bool,
    pub response_set_count: usize,
    pub response_set_before_write: bool,
    pub response_internal_error: Option<String>,
    pub status: Option<u16>,
    pub headers: Vec<(String, Vec<u8>)>,
    pub body: Vec<u8>,
    pub write_calls: usize,
    pub flush_calls: usize,
    pub outgoing_finished: bool,
    pub dropped_input_stream_with_live_pollable: bool,
    pub finished_or_dropped_incoming_body_with_live_stream: bool,
    pub dropped_output_stream_with_live_pollable: bool,
    pub finished_or_dropped_outgoing_body_with_live_stream: bool,
    pub wrote_over_check_write_budget: bool,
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
        if self.finished_or_dropped_outgoing_body_with_live_stream {
            errs.push("OutgoingBody finished/dropped while child OutputStream was still alive");
        }
        if self.wrote_over_check_write_budget {
            errs.push("OutputStream::write exceeded check_write() budget");
        }
        if self.wrote_while_flush_pending {
            errs.push("OutputStream::write called while flush was still pending");
        }
        if self.response_internal_error.is_none() && !self.outgoing_finished {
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

pub(crate) struct SharedState {
    pub(crate) report: Mutex<MockExchangeReport>,
    pub(crate) response_is_set: AtomicBool,
    pub(crate) live_in_streams: Arc<AtomicUsize>,
    pub(crate) live_out_streams: Arc<AtomicUsize>,
    pub(crate) write_budget_per_chunk: AtomicUsize,
    pub(crate) write_wait_polls: AtomicUsize,
    pub(crate) flush_wait_polls: AtomicUsize,
    pub(crate) fail_on_write_after: AtomicUsize,
}

impl SharedState {
    pub(crate) fn lock_report(&self) -> std::sync::MutexGuard<'_, MockExchangeReport> {
        self.report.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Handle cloned before running [`MockWasiExchange`] so callers can inspect the final report.
#[derive(Clone)]
pub struct MockExchangeHandle {
    shared: Arc<SharedState>,
}

impl MockExchangeHandle {
    pub fn report(&self) -> MockExchangeReport {
        self.shared.lock_report().clone()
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
                dropped_input_stream_with_live_pollable: false,
                finished_or_dropped_incoming_body_with_live_stream: false,
                dropped_output_stream_with_live_pollable: false,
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

    pub fn with_scheme(mut self, scheme: Option<WasiScheme>) -> Self {
        self.scheme = scheme;
        self
    }

    pub fn with_authority(mut self, authority: Option<impl Into<String>>) -> Self {
        self.authority = authority.map(Into::into);
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn with_body(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        let data = bytes.into();
        let mut q = VecDeque::new();
        if !data.is_empty() {
            q.push_back(MockReadStep::Chunk(data));
        }
        self.body_steps = Some(q);
        self
    }

    pub fn with_body_steps(mut self, steps: impl IntoIterator<Item = MockReadStep>) -> Self {
        self.body_steps = Some(steps.into_iter().collect());
        self
    }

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
        Ok(MockIncomingBody::new(Arc::clone(&self.shared), steps))
    }

    fn new_fields(&self) -> Self::Fields {
        MockFields::new()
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
