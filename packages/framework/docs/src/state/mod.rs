//! Reactive documentation application state, zero-alloc search scratch, and responsive breakpoints.

mod api_helpers;
mod disclosure;
mod language;
mod nav_helpers;
mod viewport;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nativeview_mdx::{
    ApiIndex, ApiIndexError, CompiledPage, CompiledSite, PrevNext, SearchHit, SearchHitRef,
    SearchIndex, SearchIndexError, SearchQueryScratch,
};
use nativeview_interop::traits::TextScale;
use nativeview_ui::{Appearance, PlatformLook, Theme, ThemeMode};

use crate::config::DocsSiteConfig;
pub use crate::hooks::{
    DocsState, DocsStateHandle, navigate_to, navigate_to_target, sync_route_from_router,
    use_docs_state, use_follow_os_appearance,
};
use crate::registry::{CustomPageRegistry, PlaygroundRegistry};
use crate::route::DocsRoute;
use crate::scroll_history::ScrollHistory;
use crate::scroll_spy::{DocsScrollSpyState, PageScroll};
use crate::theme::{DocsHostServices, ThemeModeCell, docs_theme, system_appearance};

pub use api_helpers::{api_breadcrumbs, api_page_title, api_toc_headings, is_api_content_route};
pub use disclosure::{category_key, SidebarDisclosure};
pub use language::{DocsLanguage, DocsLanguageCell, SDKS_ROUTE};
use nav_helpers::find_breadcrumbs;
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
    /// Whether the mobile slide-over sidebar drawer is currently open.
    pub mobile_drawer_open: bool,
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
    /// Scroll offset remembered per history entry for Back / Forward.
    pub scroll_history: ScrollHistory,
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
        let search_index = Arc::new(site.search_index.clone());
        let search_scratch = Arc::new(Mutex::new(SearchQueryScratch::for_index(&search_index)));
        let is_known_route = custom_pages.contains(initial_route.as_str())
            || config
                .content_route_for(initial_route.as_str())
                .is_some_and(|cr| is_api_content_route(&cr) || site.page(&cr).is_some());
        let resolved_route = if is_known_route {
            initial_route
        } else if let Some(first) = site.pages.first() {
            config.docs_route_for_content(&first.route)
        } else {
            initial_route
        };
        let sidebar = SidebarDisclosure::new(
            &site.nav.items,
            config.content_route_for(resolved_route.as_str()).as_deref(),
        );
        let active_anchor = first_toc_heading(&site, &config, &resolved_route);
        let scroll_spy = page_toc_for_route(&site, &config, &resolved_route)
            .map(DocsScrollSpyState::for_page_toc)
            .unwrap_or_default();

        let mut state = Self {
            site,
            search_index,
            api_index: Arc::new(ApiIndex::default()),
            search_index_source: SearchIndexSource::Embedded,
            search_scratch,
            config,
            playgrounds,
            custom_pages,
            host_services,
            active_route: resolved_route,
            theme_mode: ThemeModeCell::default(),
            language: DocsLanguageCell::default(),
            appearance,
            text_scale,
            platform_look: PlatformLook::Auto,
            reduced_motion,
            inspector_open: false,
            viewport,
            viewport_rev: 0,
            mobile_drawer_open: false,
            sidebar,
            search_open: false,
            search_query: String::new(),
            search_selected: 0,
            active_tabs: BTreeMap::new(),
            copied_code_key: None,
            copied_code_seq: 0,
            active_anchor,
            anchor_nav_seq: 0,
            scroll_spy,
            scroll_history: ScrollHistory::default(),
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
        self.search_index = index;
        self.search_index_source = source;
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

    /// Returns `true` when the active route points into the embedded `/api` reference section.
    pub fn is_api_route(&self) -> bool {
        self.config
            .content_route_for(self.active_route.as_str())
            .is_some_and(|cr| is_api_content_route(&cr))
    }

    /// Resolve the active compiled page, returning `None` on `/api` routes.
    pub fn current_page(&self) -> Option<&CompiledPage> {
        let content_route = self.config.content_route_for(self.active_route.as_str())?;
        if is_api_content_route(&content_route) {
            return None;
        }
        self.site
            .page(&content_route)
            .or_else(|| self.site.pages.first())
    }

    /// Return Prev/Next pagination links for the active route.
    pub fn prev_next(&self) -> PrevNext {
        let Some(content_route) = self.config.content_route_for(self.active_route.as_str()) else {
            return PrevNext::default();
        };
        self.site
            .prev_next
            .get(&content_route)
            .cloned()
            .unwrap_or_default()
    }

    /// Navigate to a new documentation route (a new history entry, starting at the top) and reset
    /// transient overlays/feedback.
    pub fn navigate(&mut self, route: DocsRoute) {
        self.push_history_entry(&route);
        self.navigate_inner(route, PageScroll::Top);
    }

    /// Key of the active history entry (hosts store it with their own entry, e.g. `history.state`).
    #[inline]
    pub const fn history_entry(&self) -> u64 {
        self.scroll_history.current()
    }

    /// Adopts the host's active history entry (see [`ScrollHistory::adopt`]); returns its key.
    pub fn adopt_history_entry(&mut self, existing: Option<u64>, seed: u64) -> u64 {
        self.scroll_history.adopt(existing, seed)
    }

    /// Back / Forward to history entry `entry` showing `route` (and optional `#anchor`): restores
    /// the offset the entry was left at; an entry without one (unknown key, or `None` for an entry
    /// the host never stamped) lands on `anchor`, else the top.
    pub fn restore_history_entry(
        &mut self,
        route: DocsRoute,
        entry: Option<u64>,
        anchor: Option<String>,
    ) {
        let leaving = self.scroll_spy.scroll_y();
        let saved = match entry {
            Some(key) => self.scroll_history.restore(leaving, key),
            None => {
                self.scroll_history.push(leaving);
                None
            }
        };
        let scroll = match (saved, &anchor) {
            (Some(y), _) => PageScroll::Restore(y),
            (None, Some(_)) => PageScroll::Keep,
            (None, None) => PageScroll::Top,
        };
        if route == self.active_route {
            match scroll {
                PageScroll::Restore(y) => self.scroll_spy.request_scroll(y),
                PageScroll::Top => self.scroll_spy.request_scroll(0.0),
                PageScroll::Keep => {}
            }
        } else {
            self.navigate_inner(route, scroll);
        }
        if saved.is_none() {
            self.jump_to(anchor);
        }
    }

    /// A route change opens a new history entry; re-navigating to the active route stays in it.
    fn push_history_entry(&mut self, route: &DocsRoute) {
        if *route != self.active_route {
            self.scroll_history.push(self.scroll_spy.scroll_y());
        }
    }

    fn navigate_inner(&mut self, route: DocsRoute, scroll: PageScroll) {
        self.active_anchor = first_toc_heading(&self.site, &self.config, &route);
        let toc = page_toc_for_route(&self.site, &self.config, &route)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        self.scroll_spy.reset_for_page(&toc, scroll);
        if let Some(content_route) = self.config.content_route_for(route.as_str()) {
            self.sidebar.reveal(&self.site.nav.items, &content_route);
        }
        self.active_route = route;
        self.adopt_sdk_route_language();
        self.mobile_drawer_open = false;
        self.search_open = false;
        self.search_query.clear();
        self.search_selected = 0;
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

    /// Records `docs-main-scroll`'s laid-out top and viewport height (`LayoutEvent::Layout`).
    pub fn record_main_scroll_layout(&mut self, container_top: f32, viewport_height: f32) -> bool {
        self.scroll_spy
            .record_container_layout(container_top, viewport_height)
    }

    /// Records a ToC heading's laid-out absolute Y coordinate (`LayoutEvent::Layout`).
    pub fn record_heading_layout(&mut self, heading_id: &str, abs_y: f32) -> bool {
        self.scroll_spy.record_heading_layout(heading_id, abs_y)
    }

    /// Installs host-measured content-space heading offsets and container viewport height.
    pub fn set_scroll_spy_layout(
        &mut self,
        viewport_height: f32,
        headings: Vec<(String, f32)>,
    ) -> bool {
        self.scroll_spy
            .set_layout_metrics(viewport_height, headings)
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

    /// Open the `⌘K` search modal and reset query selection.
    pub fn open_search(&mut self) {
        self.search_open = true;
        self.search_selected = 0;
    }

    /// Close the `⌘K` search modal.
    pub fn close_search(&mut self) {
        self.search_open = false;
        self.search_selected = 0;
    }

    /// Update the search query and clamp selection back to index `0`.
    pub fn set_search_query(&mut self, query: String) {
        self.search_query = query;
        self.search_selected = 0;
    }

    /// Zero-allocation full-text query reusing `self.search_scratch` into caller-owned `out`.
    ///
    /// When `query` is blank, returns up to `limit` suggested pages from `self.site.pages`.
    pub fn query_search_into<'a>(
        &'a self,
        query: &str,
        limit: usize,
        out: &mut Vec<SearchHitRef<'a>>,
    ) {
        out.clear();
        if limit == 0 {
            return;
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            for (idx, p) in self.site.pages.iter().take(limit).enumerate() {
                let excerpt = if !p.description.is_empty() {
                    p.description.as_str()
                } else {
                    truncate_utf8_prefix(&p.plain_text, 120)
                };
                out.push(SearchHitRef {
                    doc_id: idx as u32,
                    route: p.route.as_str(),
                    title: p.title.as_str(),
                    section: p.title.as_str(),
                    anchor: "",
                    excerpt,
                    score: 1.0,
                });
            }
            return;
        }
        let mut scratch = self
            .search_scratch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.search_index
            .query_refs_into(trimmed, limit, &mut scratch, out);
    }

    /// Execute a live query against the active binary [`SearchIndex`] and [`ApiIndex`], returning
    /// unified owned hits for the `⌘K` modal.
    pub fn search_hits(&self, limit: usize) -> Vec<SearchHit> {
        let mut refs = Vec::with_capacity(limit);
        self.query_search_into(&self.search_query, limit, &mut refs);
        let mut hits: Vec<SearchHit> = refs.iter().map(SearchHitRef::to_owned_hit).collect();
        let trimmed = self.search_query.trim();
        if !trimmed.is_empty() && !self.api_index.is_empty() && limit > 0 {
            let api_hits = self.api_index.search(trimmed, limit.min(6));
            for ah in api_hits {
                hits.push(SearchHit {
                    route: ah.route,
                    title: ah.title,
                    section: format!("{} · {}", ah.item.kind.slug(), ah.krate.name),
                    anchor: ah.anchor.unwrap_or_default(),
                    excerpt: ah.summary.to_owned(),
                    score: ah.score as f32 / 100.0,
                });
            }
            hits.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            hits.truncate(limit);
        }
        hits
    }

    /// Move the active search hit cursor by `delta` with wrap-around.
    pub fn move_search_selection(&mut self, delta: isize, result_count: usize) {
        if result_count == 0 {
            self.search_selected = 0;
            return;
        }
        let len = result_count as isize;
        let cur = (self.search_selected as isize).rem_euclid(len);
        self.search_selected = (cur + delta).rem_euclid(len) as usize;
    }

    /// Navigate to a specific search hit and close the modal.
    pub fn select_search_hit(&mut self, hit: &SearchHit) -> DocsRoute {
        let route = self.config.docs_route_for_content(&hit.route);
        let anchor = (!hit.anchor.is_empty()).then(|| hit.anchor.clone());
        self.navigate_with_anchor(Some(route.clone()), anchor);
        route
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
        let Some(target) = self.config.content_route_for(self.active_route.as_str()) else {
            return Vec::new();
        };
        if is_api_content_route(&target) {
            return api_breadcrumbs(&self.api_index, &self.config, &target);
        }
        let mut trail = Vec::new();
        if find_breadcrumbs(&self.site.nav.items, &target, &mut trail) {
            return trail
                .into_iter()
                .map(|(title, route)| {
                    let resolved = if route.is_empty() {
                        String::new()
                    } else {
                        self.config.docs_route_for_content(&route).as_str().to_string()
                    };
                    (title, resolved)
                })
                .collect();
        }
        if let Some(page) = self.current_page() {
            vec![(
                page.title.clone(),
                self.config
                    .docs_route_for_content(&page.route)
                    .as_str()
                    .to_string(),
            )]
        } else {
            Vec::new()
        }
    }
}

#[inline]
fn truncate_utf8_prefix(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn page_toc_for_route<'a>(
    site: &'a CompiledSite,
    config: &DocsSiteConfig,
    route: &DocsRoute,
) -> Option<&'a [nativeview_mdx::TocHeading]> {
    let content_route = config.content_route_for(route.as_str())?;
    let page = site.page(&content_route).or_else(|| site.pages.first())?;
    Some(&page.toc)
}

fn first_toc_heading(
    site: &CompiledSite,
    config: &DocsSiteConfig,
    route: &DocsRoute,
) -> Option<String> {
    page_toc_for_route(site, config, route)?
        .iter()
        .find(|h| h.level == 2 || h.level == 3)
        .map(|h| h.id.clone())
}
