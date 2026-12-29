//! Natural-language intent and synonym index (`IntentRule`, `IntentSynonymIndex`) for docs search.

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::{AsyncSearchProvider, DocsSearchContext, DocsSearchEntity};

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
            crate::state::search::cmp_score_desc(a.0, b.0)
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

    fn supports_async(&self) -> bool {
        false
    }
}

const fn is_combining_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

fn normalize_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch.to_ascii_lowercase());
            }
            continue;
        }
        if ch == '\u{308}' && out.ends_with(['a', 'o', 'u']) {
            out.push('e');
        }
        if is_combining_mark(ch) {
            continue;
        }
        for lower in ch.to_lowercase() {
            let folded = match lower {
                'ä' | 'æ' => "ae",
                'ö' | 'œ' | 'ø' => "oe",
                'ü' => "ue",
                'ß' => "ss",
                'þ' => "th",
                'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
                'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
                'ð' | 'ď' | 'đ' => "d",
                'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
                'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
                'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
                'ķ' => "k",
                'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
                'ñ' | 'ń' | 'ņ' | 'ň' => "n",
                'ò'..='õ' | 'ō' | 'ŏ' | 'ő' => "o",
                'ŕ' | 'ŗ' | 'ř' => "r",
                'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
                'ţ' | 'ť' | 'ț' => "t",
                'ù'..='û' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
                'ý' | 'ÿ' => "y",
                'ź' | 'ż' | 'ž' => "z",
                other => {
                    if other.is_alphanumeric() {
                        out.push(other);
                    }
                    continue;
                }
            };
            out.push_str(folded);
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

        let hits = index.query("change my password", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "pwd");
        assert_eq!(hits[0].route.as_deref(), Some("/settings/security"));
        assert_eq!(hits[0].anchor.as_deref(), Some("password"));

        let de_hits = index.query("passwort ändern", 5);
        assert!(!de_hits.is_empty());
        assert_eq!(de_hits[0].id, "pwd");

        let theme_hits = index.query("enable dark mode", 5);
        assert!(!theme_hits.is_empty());
        assert_eq!(theme_hits[0].id, "theme");
    }
}
