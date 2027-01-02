//! Reactive documentation application state, zero-alloc search scratch, and responsive breakpoints.

mod api_helpers;
mod disclosure;
mod history;
mod language;
mod nav_helpers;
mod remote_load;
mod remote_pages;
pub(crate) mod search;
mod stage;
mod viewport;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    ApiIndex, ApiIndexError, CompiledPage, CompiledSite, PrevNext,
    SearchIndex, SearchIndexError, SearchQueryScratch,
};
use nativeview_interop::traits::TextScale;
use nativeview_ui::{Appearance, PlatformLook, Theme, ThemeMode};

use crate::config::DocsSiteConfig;
pub use crate::hooks::{
    DocsState, DocsStateHandle, navigate_to, navigate_to_target, sync_route_from_router,
    use_docs_state, use_follow_os_appearance,
};
use crate::locale::resolve_localized_page;
use crate::registry::{CustomPageRegistry, PlaygroundRegistry};
use crate::route::DocsRoute;
use crate::search_provider::DocsSearchEntity;
use nativeview_router::RouterState;

use crate::scroll_spy::{DocsScrollSpyState, PageScroll};
use crate::theme::{DocsHostServices, ThemeModeCell, docs_theme, system_appearance};

pub use api_helpers::{
    api_breadcrumbs, api_breadcrumbs_in_locale, api_crate_for_public_route, api_page_title,
    api_toc_headings, is_api_content_route,
};
pub use disclosure::{category_key, SidebarDisclosure};
pub use language::{
    docs_language_for_sdk_route, docs_language_sdk_route, DocsLanguage, DocsLanguageCell,
    SDKS_ROUTE,
};
use nav_helpers::find_breadcrumbs;
pub use remote_load::{RemoteLoad, RemoteLoadError};
pub use stage::{
    chapter_slug_for_content_route, provide_stage_context, stage_key_for, stage_slot_for_state,
    try_use_stage_context, use_stage_context, StageCommand, StageContext, StageSlot, StageStatus,
};
pub use viewport::{DocsViewport, MOBILE_BREAKPOINT_PT, SearchIndexSource, TOC_BREAKPOINT_PT};

/// Complete reactive state for a mounted `nativeview-docs` application surface.
#[derive(Clone)]
pub struct DocsAppState {
    /// Compiled MDX documentation site (pages, sidebar navigation, and pagination).
    pub site: Arc<CompiledSite>,
    /// Active full-text search index queried by the `⌘K` search modal.
    pub search_index: Arc<SearchIndex>,
    /// Embedded Rust API reference index (`api.nv-api`) powering inline code links & `/api` pages.
    pub api_index: Arc<ApiIndex>,
    search_index_source: SearchIndexSource,
    search_scratch: Arc<Mutex<SearchQueryScratch>>,
    pub(crate) locale_visibility: search::LocaleSearchVisibility,
    /// Site title, prefixes, navigation sections, and host handle configuration.
    pub config: DocsSiteConfig,
    /// Registry of live interactive playgrounds referenced by `:::demo` / `<LiveDemo>`.
    pub playgrounds: Arc<PlaygroundRegistry>,
    /// Registry of full-bleed custom routes sharing the global navbar and search modal.
    pub custom_pages: Arc<CustomPageRegistry>,
    /// Host clipboard, linking, and system-env service bundle.
    pub host_services: DocsHostServices,
    /// Currently active normalized documentation route.
    pub active_route: DocsRoute,
    /// Currently active human documentation locale code (e.g. `"en"`, `"de"`).
    pub locale: String,
    /// Async entity search hits from the latest settled [`crate::AsyncSearchProvider`] query.
    pub(crate) async_entity_hits: Vec<DocsSearchEntity>,
    /// Monotonic generation guarding async search responses against out-of-order commits.
    pub(crate) entity_search_gen: u64,
    /// Monotonic revision bumped whenever `async_entity_hits` or `entity_search_loading` changes.
    pub(crate) entity_search_rev: u64,
    /// Whether an async search provider query is currently in flight.
    pub(crate) entity_search_loading: bool,
    /// Optional error message reported by the latest async entity search request.
    pub(crate) entity_search_error: Option<String>,
    /// The user's color-scheme preference (`ThemeMode::System` follows the OS), shared with the
    /// host across surface rebuilds via [`Self::with_theme_mode`].
    pub theme_mode: ThemeModeCell,
    /// The reader's SDK language, shared with the host like [`Self::theme_mode`] (see
    /// [`Self::with_language`]).
    pub language: DocsLanguageCell,
    /// Last known host appearance (`nativeview-system-env`).
    pub appearance: Appearance,
    /// Sanitized Dynamic Type multiplier: the host's (`nativeview-system-env`) until the user
    /// picks one in the workbench.
    pub text_scale: f32,
    /// OS design language applied over the Docs theme ([`PlatformLook::Auto`] keeps Docs tokens).
    pub platform_look: PlatformLook,
    /// Whether motion is reduced (zero durations, settled springs); starts at the host setting.
    pub reduced_motion: bool,
    /// Whether the layout inspector overlay is shown.
    pub inspector_open: bool,
    /// Current logical viewport dimensions.
    pub viewport: DocsViewport,
    /// Monotonic revision bumped whenever `viewport` dimensions change.
    pub viewport_rev: u64,
    /// Monotonic revision bumped whenever a remote `*.nv-page` finishes or fails to load.
    pub page_rev: u64,
    page_load: RemoteLoad,
    search_load: RemoteLoad,
    /// Whether the mobile slide-over sidebar drawer is currently open.
    pub mobile_drawer_open: bool,
    /// Whether the desktop left sidebar is collapsed (`⌘\` or navbar toggle).
    pub sidebar_collapsed: bool,
    sidebar_user_pinned: Option<bool>,
    /// Collapsed sidebar folders and categories plus the sidebar filter query.
    pub sidebar: SidebarDisclosure,
    /// Whether the global `⌘K` search modal is currently open.
    pub search_open: bool,
    /// Current query text in the search modal input.
    pub search_query: String,
    /// Zero-based index of the highlighted result in the search modal.
    pub search_selected: usize,
    /// Active tab label per `:::tabs` / `<Tabs>` group key.
    pub active_tabs: BTreeMap<String, String>,
    /// Key of the code block currently showing `"Copied"` feedback.
    pub copied_code_key: Option<String>,
    /// Monotonic sequence number bumped on every code copy action.
    pub copied_code_seq: u64,
    /// Currently active ToC heading anchor slug.
    pub active_anchor: Option<String>,
    /// Monotonic sequence number bumped on explicit anchor navigation.
    pub anchor_nav_seq: u64,
    /// Cross-platform scroll-spy and declarative jump state.
    pub scroll_spy: DocsScrollSpyState,
    /// Router history stack providing per-entry IDs for `StateSlab` scroll restoration and
    /// `BrowserHistoryBackend` `history.state` matching.
    pub router: RouterState<DocsRoute>,
}

impl DocsAppState {
    /// Construct initial state synchronized with `SystemEnv` and compiled navigation metadata.
    pub fn new(
        config: DocsSiteConfig,
        site: Arc<CompiledSite>,
        playgrounds: Arc<PlaygroundRegistry>,
        host_services: DocsHostServices,
        initial_route: DocsRoute,
        viewport: DocsViewport,
    ) -> Self {
        Self::new_with_pages(
            config,
            site,
            playgrounds,
            Arc::new(CustomPageRegistry::new()),
            host_services,
            initial_route,
            viewport,
        )
    }

    /// Construct initial state with custom full-bleed pages (such as `/` landing and `/examples`).
    pub fn new_with_pages(
        config: DocsSiteConfig,
        site: Arc<CompiledSite>,
        playgrounds: Arc<PlaygroundRegistry>,
        custom_pages: Arc<CustomPageRegistry>,
        host_services: DocsHostServices,
        initial_route: DocsRoute,
        viewport: DocsViewport,
    ) -> Self {
        let appearance = system_appearance(&host_services, config.default_dark);
        let snapshot = host_services.system_env().and_then(|env| env.theme_snapshot().ok());
        let text_scale = snapshot.as_ref().map_or(1.0, |snap| snap.font_scale());
        let reduced_motion = snapshot.as_ref().is_some_and(|snap| snap.reduced_motion);
        let search_index = Arc::clone(&site.search_index);
        let search_scratch = Arc::new(Mutex::new(SearchQueryScratch::for_index(&search_index)));
        let locale_visibility = search::LocaleSearchVisibility::build(&site, &search_index, &config);
        let is_known_route = custom_pages.contains(initial_route.as_str())
            || config
                .unlocalized_content_route(initial_route.as_str())
                .is_some_and(|u| is_api_content_route(&u))
            || config.content_route_for(initial_route.as_str()).is_some_and(|cr| {
                site.has_page(&cr)
                    || (!config.locales.is_empty() && {
                        let (loc, _) = config.detect_locale_in_route(initial_route.as_str());
                        resolve_localized_page(
                            &site,
                            &config.locales,
                            Some(config.default_locale_code()),
                            config.prefix_default_locale,
                            &loc,
                            &cr,
                        )
                        .is_some()
                    })
            });
        let resolved_route = if is_known_route {
            initial_route
        } else if let Some(first) = site.pages.first() {
            config.docs_route_for_content(&first.route)
        } else {
            initial_route
        };
        let (initial_locale, _) = config.detect_locale_in_route(resolved_route.as_str());
        let sidebar = SidebarDisclosure::new(
            &site.nav.items,
            config.content_route_for(resolved_route.as_str()).as_deref(),
        );
        let active_anchor = first_toc_heading(&site, &config, &resolved_route);
        let scroll_spy = page_toc_for_route(&site, &config, &resolved_route)
            .map(DocsScrollSpyState::for_page_toc)
            .unwrap_or_default();

        let sidebar_collapsed = config.sidebar_collapsed_by_default(resolved_route.as_str());
        let mut state = Self {
            site, search_index, api_index: Arc::new(ApiIndex::default()),
            search_index_source: SearchIndexSource::Embedded, search_scratch, locale_visibility,
            config, playgrounds, custom_pages, host_services,
            active_route: resolved_route.clone(), locale: initial_locale,
            async_entity_hits: Vec::new(), entity_search_gen: 0, entity_search_rev: 0,
            entity_search_loading: false, entity_search_error: None, theme_mode: ThemeModeCell::default(),
            language: DocsLanguageCell::default(), appearance, text_scale,
            platform_look: PlatformLook::Auto, reduced_motion, inspector_open: false,
            viewport, viewport_rev: 0, page_rev: 0, page_load: RemoteLoad::Idle,
            search_load: RemoteLoad::Idle, mobile_drawer_open: false,
            sidebar_collapsed, sidebar_user_pinned: None, sidebar, search_open: false,
            search_query: String::new(), search_selected: 0, active_tabs: BTreeMap::new(),
            copied_code_key: None, copied_code_seq: 0, active_anchor, anchor_nav_seq: 0,
            scroll_spy, router: RouterState::new(resolved_route),
        };
        state.adopt_sdk_route_language();
        state
    }

    /// Builder that attaches a host-shared [`ThemeModeCell`] so surface rebuilds preserve the
    /// user's chosen theme mode.
    pub fn with_theme_mode(mut self, theme_mode: ThemeModeCell) -> Self {
        self.theme_mode = theme_mode;
        self
    }

    /// Builder that replaces the search index with a caller-supplied [`SearchIndex`].
    pub fn with_search_index(mut self, index: Arc<SearchIndex>, source: SearchIndexSource) -> Self {
        self.replace_search_index(index, source);
        self
    }

    /// Swap the active [`SearchIndex`] and re-size the reusable query scratch workspace.
    pub fn replace_search_index(&mut self, index: Arc<SearchIndex>, source: SearchIndexSource) {
        self.search_scratch = Arc::new(Mutex::new(SearchQueryScratch::for_index(&index)));
        self.locale_visibility =
            search::LocaleSearchVisibility::build(&self.site, &index, &self.config);
        self.search_index = index;
        self.search_index_source = source;
        self.set_search_load(RemoteLoad::Idle);
    }

    /// Decode a binary `search.nv-idx` payload, verify its XXH64 checksum, install it as
    /// [`SearchIndexSource::BinaryFetched`], and return the indexed document count.
    pub fn load_search_index_bytes(&mut self, bytes: &[u8]) -> Result<usize, SearchIndexError> {
        let index = SearchIndex::decode(bytes)?;
        let doc_count = index.docs.len();
        self.replace_search_index(Arc::new(index), SearchIndexSource::BinaryFetched);
        Ok(doc_count)
    }

    /// Returns the provenance of the currently installed search index.
    #[inline]
    pub fn search_index_source(&self) -> SearchIndexSource {
        self.search_index_source
    }

    /// Resolve the active unscaled Docs-brand [`Theme`] from the user mode and host appearance.
    ///
    /// Dynamic Type scaling is resolved from the single [`nativeview_interop::traits::TextScale`]
    /// `ReactiveTraitStore` via [`nativeview_ui::use_theme`].
    pub fn theme(&self) -> Theme {
        docs_theme(self.theme_mode(), self.appearance, self.platform_look, self.reduced_motion)
    }

    /// The user's color-scheme preference ([`ThemeMode::System`] follows the OS).
    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_mode.get()
    }

    /// Builder that attaches a caller-supplied [`ApiIndex`] (`api.nv-api`).
    pub fn with_api_index(mut self, api_index: Arc<ApiIndex>) -> Self {
        self.api_index = api_index;
        self
    }

    /// Replace the active [`ApiIndex`] (e.g. after async browser fetch of `/api.nv-api`).
    pub fn replace_api_index(&mut self, api_index: Arc<ApiIndex>) {
        self.api_index = api_index;
    }

    /// Decode a binary `api.nv-api` payload, install it, and return the indexed item count.
    pub fn load_api_index_bytes(&mut self, bytes: &[u8]) -> Result<usize, ApiIndexError> {
        let index = ApiIndex::decode(bytes)?;
        let count = index.items.len();
        self.replace_api_index(Arc::new(index));
        Ok(count)
    }

    /// Returns `true` when the active route points into the embedded `/api` reference section
    /// (including locale-prefixed routes such as `/docs/de/api/...`).
    pub fn is_api_route(&self) -> bool {
        self.config
            .unlocalized_content_route(self.active_route.as_str())
            .is_some_and(|cr| is_api_content_route(&cr))
    }

    /// Resolve the active compiled page (honoring human-locale prefix & fallback routing when
    /// locales are configured), returning `None` on `/api` routes.
    pub fn current_page(&self) -> Option<&CompiledPage> {
        let (effective, _) = self.effective_content_route(self.active_route.as_str())?;
        if is_api_content_route(&effective) {
            return None;
        }
        self.site.page(&effective).or_else(|| self.site.first_page())
    }

    /// Return Prev/Next pagination links for the active route.
    pub fn prev_next(&self) -> PrevNext {
        let Some((effective, _)) = self.effective_content_route(self.active_route.as_str()) else {
            return PrevNext::default();
        };
        self.site
            .prev_next
            .get(&effective)
            .cloned()
            .unwrap_or_default()
    }

    /// Navigate to a new documentation route (a new history entry, starting at the top) and reset
    /// transient overlays/feedback.
    pub fn navigate(&mut self, route: DocsRoute) {
        self.push_history_entry(&route);
        self.navigate_inner(route, PageScroll::Top);
    }

    /// A route change opens a new history entry; re-navigating to the active route stays in it.
    fn push_history_entry(&mut self, route: &DocsRoute) {
        if *route != self.active_route {
            let _ = self.router.push(route.clone());
        }
    }

    fn navigate_inner(&mut self, route: DocsRoute, scroll: PageScroll) {
        self.active_anchor = first_toc_heading(&self.site, &self.config, &route);
        let toc = page_toc_for_route(&self.site, &self.config, &route)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        self.scroll_spy.reset_for_page(&toc, scroll);
        if let Some((content_route, _)) = self.effective_content_route(route.as_str()) {
            self.sidebar.reveal(&self.site.nav.items, &content_route);
        }
        let default_collapsed = self.config.sidebar_collapsed_by_default(route.as_str());
        self.sidebar_collapsed = self.sidebar_user_pinned.unwrap_or(default_collapsed);
        let mut search_invalidated = false;
        if !self.config.locales.is_empty() && !self.custom_pages.contains(route.as_str()) {
            let (detected, _) = self.config.detect_locale_in_route(route.as_str());
            if self.locale != detected {
                self.locale = detected;
                search_invalidated = true;
            }
        }
        if self.active_route != route {
            self.page_load = RemoteLoad::Idle;
        }
        self.active_route = route;
        self.adopt_sdk_route_language();
        self.mobile_drawer_open = false;
        self.search_open = false;
        if !self.search_query.is_empty() || search_invalidated {
            self.search_query.clear();
            self.search_selected = 0;
            self.invalidate_async_entity_search();
        } else {
            self.search_selected = 0;
        }
        self.copied_code_key = None;
    }

    /// Navigate to an internal route and optional heading anchor (bumping `anchor_nav_seq`).
    pub fn navigate_with_anchor(&mut self, route: Option<DocsRoute>, anchor: Option<String>) {
        if let Some(target) = route {
            self.push_history_entry(&target);
            let scroll = if anchor.is_none() { PageScroll::Top } else { PageScroll::Keep };
            self.navigate_inner(target, scroll);
        }
        self.jump_to(anchor);
    }

    fn jump_to(&mut self, anchor: Option<String>) {
        if let Some(a) = anchor {
            let _ = self.scroll_spy.jump_to_anchor(&a);
            self.active_anchor = Some(a);
            self.anchor_nav_seq = self.anchor_nav_seq.wrapping_add(1);
        }
    }

    /// Update the active ToC heading from scroll-spy without bumping `anchor_nav_seq`.
    /// Returns `true` when the active anchor actually changed.
    pub fn set_scroll_spy_anchor(&mut self, anchor: Option<String>) -> bool {
        if self.active_anchor == anchor {
            return false;
        }
        self.active_anchor = anchor;
        true
    }

    /// Re-evaluates the active heading at the current offset (no scroll event: a restored offset
    /// whose echo the host swallowed). Returns `true` when `active_anchor` changed.
    pub(crate) fn refresh_scroll_spy_anchor(&mut self) -> bool {
        match self.scroll_spy.active_heading_at_offset(self.viewport.height) {
            Some(next) => self.set_scroll_spy_anchor(next),
            None => false,
        }
    }

    /// Records `docs-main-scroll`'s laid-out top and viewport height (`LayoutEvent::Layout`).
    /// Returns `true` when a pending anchor jump resolved or the active heading changed.
    pub fn record_main_scroll_layout(&mut self, container_top: f32, viewport_height: f32) -> bool {
        let jumped = self
            .scroll_spy
            .record_container_layout(container_top, viewport_height);
        self.refresh_scroll_spy_anchor() | jumped
    }

    /// Records a ToC heading's laid-out absolute Y coordinate (`LayoutEvent::Layout`).
    /// Returns `true` when a pending anchor jump resolved or the active heading changed.
    pub fn record_heading_layout(&mut self, heading_id: &str, abs_y: f32) -> bool {
        let jumped = self.scroll_spy.record_heading_layout(heading_id, abs_y);
        self.refresh_scroll_spy_anchor() | jumped
    }

    /// Installs host-measured content-space heading offsets and container viewport height.
    /// Returns `true` when a pending anchor jump resolved or the active heading changed.
    pub fn set_scroll_spy_layout(
        &mut self,
        viewport_height: f32,
        headings: Vec<(String, f32)>,
    ) -> bool {
        let jumped = self.scroll_spy.set_layout_metrics(viewport_height, headings);
        self.refresh_scroll_spy_anchor() | jumped
    }

    /// Handles a `ScrollEvent::Scroll` on `docs-main-scroll`, updating `active_anchor` via
    /// [`crate::active_heading_for_scroll`]. Returns `true` when `active_anchor` changed.
    pub fn on_main_scroll(&mut self, scroll_y: f32, content_height: f32) -> bool {
        let Some(next) = self
            .scroll_spy
            .on_scroll(scroll_y, content_height, self.viewport.height)
        else {
            return false;
        };
        self.set_scroll_spy_anchor(next)
    }

    /// Sets the user's color-scheme preference.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode.set(mode);
    }

    /// Sets the OS design language applied over the Docs theme.
    pub fn set_platform_look(&mut self, look: PlatformLook) {
        self.platform_look = look;
    }

    /// Sets the Dynamic Type multiplier (sanitized to `[0.5, 3.5]`).
    pub fn set_text_scale(&mut self, scale: f32) {
        self.text_scale = TextScale::sanitize(scale);
    }

    /// Turns reduced motion on or off.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
    }

    /// Shows or hides the layout inspector overlay.
    pub fn set_inspector_open(&mut self, open: bool) {
        self.inspector_open = open;
    }

    /// Toggle the desktop sidebar between expanded and collapsed.
    pub fn toggle_sidebar(&mut self) {
        self.set_sidebar_collapsed(!self.sidebar_collapsed);
    }

    /// Explicitly collapse or expand the desktop sidebar.
    pub fn set_sidebar_collapsed(&mut self, collapsed: bool) {
        self.sidebar_collapsed = collapsed;
        let default_collapsed = self
            .config
            .sidebar_collapsed_by_default(self.active_route.as_str());
        self.sidebar_user_pinned = (collapsed != default_collapsed).then_some(collapsed);
    }

    /// Toggle the mobile slide-over sidebar drawer.
    pub fn toggle_mobile_drawer(&mut self) {
        self.mobile_drawer_open = !self.mobile_drawer_open;
    }

    /// Explicitly open or close the mobile sidebar drawer.
    pub fn set_mobile_drawer(&mut self, open: bool) {
        self.mobile_drawer_open = open;
    }

    /// Update the responsive viewport dimensions.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        let before = self.viewport;
        if width.is_finite() && width > 0.0 {
            self.viewport.width = width;
        }
        if height.is_finite() && height > 0.0 {
            self.viewport.height = height;
        }
        if self.viewport != before {
            self.viewport_rev = self.viewport_rev.wrapping_add(1);
        }
        if !self.viewport.is_mobile() {
            self.mobile_drawer_open = false;
        }
    }

    /// Toggle collapse state for a sidebar folder group by slug.
    pub fn toggle_folder(&mut self, slug: &str) {
        self.sidebar.toggle_folder(slug);
    }

    /// Returns `true` if the sidebar folder identified by `slug` is currently collapsed.
    pub fn is_folder_collapsed(&self, slug: &str) -> bool {
        self.sidebar.is_folder_collapsed(slug)
    }

    /// Resolve the active tab value for a given tab group key.
    pub fn active_tab(&self, group_key: &str, default_value: &str) -> String {
        self.active_tabs
            .get(group_key)
            .cloned()
            .unwrap_or_else(|| default_value.to_string())
    }

    /// Set the active tab value for a given tab group key.
    pub fn set_active_tab(&mut self, group_key: impl Into<String>, value: impl Into<String>) {
        self.active_tabs.insert(group_key.into(), value.into());
    }

    /// Write `code` to the host clipboard via `ServiceSlots` (`ClipboardBackend`) and record feedback.
    pub fn copy_code(&mut self, block_key: &str, code: &str) -> bool {
        if self
            .host_services
            .clipboard()
            .is_some_and(|clip| clip.write_text(code).is_ok())
        {
            self.copied_code_key = Some(block_key.to_string());
            self.copied_code_seq = self.copied_code_seq.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Clears `copied_code_key` only if `copied_code_seq` still matches `seq` (guards timed reset
    /// against racing with a newer copy action).
    pub fn clear_copied_code_if_seq(&mut self, seq: u64) -> bool {
        if self.copied_code_seq == seq && self.copied_code_key.is_some() {
            self.copied_code_key = None;
            true
        } else {
            false
        }
    }

    /// Check whether `block_key` is the most recently copied code block.
    pub fn is_code_copied(&self, block_key: &str) -> bool {
        self.copied_code_key.as_deref() == Some(block_key)
    }

    /// Compute the breadcrumb trail `(title, route)` for the active route from `CompiledSite::nav`.
    pub fn breadcrumbs(&self) -> Vec<(String, String)> {
        let Some((target, _)) = self.effective_content_route(self.active_route.as_str()) else {
            return Vec::new();
        };
        if is_api_content_route(&target) {
            return api_breadcrumbs_in_locale(
                &self.api_index,
                &self.config,
                &target,
                self.language(),
                (!self.config.locales.is_empty()).then_some(self.locale.as_str()),
            );
        }
        let mut trail = Vec::new();
        if find_breadcrumbs(&self.site.nav.items, &target, &mut trail) {
            return trail
                .into_iter()
                .map(|(title, route)| {
                    let resolved = if route.is_empty() {
                        String::new()
                    } else {
                        self.localized_route_for_content(&route).as_str().to_string()
                    };
                    (title, resolved)
                })
                .collect();
        }
        if let Some(page) = self.current_page() {
            vec![(page.title.clone(), self.localized_route_for_content(&page.route).as_str().to_string())]
        } else {
            Vec::new()
        }
    }
}

fn page_toc_for_route<'a>(site: &'a CompiledSite, config: &DocsSiteConfig, route: &DocsRoute) -> Option<&'a [nativeview_mdx::TocHeading]> {
    let content_route = config.content_route_for(route.as_str())?;
    let page = if !config.locales.is_empty() {
        let (loc, _) = config.detect_locale_in_route(route.as_str());
        resolve_localized_page(site, &config.locales, Some(config.default_locale_code()), config.prefix_default_locale, &loc, &content_route)
            .map(|(p, _)| p)
            .or_else(|| site.page(&content_route))
            .or_else(|| site.first_page())?
    } else {
        site.page(&content_route).or_else(|| site.first_page())?
    };
    Some(&page.toc)
}

fn first_toc_heading(site: &CompiledSite, config: &DocsSiteConfig, route: &DocsRoute) -> Option<String> {
    let toc = page_toc_for_route(site, config, route)?;
    toc.iter().find(|h| h.level == 2).or_else(|| toc.iter().find(|h| h.level == 3)).map(|h| h.id.clone())
}
