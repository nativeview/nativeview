//! Native OS notifications backend wrapping the canonical Apple (`UNUserNotificationCenter`),
//! Linux (`org.freedesktop.Notifications` / Portal over pure `GIO`), and Windows cores.

use std::fmt;
use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus};

use crate::contract::{
    sanitize_notification_channel_if_unchecked, sanitize_notification_request_if_unchecked,
    validate_notification_channel_id_if_unchecked, validate_notification_id_if_unchecked,
    validate_push_register_config_if_unchecked,
};
use crate::spec::{
    ForegroundPresentation, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsCapabilities,
    PendingNotificationInfo, PushMessageRecord, PushRegisterConfig, PushRegistration,
};

mod sink;
pub(crate) use sink::NativeNotificationsInner;

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
pub(self) fn with_inner(
    ctx: *mut core::ffi::c_void,
    f: impl FnOnce(&NativeNotificationsInner),
) {
    // SAFETY: `ctx` is the boxed `Weak` owned by `OsHost`, alive until destroy returns.
    unsafe { nativeview_abi::with_weak_ffi_ctx(ctx, f) };
}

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

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
)))]
mod fallback;
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
)))]
use fallback as platform;

#[cfg(test)]
mod tests;

pub(crate) type PermCallback = Box<dyn FnOnce(Result<NotificationPermission, NvModStatus>) + Send>;
pub(crate) type PushCallback = Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>;

mod host_ops;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use apple::bridge as apple_push;
pub(crate) use host_ops::PlatformHost;
#[cfg(target_os = "windows")]
pub use windows::WindowsToastConfig;

/// Native OS [`NotificationsBackend`] backed by canonical Apple, Linux GIO D-Bus, and Windows cores.
pub struct NativeNotifications {
    inner: Arc<NativeNotificationsInner>,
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
        let inner = Arc::new(NativeNotificationsInner::default());
        let os_host = platform::OsHost::new(Arc::downgrade(&inner));
        Self { inner, os_host }
    }

    /// Creates a native OS notifications backend pre-bound to `sink` for push events.
    pub fn with_event_sink(sink: NvDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    /// Binds or clears the Direct-FFI push event sink notified on click/reply/dismiss/push events.
    /// Binding replays events that arrived while no sink was bound (e.g. a cold-launch tap).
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

#[cfg(target_os = "windows")]
impl NativeNotifications {
    /// Switches Windows delivery from `Shell_NotifyIconW` balloons to WinRT toasts (actions,
    /// inline reply, hero image, scheduling, Action Center history). Unpackaged apps are
    /// registered under `HKCU\Software\Classes`; on failure the backend keeps using balloons.
    pub fn configure_windows_toasts(&self, config: &WindowsToastConfig) -> Result<(), NvModStatus> {
        self.os_host.configure_toasts(config)
    }

    /// Deletes an unpackaged toast registration and returns to balloon delivery. Pass the config
    /// to remove it even when toasts were never configured in this process (uninstallers).
    pub fn unregister_windows_toasts(
        &self,
        config: Option<&WindowsToastConfig>,
    ) -> Result<(), NvModStatus> {
        self.os_host.unregister_toasts(config)
    }
}

impl NotificationsBackend for NativeNotifications {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        self.os_host.capabilities()
    }

    fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        self.os_host.check_permission()
    }

    fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus> {
        let clean = sanitize_notification_request_if_unchecked(request)?;
        self.os_host.show(&clean)
    }

    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        self.os_host
            .cancel(validate_notification_id_if_unchecked(id)?)
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        self.os_host.cancel_all()
    }

    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        self.os_host.cancel_all()
    }

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        self.os_host.list_pending()
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        self.os_host.list_delivered()
    }

    fn upsert_channel(
        &self,
        channel: crate::spec::NotificationChannelSpec,
    ) -> Result<(), NvModStatus> {
        let _clean = sanitize_notification_channel_if_unchecked(channel)?;
        Err(NvModStatus::Unsupported)
    }

    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        let _valid = validate_notification_channel_id_if_unchecked(channel_id)?;
        Err(NvModStatus::Unsupported)
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        self.os_host.set_badge_count(count)
    }

    fn set_foreground_presentation(
        &self,
        policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        self.os_host.set_foreground_presentation(policy)
    }

    fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus> {
        Ok(self.os_host.current_push_registration())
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
    fn request_permission(&self, on_done: PermCallback) -> Option<u64> {
        self.os_host.request_permission(on_done)
    }

    fn register_push(&self, config: PushRegisterConfig, on_done: PushCallback) -> Option<u64> {
        if let Err(status) = validate_push_register_config_if_unchecked(&config) {
            on_done(Err(status));
            return None;
        }
        self.os_host.register_push(&config, on_done)
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        self.os_host.unregister_push(on_done)
    }

    fn cancel(&self, request_id: u64) {
        self.os_host.cancel_request(request_id);
    }
}
