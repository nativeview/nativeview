//! Pending deep-link queue draining (`take_pending_url()` + `url_received`).

use std::rc::Rc;
use std::sync::Arc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::{ServiceError, ServiceSlots};
use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
use nativeview_linking::{DirectLinkingClient, LinkingService};
pub use nativeview_linking::{EVENT_URL_RECEIVED, MAX_PENDING_URLS, NV_MOD_LINKING_SERVICE_ID};

use super::{install_host_drain, log_drain_error, LaunchSync};
use crate::deeplink::{DeepLinkConfig, UnmatchedDeepLink};
use crate::route::Routable;

/// Callback invoked when a drained deep-link URL fails to match any compiled-in route.
pub(crate) type UnmatchedDeepLinkHook<R> = Rc<dyn Fn(&UnmatchedDeepLink) -> Option<R>>;

/// Queue marker for [`LaunchUrlSync`] (pending deep-link URLs).
pub enum PendingUrls {}

/// Per-surface [`LaunchSync`] record for the pending deep-link URL queue.
pub type LaunchUrlSync = LaunchSync<PendingUrls>;

/// Atomically pops the oldest queued deep-link URL from Direct-FFI (`DirectLinkingClient`) when
/// bound, else from single-binary `ServiceSlots` (`LinkingService`).
pub fn take_pending_url(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Option<String>, ServiceError> {
    if let Some(h) = host
        && let Some(env) = h.peek_env()
    {
        // SAFETY: `env` stays live until the host calls `bind_direct_host(None)`.
        let client = unsafe { DirectLinkingClient::from_env(env, Arc::clone(h.local_async())) };
        if let Some(client) = client {
            return client.take_pending_url().map_err(ServiceError::from);
        }
    }
    match slots.and_then(|s| s.get::<LinkingService>()) {
        Some(service) => service.take_pending_url().map_err(ServiceError::from),
        None => Err(ServiceError::Unsupported),
    }
}

/// Drains the host's pending deep-link queue in FIFO order, strictly bounded to
/// [`MAX_PENDING_URLS`], returning `Err((drained, err))` if `take_pending_url` returns an
/// unexpected error other than [`ServiceError::Unsupported`].
pub fn try_drain_pending_urls(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Result<Vec<String>, (Vec<String>, ServiceError)> {
    let mut urls = Vec::new();
    while urls.len() < MAX_PENDING_URLS {
        match take_pending_url(host, slots) {
            Ok(Some(url)) => urls.push(url),
            Ok(None) | Err(ServiceError::Unsupported) => break,
            Err(err) => return Err((urls, err)),
        }
    }
    Ok(urls)
}

/// Drains the host's pending deep-link queue in FIFO order, strictly bounded to
/// [`MAX_PENDING_URLS`] (one queue's capacity, so a single drain empties it without looping
/// indefinitely against a pathological host). Logs unexpected non-`Unsupported` errors.
///
/// Called on mount/bind and on every payload-free [`EVENT_URL_RECEIVED`] wake-up: the queue is
/// the single source of truth, so coalesced wake-ups and links queued while unbound or unmounted
/// route exactly once.
pub fn drain_pending_urls(
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
) -> Vec<String> {
    match try_drain_pending_urls(host, slots) {
        Ok(urls) => urls,
        Err((urls, err)) => {
            log_drain_error("take_pending_url", &err);
            urls
        }
    }
}

/// Drains pending URLs, matches each against `config`, and forwards every matched route `R` to
/// `apply` in FIFO order (silently ignoring unmatched/invalid URLs). Returns how many routes were
/// matched and passed to `apply`.
pub(crate) fn drain_matching_routes<R: Routable>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    apply: impl FnMut(R),
) -> usize {
    drain_matching_routes_with_fallback(config, host, slots, apply, |_| None)
}

/// Drains pending URLs, matching each against `config` and invoking `on_unmatched` whenever a URL
/// fails to match any compiled-in route. If `on_unmatched` returns `Some(fallback_route)`, that
/// route is forwarded to `apply` and counted in the returned match total.
pub(crate) fn drain_matching_routes_with_fallback<R: Routable>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    mut apply: impl FnMut(R),
    mut on_unmatched: impl FnMut(&UnmatchedDeepLink) -> Option<R>,
) -> usize {
    let mut matched = 0usize;
    for url in drain_pending_urls(host, slots) {
        if let Some(route) = config.match_uri_or_else::<R>(&url, |u| on_unmatched(u)) {
            apply(route);
            matched += 1;
        }
    }
    matched
}

/// Installs reactive mount/rebind pending-URL draining and live [`EVENT_URL_RECEIVED`]
/// subscription inside the active router scope.
pub(crate) fn install_deep_link_drain<R: Routable>(
    config: Rc<DeepLinkConfig>,
    explicit_slots: Option<Arc<ServiceSlots>>,
    apply: impl Fn(R) + 'static,
    on_unmatched: Option<UnmatchedDeepLinkHook<R>>,
) {
    install_host_drain::<PendingUrls>(
        NV_MOD_LINKING_SERVICE_ID,
        &[EVENT_URL_RECEIVED],
        explicit_slots,
        move |host, slots| {
            let _ = drain_matching_routes_with_fallback::<R>(
                &config,
                host,
                slots,
                &apply,
                |unmatched| on_unmatched.as_ref().and_then(|hook| hook(unmatched)),
            );
        },
    );
}
