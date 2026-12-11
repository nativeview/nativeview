//! Reactive hooks, fine-grained [`ReactiveStore`] signals, router bridge helpers, and
//! thread-safe host handle for [`DocsState`].

mod follow_os;
mod handle;

use std::sync::Arc;

use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::{ReducedMotion, TextScale};
use nativeview_mdx::{ApiIndex, CompiledPage, PrevNext, SearchHit};
use nativeview_reactive::{
    batch, try_use_context, untrack, use_shared_signal, FlatStr,
    SharedSignal, SharedSignalHandle, StoredValue,
};
use nativeview_router::view_ui::try_use_router;
use nativeview_ui::{Appearance, PlatformLook, Theme, ThemeMode};
use nativeview_view::ReactiveStore;

use crate::config::DocsSiteConfig;
use crate::registry::{CustomPageRenderer, PlaygroundEntry};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsLanguage, DocsViewport, SearchIndexSource};
use crate::theme::docs_theme;

pub use follow_os::use_follow_os_appearance;
pub use handle::DocsStateHandle;

/// Fine-grained reactive UI projection of [`DocsAppState`] via `#[derive(ReactiveStore)]`.
///
/// Each field has its own reactive signal/trigger so updating `search_query`, `active_anchor`,
/// `copied_code_key`, or `mobile_drawer_open` notifies strictly its dependent views.
#[derive(ReactiveStore)]
pub struct DocsUiSignals {
    /// Active normalized route path.
    pub route: FlatStr,
    /// Whether the `⌘K` search modal is open.
    pub search_open: bool,
    /// Current text entered in the search input.
    pub search_query: FlatStr,
    /// Zero-based selected search hit index.
    pub search_selected: u32,
    /// Whether the mobile slide-over sidebar drawer is open.
    pub mobile_drawer_open: bool,
    /// Whether the desktop left sidebar is collapsed.
    pub sidebar_collapsed: bool,
    /// Monotonic counter bumped whenever a code block is copied.
    pub copied_code_seq: u64,
    /// Monotonic counter bumped whenever an anchor jump is triggered.
    pub anchor_nav_seq: u64,
    /// Monotonic sequence number for declarative scroll requests.
    pub requested_scroll_seq: u32,
    /// Encoded [`ThemeMode`] preference byte.
    pub theme_mode_u8: u8,
    /// Sanitized Dynamic Type text scale multiplier.
    pub text_scale: f32,
    /// Encoded [`PlatformLook`] byte.
    pub platform_look_u8: u8,
    /// Encoded [`DocsLanguage`] byte.
    pub language_u8: u8,
    /// Whether motion is reduced.
    pub reduced_motion: bool,
    /// Whether the layout inspector overlay is shown.
    pub inspector_open: bool,
    /// Revision counter bumped when an active tab changes.
    pub tabs_rev: u64,
    /// Mirror of [`crate::SidebarDisclosure::rev`]: bumped when a sidebar folder or category
    /// opens or closes or the sidebar filter changes.
    pub sidebar_rev: u64,
    /// Revision counter bumped when the search index is replaced.
    pub search_index_rev: u64,
    /// Revision counter bumped when the API reference index is replaced.
    pub api_index_rev: u64,
    /// Revision counter bumped when viewport dimensions change.
    pub viewport_rev: u64,
    /// Last known host color scheme and contrast appearance.
    #[ephemeral]
    pub appearance: Appearance,
    /// Currently active ToC heading anchor slug.
    #[ephemeral]
    pub active_anchor: Option<String>,
    /// Key of the code block currently displaying `"Copied"` feedback.
    #[ephemeral]
    pub copied_code_key: Option<String>,
    /// Target vertical scroll offset for the latest scroll request.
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
    /// Fine-grained reactive field signals synchronized from the backing [`DocsAppState`].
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
            sidebar_collapsed: initial.sidebar_collapsed,
            copied_code_seq: initial.copied_code_seq,
            anchor_nav_seq: initial.anchor_nav_seq,
            requested_scroll_seq,
            theme_mode_u8: initial.theme_mode().as_u8(),
            text_scale: initial.text_scale,
            platform_look_u8: initial.platform_look as u8,
            language_u8: initial.language().as_u8(),
            reduced_motion: initial.reduced_motion,
            inspector_open: initial.inspector_open,
            tabs_rev: 0,
            sidebar_rev: initial.sidebar.rev(),
            search_index_rev: 0,
            api_index_rev: 0,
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
            sidebar_rev, (platform_look_u8, reduced_motion, inspector_open, language_u8, sidebar_collapsed),
        ) = self.with_untracked(|s| {
            let (req_y, req_seq) = s.scroll_spy.requested_scroll();
            (
                s.active_route.as_str().to_owned(), s.search_open, s.search_query.clone(),
                s.search_selected as u32, s.mobile_drawer_open, s.copied_code_seq,
                s.anchor_nav_seq, req_seq, s.theme_mode().as_u8(), s.text_scale,
                s.appearance, s.active_anchor.clone(), s.copied_code_key.clone(), req_y,
                s.sidebar.rev(),
                (
                    s.platform_look as u8,
                    s.reduced_motion,
                    s.inspector_open,
                    s.language().as_u8(),
                    s.sidebar_collapsed,
                ),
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
            sigs.set_sidebar_collapsed(sidebar_collapsed);
            sigs.set_sidebar_rev(sidebar_rev);
            sigs.set_copied_code_seq(copied_code_seq);
            sigs.set_anchor_nav_seq(anchor_nav_seq);
            if sigs.requested_scroll_seq().peek() != requested_scroll_seq {
                sigs.set_requested_scroll_y(requested_scroll_y);
                sigs.set_requested_scroll_seq(requested_scroll_seq);
            }
            sigs.set_theme_mode_u8(theme_mode_u8);
            sigs.set_platform_look_u8(platform_look_u8);
            sigs.set_language_u8(language_u8);
            sigs.set_reduced_motion(reduced_motion);
            sigs.set_inspector_open(inspector_open);
            if (sigs.text_scale().peek() - text_scale).abs() > f32::EPSILON {
                sigs.set_text_scale(text_scale);
            }
            if sigs.appearance().peek() != appearance {
                sigs.set_appearance(appearance);
            }
            let viewport_rev = self.with_untracked(|s| s.viewport_rev);
            if sigs.viewport_rev().peek() != viewport_rev {
                sigs.set_viewport_rev(viewport_rev);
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
                let _ = store.set::<ReducedMotion>(reduced_motion);
            }
        });
    }

    #[inline]
    fn bump_tabs_rev(&self) {
        self.signals.set_tabs_rev(self.signals.tabs_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_search_index_rev(&self) {
        self.signals.set_search_index_rev(self.signals.search_index_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_api_index_rev(&self) {
        self.signals.set_api_index_rev(self.signals.api_index_rev().peek().wrapping_add(1));
    }

    #[inline]
    fn bump_viewport_rev(&self) {
        self.signals.set_viewport_rev(self.signals.viewport_rev().peek().wrapping_add(1));
    }

    /// Reactive active route (tracks only `route`).
    pub fn active_route(&self) -> DocsRoute {
        self.signals.route_signal().with_view(|s| DocsRoute::new(s))
    }

    /// Reactive unscaled docs theme (tracks `theme_mode_u8`, `appearance`, `platform_look_u8`, and
    /// `reduced_motion`).
    pub fn theme(&self) -> Theme {
        let mode = ThemeMode::from_u8(self.signals.theme_mode_u8().get());
        let appearance = self.signals.appearance().get();
        docs_theme(mode, appearance, self.platform_look(), self.reduced_motion())
    }

    /// Reactive OS design language applied over the docs theme.
    pub fn platform_look(&self) -> PlatformLook {
        PlatformLook::from_u8(self.signals.platform_look_u8().get())
    }

    /// Reactive SDK language of language-aware snippets.
    pub fn language(&self) -> DocsLanguage {
        DocsLanguage::from_u8(self.signals.language_u8().get())
    }

    /// Reactive Dynamic Type multiplier.
    pub fn text_scale(&self) -> f32 {
        self.signals.text_scale().get()
    }

    /// Reactive reduced-motion flag.
    pub fn reduced_motion(&self) -> bool {
        self.signals.reduced_motion().get()
    }

    /// Reactive layout-inspector flag.
    pub fn inspector_open(&self) -> bool {
        self.signals.inspector_open().get()
    }

    /// Reactive user theme mode preference (tracks only `theme_mode_u8`).
    pub fn theme_mode(&self) -> ThemeMode {
        ThemeMode::from_u8(self.signals.theme_mode_u8().get())
    }

    /// Reactive mobile drawer open flag.
    pub fn mobile_drawer_open(&self) -> bool {
        self.signals.mobile_drawer_open().get()
    }

    /// Reactive desktop sidebar collapsed flag.
    pub fn sidebar_collapsed(&self) -> bool {
        self.signals.sidebar_collapsed().get()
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
        let _ = self.signals.sidebar_rev().get();
        self.with_untracked(|s| s.sidebar.is_folder_collapsed(slug))
    }

    /// Reactive check for whether a sidebar category (titled separator group) is collapsed.
    pub fn is_category_collapsed(&self, key: &str) -> bool {
        let _ = self.signals.sidebar_rev().get();
        self.with_untracked(|s| s.sidebar.is_category_collapsed(key))
    }

    /// Reactive sidebar filter query.
    pub fn sidebar_filter(&self) -> String {
        let _ = self.signals.sidebar_rev().get();
        self.with_untracked(|s| s.sidebar.filter().to_owned())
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

    /// Reactive embedded Rust API reference index (tracks `api_index_rev`).
    pub fn api_index(&self) -> Arc<ApiIndex> {
        let _ = self.signals.api_index_rev().get();
        self.with_untracked(|s| Arc::clone(&s.api_index))
    }

    /// Reactive content route stripped of `docs_prefix` (tracks `route`).
    pub fn active_content_route(&self) -> Option<String> {
        let route = self.active_route();
        self.with_untracked(|s| s.config.content_route_for(route.as_str()))
    }

    /// Reactive check for whether the active route targets `/api` or `/api/*`.
    pub fn is_api_route(&self) -> bool {
        self.active_content_route()
            .is_some_and(|cr| crate::state::is_api_content_route(&cr))
    }

    /// Reactive search hits (tracks `search_query`, `search_index_rev`, and `api_index_rev`).
    pub fn search_hits(&self, limit: usize) -> Vec<SearchHit> {
        let _ = self.signals.search_query_signal().with_view(str::len);
        let _ = self.signals.search_index_rev().get();
        let _ = self.signals.api_index_rev().get();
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

    /// Sets the user's preferred [`ThemeMode`].
    pub fn set_theme_mode(&self, mode: ThemeMode) {
        self.update(|s| s.set_theme_mode(mode));
    }

    /// Sets the SDK language of every language-aware snippet.
    pub fn set_language(&self, language: DocsLanguage) {
        self.update(|s| s.set_language(language));
    }

    /// Sets the OS design language applied over the docs theme.
    pub fn set_platform_look(&self, look: PlatformLook) {
        self.update(|s| s.set_platform_look(look));
    }

    /// Sets the Dynamic Type multiplier.
    pub fn set_text_scale(&self, scale: f32) {
        self.update(|s| s.set_text_scale(scale));
    }

    /// Turns reduced motion on or off.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.update(|s| s.set_reduced_motion(reduced));
    }

    /// Shows or hides the layout inspector overlay.
    pub fn set_inspector_open(&self, open: bool) {
        self.update(|s| s.set_inspector_open(open));
    }

    /// Toggles the desktop sidebar collapsed state.
    pub fn toggle_sidebar(&self) {
        self.update(DocsAppState::toggle_sidebar);
    }

    /// Explicitly sets the desktop sidebar collapsed state.
    pub fn set_sidebar_collapsed(&self, collapsed: bool) {
        self.update(|s| s.set_sidebar_collapsed(collapsed));
    }

    /// Toggles the mobile sidebar drawer open or closed.
    pub fn toggle_mobile_drawer(&self) {
        self.update(DocsAppState::toggle_mobile_drawer);
    }

    /// Explicitly opens or closes the mobile sidebar drawer.
    pub fn set_mobile_drawer(&self, open: bool) {
        self.update(|s| s.set_mobile_drawer(open));
    }

    /// Toggles the collapsed state of a sidebar folder by slug.
    pub fn toggle_folder(&self, slug: &str) {
        self.update(|s| s.sidebar.toggle_folder(slug));
    }

    /// Toggles the collapsed state of a sidebar category by key.
    pub fn toggle_category(&self, key: &str) {
        self.update(|s| s.sidebar.toggle_category(key));
    }

    /// Replaces the sidebar filter query.
    pub fn set_sidebar_filter(&self, query: String) {
        self.update(|s| s.sidebar.set_filter(query));
    }

    /// Opens the global `⌘K` search modal.
    pub fn open_search(&self) {
        self.update(DocsAppState::open_search);
    }

    /// Closes the global `⌘K` search modal.
    pub fn close_search(&self) {
        self.update(DocsAppState::close_search);
    }

    /// Updates the search modal query string and resets hit selection to `0`.
    pub fn set_search_query(&self, query: String) {
        self.update(|s| s.set_search_query(query));
    }

    /// Moves the highlighted search result cursor by `delta` with wrap-around.
    pub fn move_search_selection(&self, delta: isize, result_count: usize) {
        self.update(|s| s.move_search_selection(delta, result_count));
    }

    /// Sets the active tab value for `group_key` and notifies tab subscribers.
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

    /// Copies `code` to the host clipboard and marks `block_key` as copied.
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

/// Fallible lookup of the enclosing [`DocsState`].
#[inline]
pub fn try_use_docs_state() -> Option<DocsState> {
    try_use_context::<DocsState>()
}

/// Consume the shared reactive [`DocsState`] inside any `nativeview-docs` component.
#[cfg_attr(
    not(test),
    expect(
        clippy::expect_used,
        reason = "panicking context hook mirroring try_use_docs_state() for callers guaranteed inside DocsApp"
    )
)]
pub fn use_docs_state() -> DocsState {
    try_use_context::<DocsState>().expect("use_docs_state called outside DocsApp")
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
