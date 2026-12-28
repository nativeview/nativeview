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
    active_cancel: Option<Arc<AtomicBool>>,
    last_event_id: Option<String>,
    on_state: Option<RealtimeStateCallback>,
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
                    active_cancel: None,
                    last_event_id: None,
                    on_state: None,
                }),
                Condvar::new(),
            )),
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
                    on_event,
                    on_state,
                    on_error,
                );
            });
    }

    fn pause(&self) {
        let (state_cb, cancel) = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.mode != RunMode::Running {
                return;
            }
            ctrl.mode = RunMode::Paused;
            let cancel = ctrl.active_cancel.clone();
            let cb = ctrl.on_state.clone();
            self.control.1.notify_all();
            (cb, cancel)
        };
        if let Some(flag) = cancel {
            flag.store(true, Ordering::Release);
        }
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Paused);
        }
    }

    fn resume(&self) {
        let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
        if ctrl.mode == RunMode::Paused {
            ctrl.mode = RunMode::Running;
            self.control.1.notify_all();
        }
    }

    fn close(&self) {
        let (state_cb, cancel) = {
            let mut ctrl = self.control.0.lock().unwrap_or_else(|e| e.into_inner());
            if ctrl.mode == RunMode::Closed {
                return;
            }
            ctrl.mode = RunMode::Closed;
            let cancel = ctrl.active_cancel.take();
            let cb = ctrl.on_state.take();
            self.control.1.notify_all();
            (cb, cancel)
        };
        if let Some(flag) = cancel {
            flag.store(true, Ordering::Release);
        }
        if let Some(cb) = state_cb {
            cb(RealtimeConnectionState::Closed);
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
                let mode = ctrl_for_state
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .mode;
                if cancel_for_state.load(Ordering::Acquire) && mode != RunMode::Closed {
                    return;
                }
                if mode == RunMode::Paused && st == SseConnectionState::Closed {
                    return;
                }
                if mode == RunMode::Closed && st != SseConnectionState::Closed {
                    return;
                }
                state_cb(map_sse_state(st));
            })
            .on_error(move |err| {
                if cancel_for_err.load(Ordering::Acquire) {
                    return;
                }
                let mode = ctrl_for_err
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .mode;
                if mode != RunMode::Running {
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
                        let id_opt = if ev.id.is_empty() {
                            None
                        } else {
                            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
                            ctrl.last_event_id = Some(ev.id.clone());
                            Some(ev.id)
                        };
                        let still_running = control
                            .0
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .mode
                            == RunMode::Running;
                        if !still_running {
                            break;
                        }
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
                            ctrl.last_event_id = Some(latest.to_owned());
                        }
                        break;
                    }
                }
            }
        }

        let was_cancelled = cancel.load(Ordering::Acquire);
        let next_mode = {
            let mut ctrl = control.0.lock().unwrap_or_else(|e| e.into_inner());
            ctrl.active_cancel = None;
            if ctrl.mode == RunMode::Running && !was_cancelled {
                ctrl.mode = RunMode::Closed;
            }
            ctrl.mode
        };
        match next_mode {
            RunMode::Paused | RunMode::Running => continue,
            RunMode::Closed => {
                on_state(RealtimeConnectionState::Closed);
                return;
            }
        }
    }
}
