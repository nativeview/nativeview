//! Pluggable async entity search provider (`AsyncSearchProvider`) and natural-language
//! intent/context synonym matching (`IntentSynonymIndex`) for the `⌘K` search palette.

use std::collections::BTreeSet;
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

    /// Optional zero-latency synchronous fast path (used by in-memory providers such as
    /// [`IntentSynonymIndex`] so results render on the exact same frame as keystrokes).
    fn search_sync(&self, _ctx: &DocsSearchContext) -> Option<Vec<DocsSearchEntity>> {
        None
    }
}

/// One intent/synonym search rule mapping natural-language user phrases (e.g. `"change my
/// password"`, `"reset credentials"`) to a target entity or route.
#[derive(Clone)]
pub struct IntentRule {
    /// Stable identifier.
    pub id: String,
    /// Group heading (e.g. `"Settings"`, `"Security"`).
    pub group: String,
    /// Display title (e.g. `"Password"`).
    pub title: String,
    /// Optional subtitle shown beneath the title.
    pub subtitle: Option<String>,
    /// Optional route to navigate to when selected.
    pub route: Option<String>,
    /// Optional anchor slug.
    pub anchor: Option<String>,
    /// Optional badge pill.
    pub badge: Option<String>,
    /// Natural-language intent phrases (e.g. `"change my password"`, `"forgot login"`).
    pub intents: Vec<String>,
    /// Extra domain keywords/synonyms.
    pub keywords: Vec<String>,
    /// Optional custom selection callback.
    pub on_select: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl fmt::Debug for IntentRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IntentRule")
            .field("id", &self.id)
            .field("group", &self.group)
            .field("title", &self.title)
            .field("route", &self.route)
            .field("intents", &self.intents)
            .finish_non_exhaustive()
    }
}

impl IntentRule {
    /// Creates a new intent rule for a named destination.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        route: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            group: "Suggestions".to_owned(),
            title: title.into(),
            subtitle: None,
            route: Some(route.into()),
            anchor: None,
            badge: None,
            intents: Vec::new(),
            keywords: Vec::new(),
            on_select: None,
        }
    }

    /// Sets the result group heading.
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    /// Sets the secondary subtitle.
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the target heading anchor.
    #[must_use]
    pub fn with_anchor(mut self, anchor: impl Into<String>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    /// Sets an optional badge pill.
    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Adds natural-language intent phrases matched against user queries.
    #[must_use]
    pub fn with_intents<I, S>(mut self, intents: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.intents.extend(intents.into_iter().map(Into::into));
        self
    }

    /// Adds extra keywords/tags associated with this destination.
    #[must_use]
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords.extend(keywords.into_iter().map(Into::into));
        self
    }

    /// Attaches a custom action callback.
    #[must_use]
    pub fn with_on_select(mut self, action: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_select = Some(Arc::new(action));
        self
    }
}

const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "at", "can", "do", "for", "how", "i", "in", "is", "it", "me", "my", "of",
    "on", "or", "please", "the", "to", "want", "where", "with", "das", "der", "die", "ein",
    "eine", "ich", "mein", "meine", "mit", "und", "wie", "wo", "zu",
];

const DEFAULT_SYNONYM_GROUPS: &[&[&str]] = &[
    &["change", "update", "reset", "modify", "edit", "rotate", "switch", "aendern", "andern"],
    &["password", "passphrase", "credentials", "secret", "pin", "login", "passwort", "kennwort"],
    &["theme", "appearance", "dark", "light", "color", "colors", "darstellung", "design"],
    &["language", "locale", "translate", "translation", "sprache", "deutsch", "german", "english"],
    &["account", "profile", "user", "konto", "profil", "benutzer"],
    &["billing", "invoice", "payment", "subscription", "plan", "rechnung", "zahlung"],
    &["shortcut", "shortcuts", "hotkey", "keybind", "keyboard", "tastatur"],
    &["delete", "remove", "erase", "destroy", "loeschen", "loschen", "entfernen"],
    &["security", "auth", "authentication", "2fa", "mfa", "totp", "sicherheit"],
];

/// Intent & context synonym search index matching natural-language queries (e.g.
/// `"change my password"` -> `"Password"` setting) across English and German phrasing.
#[derive(Debug, Clone)]
pub struct IntentSynonymIndex {
    rules: Vec<IntentRule>,
    synonym_groups: Vec<Vec<String>>,
}

impl Default for IntentSynonymIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl IntentSynonymIndex {
    /// Creates an index seeded with standard cross-domain synonym groups.
    #[must_use]
    pub fn new() -> Self {
        let synonym_groups = DEFAULT_SYNONYM_GROUPS
            .iter()
            .map(|group| group.iter().map(|s| (*s).to_owned()).collect())
            .collect();
        Self {
            rules: Vec::new(),
            synonym_groups,
        }
    }

    /// Registers an [`IntentRule`].
    pub fn add_rule(&mut self, rule: IntentRule) -> &mut Self {
        self.rules.push(rule);
        self
    }

    /// Builder-style helper adding one [`IntentRule`].
    #[must_use]
    pub fn with_rule(mut self, rule: IntentRule) -> Self {
        self.rules.push(rule);
        self
    }

    /// Registers an additional domain-specific synonym group (all words in the group expand to
    /// the same canonical concept).
    pub fn add_synonym_group<I, S>(&mut self, words: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let group: Vec<String> = words
            .into_iter()
            .map(|w| normalize_token(&w.into()))
            .filter(|w| !w.is_empty())
            .collect();
        if group.len() >= 2 {
            self.synonym_groups.push(group);
        }
        self
    }

    /// Returns `true` when no intent rules have been added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Ranks matching [`IntentRule`] entries against `query` using direct substring checks plus
    /// stop-word-stripped synonym-expanded token overlap.
    #[must_use]
    pub fn query(&self, query: &str, limit: usize) -> Vec<DocsSearchEntity> {
        if limit == 0 || self.rules.is_empty() {
            return Vec::new();
        }
        let q_norm = normalize_phrase(query);
        if q_norm.is_empty() {
            return Vec::new();
        }
        let q_tokens = self.expand_tokens(&q_norm);
        if q_tokens.is_empty() {
            return Vec::new();
        }

        let mut scored: Vec<(f32, &IntentRule)> = Vec::new();
        for rule in &self.rules {
            let score = self.score_rule(rule, &q_norm, &q_tokens);
            if score > 0.0 {
                scored.push((score, rule));
            }
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.title.cmp(&b.1.title))
        });
        scored
            .into_iter()
            .take(limit)
            .map(|(score, rule)| DocsSearchEntity {
                id: rule.id.clone(),
                group: rule.group.clone(),
                title: rule.title.clone(),
                subtitle: rule.subtitle.clone(),
                route: rule.route.clone(),
                anchor: rule.anchor.clone(),
                badge: rule.badge.clone(),
                score,
                on_select: rule.on_select.clone(),
            })
            .collect()
    }

    fn canonicalize(&self, tok: &str) -> String {
        for (idx, group) in self.synonym_groups.iter().enumerate() {
            if group.iter().any(|w| w == tok) {
                return format!("@syn{idx}");
            }
        }
        tok.to_owned()
    }

    fn expand_tokens(&self, phrase: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for raw in phrase.split_whitespace() {
            let tok = normalize_token(raw);
            if tok.is_empty() || STOP_WORDS.contains(&tok.as_str()) {
                continue;
            }
            out.insert(self.canonicalize(&tok));
        }
        out
    }

    fn score_rule(&self, rule: &IntentRule, q_norm: &str, q_tokens: &BTreeSet<String>) -> f32 {
        let mut best = 0.0f32;
        let title_norm = normalize_phrase(&rule.title);
        if title_norm == q_norm {
            best = best.max(12.0);
        } else if title_norm.contains(q_norm) {
            best = best.max(8.5);
        }

        let mut rule_tokens = self.expand_tokens(&title_norm);
        if let Some(sub) = &rule.subtitle {
            rule_tokens.extend(self.expand_tokens(&normalize_phrase(sub)));
        }
        for kw in &rule.keywords {
            rule_tokens.extend(self.expand_tokens(&normalize_phrase(kw)));
        }
        for intent in &rule.intents {
            let intent_norm = normalize_phrase(intent);
            if intent_norm == q_norm {
                best = best.max(14.0);
            } else if intent_norm.contains(q_norm) || q_norm.contains(&intent_norm) {
                best = best.max(10.0);
            }
            rule_tokens.extend(self.expand_tokens(&intent_norm));
        }

        let matched = q_tokens
            .iter()
            .filter(|qt| {
                rule_tokens.contains(*qt)
                    || (!qt.starts_with("@syn")
                        && rule_tokens
                            .iter()
                            .any(|rt| !rt.starts_with("@syn") && rt.starts_with(qt.as_str())))
            })
            .count();

        if matched > 0 {
            let coverage = matched as f32 / q_tokens.len() as f32;
            let token_score = 4.0 + coverage * 7.5 + (matched.min(4) as f32) * 0.5;
            best = best.max(token_score);
        }
        best
    }
}

impl AsyncSearchProvider for IntentSynonymIndex {
    fn name(&self) -> &str {
        "intent-synonyms"
    }

    fn search(
        &self,
        ctx: DocsSearchContext,
    ) -> Pin<Box<dyn Future<Output = Vec<DocsSearchEntity>> + Send>> {
        let results = self.query(&ctx.query, ctx.limit);
        Box::pin(async move { results })
    }

    fn search_sync(&self, ctx: &DocsSearchContext) -> Option<Vec<DocsSearchEntity>> {
        Some(self.query(&ctx.query, ctx.limit))
    }
}

fn normalize_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            'ä' | 'Ä' => out.push_str("ae"),
            'ö' | 'Ö' => out.push_str("oe"),
            'ü' | 'Ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    out
}

fn normalize_phrase(raw: &str) -> String {
    raw.split(|c: char| !c.is_alphanumeric())
        .map(normalize_token)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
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

    /// Dispatches asynchronous [`AsyncSearchProvider::search`] futures for providers without a
    /// synchronous fast path, committing results only if the query generation still matches.
    pub fn trigger_async_entity_search(&self, limit: usize) {
        let (providers, ctx, generation) = self.with_untracked(|s| {
            let ctx = s.search_context(limit);
            let async_only: Vec<Arc<dyn AsyncSearchProvider>> = s
                .config
                .search_providers
                .iter()
                .filter(|p| p.search_sync(&ctx).is_none())
                .cloned()
                .collect();
            (async_only, ctx, s.entity_search_gen)
        });
        if providers.is_empty() || ctx.query.is_empty() || limit == 0 {
            return;
        }
        let state = *self;
        state.update(|s| {
            let _ = s.set_entity_search_loading(generation, true);
        });
        let _ = nativeview_reactive::spawn(async move {
            let mut merged = Vec::new();
            for provider in providers {
                let hits = provider.search(ctx.clone()).await;
                merged.extend(hits);
            }
            state.update(|s| {
                let _ = s.commit_async_entity_hits(generation, merged);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_natural_language_intents_and_german_synonyms() {
        let index = IntentSynonymIndex::new()
            .with_rule(
                IntentRule::new("pwd", "Password", "/settings/security")
                    .with_group("Settings")
                    .with_anchor("password")
                    .with_subtitle("Manage your sign-in credentials and 2FA")
                    .with_intents(["update password", "reset credentials"]),
            )
            .with_rule(
                IntentRule::new("theme", "Appearance", "/settings/appearance")
                    .with_group("Settings")
                    .with_intents(["switch to dark mode", "change color theme"]),
            );

        // "change my password" matches "Password" despite neither "change" nor "my" in title.
        let hits = index.query("change my password", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "pwd");
        assert_eq!(hits[0].route.as_deref(), Some("/settings/security"));
        assert_eq!(hits[0].anchor.as_deref(), Some("password"));

        // German synonym query "passwort ändern" also matches "Password".
        let de_hits = index.query("passwort ändern", 5);
        assert!(!de_hits.is_empty());
        assert_eq!(de_hits[0].id, "pwd");

        // Context query "dark mode" matches "Appearance".
        let theme_hits = index.query("enable dark mode", 5);
        assert!(!theme_hits.is_empty());
        assert_eq!(theme_hits[0].id, "theme");
    }
}
