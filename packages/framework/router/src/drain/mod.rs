//! Host-queue deep-link draining shared by [`crate::RouterProvider`], [`crate::Tabs`], and
//! host-integrated apps: pending URLs ([`linking`]) and notification taps ([`notification`]).
//!
//! Every drain follows one rule: the host's queue is the single source of truth and push events
//! are payload-free wake-ups. A drain consumes the queue atomically, so mount, Direct-FFI rebind,
//! and any number of (coalesced) wake-ups deliver each queued entry exactly once.

pub mod linking;
pub mod notification;

pub use linking::{
    drain_pending_urls, take_pending_url, try_drain_pending_urls, LaunchUrlSync, PendingUrls,
    EVENT_URL_RECEIVED, MAX_PENDING_URLS, NV_MOD_LINKING_SERVICE_ID,
};
pub use notification::{
    drain_notification_routes, match_notification_event, poll_notification_events,
    LaunchNotificationSync, NotificationDeepLinkMatch, NotificationEventKind,
    NotificationEventRecord, NotificationEvents, EVENT_NOTIFICATION_CLICKED,
    EVENT_NOTIFICATION_DISMISSED, MAX_NOTIFICATION_PENDING_EVENTS, NV_MOD_NOTIFICATIONS_SERVICE_ID,
};

use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::HostServiceId;
use nativeview_app::{try_use_direct_host, use_direct_event, DirectHostHandle};
use nativeview_host_services::{ServiceError, ServiceSlots};
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context_in_scope, try_use_context, untrack, ScopeId,
};

use crate::deeplink::DeepLinkConfig;
use crate::route::Routable;

use linking::UnmatchedDeepLinkHook;
use notification::NotificationEventHook;

/// Per-surface record (root-scope context) of the Direct-FFI binding revision whose queue `K`
/// was already drained, so a host module's synchronous bind and a mounted router/bridge never
/// drain the same revision twice. `None` while unbound. Each queue kind `K` keeps its own record.
pub struct LaunchSync<K>(Rc<Cell<Option<u64>>>, PhantomData<fn() -> K>);

impl<K> Clone for LaunchSync<K> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0), PhantomData)
    }
}

impl<K> Default for LaunchSync<K> {
    fn default() -> Self {
        Self(Rc::default(), PhantomData)
    }
}

impl<K: 'static> LaunchSync<K> {
    /// Returns the current surface's record, providing it at `ScopeId::ROOT` on first use.
    pub fn from_root() -> Self {
        try_use_context::<Self>().unwrap_or_else(|| {
            let v = Self::default();
            provide_context_in_scope(ScopeId::ROOT, v.clone());
            v
        })
    }

    /// Records `rev` (or `None` when unbound) as already synced.
    pub fn record(&self, rev: Option<u64>) {
        self.0.set(rev);
    }

    /// Marks `rev` synced, returning `true` only if it was NOT already synced.
    pub fn mark(&self, rev: u64) -> bool {
        self.0.replace(Some(rev)) != Some(rev)
    }

    /// Forgets `rev` if it is still the synced revision, so the next drainer mounted at the same
    /// binding revision drains again (entries queued while no drainer was mounted).
    pub fn release(&self, rev: u64) {
        if self.0.get() == Some(rev) {
            self.0.set(None);
        }
    }
}

fn log_drain_error(op: &str, err: &ServiceError) {
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    web_sys::console::warn_1(&wasm_bindgen::JsValue::from_str(&format!(
        "[nativeview-router] {op} failed: {err}"
    )));
    #[cfg(all(target_arch = "wasm32", not(feature = "web-dom")))]
    let _ = (op, err);
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("[nativeview-router] {op} failed: {err}");
}

/// Drains one host queue from Direct-FFI (when bound) or `ServiceSlots`.
type HostDrainFn = dyn Fn(Option<&DirectHostHandle>, Option<&ServiceSlots>);

/// Installs reactive draining of host queue `K` inside the active scope: once on mount (from
/// `ServiceSlots` when no Direct-FFI host exists), once per new Direct-FFI binding revision
/// (deduplicated per surface by [`LaunchSync<K>`], released again when the scope disposes so a
/// remount at the same revision drains what queued in between), and on every `wake_events` push
/// event of `service_id` (payloads ignored: the queue is the source of truth). Drains run
/// untracked, so signals read by `drain` never subscribe the binding-revision effect.
fn install_host_drain<K: 'static>(
    service_id: HostServiceId,
    wake_events: &[u32],
    explicit_slots: Option<Arc<ServiceSlots>>,
    drain: impl Fn(Option<&DirectHostHandle>, Option<&ServiceSlots>) + 'static,
) {
    let drain: Rc<HostDrainFn> = Rc::new(
        move |host: Option<&DirectHostHandle>, slots: Option<&ServiceSlots>| {
            untrack(|| drain(host, slots));
        },
    );
    let host = try_use_direct_host();
    let slots = explicit_slots.or_else(try_use_context::<Arc<ServiceSlots>>);

    if let Some(host_for_rev) = host.clone() {
        let sync = LaunchSync::<K>::from_root();
        let owned_rev = Rc::new(Cell::new(None::<u64>));
        let (sync_cleanup, owned_cleanup) = (sync.clone(), Rc::clone(&owned_rev));
        on_cleanup(move || {
            if let Some(rev) = owned_cleanup.get() {
                sync_cleanup.release(rev);
            }
        });
        let last_rev = Cell::new(None::<u64>);
        let slots_eff = slots.clone();
        let drain_eff = Rc::clone(&drain);
        create_effect(move || {
            let current_rev = host_for_rev.binding_revision();
            let prev_rev = last_rev.replace(Some(current_rev));
            if prev_rev == Some(current_rev) {
                return;
            }
            if host_for_rev.peek_env().is_none() {
                sync.record(None);
                // Cold mount with no Direct-FFI host bound: drain any `ServiceSlots` backend once.
                if prev_rev.is_none() && slots_eff.is_some() {
                    drain_eff(None, slots_eff.as_deref());
                }
            } else if sync.mark(current_rev) {
                owned_rev.set(Some(current_rev));
                drain_eff(Some(&host_for_rev), slots_eff.as_deref());
            }
        });
    } else if slots.is_some() {
        drain(None, slots.as_deref());
    }

    for &event_id in wake_events {
        let (drain, host, slots) = (Rc::clone(&drain), host.clone(), slots.clone());
        use_direct_event(service_id, event_id, move |_payload| {
            drain(host.as_ref(), slots.as_deref());
        });
    }
}

/// Deep-link wiring shared by [`crate::RouterProvider`] and [`crate::Tabs`]: pending-URL drain
/// plus (by default) notification-tap drain, both matched against one [`DeepLinkConfig`].
pub(crate) struct DeepLinkSetup<R: Routable> {
    pub(crate) config: Option<DeepLinkConfig>,
    pub(crate) slots: Option<Arc<ServiceSlots>>,
    pub(crate) notification_taps: bool,
    pub(crate) on_notification: Option<NotificationEventHook<R>>,
    pub(crate) on_unmatched: Option<UnmatchedDeepLinkHook<R>>,
}

impl<R: Routable> Default for DeepLinkSetup<R> {
    fn default() -> Self {
        Self {
            config: None,
            slots: None,
            notification_taps: true,
            on_notification: None,
            on_unmatched: None,
        }
    }
}

impl<R: Routable> DeepLinkSetup<R> {
    /// Installs every configured drain in the active router scope, forwarding matched routes to
    /// `apply` in FIFO order. No-op without a [`DeepLinkConfig`].
    pub(crate) fn install(self, apply: impl Fn(R) + Clone + 'static) {
        let Some(config) = self.config else {
            return;
        };
        let config = Rc::new(config);
        linking::install_deep_link_drain::<R>(
            Rc::clone(&config),
            self.slots.clone(),
            apply.clone(),
            self.on_unmatched,
        );
        if self.notification_taps {
            let hook = self.on_notification;
            notification::install_notification_deep_link_drain::<R>(
                config,
                self.slots,
                hook.is_some(),
                move |tap: NotificationDeepLinkMatch<R>| {
                    let navigate = hook.as_ref().is_none_or(|h| h(&tap));
                    if navigate
                        && tap.event.foreground
                        && let Some(link) = tap.link
                    {
                        apply(link.route);
                    }
                },
            );
        }
    }
}

/// Deep-link builder methods shared by [`crate::RouterProvider`] and [`crate::Tabs`] (both hold a
/// `deep_links: DeepLinkSetup<R>` field).
macro_rules! deep_link_builders {
    () => {
        /// Enables inbound deep links matched against `config`: pending URLs
        /// (`take_pending_url()`, bounded to [`crate::MAX_PENDING_URLS`]) and notification taps
        /// (`poll_events()`, bounded to [`crate::MAX_NOTIFICATION_PENDING_EVENTS`]) drain on mount
        /// and Direct-FFI rebind, and again on live `url_received` / notification `clicked` events.
        /// Hosts without the linking or notifications service are a silent no-op.
        pub fn with_deep_links(mut self, config: $crate::deeplink::DeepLinkConfig) -> Self {
            self.deep_links.config = Some(config);
            self
        }

        /// Provides single-binary [`nativeview_host_services::ServiceSlots`] (`LinkingService`, `NotificationsService`)
        /// for deep-link draining when no Direct-FFI host is bound (optional: `Arc<ServiceSlots>`
        /// in reactive context is also discovered).
        pub fn with_service_slots(mut self, slots: std::sync::Arc<nativeview_host_services::ServiceSlots>) -> Self {
            self.deep_links.slots = Some(slots);
            self
        }

        /// Enables or disables notification-tap deep links under [`Self::with_deep_links`]
        /// (enabled by default). Disable when the app consumes the notifications event queue
        /// (`poll_events()`) itself.
        pub fn notification_deep_links(mut self, enabled: bool) -> Self {
            self.deep_links.notification_taps = enabled;
            self
        }

        /// Observes every drained notification event (clicks, inline replies with
        /// `reply_text`, action `action_id`, `data`, and dismissals) in FIFO order before the
        /// router navigates. Only foreground interactions navigate (`tap.default_route()`);
        /// background actions and inline replies (`tap.event.foreground == false`) still carry
        /// their matched `tap.link`, so the hook may navigate itself via `use_router()`. Return
        /// `false` to skip navigating a foreground tap.
        pub fn on_notification_event(
            mut self,
            hook: impl Fn(&$crate::drain::notification::NotificationDeepLinkMatch<R>) -> bool + 'static,
        ) -> Self {
            self.deep_links.on_notification = Some(std::rc::Rc::new(hook));
            self
        }

        /// Handles any drained deep-link URL that fails to match a compiled-in route (for example,
        /// a full-app URL opened inside an App Clip where that route was compiled out via
        /// `#[cfg(...)]`). Returning `Some(route)` navigates to that fallback route via
        /// `apply_deep_link`; returning `None` leaves the current route unchanged so the handler
        /// can present an overlay (e.g. `nativeview_linking::present_app_clip_overlay`) or update
        /// application state directly.
        pub fn on_unmatched_deep_link(
            mut self,
            hook: impl Fn(&$crate::deeplink::UnmatchedDeepLink) -> ::core::option::Option<R> + 'static,
        ) -> Self {
            self.deep_links.on_unmatched = Some(std::rc::Rc::new(hook));
            self
        }
    };
}
pub(crate) use deep_link_builders;
