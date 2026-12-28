//! Browser [`WebSseRealtimeSource`] adapter (zero `web-sys`), portable SSE-to-Realtime mapping
//! helpers, and unified [`attach_browser_data_lifecycle`] coordinating `QueryClient`,
//! `EntityStore` offline gating, and `RealtimeBridge` pause/resume across visibility and
//! connectivity transitions.

use core::cell::Cell;

use nativeview_http::sse::{SseConnectionState, SseEvent, SseStreamError};
use nativeview_query::{
    EntityStore, QueryClient, RealtimeBridge, RealtimeConnectionState, RealtimeError,
    RealtimeRawEvent,
};

use crate::transport::LifecycleGuard;

/// Converts an [`SseConnectionState`] into the target-independent [`RealtimeConnectionState`].
#[inline]
pub const fn sse_state_to_realtime(state: SseConnectionState) -> RealtimeConnectionState {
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

/// Converts an [`SseStreamError`] into the target-independent [`RealtimeError`].
pub fn sse_error_to_realtime(err: &SseStreamError) -> RealtimeError {
    match err {
        SseStreamError::Unauthorized(code) => RealtimeError::Unauthorized(*code),
        SseStreamError::Forbidden(code) => RealtimeError::Forbidden(*code),
        SseStreamError::HttpStatus(code) => RealtimeError::HttpStatus(*code),
        SseStreamError::Transport(msg) => RealtimeError::Transport(msg.clone()),
        SseStreamError::FrameTooLarge => RealtimeError::FrameTooLarge,
    }
}

/// Converts a parsed [`SseEvent`] into a [`RealtimeRawEvent`] (normalizing empty IDs to `None`).
pub fn sse_event_to_realtime(ev: SseEvent) -> RealtimeRawEvent {
    let id = (!ev.id.is_empty()).then_some(ev.id);
    RealtimeRawEvent {
        event: ev.event,
        data: ev.data,
        id,
    }
}

/// Portable state machine driving [`QueryClient`] focus/online revalidation, [`EntityStore`]
/// offline gating, and [`RealtimeBridge`] pause/resume across visibility and network changes.
///
/// Tracks `hidden` and `offline` independently so a tab that regains network connectivity while
/// hidden stays paused until it returns to the foreground, and a tab returning to the foreground
/// while offline stays paused until network connectivity returns.
pub struct BrowserDataLifecycleDriver<T, C> {
    client: QueryClient<T, C>,
    entities: Option<EntityStore>,
    realtime: Option<RealtimeBridge>,
    hidden: Cell<bool>,
    offline: Cell<bool>,
    paused_by_lifecycle: Cell<bool>,
}

impl<T, C> BrowserDataLifecycleDriver<T, C> {
    /// Creates a new lifecycle driver with explicit initial `hidden` and `offline` flags,
    /// immediately syncing [`EntityStore::set_offline`] and pausing realtime if starting hidden
    /// or offline (without claiming ownership over an already-paused or closed realtime stream).
    pub fn new(
        client: QueryClient<T, C>,
        entities: Option<EntityStore>,
        realtime: Option<RealtimeBridge>,
        initially_hidden: bool,
        initially_offline: bool,
    ) -> Self {
        if initially_offline && let Some(ref store) = entities {
            store.set_offline(true);
        }
        let driver = Self {
            client,
            entities,
            realtime,
            hidden: Cell::new(initially_hidden),
            offline: Cell::new(initially_offline),
            paused_by_lifecycle: Cell::new(false),
        };
        if initially_hidden || initially_offline {
            driver.pause_realtime_if_owned();
        }
        driver
    }

    fn pause_realtime_if_owned(&self) {
        if !self.paused_by_lifecycle.get()
            && let Some(ref rt) = self.realtime
            && !matches!(
                rt.state(),
                RealtimeConnectionState::Paused | RealtimeConnectionState::Closed
            )
        {
            self.paused_by_lifecycle.set(true);
            rt.pause();
        }
    }

    fn resume_realtime_if_owned(&self) {
        if !self.hidden.get()
            && !self.offline.get()
            && self.paused_by_lifecycle.replace(false)
            && let Some(ref rt) = self.realtime
        {
            rt.resume();
        }
    }

    /// Handles `visibilitychange -> visible` or `window.focus`: invalidates focus-eligible stale
    /// queries and resumes realtime when online if this driver paused it.
    pub fn on_focus(&self) {
        self.hidden.set(false);
        let handles = self.client.on_window_focus();
        self.client.invalidate_handles(&handles);
        self.resume_realtime_if_owned();
    }

    /// Handles `visibilitychange -> hidden`: pauses realtime while backgrounded unless already
    /// user-paused or closed.
    pub fn on_hidden(&self) {
        self.hidden.set(true);
        self.pause_realtime_if_owned();
    }

    /// Handles `window.online`: clears [`EntityStore`] offline gating, invalidates
    /// reconnect-eligible queries, and resumes realtime when visible if this driver paused it.
    pub fn on_online(&self) {
        self.offline.set(false);
        if let Some(ref store) = self.entities {
            store.set_offline(false);
        }
        let handles = self.client.on_network_online();
        self.client.invalidate_handles(&handles);
        self.resume_realtime_if_owned();
    }

    /// Handles `window.offline`: enables [`EntityStore`] offline gating and pauses realtime unless
    /// already user-paused or closed.
    pub fn on_offline(&self) {
        self.offline.set(true);
        if let Some(ref store) = self.entities {
            store.set_offline(true);
        }
        self.pause_realtime_if_owned();
    }
}

/// Attaches browser `visibilitychange`, `focus`, `online`, and `offline` listeners wired to
/// `client`, optional `entities`, and optional `realtime`, detaching all listeners when the
/// returned [`LifecycleGuard`] drops.
///
/// On non-`wasm32` targets (or without `feature = "web-dom"`), returns an inert [`LifecycleGuard`]
/// so cross-platform app startup code compiles unconditionally.
pub fn attach_browser_data_lifecycle<T, C>(
    client: QueryClient<T, C>,
    entities: Option<EntityStore>,
    realtime: Option<RealtimeBridge>,
) -> LifecycleGuard
where
    T: 'static,
    C: 'static,
{
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
    {
        use std::rc::Rc;

        let driver = Rc::new(BrowserDataLifecycleDriver::new(
            client,
            entities,
            realtime,
            crate::js_fetch::is_document_hidden(),
            crate::js_fetch::is_browser_offline(),
        ));
        let d_focus = Rc::clone(&driver);
        let d_hidden = Rc::clone(&driver);
        let d_online = Rc::clone(&driver);
        let d_offline = driver;
        LifecycleGuard::from_js(crate::js_fetch::attach_js_data_lifecycle(
            Box::new(move || d_focus.on_focus()),
            Box::new(move || d_hidden.on_hidden()),
            Box::new(move || d_online.on_online()),
            Box::new(move || d_offline.on_offline()),
        ))
    }

    #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom")))]
    {
        let _ = (client, entities, realtime);
        LifecycleGuard::inert()
    }
}

/// Zero-`web-sys` browser Server-Sent Events [`nativeview_query::RealtimeSource`] backed by
/// [`crate::connect_sse`] and [`crate::SseHandle`].
#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
pub struct WebSseRealtimeSource {
    config: crate::sse::SseConfig,
    handle: core::cell::RefCell<Option<crate::sse::SseHandle>>,
    started: Cell<bool>,
    paused: Cell<bool>,
    closed: Cell<bool>,
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl WebSseRealtimeSource {
    /// Creates a new browser SSE realtime source from `config`.
    #[must_use]
    pub fn new(config: crate::sse::SseConfig) -> Self {
        Self {
            config,
            handle: core::cell::RefCell::new(None),
            started: Cell::new(false),
            paused: Cell::new(false),
            closed: Cell::new(false),
        }
    }

    /// Returns a reference to the underlying [`crate::SseConfig`].
    #[must_use]
    #[inline]
    pub fn config(&self) -> &crate::sse::SseConfig {
        &self.config
    }

    /// Converges `handle` to `self.closed` / `self.paused` strictly outside any `RefCell` borrow
    /// so synchronous state callbacks may freely call `pause`, `resume`, or `close` without
    /// triggering a `BorrowMutError` or leaking an open stream.
    fn store_or_reconcile(&self, handle: crate::sse::SseHandle) {
        loop {
            if self.closed.get() {
                handle.close();
                return;
            }
            let cur_state = handle.state();
            let want_paused = self.paused.get();
            let is_paused = cur_state == SseConnectionState::Paused;
            if want_paused && !is_paused && !handle.is_closed() {
                handle.pause();
                if handle.state() != cur_state {
                    continue;
                }
            } else if !want_paused && is_paused && !handle.is_closed() {
                handle.resume();
                if handle.state() != cur_state {
                    continue;
                }
            }
            if self.closed.get() {
                handle.close();
                return;
            }
            let prev = self.handle.borrow_mut().replace(handle);
            if let Some(old) = prev {
                old.close();
            }
            return;
        }
    }
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl nativeview_query::RealtimeSource for WebSseRealtimeSource {
    fn start(
        &self,
        on_event: nativeview_query::RealtimeEventCallback,
        on_state: nativeview_query::RealtimeStateCallback,
        on_error: nativeview_query::RealtimeErrorCallback,
    ) {
        if self.closed.get() || self.started.get() {
            return;
        }
        self.started.set(true);
        let state_cb = nativeview_query::Shared::clone(&on_state);
        let err_cb = nativeview_query::Shared::clone(&on_error);
        let callbacks = crate::sse::SseCallbacks::new(move |ev| {
            on_event(sse_event_to_realtime(ev));
        })
        .on_state_change(move |st| {
            state_cb(sse_state_to_realtime(st));
        })
        .on_error(move |err| {
            err_cb(sse_error_to_realtime(&err));
        });

        match crate::sse::connect_sse(self.config.clone(), callbacks) {
            Ok(handle) => {
                self.store_or_reconcile(handle);
            }
            Err(err) => {
                on_error(sse_error_to_realtime(&err));
                on_state(RealtimeConnectionState::Closed);
            }
        }
    }

    fn pause(&self) {
        self.paused.set(true);
        if let Some(handle) = self.handle.borrow_mut().take() {
            handle.pause();
            self.store_or_reconcile(handle);
        }
    }

    fn resume(&self) {
        self.paused.set(false);
        if let Some(handle) = self.handle.borrow_mut().take() {
            handle.resume();
            self.store_or_reconcile(handle);
        }
    }

    fn close(&self) {
        self.closed.set(true);
        if let Some(handle) = self.handle.borrow_mut().take() {
            handle.close();
        }
    }
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi"), feature = "web-dom"))]
impl Drop for WebSseRealtimeSource {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.get_mut().take() {
            handle.close();
        }
    }
}
