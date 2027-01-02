//! `⌘K` search on [`DocsAppState`]: modal open state, query, zero-allocation ranked hits, and
//! keyboard selection.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_mdx::{CompiledSite, SearchHit, SearchHitRef, SearchIndex};

use crate::config::DocsSiteConfig;
use crate::locale::strip_locale_prefix;
use crate::route::DocsRoute;
use crate::search_provider::{DocsSearchContext, DocsSearchEntity};
use crate::state::{DocsAppState, RemoteLoad};

/// Precomputed per-locale document visibility masks so steady-state `query_search_into` calls
/// allocate zero heap memory even on multi-locale sites with fallback pages.
#[derive(Clone, Default)]
pub(crate) struct LocaleSearchVisibility {
    by_locale: BTreeMap<String, (Vec<bool>, Vec<bool>)>,
}

impl LocaleSearchVisibility {
    pub(crate) fn build(
        site: &CompiledSite,
        search_index: &SearchIndex,
        config: &DocsSiteConfig,
    ) -> Self {
        if config.locales.is_empty() {
            return Self::default();
        }
        let def = config.default_locale_code();
        let locales = &config.locales;
        let mut by_locale = BTreeMap::new();
        for loc in locales {
            let active = loc.code.as_str();
            let active_bases: BTreeSet<String> = site
                .pages
                .iter()
                .filter_map(|p| {
                    let (code, base) = strip_locale_prefix(&p.route, locales);
                    code.filter(|c| c.eq_ignore_ascii_case(active)).map(|_| base)
                })
                .collect();
            let visible = |route: &str| {
                let (code, base) = strip_locale_prefix(route, locales);
                match code {
                    Some(c) => {
                        c.eq_ignore_ascii_case(active)
                            || (c.eq_ignore_ascii_case(def) && !active_bases.contains(&base))
                    }
                    None => active.eq_ignore_ascii_case(def) || !active_bases.contains(&base),
                }
            };
            let page_vis: Vec<bool> = site.pages.iter().map(|p| visible(&p.route)).collect();
            let doc_vis: Vec<bool> = search_index.docs.iter().map(|d| visible(&d.route)).collect();
            by_locale.insert(loc.code.clone(), (page_vis, doc_vis));
        }
        Self { by_locale }
    }

    #[inline]
    pub(crate) fn flags(&self, locale: &str) -> Option<(&[bool], &[bool])> {
        self.by_locale
            .get(locale)
            .map(|(pages, docs)| (pages.as_slice(), docs.as_slice()))
    }
}

impl DocsAppState {
    /// Open the `⌘K` search modal and reset query selection. An index that failed to load before is
    /// loaded again.
    pub fn open_search(&mut self) {
        if self.search_load.error().is_some() {
            self.set_search_load(RemoteLoad::Idle);
        }
        self.search_open = true;
        self.search_selected = 0;
    }

    /// Close the `⌘K` search modal and cancel any in-flight async search or debounce timer.
    pub fn close_search(&mut self) {
        self.search_open = false;
        self.search_selected = 0;
        self.invalidate_async_entity_search();
    }

    /// Invalidates any in-flight async entity search requests and clears stale async results
    /// (called on query, locale, and SDK-language changes).
    pub(crate) fn invalidate_async_entity_search(&mut self) {
        self.entity_search_gen = self.entity_search_gen.wrapping_add(1);
        self.async_entity_hits.clear();
        self.entity_search_loading = false;
        self.entity_search_error = None;
        self.entity_search_rev = self.entity_search_rev.wrapping_add(1);
    }

    /// Current monotonic async entity search generation (incremented whenever query, locale, or
    /// SDK language changes so stale async results are rejected).
    #[inline]
    #[must_use]
    pub const fn entity_search_generation(&self) -> u64 {
        self.entity_search_gen
    }

    /// Update the search query and clamp selection back to index `0`.
    pub fn set_search_query(&mut self, query: String) {
        self.search_query = query;
        self.search_selected = 0;
        self.invalidate_async_entity_search();
    }

    /// Builds a [`DocsSearchContext`] for the current query, locale, and SDK language.
    #[must_use]
    pub fn search_context(&self, limit: usize) -> DocsSearchContext {
        DocsSearchContext {
            query: self.search_query.trim().to_owned(),
            locale: self.locale.clone(),
            language: self.language(),
            limit,
        }
    }

    /// Evaluates every registered [`crate::AsyncSearchProvider`]'s synchronous fast path
    /// (e.g. [`crate::IntentSynonymIndex`]) and merges any settled async entity hits for the
    /// current query, deduplicated by entity ID and sorted by descending relevance score.
    #[must_use]
    pub fn entity_search_hits(&self, limit: usize) -> Vec<DocsSearchEntity> {
        let ctx = self.search_context(limit);
        if ctx.query.is_empty() || limit == 0 || self.config.search_providers.is_empty() {
            return Vec::new();
        }
        let mut combined = Vec::new();
        for provider in &self.config.search_providers {
            if let Some(sync_hits) = provider.search_sync(&ctx) {
                combined.extend(sync_hits);
            }
        }
        combined.extend(self.async_entity_hits.iter().cloned());
        // Stable sort by descending sanitized score preserves provider-returned order on ties
        // and sinks NaN / non-finite scores safely without panic.
        combined.sort_by(|a, b| cmp_score_desc(a.score, b.score));
        let mut seen = BTreeSet::new();
        combined.retain(|e| seen.insert(e.id.clone()));
        combined.truncate(limit);
        combined
    }

    /// Commits asynchronously resolved entity search hits only if `generation` still matches the
    /// active query generation (preventing stale out-of-order responses from flickering in).
    pub fn commit_async_entity_hits(
        &mut self,
        generation: u64,
        hits: Vec<DocsSearchEntity>,
    ) -> bool {
        self.commit_async_entity_result(generation, hits, None)
    }

    /// Commits asynchronously resolved entity search hits and optional error message if
    /// `generation` still matches the active query generation.
    pub fn commit_async_entity_result(
        &mut self,
        generation: u64,
        hits: Vec<DocsSearchEntity>,
        error: Option<String>,
    ) -> bool {
        if generation != self.entity_search_gen {
            return false;
        }
        self.async_entity_hits = hits;
        self.entity_search_loading = false;
        self.entity_search_error = error;
        self.entity_search_rev = self.entity_search_rev.wrapping_add(1);
        true
    }

    /// Last error reported by an async search provider for the current query, if any.
    #[inline]
    #[must_use]
    pub fn entity_search_error(&self) -> Option<&str> {
        self.entity_search_error.as_deref()
    }

    /// Marks whether an async entity search is in flight for `generation`.
    pub fn set_entity_search_loading(&mut self, generation: u64, loading: bool) -> bool {
        if generation != self.entity_search_gen {
            return false;
        }
        self.entity_search_loading = loading;
        if loading {
            self.entity_search_error = None;
        }
        self.entity_search_rev = self.entity_search_rev.wrapping_add(1);
        true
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
        let vis = self.locale_visibility.flags(self.locale.as_str());
        if trimmed.is_empty() {
            let mut pushed = 0usize;
            for (idx, p) in self.site.pages.iter().enumerate() {
                if vis.is_some_and(|(page_vis, _)| !page_vis.get(idx).copied().unwrap_or(true)) {
                    continue;
                }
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
                pushed += 1;
                if pushed >= limit {
                    break;
                }
            }
            return;
        }
        let mut scratch = self
            .search_scratch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((_, doc_vis)) = vis {
            self.search_index.query_refs_filtered_into(
                trimmed,
                limit,
                &mut scratch,
                out,
                |doc_id| doc_vis.get(doc_id as usize).copied().unwrap_or(true),
            );
        } else {
            self.search_index
                .query_refs_into(trimmed, limit, &mut scratch, out);
        }
    }

    /// Execute a live query against the active binary [`SearchIndex`] and [`ApiIndex`], returning
    /// unified owned hits for the `⌘K` modal.
    pub fn search_hits(&self, limit: usize) -> Vec<SearchHit> {
        let mut refs = Vec::with_capacity(limit);
        self.query_search_into(&self.search_query, limit, &mut refs);
        let mut hits: Vec<SearchHit> = refs.iter().map(SearchHitRef::to_owned_hit).collect();
        let trimmed = self.search_query.trim();
        if !trimmed.is_empty() && !self.api_index.is_empty() && limit > 0 {
            let api_lang = self.language();
            let api_hits = self.api_index.search_in(trimmed, api_lang, limit.min(6));
            for ah in api_hits {
                hits.push(SearchHit {
                    route: ah.route,
                    title: ah.title,
                    section: format!("{} · {}", ah.item.kind.badge_label_in(api_lang), ah.krate.name),
                    anchor: ah.anchor.unwrap_or_default(),
                    excerpt: ah.summary.to_owned(),
                    score: ah.score as f32 / 100.0,
                });
            }
            hits.sort_by(|a, b| cmp_score_desc(a.score, b.score));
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

    /// Navigate to a specific search hit and close the modal, preserving active human locale.
    pub fn select_search_hit(&mut self, hit: &SearchHit) -> DocsRoute {
        let route = self.localized_route_for_content(&hit.route);
        let anchor = (!hit.anchor.is_empty()).then(|| hit.anchor.clone());
        self.navigate_with_anchor(Some(route.clone()), anchor);
        route
    }
}

#[inline]
pub(crate) fn cmp_score_desc(a: f32, b: f32) -> std::cmp::Ordering {
    let a_clean = if a.is_finite() { a } else { f32::NEG_INFINITY };
    let b_clean = if b.is_finite() { b } else { f32::NEG_INFINITY };
    b_clean.total_cmp(&a_clean)
}

#[inline]
fn truncate_utf8_prefix(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}
