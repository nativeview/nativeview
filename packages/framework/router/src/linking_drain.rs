//! Single-source pending deep-link queue draining (`take_pending_url()` + `url_received`) shared
//! by [`crate::RouterProvider`], [`crate::Tabs`], and host-integrated apps.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_app::{try_use_direct_host, use_direct_event, DirectHostHandle};
use nativeview_host_services::{ServiceError, ServiceSlots};
use nativeview_linking::spec::LinkingBackend as DirectLinkingOps;
pub use nativeview_linking::{
    EVENT_URL_RECEIVED, MAX_PENDING_URLS, NV_MOD_LINKING_SERVICE_ID,
};
use nativeview_linking::{DirectLinkingClient, LinkingService};
use nativeview_reactive::{create_effect, provide_context_in_scope, try_use_context, ScopeId};

use crate::deeplink::DeepLinkConfig;
use crate::route::Routable;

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
        if let Some(client) = unsafe { DirectLinkingClient::from_env(env, Arc::clone(h.local_async())) }
        {
            return client.take_pending_url().map_err(ServiceError::from);
        }
    }
    match slots.and_then(|s| s.get::<LinkingService>()) {
        Some(service) => service.take_pending_url().map_err(ServiceError::from),
        None => Err(ServiceError::Unsupported),
    }
}

fn log_take_pending_url_error(err: &ServiceError) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::warn_1(&wasm_bindgen::JsValue::from_str(&format!(
        "[nativeview-router] take_pending_url failed: {err}"
    )));
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("[nativeview-router] take_pending_url failed: {err}");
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
            log_take_pending_url_error(&err);
            urls
        }
    }
}

/// Per-surface record (root-scope context) of the Direct-FFI binding revision whose queued launch
/// deep links (`take_pending_url()`) were already drained, so a host module's synchronous bind
/// and a mounted router/bridge never drain the same revision twice. `None` while unbound.
#[derive(Clone, Default)]
pub struct LaunchUrlSync(Rc<Cell<Option<u64>>>);

impl LaunchUrlSync {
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
}

/// Drains pending URLs, matches each against `config`, and forwards every matched route `R` to
/// `apply` in FIFO order (silently ignoring unmatched/invalid URLs). Returns how many routes were
/// matched and passed to `apply`.
pub(crate) fn drain_matching_routes<R: Routable>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    mut apply: impl FnMut(R),
) -> usize {
    let mut matched = 0usize;
    for url in drain_pending_urls(host, slots) {
        if let Ok(m) = config.match_uri::<R>(&url) {
            apply(m.route);
            matched += 1;
        }
    }
    matched
}

/// Installs reactive mount/rebind pending-URL draining and live [`EVENT_URL_RECEIVED`]
/// subscription inside the active router scope.
pub(crate) fn install_deep_link_drain<R: Routable>(
    config: DeepLinkConfig,
    explicit_slots: Option<Arc<ServiceSlots>>,
    apply: impl Fn(R) + Clone + 'static,
) {
    let config = Rc::new(config);
    let host = try_use_direct_host();
    let slots = explicit_slots.or_else(try_use_context::<Arc<ServiceSlots>>);

    if let Some(host_for_rev) = host.clone() {
        let url_sync = LaunchUrlSync::from_root();
        let last_rev = Rc::new(Cell::new(None::<u64>));
        let cfg_eff = Rc::clone(&config);
        let slots_eff = slots.clone();
        let apply_eff = apply.clone();
        create_effect(move || {
            let current_rev = host_for_rev.binding_revision();
            let prev_rev = last_rev.replace(Some(current_rev));
            if prev_rev != Some(current_rev) {
                if host_for_rev.peek_env().is_none() {
                    url_sync.record(None);
                    // On cold mount with no Direct-FFI host bound, drain any `ServiceSlots`
                    // linking backend once.
                    if prev_rev.is_none() && slots_eff.is_some() {
                        let _ = drain_matching_routes::<R>(
                            &cfg_eff,
                            None,
                            slots_eff.as_deref(),
                            &apply_eff,
                        );
                    }
                } else if url_sync.mark(current_rev) {
                    let _ = drain_matching_routes::<R>(
                        &cfg_eff,
                        Some(&host_for_rev),
                        slots_eff.as_deref(),
                        &apply_eff,
                    );
                }
            }
        });
    } else if slots.is_some() {
        let _ = drain_matching_routes::<R>(&config, None, slots.as_deref(), &apply);
    }

    let cfg_ev = Rc::clone(&config);
    use_direct_event(NV_MOD_LINKING_SERVICE_ID, EVENT_URL_RECEIVED, move |_payload| {
        let _ = drain_matching_routes::<R>(&cfg_ev, host.as_ref(), slots.as_deref(), &apply);
    });
}
