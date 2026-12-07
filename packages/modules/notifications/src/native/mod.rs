//! Native OS notifications backend wrapping the canonical Apple (`UNUserNotificationCenter`),
//! Linux (`org.freedesktop.Notifications` over pure `GIO`), and Windows (`Shell_NotifyIconW`) cores.

use std::fmt;
use std::sync::{Arc, Mutex};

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

pub(crate) struct NativeNotificationsInner {
    events: Mutex<PendingNotificationEventQueue>,
    event_sink: Mutex<Option<NvDirectEventSink>>,
}

impl NativeNotificationsInner {
    pub(crate) fn on_os_event(
        &self,
        kind: NotificationEventKind,
        id: &str,
        action_index: Option<u32>,
    ) {
        {
            let mut q = self.events.lock().unwrap_or_else(|e| e.into_inner());
            let _ = q.push_event(kind, id, action_index);
        }
        let sink = *self.event_sink.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sink) = sink {
            match kind {
                NotificationEventKind::Clicked => {
                    let _ = emit_notifications_clicked(sink, SurfaceToken::NULL, id, action_index);
                }
                NotificationEventKind::Dismissed => {
                    let _ = emit_notifications_dismissed(sink, SurfaceToken::NULL, id);
                }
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
            event_sink: Mutex::new(None),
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
    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        *self.inner.event_sink.lock().unwrap_or_else(|e| e.into_inner()) = sink;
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
pub(crate) fn map_status(code: i32) -> NvModStatus {
    match code {
        0 => NvModStatus::Ok,
        -2 => NvModStatus::Unsupported,
        -3 => NvModStatus::PermissionDenied,
        -4 => NvModStatus::InvalidArg,
        -7 => NvModStatus::IoError,
        _ => NvModStatus::InternalError,
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
pub(crate) fn map_permission(code: u8) -> NotificationPermission {
    match code {
        1 => NotificationPermission::Denied,
        2 => NotificationPermission::Granted,
        3 => NotificationPermission::Provisional,
        _ => NotificationPermission::NotDetermined,
    }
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
        let ev_kind = match kind {
            1 => NotificationEventKind::Clicked,
            2 => NotificationEventKind::Dismissed,
            _ => return,
        };
        let idx = if action_index == u32::MAX {
            None
        } else {
            Some(action_index)
        };
        inner.on_os_event(ev_kind, id_str, idx);
    }));
}
