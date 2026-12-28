//! Zero-`web-sys` browser Server-Sent Events client over `globalThis.fetch`, `AbortController`,
//! and `ReadableStream`, powered by the shared sans-I/O [`SseParser`] and [`SseReconnectConfig`].

mod bridge;

use core::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Uint8Array};
use nativeview_http::sse::{
    is_event_stream_content_type, SseConnectionState, SseEvent, SseParser, SseStreamError,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use crate::sse::{SseCallbacks, SseConfig};

use bridge::{nv_sse_clear_timeout, nv_sse_set_timeout, nv_start_sse_fetch};

struct ActiveFetchClosures {
    _on_head: Closure<dyn FnMut(u16, String) -> bool>,
    _on_chunk: Closure<dyn FnMut(Uint8Array) -> bool>,
    _on_end: Closure<dyn FnMut()>,
    _on_err: Closure<dyn FnMut(String)>,
}

#[allow(dead_code)] // Fields are retained solely to keep JS closures alive until callback unwind.
enum RetiredClosure {
    Fetch(ActiveFetchClosures),
    Timer(Closure<dyn FnMut()>),
}

struct SseInner {
    config: SseConfig,
    parser: SseParser,
    state: SseConnectionState,
    closed: bool,
    paused: bool,
    reconnect_count: u32,
    backoff_attempt: u32,
    generation: u64,
    in_js_callback: u32,
    abort_fn: Option<Function>,
    timer_id: Option<i32>,
    active_closures: Option<ActiveFetchClosures>,
    timer_closure: Option<Closure<dyn FnMut()>>,
    retired_closures: Vec<RetiredClosure>,
    on_event: Option<Box<dyn FnMut(SseEvent)>>,
    on_state_change: Option<Box<dyn FnMut(SseConnectionState)>>,
    on_error: Option<Box<dyn FnMut(SseStreamError)>>,
    scratch: Vec<u8>,
}

impl SseInner {
    fn retire_fetch(&mut self) {
        if let Some(abort) = self.abort_fn.take() {
            let _ = abort.call0(&JsValue::NULL);
        }
        if let Some(closures) = self.active_closures.take()
            && self.in_js_callback > 0
        {
            self.retired_closures.push(RetiredClosure::Fetch(closures));
        }
    }

    fn retire_timer(&mut self) {
        if let Some(id) = self.timer_id.take() {
            nv_sse_clear_timeout(id);
        }
        if let Some(closure) = self.timer_closure.take()
            && self.in_js_callback > 0
        {
            self.retired_closures.push(RetiredClosure::Timer(closure));
        }
    }

    fn flush_retired_if_idle(&mut self) {
        if self.in_js_callback == 0 {
            self.retired_closures.clear();
            if self.closed {
                self.on_event = None;
                self.on_state_change = None;
                self.on_error = None;
            }
        }
    }
}

/// RAII guard tracking active JS-to-Rust re-entry depth so `wasm_bindgen::Closure` objects are
/// never dropped while currently executing on the JavaScript call stack.
struct JsCallbackGuard {
    inner: Rc<RefCell<SseInner>>,
}

impl JsCallbackGuard {
    fn enter(inner: &Rc<RefCell<SseInner>>) -> Self {
        inner.borrow_mut().in_js_callback += 1;
        Self {
            inner: Rc::clone(inner),
        }
    }
}

impl Drop for JsCallbackGuard {
    fn drop(&mut self) {
        let mut st = self.inner.borrow_mut();
        st.in_js_callback = st.in_js_callback.saturating_sub(1);
        st.flush_retired_if_idle();
    }
}

fn emit_state(inner: &Rc<RefCell<SseInner>>, next: SseConnectionState) {
    let mut cb = {
        let mut st = inner.borrow_mut();
        if st.state == next {
            return;
        }
        st.state = next;
        st.on_state_change.take()
    };
    if let Some(ref mut f) = cb {
        f(next);
    }
    let mut st = inner.borrow_mut();
    if !st.closed && st.on_state_change.is_none() {
        st.on_state_change = cb;
    }
}

fn emit_error(inner: &Rc<RefCell<SseInner>>, err: SseStreamError) {
    let mut cb = inner.borrow_mut().on_error.take();
    if let Some(ref mut f) = cb {
        f(err);
    }
    let mut st = inner.borrow_mut();
    if !st.closed && st.on_error.is_none() {
        st.on_error = cb;
    }
}

fn emit_events(inner: &Rc<RefCell<SseInner>>, epoch: u64, events: Vec<SseEvent>) -> bool {
    for ev in events {
        let mut cb = {
            let mut st = inner.borrow_mut();
            if st.closed || st.paused || st.generation != epoch {
                return false;
            }
            st.on_event.take()
        };
        if let Some(ref mut f) = cb {
            f(ev);
        }
        let mut st = inner.borrow_mut();
        if !st.closed && st.on_event.is_none() {
            st.on_event = cb;
        }
        if st.closed || st.paused || st.generation != epoch {
            return false;
        }
    }
    let st = inner.borrow();
    !st.closed && !st.paused && st.generation == epoch
}

fn close_inner(inner: &Rc<RefCell<SseInner>>) {
    let should_emit = {
        let mut st = inner.borrow_mut();
        if st.closed {
            return;
        }
        st.closed = true;
        st.paused = false;
        st.generation = st.generation.wrapping_add(1);
        st.retire_timer();
        st.retire_fetch();
        st.state != SseConnectionState::Closed
    };
    if should_emit {
        emit_state(inner, SseConnectionState::Closed);
    }
    inner.borrow_mut().flush_retired_if_idle();
}

fn schedule_reconnect_or_close(inner: &Rc<RefCell<SseInner>>) {
    let scheduled = {
        let mut st = inner.borrow_mut();
        if st.closed || st.paused {
            return;
        }
        if !st.config.reconnect.enabled || st.reconnect_count >= st.config.reconnect.max_reconnects
        {
            None
        } else {
            st.reconnect_count += 1;
            st.backoff_attempt = st.backoff_attempt.saturating_add(1);
            let attempt = st.backoff_attempt;
            let delay_ms = st
                .config
                .reconnect
                .delay_ms_for_attempt(attempt, st.parser.retry_ms());
            st.generation = st.generation.wrapping_add(1);
            let epoch = st.generation;
            Some((epoch, attempt, delay_ms))
        }
    };

    let Some((epoch, attempt, delay_ms)) = scheduled else {
        close_inner(inner);
        return;
    };

    emit_state(
        inner,
        SseConnectionState::Reconnecting { attempt, delay_ms },
    );

    {
        let st = inner.borrow();
        if st.closed || st.paused || st.generation != epoch {
            return;
        }
    }

    let timer_inner = Rc::clone(inner);
    let cb = Closure::<dyn FnMut()>::new(move || {
        let _guard = JsCallbackGuard::enter(&timer_inner);
        let should_connect = {
            let mut st = timer_inner.borrow_mut();
            st.timer_id = None;
            if let Some(c) = st.timer_closure.take() {
                st.retired_closures.push(RetiredClosure::Timer(c));
            }
            !st.closed && !st.paused && st.generation == epoch
        };
        if should_connect {
            start_fetch(&timer_inner);
        }
    });
    let clamped_ms = delay_ms.min(i32::MAX as u64) as i32;
    let id = nv_sse_set_timeout(cb.as_ref(), clamped_ms);
    let mut st = inner.borrow_mut();
    st.timer_id = Some(id);
    st.timer_closure = Some(cb);
}

fn start_fetch(inner: &Rc<RefCell<SseInner>>) {
    let (epoch, url, creds, header_pairs) = {
        let mut st = inner.borrow_mut();
        if st.closed || st.paused {
            return;
        }
        st.retire_timer();
        st.retire_fetch();
        st.generation = st.generation.wrapping_add(1);
        let epoch = st.generation;
        let last_id = st.parser.last_event_id().to_owned();
        let headers = st
            .config
            .build_request_headers((!last_id.is_empty()).then_some(last_id.as_str()));
        let arr = Array::new_with_length((headers.len() * 2) as u32);
        for (idx, (k, v)) in headers.iter().enumerate() {
            arr.set((idx * 2) as u32, JsValue::from_str(k));
            arr.set((idx * 2 + 1) as u32, JsValue::from_str(v));
        }
        (
            epoch,
            st.config.url.clone(),
            st.config.credentials.as_js_str(),
            arr,
        )
    };

    let head_inner = Rc::clone(inner);
    let on_head = Closure::<dyn FnMut(u16, String) -> bool>::new(
        move |status: u16, content_type: String| -> bool {
        let _guard = JsCallbackGuard::enter(&head_inner);
        {
            let st = head_inner.borrow();
            if st.closed || st.paused || st.generation != epoch {
                return false;
            }
        }
        if status == 204 {
            close_inner(&head_inner);
            return false;
        }
        if status != 200 {
            let err = SseStreamError::from_http_status(status);
            let retryable = err.is_retryable();
            head_inner.borrow_mut().retire_fetch();
            emit_error(&head_inner, err);
            let active = {
                let st = head_inner.borrow();
                !st.closed && !st.paused && st.generation == epoch
            };
            if active {
                if retryable {
                    schedule_reconnect_or_close(&head_inner);
                } else {
                    close_inner(&head_inner);
                }
            }
            return false;
        }
        if !is_event_stream_content_type(&content_type) {
            head_inner.borrow_mut().retire_fetch();
            emit_error(
                &head_inner,
                SseStreamError::Transport(
                    "SSE response missing Content-Type: text/event-stream".to_owned(),
                ),
            );
            close_inner(&head_inner);
            return false;
        }
        {
            let mut st = head_inner.borrow_mut();
            st.parser.reset_for_reconnect();
            st.backoff_attempt = 0;
        }
        emit_state(&head_inner, SseConnectionState::Connected);
        let st = head_inner.borrow();
        !st.closed && !st.paused && st.generation == epoch
    });

    let chunk_inner = Rc::clone(inner);
    let on_chunk = Closure::<dyn FnMut(Uint8Array) -> bool>::new(move |arr: Uint8Array| -> bool {
        let _guard = JsCallbackGuard::enter(&chunk_inner);
        let events_or_err = {
            let mut st = chunk_inner.borrow_mut();
            if st.closed || st.paused || st.generation != epoch {
                return false;
            }
            let len = arr.byte_length() as usize;
            st.scratch.resize(len, 0);
            arr.copy_to(&mut st.scratch);
            let SseInner {
                parser, scratch, ..
            } = &mut *st;
            match parser.try_push_sse_bytes(scratch) {
                Ok(()) => {
                    let mut events = Vec::new();
                    while let Some(ev) = parser.next_event() {
                        events.push(ev);
                    }
                    Ok(events)
                }
                Err(err) => Err(err),
            }
        };
        match events_or_err {
            Ok(events) => emit_events(&chunk_inner, epoch, events),
            Err(err) => {
                chunk_inner.borrow_mut().retire_fetch();
                emit_error(&chunk_inner, err);
                close_inner(&chunk_inner);
                false
            }
        }
    });

    let end_inner = Rc::clone(inner);
    let on_end = Closure::<dyn FnMut()>::new(move || {
        let _guard = JsCallbackGuard::enter(&end_inner);
        let trailing = {
            let mut st = end_inner.borrow_mut();
            if st.closed || st.paused || st.generation != epoch {
                return;
            }
            st.parser.finish();
            let mut events = Vec::new();
            while let Some(ev) = st.parser.next_event() {
                events.push(ev);
            }
            st.retire_fetch();
            events
        };
        if !emit_events(&end_inner, epoch, trailing) {
            return;
        }
        schedule_reconnect_or_close(&end_inner);
    });

    let err_inner = Rc::clone(inner);
    let on_err = Closure::<dyn FnMut(String)>::new(move |msg: String| {
        let _guard = JsCallbackGuard::enter(&err_inner);
        {
            let mut st = err_inner.borrow_mut();
            if st.closed || st.paused || st.generation != epoch {
                return;
            }
            st.retire_fetch();
        }
        emit_error(&err_inner, SseStreamError::Transport(msg));
        let still_active = {
            let st = err_inner.borrow();
            !st.closed && !st.paused && st.generation == epoch
        };
        if still_active {
            schedule_reconnect_or_close(&err_inner);
        }
    });

    let abort_fn = nv_start_sse_fetch(
        &url,
        creds,
        &header_pairs,
        on_head.as_ref(),
        on_chunk.as_ref(),
        on_end.as_ref(),
        on_err.as_ref(),
    );

    let mut st = inner.borrow_mut();
    if st.closed || st.paused || st.generation != epoch {
        let _ = abort_fn.call0(&JsValue::NULL);
        return;
    }
    st.abort_fn = Some(abort_fn);
    st.active_closures = Some(ActiveFetchClosures {
        _on_head: on_head,
        _on_chunk: on_chunk,
        _on_end: on_end,
        _on_err: on_err,
    });
}

/// Drop-safe handle to an active browser SSE connection.
///
/// Dropping [`SseHandle`] automatically calls [`Self::close`], aborting the underlying
/// `AbortController`, cancelling any scheduled reconnect timer, and releasing all JS closures.
pub struct SseHandle {
    inner: Rc<RefCell<SseInner>>,
}

impl SseHandle {
    /// Returns the current [`SseConnectionState`].
    #[must_use]
    pub fn state(&self) -> SseConnectionState {
        self.inner.borrow().state
    }

    /// Returns the most recent dispatched `Last-Event-ID`.
    #[must_use]
    pub fn last_event_id(&self) -> String {
        self.inner.borrow().parser.last_event_id().to_owned()
    }

    /// Returns the latest server-provided `retry:` delay in milliseconds, if any.
    #[must_use]
    pub fn retry_ms(&self) -> Option<u64> {
        self.inner.borrow().parser.retry_ms()
    }

    /// Returns `true` once the stream has permanently closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inner.borrow().closed
    }

    /// Pauses the SSE stream, aborting any active fetch or reconnect timer without closing.
    ///
    /// Call [`Self::resume`] to reconnect from the last observed `Last-Event-ID`.
    pub fn pause(&self) {
        let should_emit = {
            let mut st = self.inner.borrow_mut();
            if st.closed || st.paused {
                return;
            }
            st.paused = true;
            st.generation = st.generation.wrapping_add(1);
            st.retire_timer();
            st.retire_fetch();
            true
        };
        if should_emit {
            emit_state(&self.inner, SseConnectionState::Paused);
        }
    }

    /// Resumes a paused SSE stream, reconnecting immediately with `Last-Event-ID`.
    pub fn resume(&self) {
        let should_start = {
            let mut st = self.inner.borrow_mut();
            if st.closed || !st.paused {
                return;
            }
            st.paused = false;
            true
        };
        if should_start {
            emit_state(&self.inner, SseConnectionState::Connecting);
            start_fetch(&self.inner);
        }
    }

    /// Permanently closes the SSE stream, aborting any active fetch and reconnect timer
    /// (idempotent).
    pub fn close(&self) {
        close_inner(&self.inner);
    }
}

impl Drop for SseHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// Browser Server-Sent Events client backed by `globalThis.fetch`, `AbortController`, and
/// `ReadableStream` (zero `web-sys`).
#[derive(Debug, Clone)]
pub struct WebSseClient {
    config: SseConfig,
}

impl WebSseClient {
    /// Creates a new [`WebSseClient`] from `config`.
    #[must_use]
    pub fn new(config: SseConfig) -> Self {
        Self { config }
    }

    /// Returns a reference to the client's [`SseConfig`].
    #[must_use]
    #[inline]
    pub fn config(&self) -> &SseConfig {
        &self.config
    }

    /// Opens a live SSE connection using this client's configuration and `callbacks`.
    pub fn connect(&self, callbacks: SseCallbacks) -> Result<SseHandle, SseStreamError> {
        connect_sse(self.config.clone(), callbacks)
    }
}

/// Connects a browser Server-Sent Events stream using `config` and `callbacks`, returning a
/// drop-safe [`SseHandle`] that aborts the underlying fetch on drop or [`SseHandle::close`].
pub fn connect_sse(
    config: SseConfig,
    callbacks: SseCallbacks,
) -> Result<SseHandle, SseStreamError> {
    config.validate()?;
    let parser = match config.last_event_id.as_deref() {
        Some(id) => SseParser::with_last_event_id_and_cap(id, config.max_event_bytes),
        None => SseParser::with_max_event_bytes(config.max_event_bytes),
    };
    let inner = Rc::new(RefCell::new(SseInner {
        config,
        parser,
        state: SseConnectionState::Closed,
        closed: false,
        paused: false,
        reconnect_count: 0,
        backoff_attempt: 0,
        generation: 0,
        in_js_callback: 0,
        abort_fn: None,
        timer_id: None,
        active_closures: None,
        timer_closure: None,
        retired_closures: Vec::new(),
        on_event: Some(callbacks.on_event),
        on_state_change: callbacks.on_state_change,
        on_error: callbacks.on_error,
        scratch: Vec::new(),
    }));
    emit_state(&inner, SseConnectionState::Connecting);
    start_fetch(&inner);
    Ok(SseHandle { inner })
}
