//! Reactive hooks, fine-grained [`ReactiveStore`] signals, router bridge helpers, and
//! thread-safe host handle for [`DocsState`].

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::TextScale;
use nativeview_mdx::{CompiledPage, PrevNext, SearchHit, SearchIndex, SearchIndexError};
use nativeview_reactive::{
    batch, create_effect, on_cleanup, try_use_context, untrack, use_shared_signal, FlatStr,
    SharedSignal, SharedSignalHandle, StoredValue,
};
use nativeview_router::view_ui::try_use_router;
use nativeview_system_env::SystemEnvBridge;
use nativeview_ui::{Appearance, Theme, ThemeMode};
use nativeview_view::ReactiveStore;

use crate::config::DocsSiteConfig;
use crate::registry::{CustomPageRenderer, PlaygroundEntry};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsViewport, SearchIndexSource};
use crate::theme::{docs_theme_config, snapshot_appearance};

/// Fine-grained reactive UI projection of [`DocsAppState`] via `#[derive(ReactiveStore)]`.
///
/// Each field has its own reactive signal/trigger so updating `search_query`, `active_anchor`,
/// `copied_code_key`, or `mobile_drawer_open` notifies strictly its dependent views.
#[derive(ReactiveStore)]
pub struct DocsUiSignals {
    pub route: FlatStr,
    pub search_open: bool,
    pub search_query: FlatStr,
    pub search_selected: u32,
    pub mobile_drawer_open: bool,
    pub copied_code_seq: u64,
    pub anchor_nav_seq: u64,
    pub requested_scroll_seq: u32,
    pub theme_mode_u8: u8,
    pub text_scale: f32,
    pub tabs_rev: u64,
    pub folders_rev: u64,
    pub search_index_rev: u64,
    pub viewport_rev: u64,
    #[ephemeral]
    pub appearance: Appearance,
    #[ephemeral]
    pub active_anchor: Option<String>,
    #[ephemeral]
    pub copied_code_key: Option<String>,
    #[ephemeral]
    pub requested_scroll_y: Option<f32>,
}

/// `Copy` reactive docs state handle provided to all `nativeview-docs` components.
///
/// Combines a thread-safe [`SharedSignal<DocsAppState>`] (for host callbacks via
/// [`DocsStateHandle`] and `nativeview-system-env` theme subscriptions) with fine-grained
/// [`DocsUiSignalsStore`] field signals.
#[derive(Clone, Copy)]
pub struct DocsState {
    shared: StoredValue<SharedSignal<DocsAppState>>,
    handle: StoredValue<SharedSignalHandle<DocsAppState>>,
    pub signals: DocsUiSignalsStore,
}

impl DocsState {
    pub(crate) fn mount_from(initial: DocsAppState) -> (Self, SharedSignal<DocsAppState>) {
        let (requested_scroll_y, requested_scroll_seq) = initial.scroll_spy.requested_scroll();
        let initial_signals = DocsUiSignalsStore::new(DocsUiSignals {
            route: FlatStr::from(initial.active_route.as_str()),
            search_open: initial.search_open,
            search_query: FlatStr::from(initial.search_query.as_str()),
            search_selected: initial.search_selected as u32,
            mobile_drawer_open: initial.mobile_drawer_open,
            copied_code_seq: initial.copied_code_seq,
            anchor_nav_seq: initial.anchor_nav_seq,
            requested_scroll_seq,
            theme_mode_u8: initial.theme_mode().as_u8(),
            text_scale: initial.text_scale,
            tabs_rev: 0,
            folders_rev: 0,
            search_index_rev: 0,
            viewport_rev: 0,
            appearance: initial.appearance,
            active_anchor: initial.active_anchor.clone(),
            copied_code_key: initial.copied_code_key.clone(),
            requested_scroll_y,
        });
        let shared = SharedSignal::new(initial);
        let handle = use_shared_signal(&shared);
        let state = Self {
            shared: StoredValue::new(shared.clone()),
            handle: StoredValue::new(handle),
            signals: initial_signals,
        };
        (state, shared)
    }

    /// Reads the underlying [`DocsAppState`] without subscribing to coarse state mutations.
    #[inline]
    pub fn with_untracked<R>(&self, f: impl FnOnce(&DocsAppState) -> R) -> R {
        self.shared.with(|s| s.with(f))
    }

    /// Mutates the underlying [`DocsAppState`] and immediately synchronizes changed fine-grained
    /// signals in one reactive [`batch`].
    pub fn update<R>(&self, f: impl FnOnce(&mut DocsAppState) -> R) -> R {
        let out = self.handle.with(|h| h.with_mut(f));
        self.sync_signals_from_shared();
        out
    }

    /// Synchronizes all fine-grained [`DocsUiSignalsStore`] fields (and the root `TextScale`
    /// trait) from the backing [`SharedSignal<DocsAppState>`] inside a single [`batch`].
    pub fn sync_signals_from_shared(&self) {
        let (
            route, search_open, search_query, search_selected, mobile_drawer_open,
            copied_code_seq, anchor_nav_seq, requested_scroll_seq, theme_mode_u8,
            text_scale, appearance, active_anchor, copied_code_key, requested_scroll_y,
        ) = self.with_untracked(|s| {
            let (req_y, req_seq) = s.scroll_spy.requested_scroll();
            (
                s.active_route.as_str().to_owned(), s.search_open, s.search_query.clone(),
                s.search_selected as u32, s.mobile_drawer_open, s.copied_code_seq,
                s.anchor_nav_seq, req_seq, s.theme_mode().as_u8(), s.text_scale,
                s.appearance, s.active_anchor.clone(), s.copied_code_key.clone(), req_y,
            )
        });

        let sigs = self.signals;
        batch(|| {
            if untrack(|| sigs.route_signal().with_view(|cur| cur != route.as_str())) {
                let _ = sigs.route_signal().set_str(&route);
            }
            sigs.set_search_open(search_open);
            if untrack(|| {
                sigs.search_query_signal()
                    .with_view(|cur| cur != search_query.as_str())
            }) {
                let _ = sigs.search_query_signal().set_str(&search_query);
            }
            sigs.set_search_selected(search_selected);
            sigs.set_mobile_drawer_open(mobile_drawer_open);
            sigs.set_copied_code_seq(copied_code_seq);
            sigs.set_anchor_nav_seq(anchor_nav_seq);
            if sigs.requested_scroll_seq().peek() != requested_scroll_seq {
                sigs.set_requested_scroll_y(requested_scroll_y);
                sigs.set_requested_scroll_seq(requested_scroll_seq);
            }
            sigs.set_theme_mode_u8(theme_mode_u8);
            if (sigs.text_scale().peek() - text_scale).abs() > f32::EPSILON {
                sigs.set_text_scale(text_scale);
            }
            if sigs.appearance().peek() != appearance {
                sigs.set_appearance(appearance);
            }
            if sigs.active_anchor().with_untracked(|cur| *cur != active_anchor) {
                sigs.set_active_anchor(active_anchor);
            }
            if sigs
                .copied_code_key()
                .with_untracked(|cur| *cur != copied_code_key)
            {
                sigs.set_copied_code_key(copied_code_key);
            }
            if let Some(store) = use_trait_store() {
                let _ = store.set::<TextScale>(text_scale);
            }
        });
    }

    #[inline]
    fn bump_tabs_rev(&self) {
        self.signals.set_tabs_rev(self.signals.tabs_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_folders_rev(&self) {
        self.signals.set_folders_rev(self.signals.folders_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_search_index_rev(&self) {
        self.signals.set_search_index_rev(self.signals.search_index_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_viewport_rev(&self) {
        self.signals.set_viewport_rev(self.signals.viewport_rev().peek().wrapping_add(1));
    }

    /// Reactive active route (tracks only `route`).
    pub fn active_route(&self) -> DocsRoute {
        self.signals.route_signal().with_view(|s| DocsRoute::new(s))
    }

    /// Reactive unscaled docs theme (tracks only `theme_mode_u8` and `appearance`).
    pub fn theme(&self) -> Theme {
        let mode = ThemeMode::from_u8(self.signals.theme_mode_u8().get());
        let appearance = self.signals.appearance().get();
        docs_theme_config(mode).resolve(appearance)
    }

    /// Reactive user theme mode preference (tracks only `theme_mode_u8`).
    pub fn theme_mode(&self) -> ThemeMode {
        ThemeMode::from_u8(self.signals.theme_mode_u8().get())
    }

    /// Reactive mobile drawer open flag.
    pub fn mobile_drawer_open(&self) -> bool {
        self.signals.mobile_drawer_open().get()
    }

    /// Reactive search modal open flag.
    pub fn search_open(&self) -> bool {
        self.signals.search_open().get()
    }

    /// Reactive search query string.
    pub fn search_query(&self) -> String {
        self.signals.search_query_signal().with_view(str::to_owned)
    }

    /// Reactive search selected hit index.
    pub fn search_selected(&self) -> usize {
        self.signals.search_selected().get() as usize
    }

    /// Reactive active ToC heading anchor.
    pub fn active_anchor(&self) -> Option<String> {
        self.signals.active_anchor().get()
    }

    /// Reactive anchor navigation sequence number.
    pub fn anchor_nav_seq(&self) -> u64 {
        self.signals.anchor_nav_seq().get()
    }

    /// Reactive copied code sequence number.
    pub fn copied_code_seq(&self) -> u64 {
        self.signals.copied_code_seq().get()
    }

    /// Reactive check for whether `block_key` is currently marked copied.
    pub fn is_code_copied(&self, block_key: &str) -> bool {
        self.signals
            .copied_code_key()
            .with(|k| k.as_deref() == Some(block_key))
    }

    /// Reactive check for whether a sidebar folder is collapsed.
    pub fn is_folder_collapsed(&self, slug: &str) -> bool {
        let _ = self.signals.folders_rev().get();
        self.with_untracked(|s| s.is_folder_collapsed(slug))
    }

    /// Reactive active tab label for `group_key`.
    pub fn active_tab(&self, group_key: &str, default_value: &str) -> String {
        let _ = self.signals.tabs_rev().get();
        self.with_untracked(|s| s.active_tab(group_key, default_value))
    }

    /// Reactive responsive viewport snapshot.
    pub fn viewport(&self) -> DocsViewport {
        let _ = self.signals.viewport_rev().get();
        self.with_untracked(|s| s.viewport)
    }

    /// Reactive search index provenance.
    pub fn search_index_source(&self) -> SearchIndexSource {
        let _ = self.signals.search_index_rev().get();
        self.with_untracked(DocsAppState::search_index_source)
    }

    /// Reactive search hits (tracks `search_query` and `search_index_rev`).
    pub fn search_hits(&self, limit: usize) -> Vec<SearchHit> {
        let _ = self.signals.search_query_signal().with_view(str::len);
        let _ = self.signals.search_index_rev().get();
        self.with_untracked(|s| s.search_hits(limit))
    }

    /// Reactive current compiled page (tracks `route`).
    pub fn current_page(&self) -> Option<CompiledPage> {
        let _ = self.signals.route_signal().with_view(str::len);
        self.with_untracked(|s| s.current_page().cloned())
    }

    /// Reactive custom page renderer for the active route (tracks `route`).
    pub fn current_custom_page(&self) -> Option<CustomPageRenderer> {
        let route = self.active_route();
        self.with_untracked(|s| s.custom_pages.get(route.as_str()).cloned())
    }

    /// Reactive Prev/Next links for the active route (tracks `route`).
    pub fn prev_next(&self) -> PrevNext {
        let _ = self.signals.route_signal().with_view(str::len);
        self.with_untracked(DocsAppState::prev_next)
    }

    /// Reactive breadcrumbs for the active route (tracks `route`).
    pub fn breadcrumbs(&self) -> Vec<(String, String)> {
        let _ = self.signals.route_signal().with_view(str::len);
        self.with_untracked(DocsAppState::breadcrumbs)
    }

    /// Clone static site config without tracking.
    pub fn config(&self) -> DocsSiteConfig {
        self.with_untracked(|s| s.config.clone())
    }

    /// Look up a registered live playground by id without tracking.
    pub fn playground(&self, id: &str) -> Option<PlaygroundEntry> {
        self.with_untracked(|s| s.playgrounds.get(id).cloned())
    }

    pub fn set_theme_mode(&self, mode: ThemeMode) {
        self.update(|s| s.set_theme_mode(mode));
    }

    pub fn toggle_mobile_drawer(&self) {
        self.update(DocsAppState::toggle_mobile_drawer);
    }

    pub fn set_mobile_drawer(&self, open: bool) {
        self.update(|s| s.set_mobile_drawer(open));
    }

    pub fn toggle_folder(&self, slug: &str) {
        self.update(|s| s.toggle_folder(slug));
        self.bump_folders_rev();
    }

    pub fn open_search(&self) {
        self.update(DocsAppState::open_search);
    }

    pub fn close_search(&self) {
        self.update(DocsAppState::close_search);
    }

    pub fn set_search_query(&self, query: String) {
        self.update(|s| s.set_search_query(query));
    }

    pub fn move_search_selection(&self, delta: isize, result_count: usize) {
        self.update(|s| s.move_search_selection(delta, result_count));
    }

    pub fn set_active_tab(&self, group_key: impl Into<String>, value: impl Into<String>) {
        self.update(|s| s.set_active_tab(group_key, value));
        self.bump_tabs_rev();
    }

    /// Reactive declarative scroll target `(requested_scroll_y, requested_scroll_seq)`.
    pub fn requested_scroll(&self) -> (Option<f32>, u32) {
        let seq = self.signals.requested_scroll_seq().get();
        let y = self.signals.requested_scroll_y().with_untracked(|v| *v);
        (y, seq)
    }

    pub fn copy_code(&self, block_key: &str, code: &str) -> bool {
        self.update(|s| s.copy_code(block_key, code))
    }

    /// Clears `copied_code_key` when `copied_code_seq` still matches `seq`. Safe to call from
    /// async timer callbacks even if the reactive scope has already been disposed.
    pub fn clear_copied_code_if_seq(&self, seq: u64) -> bool {
        let Ok(should_clear) = self.shared.try_with(|s| {
            s.with(|st| st.copied_code_seq == seq && st.copied_code_key.is_some())
        }) else {
            return false;
        };
        if !should_clear {
            return false;
        }
        let Ok(cleared) = self
            .handle
            .try_with(|h| h.with_mut(|s| s.clear_copied_code_if_seq(seq)))
        else {
            return false;
        };
        if cleared {
            self.sync_signals_from_shared();
        }
        cleared
    }

    /// Records `docs-main-scroll` layout metrics; syncs signals only when a pending jump resolves.
    pub fn record_main_scroll_layout(&self, container_top: f32, viewport_height: f32) {
        let resolved = self
            .handle
            .with(|h| h.with_mut(|s| s.record_main_scroll_layout(container_top, viewport_height)));
        if resolved {
            self.sync_signals_from_shared();
        }
    }

    /// Records a ToC heading's laid-out absolute Y coordinate; syncs signals only when a pending
    /// anchor jump resolves.
    pub fn record_heading_layout(&self, heading_id: &str, abs_y: f32) {
        let resolved = self
            .handle
            .with(|h| h.with_mut(|s| s.record_heading_layout(heading_id, abs_y)));
        if resolved {
            self.sync_signals_from_shared();
        }
    }

    /// Evaluates scroll-spy on `docs-main-scroll`'s `ScrollEvent::Scroll`.
    pub fn on_main_scroll(&self, scroll_y: f32, content_height: f32) {
        let changed = self
            .handle
            .with(|h| h.with_mut(|s| s.on_main_scroll(scroll_y, content_height)));
        if changed {
            self.sync_signals_from_shared();
        }
    }
}

static NEXT_BIND_TOKEN: AtomicU64 = AtomicU64::new(1);

type BoundDocsSignal = (u64, SharedSignal<DocsAppState>);

/// Thread-safe handle bound to the mounted [`DocsState`] so hosts can inject fetched binary
/// `search.nv-idx` buffers, update scroll-spy active headings, or clear timed copy indicators.
#[derive(Clone, Default)]
pub struct DocsStateHandle(Arc<Mutex<Option<BoundDocsSignal>>>);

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

    pub(crate) fn bind(&self, state: SharedSignal<DocsAppState>) -> u64 {
        let token = NEXT_BIND_TOKEN.fetch_add(1, Ordering::Relaxed);
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, state));
        token
    }

    pub(crate) fn unbind_if_same(&self, token: u64) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(t, _)| *t == token) {
            *slot = None;
        }
    }

    pub fn read_with<R>(&self, f: impl FnOnce(&DocsAppState) -> R) -> Option<R> {
        let sig = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, s)| s.clone())?;
        Some(sig.with(f))
    }

    pub fn write_with<R>(&self, f: impl FnOnce(&mut DocsAppState) -> R) -> Option<R> {
        let sig = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, s)| s.clone())?;
        Some(sig.with_mut(f))
    }

    pub fn load_search_index_bytes(&self, bytes: &[u8]) -> Option<Result<usize, SearchIndexError>> {
        self.write_with(|s| s.load_search_index_bytes(bytes))
    }

    pub fn replace_search_index(
        &self,
        index: Arc<SearchIndex>,
        source: SearchIndexSource,
    ) -> bool {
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

    pub fn set_scroll_spy_layout(
        &self,
        viewport_height: f32,
        headings: Vec<(String, f32)>,
    ) -> bool {
        self.write_with(|s| s.set_scroll_spy_layout(viewport_height, headings))
            .unwrap_or(false)
    }

    pub fn navigate_to_anchor(&self, anchor: String) -> bool {
        self.write_with(|s| s.navigate_with_anchor(None, Some(anchor)))
            .is_some()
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

/// Fallible lookup of the enclosing [`DocsState`].
#[inline]
pub fn try_use_docs_state() -> Option<DocsState> {
    try_use_context::<DocsState>()
}

/// Consume the shared reactive [`DocsState`] inside any `nativeview-docs` component.
#[allow(clippy::expect_used)]
pub fn use_docs_state() -> DocsState {
    try_use_context::<DocsState>().expect("use_docs_state called outside DocsApp")
}

/// Follows live OS appearance and Dynamic Type scale changes (`nativeview-system-env` theme events)
/// as well as external [`DocsStateHandle`] mutations into [`DocsState`]'s fine-grained signals and
/// the surface's single [`TextScale`] `ReactiveTraitStore`.
pub fn use_follow_os_appearance(state: DocsState) {
    let (host, fallback_dark, initial_scale, shared_sig) = state.with_untracked(|s| {
        (
            s.host_services.clone(),
            s.config.default_dark,
            s.text_scale,
            state.shared.with(Clone::clone),
        )
    });
    if let Some(store) = use_trait_store() {
        let _ = store.set::<TextScale>(initial_scale);
    }

    // Track external writes through `SharedSignal` (from `DocsStateHandle` or `SystemEnvBridge`)
    // and fan them out into the fine-grained `DocsUiSignalsStore` fields + `TextScale` trait.
    let last_search_src = std::cell::Cell::new(state.with_untracked(DocsAppState::search_index_source));
    let last_viewport = std::cell::Cell::new(state.with_untracked(|s| s.viewport));
    create_effect(move || {
        let _gen = state.handle.with(SharedSignalHandle::generation);
        untrack(|| {
            state.sync_signals_from_shared();
            let (cur_src, cur_vp) =
                state.with_untracked(|s| (s.search_index_source(), s.viewport));
            if cur_src != last_search_src.get() {
                last_search_src.set(cur_src);
                state.bump_search_index_rev();
            }
            if cur_vp != last_viewport.get() {
                last_viewport.set(cur_vp);
                state.bump_viewport_rev();
            }
        });
    });

    let subscription =
        SystemEnvBridge::subscribe_theme(host.typed_events(), false, move |snapshot| {
            let next = snapshot_appearance(snapshot, fallback_dark);
            let next_scale = snapshot.font_scale();
            let needs_update = shared_sig.with(|s| {
                s.appearance != next || (s.text_scale - next_scale).abs() > f32::EPSILON
            });
            if needs_update {
                shared_sig.with_mut(|s| {
                    s.appearance = next;
                    s.text_scale = next_scale;
                });
            }
        });
    on_cleanup(move || {
        host.typed_events().unsubscribe(subscription);
    });
}

/// Navigate both [`DocsState`] and the surrounding `nativeview-router` [`Navigator`](nativeview_router::view_ui::Navigator).
pub fn navigate_to(state: DocsState, route: DocsRoute) {
    let nav_route = route.clone();
    state.update(|s| s.navigate(route));
    if let Some(nav) = try_use_router::<DocsRoute>()
        && nav.current_route() != nav_route
    {
        let _ = nav.push(nav_route);
    }
}

/// Navigate to a route and optional heading anchor across state and router.
pub fn navigate_to_target(
    state: DocsState,
    route: Option<DocsRoute>,
    anchor: Option<String>,
) {
    let nav_route = route.clone();
    state.update(|s| s.navigate_with_anchor(route, anchor));
    if let Some(target) = nav_route
        && let Some(nav) = try_use_router::<DocsRoute>()
        && nav.current_route() != target
    {
        let _ = nav.push(target);
    }
}

/// Sync `DocsAppState::active_route` when `nativeview-router` drives navigation externally (e.g. Back/Forward).
pub fn sync_route_from_router(state: DocsState, route: &DocsRoute) {
    let changed = state.with_untracked(|s| s.active_route != *route);
    if changed {
        state.update(|s| s.navigate(route.clone()));
    }
}
