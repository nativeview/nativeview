//! Pre-indexed searchable story catalog, route handoff decoder, and [`WorkbenchCatalogHandle`].

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use nativeview_reactive::LocalSignal;
use nativeview_view::{AnyView, View};

use crate::components::workbench::preview::{
    WorkbenchHandle, WorkbenchPreset, use_workbench_state,
};

/// Thread-safe renderer closure mounting one workbench story.
pub type StoryRenderer = Arc<dyn Fn() -> AnyView + Send + Sync>;

/// One story entry registered inside a [`WorkbenchStoryCatalog`].
#[derive(Clone)]
pub struct WorkbenchStory {
    /// Stable story slug/path (e.g. `"inputs/button-primary"`).
    pub id: String,
    /// Human-readable story title (e.g. `"Primary Button"`).
    pub title: String,
    /// Grouping category (e.g. `"Inputs"`, `"Overlays"`, `"Data Display"`).
    pub category: String,
    /// Optional concise description shown in the catalog list and search matching.
    pub description: Option<String>,
    /// Extra searchable tags/synonyms (e.g. `["cta", "submit", "action"]`).
    pub tags: Vec<String>,
    /// Default preview environment preset applied when opening this story.
    pub default_preset: WorkbenchPreset,
    /// Live story view factory.
    pub render: StoryRenderer,
}

impl fmt::Debug for WorkbenchStory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkbenchStory")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("category", &self.category)
            .field("tags", &self.tags)
            .finish_non_exhaustive()
    }
}

impl WorkbenchStory {
    /// Creates a new story entry under `id`, `title`, and `category`.
    #[must_use]
    pub fn new<V, F>(
        id: impl Into<String>,
        title: impl Into<String>,
        category: impl Into<String>,
        render: F,
    ) -> Self
    where
        V: View + 'static,
        F: Fn() -> V + Send + Sync + 'static,
    {
        Self {
            id: id.into(),
            title: title.into(),
            category: category.into(),
            description: None,
            tags: Vec::new(),
            default_preset: WorkbenchPreset::DESKTOP_LIGHT,
            render: Arc::new(move || AnyView::new(render())),
        }
    }

    /// Sets the story description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Appends searchable keyword tags.
    #[must_use]
    pub fn with_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags.extend(tags.into_iter().map(Into::into));
        self
    }

    /// Sets the default preview environment preset for this story.
    #[must_use]
    pub const fn with_preset(mut self, preset: WorkbenchPreset) -> Self {
        self.default_preset = preset;
        self
    }

    /// Canonical internal route for deep-linking directly into this story (`/stories/<id>`).
    #[must_use]
    pub fn route(&self) -> String {
        format!("/stories/{}", self.id.trim_start_matches('/'))
    }
}

#[derive(Debug, Clone)]
struct IndexedStory {
    id_lower: String,
    title_lower: String,
    category_lower: String,
    desc_lower: String,
    tags_lower: Vec<String>,
}

/// Ranked story match returned by [`WorkbenchStoryCatalog::search`].
#[derive(Debug, Clone, PartialEq)]
pub struct WorkbenchStoryMatch {
    /// Index of the matched story in [`WorkbenchStoryCatalog::stories`].
    pub index: usize,
    /// Stable story ID.
    pub id: String,
    /// Story title.
    pub title: String,
    /// Story category.
    pub category: String,
    /// Relevance score (higher ranks first).
    pub score: f32,
}

/// Pre-indexed searchable catalog scaling [`crate::components::workbench::ComponentWorkbench`] to
/// hundreds of stories with sub-millisecond multi-token ranked search and category filtering.
#[derive(Default, Clone)]
pub struct WorkbenchStoryCatalog {
    stories: Vec<WorkbenchStory>,
    index: Vec<IndexedStory>,
    by_id: BTreeMap<String, usize>,
    categories: Vec<(String, usize)>,
}

impl fmt::Debug for WorkbenchStoryCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkbenchStoryCatalog")
            .field("count", &self.stories.len())
            .field("categories", &self.categories)
            .finish()
    }
}

impl WorkbenchStoryCatalog {
    /// Creates an empty story catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a story (replacing any existing story with the same `id`) and updates the
    /// search and category indexes.
    #[expect(
        clippy::disallowed_methods,
        reason = "cold owned catalog index construction"
    )]
    pub fn register(&mut self, story: WorkbenchStory) -> &mut Self {
        let indexed = IndexedStory {
            id_lower: story.id.to_ascii_lowercase(),
            title_lower: story.title.to_ascii_lowercase(),
            category_lower: story.category.to_ascii_lowercase(),
            desc_lower: story
                .description
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase(),
            tags_lower: story.tags.iter().map(|t| t.to_ascii_lowercase()).collect(),
        };
        if let Some(&existing_idx) = self.by_id.get(&story.id) {
            self.stories[existing_idx] = story;
            self.index[existing_idx] = indexed;
        } else {
            let idx = self.stories.len();
            self.by_id.insert(story.id.clone(), idx);
            self.stories.push(story);
            self.index.push(indexed);
        }
        self.rebuild_categories();
        self
    }

    /// Builder-style helper registering one story.
    #[must_use]
    pub fn with_story(mut self, story: WorkbenchStory) -> Self {
        self.register(story);
        self
    }

    fn rebuild_categories(&mut self) {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for s in &self.stories {
            *counts.entry(s.category.clone()).or_insert(0) += 1;
        }
        self.categories = counts.into_iter().collect();
    }

    /// Total number of registered stories.
    #[must_use]
    pub fn len(&self) -> usize {
        self.stories.len()
    }
    /// Returns `true` when the catalog contains no stories.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stories.is_empty()
    }
    /// All stories in registration order.
    #[must_use]
    pub fn stories(&self) -> &[WorkbenchStory] {
        &self.stories
    }
    /// Sorted `(category, story_count)` pairs across the catalog.
    #[must_use]
    pub fn categories(&self) -> &[(String, usize)] {
        &self.categories
    }
    /// O(1) story lookup by `id`.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<&WorkbenchStory> {
        self.by_id.get(id).and_then(|&i| self.stories.get(i))
    }

    /// Extracts a registered story ID from an internal route (`/stories/<id>`) or
    /// `nv://open?route=%2Fstories%2F<id>` deep-link URI.
    #[must_use]
    pub fn story_id_from_route(&self, raw_route: &str) -> Option<&str> {
        let trimmed = raw_route.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control() || b == b'\\') {
            return None;
        }
        let decoded = if trimmed
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case("nv://"))
        {
            extract_nv_open_route(trimmed)?
        } else {
            trimmed.to_owned()
        };
        if decoded.starts_with("//") || decoded.contains("://") || decoded.contains("..") {
            return None;
        }
        let clean = decoded
            .split(['?', '#'])
            .next()
            .unwrap_or(&decoded)
            .trim_end_matches('/');
        let path = clean
            .strip_prefix("/stories/")
            .or_else(|| clean.strip_prefix("stories/"))
            .unwrap_or(clean.trim_start_matches('/'));
        self.by_id(path).map(|s| s.id.as_str())
    }

    /// Multi-token ranked search across title, id, category, tags, and description, optionally
    /// scoped to `category_filter`.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "cold owned catalog search query normalization"
    )]
    pub fn search(&self, query: &str, category_filter: Option<&str>) -> Vec<WorkbenchStoryMatch> {
        let cat_lower = category_filter
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_ascii_lowercase);
        let q_lower = query.trim().to_ascii_lowercase();
        let tokens: Vec<&str> = q_lower.split_whitespace().collect();

        let mut matches = Vec::new();
        for (idx, (story, meta)) in self.stories.iter().zip(&self.index).enumerate() {
            if let Some(ref cf) = cat_lower
                && meta.category_lower != *cf
            {
                continue;
            }
            let score = if tokens.is_empty() {
                1.0
            } else {
                let mut total = 0.0f32;
                let mut all_matched = true;
                for &tok in &tokens {
                    let tok_score = score_token(meta, tok);
                    if tok_score <= 0.0 {
                        all_matched = false;
                        break;
                    }
                    total += tok_score;
                }
                if !all_matched {
                    continue;
                }
                if meta.title_lower == q_lower || meta.id_lower == q_lower {
                    total += 20.0;
                } else if meta.title_lower.starts_with(&q_lower) {
                    total += 8.0;
                }
                total
            };
            matches.push(WorkbenchStoryMatch {
                index: idx,
                id: story.id.clone(),
                title: story.title.clone(),
                category: story.category.clone(),
                score,
            });
        }
        matches.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.category.cmp(&b.category))
                .then_with(|| a.title.cmp(&b.title))
        });
        matches
    }
}

fn extract_nv_open_route(raw: &str) -> Option<String> {
    let rest = raw.get(5..)?;
    let (host, query_and_frag) = rest.split_once('?')?;
    if !host.trim_end_matches('/').eq_ignore_ascii_case("open") {
        return None;
    }
    let query = query_and_frag.split('#').next().unwrap_or(query_and_frag);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k.eq_ignore_ascii_case("route")
            && !v.is_empty()
        {
            return percent_decode_utf8(v);
        }
    }
    None
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)? as u8;
            let lo = (bytes[i + 2] as char).to_digit(16)? as u8;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn score_token(meta: &IndexedStory, tok: &str) -> f32 {
    if meta.title_lower == tok || meta.id_lower == tok {
        return 12.0;
    }
    if meta.title_lower.starts_with(tok) {
        return 9.0;
    }
    if meta.title_lower.contains(tok) {
        return 7.0;
    }
    if meta.tags_lower.iter().any(|t| t == tok) {
        return 6.5;
    }
    if meta.tags_lower.iter().any(|t| t.contains(tok)) {
        return 5.0;
    }
    if meta.id_lower.contains(tok) {
        return 4.5;
    }
    if meta.category_lower.contains(tok) {
        return 3.5;
    }
    if meta.desc_lower.contains(tok) {
        return 2.0;
    }
    0.0
}

/// `Copy` reactive handle coordinating active story selection, catalog search, category filter,
/// and the embedded [`WorkbenchHandle`].
#[derive(Clone, Copy)]
pub struct WorkbenchCatalogHandle {
    catalog: LocalSignal<Arc<WorkbenchStoryCatalog>>,
    active_story_id: LocalSignal<String>,
    query: LocalSignal<String>,
    category: LocalSignal<Option<String>>,
    workbench: WorkbenchHandle,
}

impl PartialEq for WorkbenchCatalogHandle {
    fn eq(&self, other: &Self) -> bool {
        self.catalog == other.catalog
            && self.active_story_id == other.active_story_id
            && self.query == other.query
            && self.category == other.category
            && self.workbench == other.workbench
    }
}

impl Eq for WorkbenchCatalogHandle {}

/// Allocates a [`WorkbenchCatalogHandle`] backed by `catalog`. Normalizes `initial_story_id`
/// against `catalog` (falling back to the first registered story) and initializes the workbench
/// with that story's `default_preset`.
#[must_use]
pub fn use_workbench_catalog(
    catalog: Arc<WorkbenchStoryCatalog>,
    initial_story_id: Option<&str>,
) -> WorkbenchCatalogHandle {
    let initial_story = initial_story_id
        .and_then(|id| {
            catalog.by_id(id).or_else(|| {
                catalog
                    .story_id_from_route(id)
                    .and_then(|s| catalog.by_id(s))
            })
        })
        .or_else(|| catalog.stories().first());
    let (resolved_id, initial_preset) = match initial_story {
        Some(s) => (s.id.clone(), s.default_preset),
        None => (String::new(), WorkbenchPreset::DESKTOP_LIGHT),
    };
    WorkbenchCatalogHandle {
        catalog: LocalSignal::new(catalog),
        active_story_id: LocalSignal::new(resolved_id),
        query: LocalSignal::new(String::new()),
        category: LocalSignal::new(None),
        workbench: use_workbench_state(initial_preset),
    }
}

impl WorkbenchCatalogHandle {
    /// Returns the shared story catalog.
    #[must_use]
    pub fn catalog(&self) -> Arc<WorkbenchStoryCatalog> {
        self.catalog.get()
    }
    /// Active story ID (reactive).
    #[must_use]
    pub fn active_story_id(&self) -> String {
        self.active_story_id.get()
    }
    /// Selects a registered story by `id` (or `/stories/<id>` / `nv://open?route=` handoff URI),
    /// applying its `default_preset` on transition. Returns `false` if unknown.
    pub fn select_story(&self, id_or_route: impl AsRef<str>) -> bool {
        let raw = id_or_route.as_ref();
        let found = self.catalog.with(|cat| {
            cat.by_id(raw)
                .or_else(|| cat.story_id_from_route(raw).and_then(|id| cat.by_id(id)))
                .map(|s| (s.id.clone(), s.default_preset))
        });
        let Some((id, preset)) = found else {
            return false;
        };
        if self.active_story_id.with(|cur| *cur != id) {
            self.active_story_id.set(id);
            self.workbench.set_preset(preset);
        }
        true
    }
    /// Active search query string (reactive).
    #[must_use]
    pub fn query(&self) -> String {
        self.query.get()
    }
    /// Updates the catalog search query.
    pub fn set_query(&self, query: impl Into<String>) {
        self.query.set_if_changed(query.into());
    }
    /// Active category filter (`None` means all categories).
    #[must_use]
    pub fn category(&self) -> Option<String> {
        self.category.get()
    }
    /// Sets or clears the active category filter.
    pub fn set_category(&self, category: Option<String>) {
        self.category.set_if_changed(category);
    }
    /// Returns the embedded [`WorkbenchHandle`] controlling live environment presets.
    #[must_use]
    pub const fn workbench(&self) -> WorkbenchHandle {
        self.workbench
    }
}
