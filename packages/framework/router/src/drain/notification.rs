//! Notification tap deep-link draining (`poll_events()` + `clicked` / `dismissed` wake-ups).
//!
//! OS hosts enqueue every interaction into the `poll_events()` queue *before* emitting the
//! matching push event, so the router treats `clicked` / `dismissed` as payload-free wake-ups and
//! drains the queue: cold-launch taps queued before the first bind, taps queued while unbound,
//! and live taps all navigate exactly once, however many wake-ups arrive.
//!
//! Draining consumes the whole queue (clicks, replies, and dismissals). Apps that need the other
//! records observe them through `on_notification_event` on [`crate::RouterProvider`] /
//! [`crate::Tabs`] instead of polling the queue themselves.
//!
//! Only foreground interactions navigate: background actions and inline replies
//! (`event.foreground == false`, handled without opening the app) still resolve their `link` for
//! the hook, which may navigate itself via `use_router()`.

use std::rc::Rc;
use std::sync::Arc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::{ServiceError, ServiceSlots};
use nativeview_notifications::{
    DirectNotificationsClient, NotificationsBackend as _, NotificationsService,
};
pub use nativeview_notifications::{
    NotificationEventKind, NotificationEventRecord, EVENT_CLICKED as EVENT_NOTIFICATION_CLICKED,
    EVENT_DISMISSED as EVENT_NOTIFICATION_DISMISSED, MAX_NOTIFICATION_PENDING_EVENTS,
    NV_MOD_NOTIFICATIONS_SERVICE_ID,
};

use super::{install_host_drain, log_drain_error, LaunchSync};
use crate::deeplink::{DeepLinkConfig, DeepLinkMatch};
use crate::route::Routable;

/// Queue marker for [`LaunchNotificationSync`] (notification interaction events).
pub enum NotificationEvents {}

/// Per-surface [`LaunchSync`] record for the notification interaction event queue.
pub type LaunchNotificationSync = LaunchSync<NotificationEvents>;

/// One drained notification interaction and the deep link it resolved to.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationDeepLinkMatch<R> {
    /// The host's interaction record: kind, notification `id`, `action_id`, `reply_text`, `url`,
    /// `data`, `is_remote`, and `foreground`.
    pub event: NotificationEventRecord,
    /// The matched route for `Clicked` / `Replied` events whose `url` matched the router's
    /// [`DeepLinkConfig`]; `None` for dismissals, URL-less, and unmatched events.
    pub link: Option<DeepLinkMatch<R>>,
}

/// Callback observing every drained notification event; returns whether to navigate to its
/// [`NotificationDeepLinkMatch::default_route`] (ignored when that is `None`).
pub(crate) type NotificationEventHook<R> = Rc<dyn Fn(&NotificationDeepLinkMatch<R>) -> bool>;

impl<R> NotificationDeepLinkMatch<R> {
    /// The route the router navigates to by default: the matched `link` of a foreground
    /// interaction. `None` for background actions and inline replies (`event.foreground ==
    /// false`), dismissals, and URL-less or unmatched events.
    pub fn default_route(&self) -> Option<&R> {
        self.link
            .as_ref()
            .filter(|_| self.event.foreground)
            .map(|l| &l.route)
    }
}

/// Atomically drains every queued notification interaction event from Direct-FFI
/// (`DirectNotificationsClient`) when bound, else from single-binary `ServiceSlots`
/// (`NotificationsService`). [`ServiceError::Unsupported`] when neither provides notifications.
pub fn poll_notification_events(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Vec<NotificationEventRecord>, ServiceError> {
    if let Some(h) = host
        && let Some(env) = h.peek_env()
    {
        // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
        let client =
            unsafe { DirectNotificationsClient::from_env(env, Arc::clone(h.local_async())) };
        if let Some(client) = client {
            return client.poll_events().map_err(ServiceError::from);
        }
    }
    match slots.and_then(|s| s.get::<NotificationsService>()) {
        Some(service) => service.poll_events().map_err(ServiceError::from),
        None => Err(ServiceError::Unsupported),
    }
}

/// Resolves the deep link of a `Clicked` / `Replied` event's `url` against `config`. `None` for
/// dismissals, events without a `url`, and URLs `config` rejects or no route of `R` matches.
/// Background events still resolve; [`NotificationDeepLinkMatch::default_route`] gates navigation.
pub fn match_notification_event<R: Routable>(
    config: &DeepLinkConfig,
    event: &NotificationEventRecord,
) -> Option<DeepLinkMatch<R>> {
    match event.kind {
        NotificationEventKind::Clicked | NotificationEventKind::Replied => {
            config.match_uri::<R>(event.url.as_deref()?).ok()
        }
        NotificationEventKind::Dismissed => None,
    }
}

/// Drains the host's notification event queue, resolves each event via
/// [`match_notification_event`], and forwards every event in FIFO order to `on_event`. At most
/// [`MAX_NOTIFICATION_PENDING_EVENTS`] events (the newest, mirroring the queue's oldest-first
/// eviction) are processed per drain, so a pathological host cannot stall the UI thread. Logs
/// unexpected non-`Unsupported` errors. Returns how many events resolved to a route the router
/// navigates to by default ([`NotificationDeepLinkMatch::default_route`]).
pub fn drain_notification_routes<R: Routable>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    mut on_event: impl FnMut(NotificationDeepLinkMatch<R>),
) -> usize {
    let mut events = match poll_notification_events(host, slots) {
        Ok(events) => events,
        Err(ServiceError::Unsupported) => return 0,
        Err(err) => {
            log_drain_error("poll_events", &err);
            return 0;
        }
    };
    let overflow = events.len().saturating_sub(MAX_NOTIFICATION_PENDING_EVENTS);
    let mut matched = 0usize;
    for event in events.drain(overflow..) {
        let tap = NotificationDeepLinkMatch {
            link: match_notification_event::<R>(config, &event),
            event,
        };
        matched += usize::from(tap.default_route().is_some());
        on_event(tap);
    }
    matched
}

/// Installs notification-tap draining inside the active router scope: once on mount / per new
/// Direct-FFI binding revision (deduplicated per surface by [`LaunchNotificationSync`], so
/// cold-launch taps drain exactly once) and on every live [`EVENT_NOTIFICATION_CLICKED`] wake-up
/// (plus [`EVENT_NOTIFICATION_DISMISSED`] when `wake_on_dismiss`, for observers of dismissals).
pub(crate) fn install_notification_deep_link_drain<R: Routable>(
    config: Rc<DeepLinkConfig>,
    explicit_slots: Option<Arc<ServiceSlots>>,
    wake_on_dismiss: bool,
    on_event: impl Fn(NotificationDeepLinkMatch<R>) + 'static,
) {
    let wake_events: &[u32] = if wake_on_dismiss {
        &[EVENT_NOTIFICATION_CLICKED, EVENT_NOTIFICATION_DISMISSED]
    } else {
        &[EVENT_NOTIFICATION_CLICKED]
    };
    install_host_drain::<NotificationEvents>(
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
        wake_events,
        explicit_slots,
        move |host, slots| {
            let _ = drain_notification_routes::<R>(&config, host, slots, &on_event);
        },
    );
}
