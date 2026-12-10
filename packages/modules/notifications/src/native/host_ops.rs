//! Platform-leaf extension point shared by the native OS cores: the v2 operations every
//! `OsHost` exposes (defaults report `Unsupported`) plus the raw C status/permission/event glue.

use nativeview_abi::NvModStatus;

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
use super::NativeNotificationsInner;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
use crate::spec::NotificationEventKind;
use crate::spec::{
    NotificationPermission, NotificationsCapabilities, PendingNotificationInfo, PushRegistration,
};

/// v2 surface implemented per platform leaf; anything a leaf does not override is unsupported.
pub(crate) trait PlatformHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus>;

    fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn set_badge_count(&self, _count: Option<u32>) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn register_push(
        &self,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn unregister_push(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        None
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
impl PlatformHost for super::platform::OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        // Remote push is not wired on the Apple / Linux leaves yet: `supports_remote_push` stays
        // `false` and `push_transport` stays `PushTransportKind::None`.
        Ok(NotificationsCapabilities {
            supports_action_buttons: true,
            max_actions: crate::contract::MAX_NOTIFICATION_ACTIONS as u8,
            ..NotificationsCapabilities::default()
        })
    }
}

#[inline]
pub(crate) fn map_status(code: i32) -> NvModStatus {
    NvModStatus::from_i32(code)
}

#[inline]
pub(crate) fn map_permission(code: u8) -> NotificationPermission {
    NotificationPermission::from_repr(code).unwrap_or(NotificationPermission::NotDetermined)
}

/// Apple / Linux core event callback (`kind`, `id`, `action_index`).
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
pub(crate) type RawEventCb = unsafe extern "C" fn(
    ctx: *mut std::ffi::c_void,
    kind: u8,
    id: *const u8,
    id_len: usize,
    action_index: u32,
);

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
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
