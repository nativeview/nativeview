//! Bounded ring-buffer RPC call recorder, fault-injection controls, and
//! [`DevToolsRpcTransport<T>`] wrapping any [`Transport`].

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;

use crate::procedure::Effect;
use crate::status::{encode_protocol_error_json, RpcStatus, TransportError};
use crate::tag::Tag64;
use crate::transport::{BoxFuture, RawCall, RawReply, ReplyKind, Transport};

/// Default ring-buffer capacity for [`RpcDevToolsRecorder`].
pub const DEFAULT_RPC_RECORDER_CAPACITY: usize = 256;

/// Active fault-injection controls shared by [`RpcDevToolsRecorder`] and
/// [`DevToolsRpcTransport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RpcFaultConfig {
    /// When `true`, every RPC call fails with [`TransportError::offline`].
    pub offline: bool,
    /// When `Some(code)`, short-circuits RPC calls with a synthetic reply carrying `code`.
    pub force_status: Option<u16>,
    /// One-shot fault: fails the very next RPC call with a network error and resets to `false`.
    pub fail_next: bool,
}

/// One recorded RPC invocation stored in [`RpcDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcTraceEntry {
    /// Monotonic 1-based sequence identifier within the owning recorder.
    pub id: u64,
    /// Stable procedure wire name (e.g. `"issues.v1.Issues/List"`).
    pub procedure: String,
    /// Read-only vs mutating procedure classification.
    pub effect: Effect,
    /// HTTP status code if a reply arrived (`None` on transport errors).
    pub http_status: Option<u16>,
    /// Semantic reply classification if a reply arrived.
    pub reply_kind: Option<ReplyKind>,
    /// Elapsed call duration in milliseconds.
    pub duration_ms: u32,
    /// Request payload length in bytes.
    pub req_bytes: usize,
    /// Response payload length in bytes.
    pub resp_bytes: usize,
    /// Explicit cache tags invalidated by this call.
    pub invalidated_tags: Vec<Tag64>,
    /// `true` if the server emitted wildcard `*` cache invalidation.
    pub invalidate_all: bool,
    /// Optional error message if the call failed or returned an error reply.
    pub error: Option<String>,
    /// Unix-epoch timestamp in milliseconds (or `0` on targets without wall clocks).
    pub timestamp_ms: u64,
}

impl RpcTraceEntry {
    /// Returns `true` when this entry represents a transport failure or non-`Ok` reply.
    #[must_use]
    #[inline]
    pub fn is_error(&self) -> bool {
        self.error.is_some()
            || !matches!(self.reply_kind, Some(ReplyKind::Ok))
            || self.http_status.is_some_and(|s| s >= 400)
    }
}

/// Unassigned trace payload passed to [`RpcDevToolsRecorder::record`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcTraceInput {
    /// Stable procedure wire name.
    pub procedure: String,
    /// Read-only vs mutating procedure classification.
    pub effect: Effect,
    /// HTTP status code if a reply arrived.
    pub http_status: Option<u16>,
    /// Semantic reply classification if a reply arrived.
    pub reply_kind: Option<ReplyKind>,
    /// Elapsed call duration in milliseconds.
    pub duration_ms: u32,
    /// Request payload length in bytes.
    pub req_bytes: usize,
    /// Response payload length in bytes.
    pub resp_bytes: usize,
    /// Explicit cache tags invalidated by this call.
    pub invalidated_tags: Vec<Tag64>,
    /// `true` if the server emitted wildcard `*` invalidation.
    pub invalidate_all: bool,
    /// Optional error summary.
    pub error: Option<String>,
    /// Timestamp in milliseconds (`0` auto-fills current epoch ms).
    pub timestamp_ms: u64,
}

struct RecorderState {
    capacity: usize,
    next_id: u64,
    revision: u64,
    entries: VecDeque<RpcTraceEntry>,
    fault: RpcFaultConfig,
}

/// Thread-safe bounded ring-buffer recorder and fault-injection controller for RPC DevTools.
pub struct RpcDevToolsRecorder {
    state: Mutex<RecorderState>,
}

impl Default for RpcDevToolsRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl core::fmt::Debug for RpcDevToolsRecorder {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f.debug_struct("RpcDevToolsRecorder")
            .field("capacity", &st.capacity)
            .field("len", &st.entries.len())
            .field("fault", &st.fault)
            .finish()
    }
}

impl RpcDevToolsRecorder {
    /// Creates a new recorder with [`DEFAULT_RPC_RECORDER_CAPACITY`] (`256`) slots.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_RPC_RECORDER_CAPACITY)
    }

    /// Creates a new recorder retaining at most `capacity` entries (clamped to `>= 1`).
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            state: Mutex::new(RecorderState {
                capacity: cap,
                next_id: 1,
                revision: 0,
                entries: VecDeque::with_capacity(cap.min(256)),
                fault: RpcFaultConfig::default(),
            }),
        }
    }

    /// Returns the maximum number of entries retained by the ring buffer.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).capacity
    }

    /// Returns the current number of stored trace entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    /// Returns `true` when no trace entries are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns a monotonic revision bumped on every recorded call, clear, or fault change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).revision
    }

    /// Appends an RPC trace entry into the bounded ring buffer and returns its assigned `id`.
    pub fn record(&self, input: RpcTraceInput) -> u64 {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let id = st.next_id;
        st.next_id = st.next_id.wrapping_add(1).max(1);
        if st.entries.len() >= st.capacity {
            st.entries.pop_front();
        }
        let timestamp_ms = if input.timestamp_ms == 0 {
            now_epoch_ms()
        } else {
            input.timestamp_ms
        };
        st.entries.push_back(RpcTraceEntry {
            id,
            procedure: input.procedure,
            effect: input.effect,
            http_status: input.http_status,
            reply_kind: input.reply_kind,
            duration_ms: input.duration_ms,
            req_bytes: input.req_bytes,
            resp_bytes: input.resp_bytes,
            invalidated_tags: input.invalidated_tags,
            invalidate_all: input.invalidate_all,
            error: input.error,
            timestamp_ms,
        });
        st.revision = st.revision.wrapping_add(1);
        id
    }

    /// Returns a snapshot of all recorded RPC calls in chronological order (oldest first).
    #[must_use]
    pub fn entries(&self) -> Vec<RpcTraceEntry> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }

    /// Clears all recorded RPC entries.
    pub fn clear(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.entries.clear();
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns a copy of the active [`RpcFaultConfig`].
    #[must_use]
    pub fn fault_config(&self) -> RpcFaultConfig {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).fault
    }

    /// Returns whether offline simulation is currently enabled.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        self.fault_config().offline
    }

    /// Enables or disables offline simulation.
    pub fn set_offline(&self, offline: bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.offline = offline;
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns the active forced HTTP status override, if any.
    #[must_use]
    pub fn force_status(&self) -> Option<u16> {
        self.fault_config().force_status
    }

    /// Sets or clears a forced HTTP status override (`100..=599`).
    pub fn set_force_status(&self, status: Option<u16>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.force_status = status.filter(|&c| (100..=599).contains(&c));
        st.revision = st.revision.wrapping_add(1);
    }

    /// Returns whether the one-shot `fail_next` fault is armed.
    #[must_use]
    pub fn is_fail_next(&self) -> bool {
        self.fault_config().fail_next
    }

    /// Arms or disarms the one-shot `fail_next` fault.
    pub fn set_fail_next(&self, fail_next: bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.fault.fail_next = fail_next;
        st.revision = st.revision.wrapping_add(1);
    }

    /// Atomically consumes the one-shot `fail_next` flag, returning `true` if it was armed.
    pub fn take_fail_next(&self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.fault.fail_next {
            st.fault.fail_next = false;
            st.revision = st.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }
}

/// Instrumented [`Transport`] wrapper recording every RPC call into an [`RpcDevToolsRecorder`]
/// and honoring its `offline`, `fail_next`, and `force_status` fault controls.
#[derive(Debug, Clone)]
pub struct DevToolsRpcTransport<T: Transport> {
    inner: T,
    recorder: Arc<RpcDevToolsRecorder>,
}

impl<T: Transport> DevToolsRpcTransport<T> {
    /// Wraps `inner` with DevTools recording and fault simulation backed by `recorder`.
    #[must_use]
    pub fn new(inner: T, recorder: Arc<RpcDevToolsRecorder>) -> Self {
        Self { inner, recorder }
    }

    /// Returns a reference to the wrapped [`Transport`].
    #[must_use]
    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// Returns a reference to the shared [`RpcDevToolsRecorder`].
    #[must_use]
    pub fn recorder(&self) -> &Arc<RpcDevToolsRecorder> {
        &self.recorder
    }
}

impl<T: Transport> Transport for DevToolsRpcTransport<T> {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async move {
            #[cfg(not(target_arch = "wasm32"))]
            let started = Instant::now();
            let procedure = req.name.to_owned();
            let effect = req.effect;
            let req_bytes = req.body.len();

            if self.recorder.is_offline() {
                let err = TransportError::offline("simulated offline (devtools)");
                self.recorder.record(RpcTraceInput {
                    procedure,
                    effect,
                    http_status: None,
                    reply_kind: None,
                    duration_ms: elapsed_ms(
                        #[cfg(not(target_arch = "wasm32"))]
                        started,
                    ),
                    req_bytes,
                    resp_bytes: 0,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    error: Some(err.message.clone()),
                    timestamp_ms: 0,
                });
                return Err(err);
            }

            if self.recorder.take_fail_next() {
                let err = TransportError::network("simulated RPC failure (fail_next)");
                self.recorder.record(RpcTraceInput {
                    procedure,
                    effect,
                    http_status: None,
                    reply_kind: None,
                    duration_ms: elapsed_ms(
                        #[cfg(not(target_arch = "wasm32"))]
                        started,
                    ),
                    req_bytes,
                    resp_bytes: 0,
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    error: Some(err.message.clone()),
                    timestamp_ms: 0,
                });
                return Err(err);
            }

            if let Some(code) = self.recorder.force_status() {
                let reply = if (200..300).contains(&code) {
                    RawReply {
                        http_status: code,
                        kind: ReplyKind::Ok,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::new(),
                    }
                } else {
                    let rpc_status = RpcStatus::from_http_status(code);
                    let json = encode_protocol_error_json(
                        rpc_status,
                        "simulated RPC status (devtools)",
                    );
                    RawReply {
                        http_status: code,
                        kind: ReplyKind::Protocol,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        body: Bytes::from(json),
                    }
                };
                self.recorder.record(RpcTraceInput {
                    procedure,
                    effect,
                    http_status: Some(reply.http_status),
                    reply_kind: Some(reply.kind),
                    duration_ms: elapsed_ms(
                        #[cfg(not(target_arch = "wasm32"))]
                        started,
                    ),
                    req_bytes,
                    resp_bytes: reply.body.len(),
                    invalidated_tags: Vec::new(),
                    invalidate_all: false,
                    error: (reply.kind != ReplyKind::Ok)
                        .then(|| format!("simulated HTTP {} (devtools)", reply.http_status)),
                    timestamp_ms: 0,
                });
                return Ok(reply);
            }

            let res = self.inner.call_raw(req).await;
            let duration_ms = elapsed_ms(
                #[cfg(not(target_arch = "wasm32"))]
                started,
            );
            match &res {
                Ok(reply) => {
                    let error = match reply.kind {
                        ReplyKind::Ok if (200..300).contains(&reply.http_status) => None,
                        ReplyKind::Ok => Some(format!("HTTP {}", reply.http_status)),
                        ReplyKind::Domain => Some(format!("domain error ({})", reply.http_status)),
                        ReplyKind::FormValidation => {
                            Some(format!("form validation ({})", reply.http_status))
                        }
                        ReplyKind::Protocol => {
                            Some(format!("protocol error ({})", reply.http_status))
                        }
                    };
                    self.recorder.record(RpcTraceInput {
                        procedure,
                        effect,
                        http_status: Some(reply.http_status),
                        reply_kind: Some(reply.kind),
                        duration_ms,
                        req_bytes,
                        resp_bytes: reply.body.len(),
                        invalidated_tags: reply.invalidated_tags.clone(),
                        invalidate_all: reply.invalidate_all,
                        error,
                        timestamp_ms: 0,
                    });
                }
                Err(err) => {
                    self.recorder.record(RpcTraceInput {
                        procedure,
                        effect,
                        http_status: None,
                        reply_kind: None,
                        duration_ms,
                        req_bytes,
                        resp_bytes: 0,
                        invalidated_tags: Vec::new(),
                        invalidate_all: false,
                        error: Some(err.message.clone()),
                        timestamp_ms: 0,
                    });
                }
            }
            res
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(target_arch = "wasm32")]
fn now_epoch_ms() -> u64 {
    0
}

#[cfg(not(target_arch = "wasm32"))]
fn elapsed_ms(started: Instant) -> u32 {
    u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX)
}

#[cfg(target_arch = "wasm32")]
fn elapsed_ms() -> u32 {
    0
}
