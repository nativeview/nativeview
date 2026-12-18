//! `⌘K` search on [`DocsAppState`]: modal open state, query, zero-allocation ranked hits, and
//! keyboard selection.

use nativeview_mdx::{SearchHit, SearchHitRef};

use crate::route::DocsRoute;
use crate::state::DocsAppState;

impl DocsAppState {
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
            let api_lang = self.language().to_api();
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
}

#[inline]
fn truncate_utf8_prefix(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}
