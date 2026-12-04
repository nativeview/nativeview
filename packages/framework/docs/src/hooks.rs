//! Reactive hooks, router bridge helpers, and thread-safe host handle for [`DocsState`].

use std::fmt;
use std::sync::{Arc, Mutex};

use dioxus_core::{consume_context, use_drop, use_hook};
use dioxus_signals::{ReadableExt, SyncSignal, WritableExt};
use nativeview_mdx::{SearchIndex, SearchIndexError};
use nativeview_router::try_use_navigator;
use nativeview_system_env::SystemEnvBridge;

use crate::route::DocsRoute;
use crate::state::{DocsAppState, SearchIndexSource};
use crate::theme::snapshot_appearance;

/// Shared reactive docs state (`Sync` so host event callbacks can write it directly).
pub type DocsState = SyncSignal<DocsAppState>;

/// Thread-safe handle bound to the mounted [`DocsState`] so hosts can inject fetched binary
/// `search.nv-idx` buffers, update scroll-spy active headings, or clear timed copy indicators.
#[derive(Clone, Default)]
pub struct DocsStateHandle(Arc<Mutex<Option<DocsState>>>);

impl fmt::Debug for DocsStateHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocsStateHandle").finish_non_exhaustive()
    }
}

impl PartialEq for DocsStateHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DocsStateHandle {}

impl DocsStateHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn bind(&self, state: DocsState) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
    }

    pub(crate) fn unbind_if_same(&self, state: DocsState) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *slot == Some(state) {
            *slot = None;
        }
    }

    pub fn read_with<R>(&self, f: impl FnOnce(&DocsAppState) -> R) -> Option<R> {
        let sig = (*self.0.lock().unwrap_or_else(|e| e.into_inner()))?;
        sig.try_peek().ok().map(|guard| f(&guard))
    }

    pub fn write_with<R>(&self, f: impl FnOnce(&mut DocsAppState) -> R) -> Option<R> {
        let mut sig = (*self.0.lock().unwrap_or_else(|e| e.into_inner()))?;
        sig.try_write().ok().map(|mut guard| f(&mut guard))
    }

    pub fn load_search_index_bytes(&self, bytes: &[u8]) -> Option<Result<usize, SearchIndexError>> {
        self.write_with(|s| s.load_search_index_bytes(bytes))
    }

    pub fn replace_search_index(&self, index: Arc<SearchIndex>, source: SearchIndexSource) -> bool {
        self.write_with(|s| s.replace_search_index(index, source))
            .is_some()
    }

    pub fn set_scroll_spy_anchor(&self, anchor: Option<String>) -> bool {
        let changed = self
            .read_with(|s| s.active_anchor != anchor)
            .unwrap_or(false);
        if !changed {
            return false;
        }
        self.write_with(|s| s.set_scroll_spy_anchor(anchor))
            .unwrap_or(false)
    }

    pub fn clear_copied_code_if_seq(&self, seq: u64) -> bool {
        let should_clear = self
            .read_with(|s| s.copied_code_seq == seq && s.copied_code_key.is_some())
            .unwrap_or(false);
        if !should_clear {
            return false;
        }
        self.write_with(|s| s.clear_copied_code_if_seq(seq))
            .unwrap_or(false)
    }
}

/// Consume the shared reactive [`DocsAppState`] signal inside any `nativeview-docs` component.
pub fn use_docs_state() -> DocsState {
    consume_context::<DocsState>()
}

/// Follows live OS appearance and Dynamic Type scale changes (`nativeview-system-env` theme events) into
/// [`DocsAppState::appearance`] and the surface's single [`nativeview_dioxus::traits::TextScale`]
/// `ReactiveTraitStore` so `nativeview-docs` views and `nativeview-ui` controls always share one text scale.
pub fn use_follow_os_appearance(state: DocsState) {
    let current_scale = state.read().text_scale;
    if let Some(store) = nativeview_dioxus::traits::use_trait_store() {
        let _ = store.set::<nativeview_dioxus::traits::TextScale>(current_scale);
    }
    let host = use_hook(|| state.peek().host_services.clone());
    let subscription = use_hook(|| {
        let fallback_dark = state.peek().config.default_dark;
        SystemEnvBridge::subscribe_theme(host.typed_events(), false, move |snapshot| {
            let next = snapshot_appearance(snapshot, fallback_dark);
            let next_scale = snapshot.font_scale();
            let mut state = state;
            if state
                .try_peek()
                .is_ok_and(|s| s.appearance != next || (s.text_scale - next_scale).abs() > f32::EPSILON)
                && let Ok(mut s) = state.try_write()
            {
                s.appearance = next;
                s.text_scale = next_scale;
            }
        })
    });
    use_drop(move || {
        host.typed_events().unsubscribe(subscription);
    });
}

/// Navigate both [`DocsAppState`] and the surrounding `nativeview-router` [`Navigator`](nativeview_router::Navigator).
pub fn navigate_to(mut state: DocsState, route: DocsRoute) {
    let nav_route = route.clone();
    state.write().navigate(route);
    if let Some(nav) = try_use_navigator::<DocsRoute>()
        && nav.current_route() != nav_route
    {
        let _ = nav.push(nav_route);
    }
}

/// Navigate to a route and optional heading anchor across state and router.
pub fn navigate_to_target(
    mut state: DocsState,
    route: Option<DocsRoute>,
    anchor: Option<String>,
) {
    let nav_route = route.clone();
    state.write().navigate_with_anchor(route, anchor);
    if let Some(target) = nav_route
        && let Some(nav) = try_use_navigator::<DocsRoute>()
        && nav.current_route() != target
    {
        let _ = nav.push(target);
    }
}

/// Sync `DocsAppState::active_route` when `nativeview-router` drives navigation externally (e.g. Back/Forward).
pub fn sync_route_from_router(mut state: DocsState, route: &DocsRoute) {
    if state.read().active_route != *route {
        state.write().navigate(route.clone());
    }
}
