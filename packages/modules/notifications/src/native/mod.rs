//! Native OS notifications backend wrapping the canonical Apple (`UNUserNotificationCenter`),
//! Linux (`org.freedesktop.Notifications` over pure `GIO`), and Windows (`Shell_NotifyIconW`) cores.

use std::cell::Cell;
use std::fmt;
use std::sync::{Arc, Condvar, Mutex};

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};

use crate::contract::{
    sanitize_notification_request_if_unchecked, validate_notification_id_if_unchecked,
    PendingNotificationEventQueue,
};
use crate::spec::{
    emit_notifications_clicked, emit_notifications_dismissed, NotificationEventKind,
    NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationsAsyncBackend, NotificationsBackend,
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

thread_local! {
    static ACTIVE_SINK_OWNER: Cell<usize> = const { Cell::new(0) };
    static ACTIVE_SINK_DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct EventSinkState {
    sink: Option<NvDirectEventSink>,
    in_flight_emits: usize,
}

struct EmitScopeGuard<'a> {
    inner: &'a NativeNotificationsInner,
    prev_owner: usize,
    prev_depth: usize,
}

impl Drop for EmitScopeGuard<'_> {
    fn drop(&mut self) {
        ACTIVE_SINK_OWNER.with(|o| o.set(self.prev_owner));
        ACTIVE_SINK_DEPTH.with(|d| d.set(self.prev_depth));
        let mut state = self.inner.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        state.in_flight_emits -= 1;
        self.inner.event_sink_cond.notify_all();
    }
}

pub(crate) struct NativeNotificationsInner {
    events: Mutex<PendingNotificationEventQueue>,
    event_sink: Mutex<EventSinkState>,
    event_sink_cond: Condvar,
}

impl NativeNotificationsInner {
    #[inline]
    fn owner_addr(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    pub(crate) fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        let self_owner = self.owner_addr();
        let self_depth = ACTIVE_SINK_OWNER.with(|o| {
            if o.get() == self_owner {
                ACTIVE_SINK_DEPTH.with(Cell::get)
            } else {
                0
            }
        });
        let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::mem::replace(&mut state.sink, sink);
        if prev.is_some() {
            while state.in_flight_emits > self_depth {
                state = self
                    .event_sink_cond
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    pub(crate) fn on_os_event(
        &self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
    ) {
        let clamped_action = match kind {
            NotificationEventKind::Clicked => action_index,
            NotificationEventKind::Dismissed => None,
        };
        {
            let mut q = self.events.lock().unwrap_or_else(|e| e.into_inner());
            if q.push_event(kind, id, clamped_action).is_err() {
                return;
            }
        }
        let sink = {
            let mut state = self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sink) = state.sink else {
                return;
            };
            state.in_flight_emits += 1;
            sink
        };
        let self_owner = self.owner_addr();
        let prev_owner = ACTIVE_SINK_OWNER.with(|o| o.replace(self_owner));
        let prev_depth = ACTIVE_SINK_DEPTH.with(|d| {
            let prev = d.get();
            d.set(if prev_owner == self_owner { prev + 1 } else { 1 });
            prev
        });
        let _guard = EmitScopeGuard {
            inner: self,
            prev_owner,
            prev_depth,
        };
        match kind {
            NotificationEventKind::Clicked => {
                let _ = emit_notifications_clicked(sink, SurfaceToken::NULL, id, clamped_action);
            }
            NotificationEventKind::Dismissed => {
                let _ = emit_notifications_dismissed(sink, SurfaceToken::NULL, id);
            }
        }
    }
}

/// Native OS [`NotificationsBackend`] backed by canonical Apple, Linux GIO D-Bus, and Win32 cores.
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

    /// Binds or clears the Direct-FFI push event sink notified on click/dismiss events.
    ///
    /// When replacing or clearing a non-null sink, blocks until all in-flight emits on other
    /// threads have returned so the caller can safely drop sink resources immediately after.
    /// Re-entrant calls from inside the sink callback on the same thread never self-deadlock.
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

    fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus> {
        Ok(self
            .inner
            .events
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Barrier;
    use std::time::Duration;

    use nativeview_abi::HostServiceId;

    use super::*;

    struct DrainTestCtx {
        entered: Barrier,
        release: Barrier,
        freed: AtomicBool,
        emit_count: AtomicUsize,
    }

    unsafe extern "C" fn blocking_emit_fn(
        ctx: *mut std::ffi::c_void,
        _target: SurfaceToken,
        _svc: HostServiceId,
        _ev_id: u32,
        _flags: u32,
        _ptr: *const u8,
        _len: usize,
    ) -> i32 {
        // SAFETY: `ctx` stays alive until `set_event_sink(None)` finishes draining.
        let state = unsafe { &*(ctx as *const DrainTestCtx) };
        state.entered.wait();
        state.release.wait();
        assert!(
            !state.freed.load(Ordering::Acquire),
            "sink ctx was freed before in-flight emit completed!"
        );
        state.emit_count.fetch_add(1, Ordering::AcqRel);
        NvModStatus::Ok.as_i32()
    }

    #[test]
    fn set_event_sink_none_drains_in_flight_emits_before_returning() {
        let notif = Arc::new(NativeNotifications::new());
        let ctx = Box::new(DrainTestCtx {
            entered: Barrier::new(2),
            release: Barrier::new(2),
            freed: AtomicBool::new(false),
            emit_count: AtomicUsize::new(0),
        });
        let ctx_ptr = std::ptr::from_ref(ctx.as_ref()) as *mut std::ffi::c_void;
        notif.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: ctx_ptr,
            emit_fn: Some(blocking_emit_fn),
        }));

        let emitter_inner = Arc::clone(&notif.inner);
        let emitter = std::thread::spawn(move || {
            emitter_inner.on_os_event(NotificationEventKind::Clicked, "drain-1", Some(0));
        });

        // Wait until `emitter` is actively inside `blocking_emit_fn`.
        ctx.entered.wait();

        let cleared = Arc::new(AtomicBool::new(false));
        let cleared_bg = Arc::clone(&cleared);
        let clearer_notif = Arc::clone(&notif);
        let clearer = std::thread::spawn(move || {
            clearer_notif.set_event_sink(None);
            cleared_bg.store(true, Ordering::Release);
        });

        std::thread::sleep(Duration::from_millis(25));
        assert!(
            !cleared.load(Ordering::Acquire),
            "set_event_sink(None) must block while an emit is in flight"
        );

        ctx.release.wait();
        emitter.join().expect("emitter thread");
        clearer.join().expect("clearer thread");
        ctx.freed.store(true, Ordering::Release);
        assert!(cleared.load(Ordering::Acquire));
        assert_eq!(ctx.emit_count.load(Ordering::Acquire), 1);
    }

    struct ReentrantCtx {
        inner: Arc<NativeNotificationsInner>,
        calls: AtomicUsize,
    }

    unsafe extern "C" fn reentrant_clear_emit_fn(
        ctx: *mut std::ffi::c_void,
        _target: SurfaceToken,
        _svc: HostServiceId,
        _ev_id: u32,
        _flags: u32,
        _ptr: *const u8,
        _len: usize,
    ) -> i32 {
        // SAFETY: `ctx` is live for the duration of the test.
        let state = unsafe { &*(ctx as *const ReentrantCtx) };
        state.calls.fetch_add(1, Ordering::AcqRel);
        // Must not self-deadlock when clearing the sink from inside the callback.
        state.inner.set_event_sink(None);
        NvModStatus::Ok.as_i32()
    }

    #[test]
    fn reentrant_set_event_sink_none_does_not_deadlock() {
        let notif = NativeNotifications::new();
        let ctx = Box::new(ReentrantCtx {
            inner: Arc::clone(&notif.inner),
            calls: AtomicUsize::new(0),
        });
        let ctx_ptr = std::ptr::from_ref(ctx.as_ref()) as *mut std::ffi::c_void;
        notif.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: ctx_ptr,
            emit_fn: Some(reentrant_clear_emit_fn),
        }));

        notif
            .inner
            .on_os_event(NotificationEventKind::Dismissed, "reentrant-1", None);
        notif
            .inner
            .on_os_event(NotificationEventKind::Dismissed, "reentrant-2", None);
        assert_eq!(ctx.calls.load(Ordering::Acquire), 1);
    }

    #[test]
    fn invalid_os_event_id_is_filtered_before_queue_and_sink() {
        static SINK_CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counting_emit(
            _ctx: *mut std::ffi::c_void,
            _target: SurfaceToken,
            _svc: HostServiceId,
            _ev_id: u32,
            _flags: u32,
            _ptr: *const u8,
            _len: usize,
        ) -> i32 {
            SINK_CALLS.fetch_add(1, Ordering::AcqRel);
            NvModStatus::Ok.as_i32()
        }

        SINK_CALLS.store(0, Ordering::Release);
        let notif = NativeNotifications::new();
        notif.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: std::ptr::null_mut(),
            emit_fn: Some(counting_emit),
        }));

        notif
            .inner
            .on_os_event(NotificationEventKind::Clicked, "bad id with space", Some(0));
        notif
            .inner
            .on_os_event(NotificationEventKind::Clicked, "bad\u{202E}bidi", Some(0));
        notif
            .inner
            .on_os_event(NotificationEventKind::Dismissed, "valid-id", Some(2));
        notif.set_event_sink(None);

        assert_eq!(SINK_CALLS.load(Ordering::Acquire), 1);
        let events = notif.poll_events().expect("poll_events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "valid-id");
        assert_eq!(events[0].kind, NotificationEventKind::Dismissed);
        assert_eq!(events[0].action_index, None);
    }
}
