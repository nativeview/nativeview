//! Frontmatter metadata, heading slugification, and route normalization helpers split out of
//! [`crate::ast`].

use std::collections::{BTreeMap, HashMap};

use crate::ast::PropValue;

/// Typed frontmatter metadata parsed from `---` (or `+++`) headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frontmatter {
    /// Optional page title overriding the first H1 heading.
    pub title: Option<String>,
    /// Optional summary description overriding the lead paragraph.
    pub description: Option<String>,
    /// Optional numeric sort priority in sidebar navigation.
    pub order: Option<i64>,
    /// Optional sidebar/header badge text (e.g. `"New"`).
    pub badge: Option<String>,
    /// Optional sidebar/header icon identifier.
    pub icon: Option<String>,
    /// Whether the page table of contents is enabled (default `true`).
    pub toc: bool,
    /// Whether the page is a draft excluded from production builds by default.
    pub draft: bool,
    /// Optional canonical URL override for SEO metadata.
    pub canonical: Option<String>,
    /// Page tags list.
    pub tags: Vec<String>,
    /// Custom string metadata map (plus stringified custom scalars).
    pub meta: BTreeMap<String, String>,
    /// Custom string-array metadata fields.
    pub arrays: BTreeMap<String, Vec<String>>,
}

impl Frontmatter {
    /// Playground id of the page's live stage (`stage: module-camera`): an always-visible demo
    /// shown beside the text, and appended to the page's Markdown twin.
    #[must_use]
    pub fn stage(&self) -> Option<&str> {
        self.meta
            .get("stage")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }

    /// Documentation page type declared in frontmatter (`type: tutorial | how-to | reference | explanation`).
    #[must_use]
    pub fn page_type(&self) -> Option<&str> {
        self.meta
            .get("type")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
    }

    /// Look up a frontmatter key as a string (used by `{frontmatter.<key>}` interpolation).
    pub fn resolve_str(&self, key: &str) -> Option<String> {
        match key {
            "title" => self.title.clone(),
            "description" => self.description.clone(),
            "order" => self.order.map(|v| v.to_string()),
            "badge" => self.badge.clone(),
            "icon" => self.icon.clone(),
            "toc" => Some(self.toc.to_string()),
            "draft" => Some(self.draft.to_string()),
            "canonical" => self.canonical.clone(),
            "tags" if !self.tags.is_empty() => Some(self.tags.join(", ")),
            other => self
                .meta
                .get(other)
                .cloned()
                .or_else(|| self.arrays.get(other).map(|arr| arr.join(", "))),
        }
    }

    /// Look up a frontmatter key as a typed [`PropValue`].
    pub fn resolve_prop(&self, key: &str) -> Option<PropValue> {
        match key {
            "order" => self.order.map(PropValue::Int),
            "toc" => Some(PropValue::Bool(self.toc)),
            "draft" => Some(PropValue::Bool(self.draft)),
            _ => self.resolve_str(key).map(PropValue::String),
        }
    }
}

impl Default for Frontmatter {
    fn default() -> Self {
        Self {
            title: None,
            description: None,
            order: None,
            badge: None,
            icon: None,
            toc: true,
            draft: false,
            canonical: None,
            tags: Vec::new(),
            meta: BTreeMap::new(),
            arrays: BTreeMap::new(),
        }
    }
}

/// GitHub-style deterministic heading slugifier.
pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "section".to_string()
    } else {
        out
    }
}

/// Stateful slug generator that disambiguates duplicates (`slug`, `slug-1`, `slug-2`, ...).
#[derive(Debug, Default, Clone)]
pub struct SlugGenerator {
    seen: HashMap<String, usize>,
}

impl SlugGenerator {
    /// Generates the next unique heading slug, appending `-1`, `-2`, ... on collisions.
    pub fn next_slug(&mut self, heading_text: &str) -> String {
        let base = slugify(heading_text);
        if !self.seen.contains_key(&base) {
            self.seen.insert(base.clone(), 0);
            return base;
        }
        let mut count = self.seen[&base] + 1;
        let mut candidate = format!("{base}-{count}");
        while self.seen.contains_key(&candidate) {
            count += 1;
            candidate = format!("{base}-{count}");
        }
        self.seen.insert(base, count);
        self.seen.insert(candidate.clone(), 0);
        candidate
    }
}

/// Normalize an internal site route to start with `/` and have no trailing `/` (except `"/"`).
pub fn normalize_route(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or("");
    let cleaned = without_query.trim_matches('/');
    if cleaned.is_empty() {
        "/".to_string()
    } else {
        format!("/{cleaned}")
    }
}
