//! Native OS notifications backend wrapping the canonical Apple (`UNUserNotificationCenter`),
//! Linux (`org.freedesktop.Notifications` / Portal over pure `GIO`), and Windows cores.

use std::cell::RefCell;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::contract::{
    MAX_NOTIFICATION_ACTIONS, PendingNotificationEventQueue, PendingPushMessageQueue,
    sanitize_notification_channel_if_unchecked, sanitize_notification_request_if_unchecked,
    validate_notification_channel_id_if_unchecked, validate_notification_id_if_unchecked,
    validate_push_register_config_if_unchecked,
};
use crate::spec::{
    ForegroundPresentation, NotificationChannelSpec, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsCapabilities,
    PendingNotificationInfo, PushMessageRecord, PushRegisterConfig, PushRegistration,
    emit_notifications_clicked, emit_notifications_dismissed,
};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(test)]
mod tests;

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

struct EventSinkState {
    sink: Option<NvDirectEventSink>,
    in_flight_emits: usize,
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

pub(crate) struct NativeNotificationsInner {
    events: Mutex<PendingNotificationEventQueue>,
    push_messages: Mutex<PendingPushMessageQueue>,
    event_sink: Mutex<EventSinkState>,
    event_sink_cond: Condvar,
}

impl NativeNotificationsInner {
    #[inline]
    fn owner_addr(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    /// Replaces the push sink and blocks until every emit on other threads has returned, so the
    /// previous `sink_ctx` may be freed as soon as this returns.
    ///
    /// Waits on every call (not only when a sink was present): a concurrent second clear must not
    /// return while an emit started under the first sink is still running. Emits on this thread's
    /// own stack (re-entrant calls from inside `emit_fn`) are excluded to avoid self-deadlock.
    pub(crate) fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        let own_emits = emits_on_this_thread(self.owner_addr());
        let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        state.sink = sink;
        while state.in_flight_emits > own_emits {
            state = self
                .event_sink_cond
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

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
        });
    }

    /// Queues `record` (validated and normalized) and forwards the queued copy to the push sink.
    pub(crate) fn on_os_event_record(&self, record: NotificationEventRecord) {
        let record = {
            let mut q = self.events.lock().unwrap_or_else(|e| e.into_inner());
            match q.push_record(record) {
                Ok(stored) => stored.clone(),
                Err(_) => return,
            }
        };
        let sink = {
            let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sink) = state.sink else {
                return;
            };
            state.in_flight_emits += 1;
            sink
        };
        let _guard = EmitScopeGuard::enter(self);
        match record.kind {
            NotificationEventKind::Clicked | NotificationEventKind::Replied => {
                let _ = emit_notifications_clicked(sink, SurfaceToken::NULL, record);
            }
            NotificationEventKind::Dismissed => {
                let _ = emit_notifications_dismissed(sink, SurfaceToken::NULL, &record.id);
            }
        }
    }
}

/// Native OS [`NotificationsBackend`] backed by canonical Apple, Linux GIO D-Bus, and Windows cores.
pub struct NativeNotifications {
    inner: Arc<NativeNotificationsInner>,
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "linux",
        target_os = "windows"
    ))]
    os_host: platform::OsHost,
}

impl fmt::Debug for NativeNotifications {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeNotifications").finish()
    }
}

impl Default for NativeNotifications {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeNotifications {
    /// Creates a native OS notifications backend and registers platform interaction callbacks.
    pub fn new() -> Self {
        let inner = Arc::new(NativeNotificationsInner {
            events: Mutex::new(PendingNotificationEventQueue::default()),
            push_messages: Mutex::new(PendingPushMessageQueue::default()),
            event_sink: Mutex::new(EventSinkState {
                sink: None,
                in_flight_emits: 0,
            }),
            event_sink_cond: Condvar::new(),
        });
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        let os_host = platform::OsHost::new(Arc::downgrade(&inner));
        Self {
            inner,
            #[cfg(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "linux",
                target_os = "windows"
            ))]
            os_host,
        }
    }

    /// Creates a native OS notifications backend pre-bound to `sink` for push events.
    pub fn with_event_sink(sink: NvDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    /// Binds or clears the Direct-FFI push event sink notified on click/reply/dismiss/push events.
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        self.inner.set_event_sink(sink);
    }

    /// Reports whether the current Apple process is running inside a real app bundle (`false` for
    /// unbundled CLI/test binaries on macOS; always `true` on non-Apple targets).
    pub fn is_bundled_runtime(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            platform::is_bundled()
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            true
        }
    }
}

impl NotificationsBackend for NativeNotifications {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        // Remote push is not wired on any native desktop/Apple leaf yet: `supports_remote_push`
        // stays `false` and `push_transport` stays the default `PushTransportKind::None`.
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
        {
            Ok(NotificationsCapabilities {
                supports_action_buttons: true,
                max_actions: MAX_NOTIFICATION_ACTIONS as u8,
                ..NotificationsCapabilities::default()
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
        {
            let _ = MAX_NOTIFICATION_ACTIONS;
            Ok(NotificationsCapabilities::default())
        }
    }

    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.check_permission()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            Ok(NotificationPermission::NotDetermined)
        }
    }

    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request_if_unchecked(request)?;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.show(&clean)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = clean;
            Err(NvModStatus::Unsupported)
        }
    }

    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        let valid = validate_notification_id_if_unchecked(id)?;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.cancel(valid)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = valid;
            Err(NvModStatus::Unsupported)
        }
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.cancel_all()
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            Err(NvModStatus::Unsupported)
        }
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn upsert_channel(&self, channel: NotificationChannelSpec) -> Result<(), NvModStatus> {
        let _clean = sanitize_notification_channel_if_unchecked(channel)?;
        Err(NvModStatus::Unsupported)
    }

    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        let _valid = validate_notification_channel_id_if_unchecked(channel_id)?;
        Err(NvModStatus::Unsupported)
    }

    fn set_badge_count(&self, _count: Option<u32>) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn set_foreground_presentation(
        &self,
        _policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        Ok(None)
    }

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Ok(self
            .inner
            .events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain_all())
    }

    fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus> {
        Ok(self
            .inner
            .push_messages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain_all())
    }
}

impl NotificationsAsyncBackend for NativeNotifications {
    fn request_permission(
        &self,
        on_done: Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>,
    ) -> Option<u64> {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.request_permission(on_done)
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            on_done(Err(NvModStatus::Unsupported));
            None
        }
    }

    fn register_push(
        &self,
        config: PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(
            validate_push_register_config_if_unchecked(&config).and(Err(NvModStatus::Unsupported)),
        );
        None
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn cancel(&self, request_id: u64) {
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        ))]
        {
            self.os_host.cancel_request(request_id);
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "windows"
        )))]
        {
            let _ = request_id;
        }
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn map_status(code: i32) -> NvModStatus {
    NvModStatus::from_i32(code)
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
#[inline]
pub(crate) fn map_permission(code: u8) -> NotificationPermission {
    NotificationPermission::from_repr(code).unwrap_or(NotificationPermission::NotDetermined)
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(crate) type RawEventCb = unsafe extern "C" fn(
    ctx: *mut std::ffi::c_void,
    kind: u8,
    id: *const u8,
    id_len: usize,
    action_index: u32,
);

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(crate) unsafe extern "C" fn on_raw_os_event(
    ctx: *mut std::ffi::c_void,
    kind: u8,
    id: *const u8,
    id_len: usize,
    action_index: u32,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ctx.is_null() || id.is_null() || id_len == 0 {
            return;
        }
        // SAFETY: `ctx` is a valid boxed `Weak<NativeNotificationsInner>` alive until host destroy completes.
        let weak = unsafe { &*(ctx as *const std::sync::Weak<NativeNotificationsInner>) };
        // SAFETY: `id..id+id_len` is a valid byte slice for the duration of this synchronous callback.
        let bytes = unsafe { std::slice::from_raw_parts(id, id_len) };
        let Ok(id_str) = std::str::from_utf8(bytes) else {
            return;
        };
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let Some(ev_kind) = NotificationEventKind::from_repr(kind) else {
            return;
        };
        let idx = if action_index == u32::MAX {
            None
        } else {
            Some(action_index)
        };
        inner.on_os_event(ev_kind, id_str, idx);
    }));
}
