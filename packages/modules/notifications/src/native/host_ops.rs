//! Platform-leaf extension point shared by the native OS hosts: the v2 operations every
//! `OsHost` exposes (defaults report `Unsupported`) plus the raw C status/permission glue.

use nativeview_abi::NvModStatus;

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "windows"
))]
use crate::spec::NotificationPermission;
use crate::spec::{
    ForegroundPresentation, NotificationsCapabilities, PendingNotificationInfo, PushRegisterConfig,
    PushRegistration,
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

    fn set_foreground_presentation(
        &self,
        _policy: ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn register_push(
        &self,
        _config: &PushRegisterConfig,
        on_done: Box<dyn FnOnce(Result<PushRegistration, NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    fn current_push_registration(&self) -> Option<PushRegistration> {
        None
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
