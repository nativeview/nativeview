//! Browser leaf of `nativeview-notifications`: generated `export_notifications_web_host!` binding
//! (ADR-018) over `js/host.js`, which delivers through the page's active Service Worker
//! (`registration.showNotification`, action buttons, images) or `new Notification(...)` without
//! one, relays clicks / dismissals / pushes from the drop-in worker ([`SERVICE_WORKER_JS`]),
//! subscribes to Web Push (`PushManager` + VAPID), keeps session-scoped schedules, and sets the
//! app badge (`navigator.setAppBadge`).
//!
//! [`WebNotifications`] wraps `WebNotificationsHost` on `wasm32` with [`NotificationsRules`]
//! validation/sanitization so even direct calls enforce the shared contract, and aliases
//! [`nativeview_notifications::MemoryNotifications`] elsewhere so hosts name one type, box it
//! with [`web_notifications_host_ops`], and route push events with [`subscribe_web_notifications`].
//!
//! [`NotificationsRules`]: nativeview_notifications::NotificationsRules

#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_notifications::{NotificationsService, NvModNotificationsHostOps};

nativeview_notifications::export_notifications_web_host!(
    nativeview_notifications::spec,
    "/js/host.js",
    files = [
        "/js/browser.js",
        "/js/push.js",
        "/js/scheduler.js",
        "/js/sw_bridge.js",
        "/js/validate.js",
        "/js/nv_notifications_policy.generated.js"
    ]
);

/// Source of the drop-in Service Worker (`js/service-worker.js`): serve it from the app origin at
/// [`DEFAULT_SERVICE_WORKER_PATH`] (or the `PushRegisterConfig::service_worker_path` you pass), or
/// `importScripts` it from an existing worker.
///
/// A foreground click on a push uses `notification.navigate` or `url`. The app origin is
/// allowed by default. To opt in to an additional HTTPS origin, append an `nvNavigateOrigin`
/// query parameter to the registered script URL for each exact origin, for example
/// `/nv-notifications-sw.js?nvNavigateOrigin=https%3A%2F%2Faccounts.example.org`.
/// The worker opens a new window only when no app tab is available. An existing tab receives
/// a cancelable `message.notification.navigate` event with `detail.url` and `detail.replace`.
/// By default same-origin navigation replaces the history entry and dispatches `popstate`.
/// Set `replace: false` on the notification to retain the current entry.
pub const SERVICE_WORKER_JS: &str = include_str!("../js/service-worker.js");

/// Script URL `register_push` registers when no Service Worker controls the page and
/// `PushRegisterConfig::service_worker_path` is `None`.
pub const DEFAULT_SERVICE_WORKER_PATH: &str = "/nv-notifications-sw.js";

/// Worker scope used for new registrations unless the app requests a narrower one.
pub const DEFAULT_SERVICE_WORKER_SCOPE: &str = "/";

#[cfg(target_arch = "wasm32")]
mod worker_binding {
    use ::nativeview_hybrid_web::wasm_bindgen::prelude::*;

    #[wasm_bindgen(wasm_bindgen = ::nativeview_hybrid_web::wasm_bindgen, module = "/js/host.js")]
    extern "C" {
        #[wasm_bindgen(js_name = registerNotificationsServiceWorker)]
        pub(super) fn register_worker(path: &str, scope: &str);
    }
}

/// Registers the Service Worker at `path` (e.g. [`DEFAULT_SERVICE_WORKER_PATH`]), which
/// [`web_notifications`] adopts as soon as it activates.
///
/// Call it at startup when the app shows notifications without push: Android Chrome shows none
/// without a worker, and action buttons and images need one in every browser. `register_push`
/// registers the worker itself. On non-`wasm32` targets this is a no-op so shared app crates
/// compile cleanly for SSR and host tests.
pub fn register_notifications_service_worker(path: &str) {
    let _ = register_notifications_service_worker_with_scope(path, DEFAULT_SERVICE_WORKER_SCOPE);
}

/// Starts registering the worker at a same-origin path with an explicit root-relative scope.
/// The script may include a query such as the origin policy described on [`SERVICE_WORKER_JS`].
/// The scope must be a path without a query or fragment.
///
/// A script below the origin root needs a `Service-Worker-Allowed` response header when
/// its scope extends above its own directory. A later push registration for the same script
/// reuses this scope. Invalid URI text or a non-path scope returns [`NvModStatus::InvalidArg`].
/// The browser finishes installation asynchronously after a successful request.
/// Native targets validate the arguments without starting a browser worker.
pub fn register_notifications_service_worker_with_scope(
    path: &str,
    scope: &str,
) -> Result<(), NvModStatus> {
    for value in [path, scope] {
        nativeview_notifications::validate_notification_url(value)?;
        nativeview_abi::codec::web_url::validate_same_origin_web_path(value, false)
            .map_err(|_| NvModStatus::InvalidArg)?;
        if value.contains('#') || value.contains(char::is_whitespace) {
            return Err(NvModStatus::InvalidArg);
        }
    }
    if path.starts_with('?') || !scope.starts_with('/') || scope.contains('?') {
        return Err(NvModStatus::InvalidArg);
    }
    #[cfg(target_arch = "wasm32")]
    worker_binding::register_worker(path, scope);
    Ok(())
}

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

    fn cancel_all_package(&self) -> Result<(), NvModStatus> {
        nativeview_notifications::NotificationsBackend::cancel_all_package(&self.0)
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
            dyn FnOnce(Result<nativeview_notifications::NotificationPermission, NvModStatus>)
                + Send,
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

#[cfg(test)]
mod tests {
    #[test]
    fn default_service_worker_path_matches_the_js_host() {
        let push_js = include_str!("../js/push.js");
        for (name, value) in [
            ("PATH", super::DEFAULT_SERVICE_WORKER_PATH),
            ("SCOPE", super::DEFAULT_SERVICE_WORKER_SCOPE),
        ] {
            let decl = format!("DEFAULT_SERVICE_WORKER_{name} = '{value}';");
            assert!(push_js.contains(&decl), "js/push.js must declare `{decl}`");
        }
    }

    #[test]
    fn service_worker_is_a_self_contained_classic_script() {
        assert!(super::SERVICE_WORKER_JS.starts_with("// @ts-check"));
        assert!(
            !super::SERVICE_WORKER_JS.contains("\nimport "),
            "importScripts-able: no ES imports"
        );
        assert!(super::SERVICE_WORKER_JS.contains("const CHANNEL = 'nv.notifications.v2';"));
        assert!(
            include_str!("../js/sw_bridge.js")
                .contains("export const CHANNEL = 'nv.notifications.v2';")
        );
    }

    #[test]
    fn registration_defaults_to_root_and_accepts_explicit_app_scope() {
        assert_eq!(super::DEFAULT_SERVICE_WORKER_SCOPE, "/");
        for scope in [super::DEFAULT_SERVICE_WORKER_SCOPE, "/app/", "/apps/inbox/"] {
            assert_eq!(
                super::register_notifications_service_worker_with_scope("/sw.js", scope),
                Ok(())
            );
        }
    }

    #[test]
    fn registration_rejects_malformed_scopes_before_entering_the_browser() {
        for scope in [
            "",
            "app/",
            "//evil.com",
            "/\\evil",
            "/app\n",
            "/app?filter=1",
            "/app#inbox",
            "/my app/",
            "/app\u{00a0}dir/",
            "/app%2fother/",
            "/app%2Fother/",
            "/app%5cother/",
            "/app%5Cother/",
            "https://evil.com/",
        ] {
            assert_eq!(
                super::register_notifications_service_worker_with_scope("/sw.js", scope),
                Err(super::NvModStatus::InvalidArg),
                "{scope:?}"
            );
        }
    }

    #[test]
    fn registration_applies_the_shared_uri_policy_to_the_script() {
        for path in [
            "",
            "https://other.example/sw.js",
            "http://other.example/sw.js",
            "blob:https://example.org/sw.js",
            "//external/sw.js",
            "/\\external/sw.js",
            "/app%2fsw.js",
            "/app%5Csw.js",
            "/sw.js#fragment",
            "/app/../sw.js",
            "?version=1",
            "javascript:void(0)",
            "data:text/javascript,x",
            "/sw.js\n",
            "/sw\u{202e}.js",
        ] {
            assert_eq!(
                super::register_notifications_service_worker_with_scope(path, "/"),
                Err(super::NvModStatus::InvalidArg)
            );
        }
        for path in [
            "./worker.js",
            "/sw.js?nvNavigateOrigin=https%3A%2F%2Faccounts.example.org",
        ] {
            assert_eq!(
                super::register_notifications_service_worker_with_scope(path, "/"),
                Ok(())
            );
        }
    }

    #[test]
    fn classic_worker_url_limit_matches_the_notification_contract() {
        let cap = nativeview_notifications::MAX_NOTIFICATION_URL_BYTES;
        assert!(super::SERVICE_WORKER_JS.contains(&format!("const MAX_URL_BYTES = {cap};")));
    }

    #[test]
    fn register_notifications_service_worker_is_callable_on_native_targets() {
        super::register_notifications_service_worker(super::DEFAULT_SERVICE_WORKER_PATH);
    }
}
