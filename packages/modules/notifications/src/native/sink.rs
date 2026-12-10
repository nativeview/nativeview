//! Event queues and Direct-FFI sink fan-out shared by every native OS host.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};

use nativeview_abi::{NvDirectEventSink, SurfaceToken};

use crate::contract::{
    MAX_NOTIFICATION_PENDING_EVENTS, PendingNotificationEventQueue, PendingPushMessageQueue,
};
use crate::spec::{
    NotificationEventKind, NotificationEventRecord, emit_notifications_clicked,
    emit_notifications_dismissed,
};
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
use crate::spec::{PushRegistration, emit_notifications_push_token_changed};
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows",
    test
))]
use crate::spec::{PushMessageRecord, emit_notifications_push_received};

thread_local! {
    /// Owners (`NativeNotificationsInner` addresses) of the emits currently on this thread's stack,
    /// innermost last. A stack (not a single slot) keeps nested cross-instance emits
    /// (`host_1 -> host_2 -> host_1.set_event_sink(None)`) from miscounting this thread's own frames.
    static ACTIVE_EMITS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Number of emits owned by `owner` that are on the current thread's stack.
#[inline]
fn emits_on_this_thread(owner: usize) -> usize {
    ACTIVE_EMITS.with(|stack| stack.borrow().iter().filter(|&&o| o == owner).count())
}

/// One push event awaiting delivery to the sink.
enum Emission {
    Event(NotificationEventRecord),
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows",
        test
    ))]
    Push(PushMessageRecord),
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
    Token(PushRegistration),
}

#[derive(Default)]
struct EventSinkState {
    sink: Option<NvDirectEventSink>,
    in_flight_emits: usize,
    /// Emissions that arrived while no sink was bound (cold-launch taps, early pushes).
    backlog: VecDeque<Emission>,
}

/// Pops this emit from [`ACTIVE_EMITS`] and releases its in-flight slot, waking drain waiters.
struct EmitScopeGuard<'a> {
    inner: &'a NativeNotificationsInner,
}

impl<'a> EmitScopeGuard<'a> {
    /// Registers an emit already counted in `in_flight_emits` on this thread's stack.
    fn enter(inner: &'a NativeNotificationsInner) -> Self {
        ACTIVE_EMITS.with(|stack| stack.borrow_mut().push(inner.owner_addr()));
        Self { inner }
    }
}

impl Drop for EmitScopeGuard<'_> {
    fn drop(&mut self) {
        ACTIVE_EMITS.with(|stack| {
            let _ = stack.borrow_mut().pop();
        });
        let mut state = self
            .inner
            .event_sink
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.in_flight_emits -= 1;
        self.inner.event_sink_cond.notify_all();
    }
}

/// Shared state between the backend and OS callbacks (held via `Weak` by the OS host).
#[derive(Default)]
pub(crate) struct NativeNotificationsInner {
    pub(super) events: Mutex<PendingNotificationEventQueue>,
    pub(super) push_messages: Mutex<PendingPushMessageQueue>,
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
    pub(super) registration: Mutex<Option<PushRegistration>>,
    event_sink: Mutex<EventSinkState>,
    event_sink_cond: Condvar,
}

impl NativeNotificationsInner {
    #[inline]
    fn owner_addr(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    /// Replaces the push sink and blocks until every emit on other threads has returned, so the
    /// previous `sink_ctx` may be freed as soon as this returns. Attaching a sink then replays the
    /// backlog collected while none was bound (cold-launch taps, early pushes, the latest token).
    ///
    /// Waits on every call (not only when a sink was present): a concurrent second clear must not
    /// return while an emit started under the first sink is still running. Emits on this thread's
    /// own stack (re-entrant calls from inside `emit_fn`) are excluded to avoid self-deadlock.
    pub(crate) fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        let own_emits = emits_on_this_thread(self.owner_addr());
        let replay = {
            let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
            state.sink = sink;
            while state.in_flight_emits > own_emits {
                state = self
                    .event_sink_cond
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
            if state.sink.is_some() {
                std::mem::take(&mut state.backlog)
            } else {
                VecDeque::new()
            }
        };
        for emission in replay {
            self.emit(emission);
        }
    }

    #[cfg(test)]
    pub(crate) fn on_os_event(
        &self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
    ) {
        self.on_os_event_record(NotificationEventRecord {
            kind,
            id: id.to_owned(),
            action_id: None,
            action_index,
            reply_text: None,
            url: None,
            data: Vec::new(),
            is_remote: false,
            foreground: action_index.is_none(),
        });
    }

    /// Queues a validated record for `poll_events` and emits it (or backlogs it without a sink).
    pub(crate) fn on_os_event_record(&self, record: NotificationEventRecord) {
        let record = {
            let mut q = self.events.lock().unwrap_or_else(|e| e.into_inner());
            match q.push_record(record) {
                Ok(stored) => stored.clone(),
                Err(_) => return,
            }
        };
        self.emit(Emission::Event(record));
    }

    /// Queues a remote push for `poll_push_messages` and emits `push_received`.
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows",
        test
    ))]
    pub(crate) fn on_push_message(&self, message: PushMessageRecord) {
        let message = {
            let mut q = self.push_messages.lock().unwrap_or_else(|e| e.into_inner());
            match q.push_message(message) {
                Ok(stored) => stored.clone(),
                Err(_) => return,
            }
        };
        self.emit(Emission::Push(message));
    }

    /// Caches the registration (`current_push_registration`) and emits `push_token_changed`.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
    pub(crate) fn on_push_token_changed(&self, registration: PushRegistration) {
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
        {
            *self.registration.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(registration.clone());
        }
        {
            let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
            state.backlog.retain(|e| !matches!(e, Emission::Token(_)));
        }
        self.emit(Emission::Token(registration));
    }

    /// Forgets the cached registration and any `push_token_changed` still waiting for a sink, so an
    /// unregistered token is never replayed to a sink attached later.
    #[cfg(any(target_os = "macos", target_os = "ios", test))]
    pub(crate) fn clear_push_registration(&self) {
        *self.registration.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        state.backlog.retain(|e| !matches!(e, Emission::Token(_)));
    }

    fn emit(&self, emission: Emission) {
        let sink = {
            let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sink) = state.sink else {
                if state.backlog.len() >= MAX_NOTIFICATION_PENDING_EVENTS {
                    state.backlog.pop_front();
                }
                state.backlog.push_back(emission);
                return;
            };
            state.in_flight_emits += 1;
            sink
        };
        let _guard = EmitScopeGuard::enter(self);
        let target = SurfaceToken::NULL;
        let _ = match emission {
            Emission::Event(record) if record.kind == NotificationEventKind::Dismissed => {
                emit_notifications_dismissed(sink, target, &record.id)
            }
            Emission::Event(record) => emit_notifications_clicked(sink, target, record),
            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "linux",
                target_os = "windows",
                test
            ))]
            Emission::Push(message) => emit_notifications_push_received(sink, target, message),
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux", test))]
            Emission::Token(reg) => emit_notifications_push_token_changed(sink, target, reg),
        };
    }
}
