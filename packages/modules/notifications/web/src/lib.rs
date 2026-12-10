//! Browser leaf of `nativeview-notifications`: generated `export_notifications_web_host!` binding
//! (ADR-018) over `js/host.js`, which bridges `Notification.permission`,
//! `Notification.requestPermission()`, `new Notification(title, { body, tag, silent })`,
//! `notification.close()`, and `onclick`/`onclose` events.
//!
//! [`WebNotifications`] wraps `WebNotificationsHost` on `wasm32` with [`NotificationsRules`]
//! validation/sanitization so even direct calls enforce the shared contract, and aliases
//! [`nativeview_notifications::MemoryNotifications`] elsewhere so hosts name one type, box it
//! with [`web_notifications_host_ops`], and route push events with [`subscribe_web_notifications`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_notifications::{NotificationsService, NvModNotificationsHostOps};

nativeview_notifications::export_notifications_web_host!(
    nativeview_notifications::spec,
    "/js/host.js",
    files = ["/js/nv_notifications_policy.generated.js"]
);

/// The browser notifications backend for `wasm32`, enforcing [`nativeview_notifications::NotificationsRules`]
/// on direct backend calls in addition to service/Direct-FFI dispatch.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub struct WebNotifications(WebNotificationsHost);

#[cfg(target_arch = "wasm32")]
impl nativeview_notifications::NotificationsBackend for WebNotifications {
    fn capabilities(
        &self,
    ) -> Result<nativeview_notifications::NotificationsCapabilities, NvModStatus> {
        nativeview_notifications::NotificationsBackend::capabilities(&self.0)
    }

    fn check_permission(
        &self,
    ) -> Result<nativeview_notifications::NotificationPermission, NvModStatus> {
        nativeview_notifications::NotificationsBackend::check_permission(&self.0)
    }

    fn schedule_or_show(
        &self,
        request: nativeview_notifications::NotificationRequest,
    ) -> Result<(), NvModStatus> {
        <nativeview_notifications::NotificationsRules as nativeview_notifications::NotificationsContract>::schedule_or_show(
            request,
            |clean| nativeview_notifications::NotificationsBackend::schedule_or_show(&self.0, clean),
        )
    }

    fn cancel_notification(&self, id: &str) -> Result<(), NvModStatus> {
        <nativeview_notifications::NotificationsRules as nativeview_notifications::NotificationsContract>::cancel_notification(
            id,
            |valid| nativeview_notifications::NotificationsBackend::cancel_notification(&self.0, valid),
        )
    }

    fn cancel_all(&self) -> Result<(), NvModStatus> {
        nativeview_notifications::NotificationsBackend::cancel_all(&self.0)
    }

    fn list_pending(
        &self,
    ) -> Result<Vec<nativeview_notifications::PendingNotificationInfo>, NvModStatus> {
        nativeview_notifications::NotificationsBackend::list_pending(&self.0)
    }

    fn list_delivered(&self) -> Result<Vec<String>, NvModStatus> {
        nativeview_notifications::NotificationsBackend::list_delivered(&self.0)
    }

    fn upsert_channel(
        &self,
        channel: nativeview_notifications::NotificationChannelSpec,
    ) -> Result<(), NvModStatus> {
        <nativeview_notifications::NotificationsRules as nativeview_notifications::NotificationsContract>::upsert_channel(
            channel,
            |clean| nativeview_notifications::NotificationsBackend::upsert_channel(&self.0, clean),
        )
    }

    fn delete_channel(&self, channel_id: &str) -> Result<(), NvModStatus> {
        <nativeview_notifications::NotificationsRules as nativeview_notifications::NotificationsContract>::delete_channel(
            channel_id,
            |valid| nativeview_notifications::NotificationsBackend::delete_channel(&self.0, valid),
        )
    }

    fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus> {
        nativeview_notifications::NotificationsBackend::set_badge_count(&self.0, count)
    }

    fn set_foreground_presentation(
        &self,
        policy: nativeview_notifications::ForegroundPresentation,
    ) -> Result<(), NvModStatus> {
        nativeview_notifications::NotificationsBackend::set_foreground_presentation(&self.0, policy)
    }

    fn current_push_registration(
        &self,
    ) -> Result<Option<nativeview_notifications::PushRegistration>, NvModStatus> {
        nativeview_notifications::NotificationsBackend::current_push_registration(&self.0)
    }

    fn poll_events(
        &self,
    ) -> Result<Vec<nativeview_notifications::NotificationEventRecord>, NvModStatus> {
        nativeview_notifications::NotificationsBackend::poll_events(&self.0)
    }

    fn poll_push_messages(
        &self,
    ) -> Result<Vec<nativeview_notifications::PushMessageRecord>, NvModStatus> {
        nativeview_notifications::NotificationsBackend::poll_push_messages(&self.0)
    }
}

#[cfg(target_arch = "wasm32")]
impl nativeview_notifications::NotificationsAsyncBackend for WebNotifications {
    fn request_permission(
        &self,
        on_done: Box<
            dyn FnOnce(Result<nativeview_notifications::NotificationPermission, NvModStatus>) + Send,
        >,
    ) -> Option<u64> {
        nativeview_notifications::NotificationsAsyncBackend::request_permission(&self.0, on_done)
    }

    fn register_push(
        &self,
        config: nativeview_notifications::PushRegisterConfig,
        on_done: Box<
            dyn FnOnce(Result<nativeview_notifications::PushRegistration, NvModStatus>) + Send,
        >,
    ) -> Option<u64> {
        <nativeview_notifications::NotificationsRules as nativeview_notifications::NotificationsContract>::register_push(
            config,
            on_done,
            |cfg, cb| nativeview_notifications::NotificationsAsyncBackend::register_push(&self.0, cfg, cb),
        )
    }

    fn unregister_push(
        &self,
        on_done: Box<dyn FnOnce(Result<(), NvModStatus>) + Send>,
    ) -> Option<u64> {
        nativeview_notifications::NotificationsAsyncBackend::unregister_push(&self.0, on_done)
    }

    fn cancel(&self, request_id: u64) {
        nativeview_notifications::NotificationsAsyncBackend::cancel(&self.0, request_id);
    }
}

/// The browser notifications backend for non-wasm targets (deterministic in-memory backend).
#[cfg(not(target_arch = "wasm32"))]
pub type WebNotifications = nativeview_notifications::MemoryNotifications;

/// Creates the page's browser notifications backend.
pub fn web_notifications() -> Arc<WebNotifications> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebNotificationsHost::ensure();
        Arc::new(WebNotifications(WebNotificationsHost))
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

/// Routes browser notification push events (`clicked`, `dismissed`) to a sink until dropped.
#[cfg(target_arch = "wasm32")]
pub type WebNotificationsEvents = nativeview_hybrid_web::EventSubscription;

/// Routes browser notification push events to a sink until dropped.
#[cfg(not(target_arch = "wasm32"))]
#[must_use = "dropping the subscription stops notification push events"]
pub struct WebNotificationsEvents(Arc<WebNotifications>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WebNotificationsEvents {
    fn drop(&mut self) {
        self.0.set_event_sink(None);
    }
}

/// Subscribes `sink` to notification click/dismiss push events for `surface` while the returned
/// subscription lives.
pub fn subscribe_web_notifications(
    notifications: &Arc<WebNotifications>,
    sink: NvDirectEventSink,
    surface: SurfaceToken,
) -> Result<WebNotificationsEvents, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = notifications;
        WebNotificationsHost::subscribe(sink, surface)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = surface;
        notifications.set_event_sink(Some(sink));
        Ok(WebNotificationsEvents(Arc::clone(notifications)))
    }
}
