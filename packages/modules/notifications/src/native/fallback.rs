//! Targets without a native notifications core (e.g. Android, which uses the Java host): every
//! OS operation reports `Unsupported`.

use std::sync::Weak;

use nativeview_abi::NvModStatus;

use super::{NativeNotificationsInner, PermCallback, PlatformHost};
use crate::spec::{NotificationPermission, NotificationRequest, NotificationsCapabilities};

pub struct OsHost;

impl PlatformHost for OsHost {
    fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus> {
        Ok(NotificationsCapabilities::default())
    }
}

impl OsHost {
    pub fn new(_weak: Weak<NativeNotificationsInner>) -> Self {
        Self
    }

    pub fn check_permission(&self) -> Result<NotificationPermission, NvModStatus> {
        Ok(NotificationPermission::NotDetermined)
    }

    pub fn request_permission(&self, on_done: PermCallback) -> Option<u64> {
        on_done(Err(NvModStatus::Unsupported));
        None
    }

    pub fn cancel_request(&self, _request_id: u64) {}

    pub fn show(&self, _req: &NotificationRequest) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn cancel(&self, _id: &str) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    pub fn cancel_all(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
}
