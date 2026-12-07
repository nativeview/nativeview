//! Browser leaf of `nativeview-notifications`: generated `export_notifications_web_host!` binding
//! (ADR-018) over `js/host.js`, which bridges `Notification.permission`,
//! `Notification.requestPermission()`, `new Notification(title, { body, tag, silent })`,
//! `notification.close()`, and `onclick`/`onclose` events.
//!
//! [`WebNotifications`] is `WebNotificationsHost` on `wasm32` and the shared in-memory
//! [`nativeview_notifications::MemoryNotifications`] elsewhere so hosts name one type and box it
//! with [`web_notifications_host_ops`].

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_notifications::{NotificationsService, NvModNotificationsHostOps};

nativeview_notifications::export_notifications_web_host!(
    nativeview_notifications::spec,
    "/js/host.js",
    files = ["/js/nv_notifications_policy.generated.js"]
);

/// The browser notifications backend for this target.
#[cfg(target_arch = "wasm32")]
pub type WebNotifications = WebNotificationsHost;

/// The browser notifications backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebNotifications = nativeview_notifications::MemoryNotifications;

/// Creates the page's browser notifications backend.
pub fn web_notifications() -> Arc<WebNotifications> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebNotificationsHost::ensure();
        Arc::new(WebNotificationsHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebNotifications::default())
    }
}

/// Wraps [`web_notifications`] in a [`NotificationsService`] for `ServiceSlots`.
pub fn web_notifications_service() -> NotificationsService {
    NotificationsService::new(web_notifications())
}

/// Boxes [`WebNotifications`] into a Direct-FFI `NvModNotificationsHostOps` table.
pub fn web_notifications_host_ops(
    notifications: Arc<WebNotifications>,
) -> OwnedHostOps<NvModNotificationsHostOps> {
    nativeview_notifications::box_notifications_host_ops(notifications)
}
