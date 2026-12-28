//! Native HTTP Server-Sent Events ([`HttpSseRealtimeSource`]) adapter over
//! [`nativeview_http::ReconnectingSseStream`] running on a single cooperative background thread
//! with instant socket cancellation on `pause()` / `close()` and `Last-Event-ID` preservation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use nativeview_http::{
    HttpClient, HttpHeader, HttpRequest, ReconnectingSseStream, SseConnectionState,
    SseReconnectConfig, SseStreamError, SseStreamOptions, DEFAULT_MAX_SSE_EVENT_BYTES,
};

use super::{
    RealtimeConnectionState, RealtimeError, RealtimeErrorCallback, RealtimeEventCallback,
    RealtimeRawEvent, RealtimeSource, RealtimeStateCallback,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunMode {
    Running,
    Paused,
    Closed,
}

struct SseControl {
    mode: RunMode,
    started: bool,
    state_seq: u64,
    active_cancel: Option<Arc<AtomicBool>>,
    last_event_id: Option<String>,
    on_state: Option<RealtimeStateCallback>,
}

struct StateEmitSlot {
    latest_seq: u64,
    pending: Option<(RealtimeConnectionState, RealtimeStateCallback)>,
    emitting: bool,
}

struct EmitGuard<'a>(&'a Mutex<StateEmitSlot>);

impl Drop for EmitGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.emitting = false;
    }
}

/// Delivers state transitions in strict monotonic `state_seq` order without ever holding any lock
/// across user callbacks (preventing both out-of-order `Paused` overwrites and re-entrant deadlocks).
fn emit_state_ordered(
    slot: &Mutex<StateEmitSlot>,
    seq: u64,
    state: RealtimeConnectionState,
    cb: RealtimeStateCallback,
) {
    let mut cur = {
        let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
        if seq <= g.latest_seq {
            return;
        }
        g.latest_seq = seq;
        if g.emitting {
            g.pending = Some((state, cb));
            return;
        }
        g.emitting = true;
        (state, cb)
    };
    let guard = EmitGuard(slot);
    loop {
        (cur.1)(cur.0);
        let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(next) = g.pending.take() {
            cur = next;
        } else {
            g.emitting = false;
            core::mem::forget(guard);
            return;
        }
    }
}

/// Native Server-Sent Events [`RealtimeSource`] backed by [`ReconnectingSseStream`].
///
/// Spawns one cooperative background `std::thread` on [`RealtimeSource::start`]. Calling
/// [`RealtimeSource::pause`] aborts the active socket immediately while preserving the latest
/// `Last-Event-ID`; [`RealtimeSource::resume`] reconnects with that `Last-Event-ID`; and
/// [`RealtimeSource::close`] terminates the background thread cleanly.
pub struct HttpSseRealtimeSource {
    client: Arc<HttpClient>,
    request: HttpRequest,
    headers: Vec<HttpHeader>,
    reconnect: SseReconnectConfig,
    max_event_bytes: usize,
    control: Arc<(Mutex<SseControl>, Condvar)>,
    state_emit: Arc<Mutex<StateEmitSlot>>,
}

impl HttpSseRealtimeSource {
    /// Creates an SSE source targeting `url` via `client` with default reconnect policy.
    pub fn new(client: Arc<HttpClient>, url: impl Into<String>) -> Self {
        Self::with_request(client, HttpRequest::get(url))
    }

    /// Creates an SSE source using an explicit base [`HttpRequest`].
    pub fn with_request(client: Arc<HttpClient>, request: HttpRequest) -> Self {
        Self {
            client,
            request,
            headers: Vec::new(),
            reconnect: SseReconnectConfig::default(),
            max_event_bytes: DEFAULT_MAX_SSE_EVENT_BYTES,
            control: Arc::new((
                Mutex::new(SseControl {
                    mode: RunMode::Running,
                    started: false,
                    state_seq: 0,
                    active_cancel: None,
                    last_event_id: None,
                    on_state: None,
                }),
                Condvar::new(),
            )),
            state_emit: Arc::new(Mutex::new(StateEmitSlot {
                latest_seq: 0,
                pending: None,
                emitting: false,
            })),
        }
    }

    /// Appends a custom HTTP header (e.g. `Authorization`, `Cookie`) sent on every connect.
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push(HttpHeader {
            name: name.into(),
            value: value.into(),
        });
        self
    }

    /// Appends multiple custom HTTP headers sent on every connect.
    #[must_use]
    pub fn with_headers(mut self, headers: impl IntoIterator<Item = HttpHeader>) -> Self {
        self.headers.extend(headers);
        self
    }

    /// Attaches an `Authorization` header (e.g. `"Bearer <token>"`).
    #[must_use]
    pub fn with_authorization(self, value: impl Into<String>) -> Self {
        self.with_header("Authorization", value)
    }

    /// Attaches a `Cookie` header.
    #[must_use]
    pub fn with_cookie(self, value: impl Into<String>) -> Self {
        self.with_header("Cookie", value)
    }

    /// Overrides the automatic [`SseReconnectConfig`] policy.
    #[must_use]
    pub fn with_reconnect(mut self, reconnect: SseReconnectConfig) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// Overrides the maximum buffered bytes for a single SSE event/line.
    #[must_use]
    pub fn with_max_event_bytes(mut self, max_event_bytes: usize) -> Self {
        self.max_event_bytes = max_event_bytes.max(1);
        self
    }

    /// Pre-seeds an initial `Last-Event-ID` header value for the first connection attempt.
    #[must_use]
    pub fn with_last_event_id(self, id: impl Into<String>) -> Self {
        let mut guard = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_event_id = Some(id.into());
        drop(guard);
        self
    }

    /// Returns the most recently observed `Last-Event-ID`, if any.
    pub fn last_event_id(&self) -> Option<String> {
        let guard = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_event_id.clone()
    }
}

impl Drop for HttpSseRealtimeSource {
    fn drop(&mut self) {
        self.close();
    }
}

fn map_sse_state(state: SseConnectionState) -> RealtimeConnectionState {
    match state {
        SseConnectionState::Connecting => RealtimeConnectionState::Connecting,
        SseConnectionState::Connected => RealtimeConnectionState::Connected,
        SseConnectionState::Reconnecting { attempt, delay_ms } => {
            RealtimeConnectionState::Reconnecting { attempt, delay_ms }
        }
        SseConnectionState::Paused => RealtimeConnectionState::Paused,
        SseConnectionState::Closed => RealtimeConnectionState::Closed,
    }
}

fn map_sse_error(err: &SseStreamError) -> RealtimeError {
    match err {
        SseStreamError::Unauthorized(code) => RealtimeError::Unauthorized(*code),
        SseStreamError::Forbidden(code) => RealtimeError::Forbidden(*code),
        SseStreamError::HttpStatus(code) => RealtimeError::HttpStatus(*code),
        SseStreamError::Transport(msg) => RealtimeError::Transport(msg.clone()),
        SseStreamError::FrameTooLarge => RealtimeError::FrameTooLarge,
    }
}

impl RealtimeSource for HttpSseRealtimeSource {
    fn start(
        &self,
        on_event: RealtimeEventCallback,
        on_state: RealtimeStateCallback,
        on_error: RealtimeErrorCallback,
    ) {
        {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.started || ctrl.mode == RunMode::Closed {
                return;
            }
            ctrl.started = true;
            ctrl.on_state = Some(Arc::clone(&on_state));
        }

        let client = Arc::clone(&self.client);
        let request = self.request.clone();
        let headers = self.headers.clone();
        let reconnect = self.reconnect.clone();
        let max_event_bytes = self.max_event_bytes;
        let control = Arc::clone(&self.control);
        let state_emit = Arc::clone(&self.state_emit);

        let _ = std::thread::Builder::new()
            .name("nv-query-sse".to_owned())
            .spawn(move || {
                run_sse_worker(
                    client,
                    request,
                    headers,
                    reconnect,
                    max_event_bytes,
                    control,
                    state_emit,
                    on_event,
                    on_state,
                    on_error,
                );
            });
    }

    fn pause(&self) {
        let emit = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.mode != RunMode::Running {
                return;
            }
            ctrl.mode = RunMode::Paused;
            if let Some(ref flag) = ctrl.active_cancel {
                flag.store(true, Ordering::Release);
            }
            ctrl.state_seq = ctrl.state_seq.wrapping_add(1).max(1);
            let seq = ctrl.state_seq;
            let cb = ctrl.on_state.clone();
            self.control.1.notify_all();
            cb.map(|cb| (seq, cb))
        };
        if let Some((seq, cb)) = emit {
            emit_state_ordered(&self.state_emit, seq, RealtimeConnectionState::Paused, cb);
        }
    }

    fn resume(&self) {
        let emit = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.mode != RunMode::Paused {
                return;
            }
            ctrl.mode = RunMode::Running;
            ctrl.state_seq = ctrl.state_seq.wrapping_add(1).max(1);
            let seq = ctrl.state_seq;
            let cb = ctrl.on_state.clone();
            self.control.1.notify_all();
            cb.map(|cb| (seq, cb))
        };
        if let Some((seq, cb)) = emit {
            emit_state_ordered(
                &self.state_emit,
                seq,
                RealtimeConnectionState::Connecting,
                cb,
            );
        }
    }

    fn close(&self) {
        let emit = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.mode == RunMode::Closed {
                return;
            }
            ctrl.mode = RunMode::Closed;
            if let Some(flag) = ctrl.active_cancel.take() {
                flag.store(true, Ordering::Release);
            }
            ctrl.state_seq = ctrl.state_seq.wrapping_add(1).max(1);
            let seq = ctrl.state_seq;
            let cb = ctrl.on_state.take();
            self.control.1.notify_all();
            cb.map(|cb| (seq, cb))
        };
        if let Some((seq, cb)) = emit {
            emit_state_ordered(&self.state_emit, seq, RealtimeConnectionState::Closed, cb);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_sse_worker(
    client: Arc<HttpClient>,
    request: HttpRequest,
    headers: Vec<HttpHeader>,
    reconnect: SseReconnectConfig,
    max_event_bytes: usize,
    control: Arc<(Mutex<SseControl>, Condvar)>,
    state_emit: Arc<Mutex<StateEmitSlot>>,
    on_event: RealtimeEventCallback,
    on_state: RealtimeStateCallback,
    on_error: RealtimeErrorCallback,
) {
    loop {
        let (cancel, last_event_id) = {
            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
            while ctrl.mode == RunMode::Paused {
                ctrl = control.1.wait(ctrl).unwrap_or_else(|e| e.into_inner());
            }
            if ctrl.mode == RunMode::Closed {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            ctrl.active_cancel = Some(Arc::clone(&cancel));
            (cancel, ctrl.last_event_id.clone())
        };

        let ctrl_for_state = Arc::clone(&control);
        let emit_for_state = Arc::clone(&state_emit);
        let cancel_for_state = Arc::clone(&cancel);
        let state_cb = Arc::clone(&on_state);
        let ctrl_for_err = Arc::clone(&control);
        let cancel_for_err = Arc::clone(&cancel);
        let err_cb = Arc::clone(&on_error);

        let mut options = SseStreamOptions::new()
            .with_reconnect(reconnect.clone())
            .with_max_event_bytes(max_event_bytes)
            .with_headers(headers.clone())
            .on_state_change(move |st| {
                let emit = {
                    let mut ctrl = ctrl_for_state
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if cancel_for_state.load(Ordering::Acquire) || ctrl.mode != RunMode::Running {
                        return;
                    }
                    let mapped = map_sse_state(st);
                    ctrl.state_seq = ctrl.state_seq.wrapping_add(1).max(1);
                    (ctrl.state_seq, mapped)
                };
                emit_state_ordered(&emit_for_state, emit.0, emit.1, Arc::clone(&state_cb));
            })
            .on_error(move |err| {
                let running = {
                    let ctrl = ctrl_for_err.0.lock().unwrap_or_else(|e| e.into_inner());
                    !cancel_for_err.load(Ordering::Acquire) && ctrl.mode == RunMode::Running
                };
                if !running {
                    return;
                }
                err_cb(map_sse_error(err));
            });

        if let Some(id) = last_event_id {
            options = options.with_last_event_id(id);
        }

        if let Ok(mut stream) = ReconnectingSseStream::connect_with_options(
            &client,
            request.clone(),
            options,
            Arc::clone(&cancel),
        ) {
            loop {
                match stream.next_sse_event() {
                    Ok(Some(ev)) => {
                        let id_opt = {
                            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
                            if cancel.load(Ordering::Acquire) || ctrl.mode != RunMode::Running {
                                break;
                            }
                            if ev.id.is_empty() {
                                None
                            } else {
                                ctrl.last_event_id = Some(ev.id.clone());
                                Some(ev.id)
                            }
                        };
                        on_event(RealtimeRawEvent {
                            event: ev.event,
                            data: ev.data,
                            id: id_opt,
                        });
                    }
                    Ok(None) | Err(_) => {
                        let latest = stream.last_event_id();
                        if !latest.is_empty() {
                            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
                            if !cancel.load(Ordering::Acquire) && ctrl.mode != RunMode::Closed {
                                ctrl.last_event_id = Some(latest.to_owned());
                            }
                        }
                        break;
                    }
                }
            }
        }

        let (next_mode, closed_seq) = {
            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
            let was_cancelled = cancel.load(Ordering::Acquire);
            if ctrl
                .active_cancel
                .as_ref()
                .is_some_and(|c| Arc::ptr_eq(c, &cancel))
            {
                ctrl.active_cancel = None;
            }
            if ctrl.mode == RunMode::Running && !was_cancelled {
                ctrl.mode = RunMode::Closed;
                ctrl.state_seq = ctrl.state_seq.wrapping_add(1).max(1);
                (RunMode::Closed, Some(ctrl.state_seq))
            } else {
                (ctrl.mode, None)
            }
        };
        if let Some(seq) = closed_seq {
            emit_state_ordered(
                &state_emit,
                seq,
                RealtimeConnectionState::Closed,
                Arc::clone(&on_state),
            );
            return;
        }
        match next_mode {
            RunMode::Paused | RunMode::Running => continue,
            RunMode::Closed => return,
        }
    }
}
