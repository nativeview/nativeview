//! Pluggable async entity search provider (`AsyncSearchProvider`) and natural-language
//! intent/context synonym matching (`IntentSynonymIndex`) for the `⌘K` search palette.

mod intent;

pub use intent::{IntentRule, IntentSynonymIndex};

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::state::DocsLanguage;

/// Context passed to an [`AsyncSearchProvider`] when the user types in the `⌘K` search modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsSearchContext {
    /// Trimmed user search query.
    pub query: String,
    /// Active human locale code (e.g. `"en"`, `"de"`).
    pub locale: String,
    /// Active SDK programming language.
    pub language: DocsLanguage,
    /// Maximum number of entity hits requested.
    pub limit: usize,
}

/// One entity or action result returned by an [`AsyncSearchProvider`] or [`IntentSynonymIndex`].
#[derive(Clone)]
pub struct DocsSearchEntity {
    /// Stable identifier used for deduplication and `test_id` suffixes.
    pub id: String,
    /// Section group heading rendered in the search modal (e.g. `"Settings"`, `"Actions"`).
    pub group: String,
    /// Primary hit label.
    pub title: String,
    /// Optional secondary subtitle or description.
    pub subtitle: Option<String>,
    /// Optional internal route to navigate to when selected.
    pub route: Option<String>,
    /// Optional heading anchor slug to jump to when selected.
    pub anchor: Option<String>,
    /// Optional short pill badge (e.g. `"Setting"`, `"Action"`).
    pub badge: Option<String>,
    /// Relevance score used to rank alongside full-text and API results (higher wins).
    pub score: f32,
    /// Optional custom action invoked on selection instead of (or in addition to) route navigation.
    pub on_select: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl fmt::Debug for DocsSearchEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocsSearchEntity")
            .field("id", &self.id)
            .field("group", &self.group)
            .field("title", &self.title)
            .field("subtitle", &self.subtitle)
            .field("route", &self.route)
            .field("anchor", &self.anchor)
            .field("badge", &self.badge)
            .field("score", &self.score)
            .finish_non_exhaustive()
    }
}

impl PartialEq for DocsSearchEntity {
    fn eq(&self, other: &Self) -> bool {
        let same_cb = match (&self.on_select, &other.on_select) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.id == other.id
            && self.group == other.group
            && self.title == other.title
            && self.subtitle == other.subtitle
            && self.route == other.route
            && self.anchor == other.anchor
            && self.badge == other.badge
            && self.score.to_bits() == other.score.to_bits()
            && same_cb
    }
}

impl DocsSearchEntity {
    /// Creates a route-backed search entity hit.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        group: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            group: group.into(),
            title: title.into(),
            subtitle: None,
            route: None,
            anchor: None,
            badge: None,
            score: 10.0,
            on_select: None,
        }
    }

    /// Sets the target internal route.
    #[must_use]
    pub fn with_route(mut self, route: impl Into<String>) -> Self {
        self.route = Some(route.into());
        self
    }

    /// Sets the optional target anchor slug.
    #[must_use]
    pub fn with_anchor(mut self, anchor: impl Into<String>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets the secondary subtitle text.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets an optional badge pill label.
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Sets the ranking score.
    #[must_use]
    pub const fn with_score(mut self, score: f32) -> Self {
        self.score = score;
        self
    }

    /// Attaches a custom action callback invoked when the user activates this entity.
    #[must_use]
    pub fn with_on_select(mut self, action: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_select = Some(Arc::new(action));
        self
    }
}

/// Pluggable asynchronous search provider returning arbitrary app entities (settings, users,
/// commands, issues, API endpoints) inside the `nativeview-docs` `⌘K` search palette.
pub trait AsyncSearchProvider: Send + Sync {
    /// Human-readable provider name for debugging/diagnostics.
    fn name(&self) -> &str;

    /// Asynchronously resolves entity hits for `ctx`.
    fn search(
        &self,
        ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>>;

    /// Fallible async search variant allowing remote providers to surface network/backend errors
    /// cleanly in [`crate::SearchModal`] without discarding local full-text search hits.
    /// Defaults to wrapping [`Self::search`] in `Ok(...)`.
    fn try_search(
        &self,
        ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<DocsSearchEntity>, String>> + Send>> {
        let fut = self.search(ctx);
        Box::pin(async move { Ok(fut.await) })
    }

    /// Optional zero-latency synchronous fast path (used by in-memory providers such as
    /// [`IntentSynonymIndex`] so results render on the exact same frame as keystrokes).
    fn search_sync(&self, _ctx: &DocsSearchContext) -> Option<Vec<DocsSearchEntity>> {
        None
    }

    /// Returns `false` for purely synchronous in-memory providers so
    /// [`crate::DocsState::trigger_async_entity_search`] skips them without invoking
    /// [`Self::search_sync`] a second time per keystroke.
    fn supports_async(&self) -> bool {
        true
    }
}

impl crate::config::DocsSiteConfig {
    /// Registers a pluggable [`AsyncSearchProvider`] for the `⌘K` search palette.
    pub fn with_search_provider(mut self, provider: Arc<dyn AsyncSearchProvider>) -> Self {
        self.search_providers.push(provider);
        self
    }

    /// Registers an [`IntentSynonymIndex`] for context/intent search matching (e.g. `"change my
    /// password"` -> password setting).
    pub fn with_intent_synonyms(self, index: IntentSynonymIndex) -> Self {
        self.with_search_provider(Arc::new(index))
    }
}

impl crate::hooks::DocsState {
    /// Reactive entity hits from all registered [`AsyncSearchProvider`]s (sync fast-path +
    /// latest settled async results), tracking `search_query`, `locale`, `language`, and
    /// `entity_search_rev`.
    #[must_use]
    pub fn entity_search_hits(&self, limit: usize) -> Vec<DocsSearchEntity> {
        let _ = self.signals.search_query_signal().with_view(str::len);
        let _ = self.signals.locale_signal().with_view(str::len);
        let _ = self.signals.entity_search_rev().get();
        let _ = self.language();
        self.with_untracked(|s| s.entity_search_hits(limit))
    }

    /// Reactive flag indicating whether an async search provider request is currently in flight.
    #[must_use]
    pub fn entity_search_loading(&self) -> bool {
        self.signals.entity_search_loading().get()
    }

    /// Reactive last error reported by an async search provider for the current query.
    #[must_use]
    pub fn entity_search_error(&self) -> Option<String> {
        self.signals.entity_search_error().get()
    }

    /// Dispatches asynchronous [`AsyncSearchProvider::try_search`] futures for providers without a
    /// synchronous fast path, honoring [`crate::DocsSiteConfig::async_search_debounce_ms`],
    /// cancelling superseded work via generation IDs, and committing results + error state only if
    /// the query generation still matches.
    pub fn trigger_async_entity_search(&self, limit: usize) {
        let Some((providers, ctx, generation, debounce_ms)) = self.try_with_untracked(|s| {
            let ctx = s.search_context(limit);
            let async_only: Vec<Arc<dyn AsyncSearchProvider>> = s
                .config
                .search_providers
                .iter()
                .filter(|p| p.supports_async() && p.search_sync(&ctx).is_none())
                .cloned()
                .collect();
            (async_only, ctx, s.entity_search_gen, s.config.async_search_debounce_ms)
        }) else {
            return;
        };
        if providers.is_empty() || ctx.query.is_empty() || limit == 0 {
            return;
        }
        let state = *self;
        if state
            .try_update(|s| s.set_entity_search_loading(generation, true))
            .is_none()
        {
            return;
        }
        let _ = nativeview_reactive::spawn_in_scope(state.owner_scope(), async move {
            if debounce_ms > 0 {
                nativeview_timer::sleep_ms(debounce_ms).await;
                let still_current = state
                    .try_with_untracked(|s| s.entity_search_generation() == generation)
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
            }
            let mut merged = Vec::new();
            let mut first_error: Option<String> = None;
            for provider in providers {
                let still_current = state
                    .try_with_untracked(|s| s.entity_search_generation() == generation)
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
                match provider.try_search(ctx.clone()).await {
                    Ok(hits) => merged.extend(hits),
                    Err(err) if first_error.is_none() => {
                        let trimmed = err.trim();
                        if !trimmed.is_empty() {
                            first_error = Some(trimmed.to_owned());
                        } else {
                            let pname = provider.name().trim();
                            first_error = Some(if pname.is_empty() {
                                "Search provider failed".to_owned()
                            } else {
                                format!("{pname} search failed")
                            });
                        }
                    }
                    Err(_) => {}
                }
            }
            let _ = state.try_update(|s| {
                let _ = s.commit_async_entity_result(generation, merged, first_error);
            });
        });
    }
}
