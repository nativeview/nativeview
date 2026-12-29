//! Human-locale multi-language documentation configuration, URL prefix/fallback routing,
//! localized UI chrome strings (`en` / `de` presets + custom locales), and locale-scoped
//! sidebar navigation filtering.

use nativeview_mdx::{CompiledPage, CompiledSite, NavNode, normalize_route};

/// Localized UI copy rendered by [`crate::DocsShell`] chrome (navbar, sidebar, search modal,
/// table of contents, and footer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsUiStrings {
    /// Label inside the navbar search button.
    pub search_button: String,
    /// Input placeholder inside the `⌘K` search modal.
    pub search_placeholder: String,
    /// Prefix shown before the quoted query when no search results match.
    pub search_empty_prefix: String,
    /// Singular result count footer label (`"1 result"`).
    pub result_singular: String,
    /// Plural suffix after the result count (`"results"` -> `"5 results"`).
    pub result_plural: String,
    /// Right-rail and mobile table-of-contents title (`"On this page"`).
    pub on_this_page: String,
    /// Previous-page pagination caption.
    pub previous_page: String,
    /// Next-page pagination caption.
    pub next_page: String,
    /// Footer link label for editing the active page in source control.
    pub edit_this_page: String,
    /// Mobile navigation drawer title.
    pub navigation: String,
    /// Close button accessible label.
    pub close: String,
    /// Accessible label for the human-locale switcher button.
    pub locale_switcher_label: String,
    /// Notice displayed when the requested locale fell back to another locale's page.
    pub fallback_notice: String,
}

impl Default for DocsUiStrings {
    fn default() -> Self {
        Self::english()
    }
}

impl DocsUiStrings {
    /// Built-in English (`en`) documentation chrome copy.
    #[must_use]
    pub fn english() -> Self {
        Self {
            search_button: "Search".to_owned(),
            search_placeholder: "Search pages, headings, and APIs…".to_owned(),
            search_empty_prefix: "No results for".to_owned(),
            result_singular: "1 result".to_owned(),
            result_plural: "results".to_owned(),
            on_this_page: "On this page".to_owned(),
            previous_page: "Previous".to_owned(),
            next_page: "Next".to_owned(),
            edit_this_page: "Edit this page on GitHub".to_owned(),
            navigation: "Navigation".to_owned(),
            close: "Close".to_owned(),
            locale_switcher_label: "Documentation language".to_owned(),
            fallback_notice: "This page is not yet translated into the selected language; showing the default language.".to_owned(),
        }
    }

    /// Built-in German (`de`) documentation chrome copy.
    #[must_use]
    pub fn german() -> Self {
        Self {
            search_button: "Suchen".to_owned(),
            search_placeholder: "Seiten, Überschriften und APIs durchsuchen…".to_owned(),
            search_empty_prefix: "Keine Ergebnisse für".to_owned(),
            result_singular: "1 Ergebnis".to_owned(),
            result_plural: "Ergebnisse".to_owned(),
            on_this_page: "Auf dieser Seite".to_owned(),
            previous_page: "Zurück".to_owned(),
            next_page: "Weiter".to_owned(),
            edit_this_page: "Diese Seite auf GitHub bearbeiten".to_owned(),
            navigation: "Navigation".to_owned(),
            close: "Schließen".to_owned(),
            locale_switcher_label: "Dokumentationssprache".to_owned(),
            fallback_notice: "Diese Seite ist noch nicht übersetzt; es wird die Standardsprache angezeigt.".to_owned(),
        }
    }

    /// Formats the result count footer (`"1 result"` / `"4 results"`).
    #[must_use]
    pub fn format_result_count(&self, count: usize) -> String {
        if count == 1 {
            self.result_singular.clone()
        } else {
            format!("{count} {}", self.result_plural)
        }
    }
}

/// Configuration for one human language locale (e.g. `en`, `de`) served by `nativeview-docs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsLocaleConfig {
    /// BCP-47 short code used as URL path prefix and `data-locale` value (e.g. `"en"`, `"de"`).
    pub code: String,
    /// English/canonical name (e.g. `"German"`).
    pub label: String,
    /// Endonym shown in the locale switcher (e.g. `"Deutsch"`).
    pub native_label: String,
    /// Whether this locale uses right-to-left writing direction.
    pub rtl: bool,
    /// Optional fallback locale code when a route has no translation in this locale.
    pub fallback: Option<String>,
    /// Localized chrome strings for this locale.
    pub strings: DocsUiStrings,
}

impl DocsLocaleConfig {
    /// Creates a new locale configuration with default English UI strings.
    ///
    /// Normalizes `code` to lowercase ASCII BCP-47 characters (`[a-z0-9-]`, no path separators or
    /// control chars).
    #[must_use]
    pub fn new(code: impl Into<String>, label: impl Into<String>) -> Self {
        let label = label.into();
        let native_label = label.clone();
        Self { code: sanitize_locale_code(&code.into()), label, native_label, rtl: false, fallback: None, strings: DocsUiStrings::english() }
    }

    /// Built-in English (`en`) locale preset.
    #[must_use]
    pub fn english() -> Self {
        Self { code: "en".to_owned(), label: "English".to_owned(), native_label: "English".to_owned(), rtl: false, fallback: None, strings: DocsUiStrings::english() }
    }

    /// Built-in German (`de`) locale preset falling back to `"en"`.
    #[must_use]
    pub fn german() -> Self {
        Self { code: "de".to_owned(), label: "German".to_owned(), native_label: "Deutsch".to_owned(), rtl: false, fallback: Some("en".to_owned()), strings: DocsUiStrings::german() }
    }

    /// Sets the native display label (endonym).
    #[must_use]
    pub fn with_native_label(mut self, native_label: impl Into<String>) -> Self {
        self.native_label = native_label.into();
        self
    }

    /// Marks this locale as right-to-left (`rtl = true`).
    #[must_use]
    pub const fn with_rtl(mut self, rtl: bool) -> Self {
        self.rtl = rtl;
        self
    }

    /// Sets the fallback locale code used when a page is missing in this locale.
    #[must_use]
    pub fn with_fallback(mut self, fallback: impl Into<String>) -> Self {
        let fb = sanitize_locale_code(&fallback.into());
        self.fallback = (!fb.is_empty()).then_some(fb);
        self
    }

    /// Sets the localized UI chrome strings for this locale.
    #[must_use]
    pub fn with_strings(mut self, strings: DocsUiStrings) -> Self {
        self.strings = strings;
        self
    }
}

/// Extracts an explicit leading locale segment from a normalized content route
/// (e.g. `"/de/guides/auth"` -> `(Some("de"), "/guides/auth")`, `"/de"` -> `(Some("de"), "/")`).
#[must_use]
pub fn strip_locale_prefix<'a>(
    content_route: &str,
    locales: &'a [DocsLocaleConfig],
) -> (Option<&'a str>, String) {
    let norm = normalize_route(content_route);
    let trimmed = norm.trim_start_matches('/');
    let (first, rest) = match trimmed.split_once('/') {
        Some((head, tail)) => (head, Some(tail)),
        None => (trimmed, None),
    };
    if let Some(loc) = locales.iter().find(|l| l.code.eq_ignore_ascii_case(first)) {
        let unlocalized = match rest {
            Some(tail) if !tail.is_empty() => normalize_route(&format!("/{tail}")),
            _ => "/".to_owned(),
        };
        return (Some(loc.code.as_str()), unlocalized);
    }
    (None, norm)
}

/// Prefixes an unlocalized content route with `locale` unless `locale` is the default locale and
/// `prefix_default` is `false`.
#[must_use]
pub fn apply_locale_prefix(
    unlocalized_content_route: &str,
    locale: &str,
    default_locale: Option<&str>,
    prefix_default: bool,
) -> String {
    let norm = normalize_route(unlocalized_content_route);
    let is_default = default_locale.is_some_and(|d| d.eq_ignore_ascii_case(locale));
    if locale.is_empty() || (is_default && !prefix_default) {
        return norm;
    }
    if norm == "/" {
        format!("/{locale}")
    } else {
        format!("/{locale}{norm}")
    }
}

/// Resolves the best matching [`CompiledPage`] for `(active_locale, content_route)` with
/// deterministic fallback routing:
/// 1. Exact `content_route` (when matching the active locale),
/// 2. Active-locale prefixed route (`/{active_locale}{base}`),
/// 3. Configured fallback locale (`/{fallback}{base}` and unprefixed `{base}`),
/// 4. Default locale (`/{default}{base}` and unprefixed `{base}`).
///
/// Returns `Some((page, is_fallback))` where `is_fallback` is `true` whenever a fallback locale
/// satisfied the request.
#[must_use]
pub fn resolve_localized_page<'a>(
    site: &'a CompiledSite,
    locales: &[DocsLocaleConfig],
    default_locale: Option<&str>,
    prefix_default: bool,
    active_locale: &str,
    content_route: &str,
) -> Option<(&'a CompiledPage, bool)> {
    if locales.is_empty() {
        return site.page(content_route).map(|p| (p, false));
    }
    let (_, base) = strip_locale_prefix(content_route, locales);
    let primary_candidate = apply_locale_prefix(&base, active_locale, default_locale, prefix_default);
    if let Some(page) = site.page(&primary_candidate) {
        return Some((page, false));
    }
    // Also check explicit `/{active_locale}{base}` when default is unprefixed or vice versa.
    let explicit_active = if base == "/" {
        format!("/{active_locale}")
    } else {
        format!("/{active_locale}{base}")
    };
    if explicit_active != primary_candidate
        && let Some(page) = site.page(&explicit_active)
    {
        return Some((page, false));
    }

    // Fallback chain: configured locale fallback -> default locale -> bare unlocalized route.
    let mut fallbacks: Vec<&str> = Vec::new();
    if let Some(loc_cfg) = locales
        .iter()
        .find(|l| l.code.eq_ignore_ascii_case(active_locale))
        && let Some(fb) = loc_cfg.fallback.as_deref()
    {
        fallbacks.push(fb);
    }
    if let Some(def) = default_locale
        && !fallbacks.iter().any(|f| f.eq_ignore_ascii_case(def))
    {
        fallbacks.push(def);
    }
    for fb in fallbacks {
        if fb.eq_ignore_ascii_case(active_locale) {
            continue;
        }
        let fb_prefixed = apply_locale_prefix(&base, fb, default_locale, prefix_default);
        if let Some(page) = site.page(&fb_prefixed) {
            return Some((page, true));
        }
        let fb_explicit = if base == "/" {
            format!("/{fb}")
        } else {
            format!("/{fb}{base}")
        };
        if let Some(page) = site.page(&fb_explicit) {
            return Some((page, true));
        }
    }
    site.page(&base).map(|p| {
        let is_default = default_locale.is_some_and(|d| d.eq_ignore_ascii_case(active_locale));
        (p, !is_default)
    })
}

/// Filters `nav_items` to the active locale so sibling locale folders (e.g. top-level `de/` when
/// browsing `en`) stay hidden while keeping localized pages (or falling back to default-locale
/// navigation when a locale has no dedicated folder yet).
#[must_use]
pub fn filter_nav_for_locale(
    nav_items: &[NavNode],
    locales: &[DocsLocaleConfig],
    default_locale: Option<&str>,
    active_locale: &str,
) -> Vec<NavNode> {
    if locales.is_empty() {
        return nav_items.to_vec();
    }
    let is_locale_code = |slug: &str| locales.iter().any(|l| l.code.eq_ignore_ascii_case(slug));

    // If the site organizes translations in top-level `<locale>/` folders, unwrap the active
    // locale's folder directly into the sidebar root.
    for node in nav_items {
        if let NavNode::Folder {
            slug,
            index_route,
            children,
            ..
        } = node
            && slug.eq_ignore_ascii_case(active_locale)
        {
            let mut out = Vec::with_capacity(children.len() + 1);
            if let Some(route) = index_route {
                out.push(NavNode::Page {
                    title: "Overview".to_owned(),
                    route: route.clone(),
                    badge: None,
                    icon: None,
                });
            }
            out.extend(children.iter().cloned());
            return out;
        }
    }

    // Otherwise filter out folders belonging to *other* locales; if we are on a non-default
    // locale without a top-level folder, fall back cleanly to the default locale's tree.
    let _ = default_locale;
    nav_items
        .iter()
        .filter(|node| match node {
            NavNode::Folder { slug, .. } => {
                !is_locale_code(slug) || slug.eq_ignore_ascii_case(active_locale)
            }
            NavNode::Page { route, .. } => {
                let (route_loc, _) = strip_locale_prefix(route, locales);
                route_loc.is_none()
                    || route_loc.is_some_and(|c| c.eq_ignore_ascii_case(active_locale))
            }
            NavNode::Separator { .. } | NavNode::ExternalLink { .. } => true,
        })
        .cloned()
        .collect()
}

impl crate::config::DocsSiteConfig {
    /// Configures human-language multi-locale docs (`en`, `de`, …) with `default_locale`.
    ///
    /// Invalid or duplicate locale codes are filtered out; if `default_locale` is not among the
    /// valid locales, the first registered locale is used as default.
    pub fn with_locales(
        mut self,
        locales: Vec<DocsLocaleConfig>,
        default_locale: impl Into<String>,
    ) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        let mut clean = Vec::with_capacity(locales.len());
        for mut loc in locales {
            loc.code = sanitize_locale_code(&loc.code);
            if !loc.code.is_empty() && seen.insert(loc.code.clone()) {
                if let Some(fb) = loc.fallback.take() {
                    let clean_fb = sanitize_locale_code(&fb);
                    if !clean_fb.is_empty() {
                        loc.fallback = Some(clean_fb);
                    }
                }
                clean.push(loc);
            }
        }
        let def = sanitize_locale_code(&default_locale.into());
        let valid_def = (!def.is_empty() && clean.iter().any(|l| l.code == def))
            .then_some(def)
            .or_else(|| clean.first().map(|l| l.code.clone()));
        self.locales = clean;
        self.default_locale = valid_def;
        self
    }

    /// Controls whether the default locale also carries a `/<locale>` URL prefix.
    pub const fn with_prefix_default_locale(mut self, prefixed: bool) -> Self {
        self.prefix_default_locale = prefixed;
        self
    }

    /// Returns the active default human locale code (`"en"` when unconfigured).
    #[must_use]
    pub fn default_locale_code(&self) -> &str {
        self.default_locale.as_deref().or_else(|| self.locales.first().map(|l| l.code.as_str())).unwrap_or("en")
    }

    /// Looks up the [`DocsLocaleConfig`] matching `code` (ASCII case-insensitive).
    #[must_use]
    pub fn locale_config(&self, code: &str) -> Option<&DocsLocaleConfig> {
        self.locales.iter().find(|l| l.code.eq_ignore_ascii_case(code))
    }

    /// Returns `true` when `code` is configured as a right-to-left (RTL) locale.
    #[must_use]
    pub fn is_locale_rtl(&self, code: &str) -> bool {
        self.locale_config(code).is_some_and(|l| l.rtl)
    }

    /// Resolves localized [`DocsUiStrings`] for `code` (falling back to English).
    #[must_use]
    pub fn ui_strings(&self, code: &str) -> DocsUiStrings {
        self.locale_config(code).map(|l| l.strings.clone()).unwrap_or_default()
    }

    /// Detects the active locale code and unlocalized content route from `app_route`.
    #[must_use]
    pub fn detect_locale_in_route(&self, app_route: &str) -> (String, String) {
        let content = self.content_route_for(app_route).unwrap_or_else(|| normalize_route(app_route));
        if self.locales.is_empty() {
            return (self.default_locale_code().to_owned(), content);
        }
        let (found, unlocalized) = strip_locale_prefix(&content, &self.locales);
        (found.unwrap_or_else(|| self.default_locale_code()).to_owned(), unlocalized)
    }

    /// Returns the unlocalized content route under `docs_prefix` (`None` outside `docs_prefix`),
    /// stripping any configured `/<locale>` prefix so `/docs/de/api/...` resolves to `/api/...`.
    #[must_use]
    pub fn unlocalized_content_route(&self, app_route: &str) -> Option<String> {
        let content = self.content_route_for(app_route)?;
        Some(if self.locales.is_empty() { content } else { strip_locale_prefix(&content, &self.locales).1 })
    }

    /// Builds `(hreflang, absolute_url)` alternate pairs for `unlocalized_content_route` across
    /// all configured locales plus `"x-default"` (empty when single-locale).
    #[must_use]
    pub fn hreflang_alternates(&self, site_root: &str, unlocalized_content_route: &str) -> Vec<(String, String)> {
        self.hreflang_alternates_for_routes(site_root, unlocalized_content_route, |_| true)
    }

    /// Builds `(hreflang, absolute_url)` alternates restricted strictly to locales whose public
    /// route satisfies `has_public_route`, preventing 404 alternate `<link>` tags when only a
    /// subset of locales is materialized in static output.
    #[must_use]
    pub fn hreflang_alternates_for_routes(
        &self,
        site_root: &str,
        unlocalized_content_route: &str,
        has_public_route: impl Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        if self.locales.is_empty() { return Vec::new(); }
        let root = site_root.trim().trim_end_matches('/');
        let fmt_url = |pub_route: &str| {
            let t = pub_route.trim().trim_matches('/');
            if t.is_empty() { format!("{root}/") } else { format!("{root}/{t}/") }
        };
        let mut out: Vec<_> = self.locales.iter().filter_map(|loc| {
            let r = self.localized_docs_route(&loc.code, unlocalized_content_route);
            has_public_route(r.as_str()).then(|| (loc.code.clone(), fmt_url(r.as_str())))
        }).collect();
        if out.len() < 2 {
            return Vec::new();
        }
        let def_r = self.localized_docs_route(self.default_locale_code(), unlocalized_content_route);
        if has_public_route(def_r.as_str()) {
            out.push(("x-default".to_owned(), fmt_url(def_r.as_str())));
        }
        out
    }

    /// Maps `(locale, unlocalized_content_route)` into a public [`crate::DocsRoute`] under `docs_prefix`.
    #[must_use]
    pub fn localized_docs_route(&self, locale: &str, unlocalized_content_route: &str) -> crate::route::DocsRoute {
        let prefixed = apply_locale_prefix(unlocalized_content_route, locale, Some(self.default_locale_code()), self.prefix_default_locale);
        self.docs_route_for_content(&prefixed)
    }
}

fn sanitize_locale_code(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return String::new();
    }
    trimmed.bytes().map(|b| b.to_ascii_lowercase() as char).collect()
}

impl crate::state::DocsAppState {
    /// Resolves the effective compiled-site content route for `public_route` (honoring configured
    /// locale prefix and fallback routing), returning `(effective_content_route, is_fallback)`.
    #[must_use]
    pub fn effective_content_route(&self, public_route: &str) -> Option<(String, bool)> {
        let content_route = self.config.content_route_for(public_route)?;
        let unlocalized = self
            .config
            .unlocalized_content_route(public_route)
            .unwrap_or_else(|| content_route.clone());
        if crate::state::is_api_content_route(&unlocalized) {
            return Some((unlocalized, false));
        }
        if !self.config.locales.is_empty() {
            let (loc, _) = self.config.detect_locale_in_route(public_route);
            let active_loc = if public_route == self.active_route.as_str() {
                self.locale.as_str()
            } else {
                loc.as_str()
            };
            if let Some((page, is_fb)) = resolve_localized_page(
                &self.site,
                &self.config.locales,
                Some(self.config.default_locale_code()),
                self.config.prefix_default_locale,
                active_loc,
                &content_route,
            ) {
                return Some((page.route.clone(), is_fb));
            }
        }
        Some((content_route, false))
    }

    /// Returns `true` when the active page fell back to another locale because a translation is
    /// missing in [`Self::locale`].
    #[must_use]
    pub fn is_current_page_locale_fallback(&self) -> bool {
        if self.config.locales.is_empty() {
            return false;
        }
        self.effective_content_route(self.active_route.as_str())
            .is_some_and(|(_, is_fb)| is_fb)
    }

    /// Localized UI chrome strings for the active human locale.
    #[must_use]
    pub fn ui_strings(&self) -> DocsUiStrings {
        self.config.ui_strings(&self.locale)
    }

    /// Switches the active human locale (e.g. `"en"` -> `"de"`), rewrites the active docs route
    /// to the target locale preserving the unlocalized content path, and navigates cleanly.
    ///
    /// Unregistered locale codes are rejected when [`DocsSiteConfig::locales`] is configured.
    pub fn switch_locale(&mut self, locale: &str) -> crate::route::DocsRoute {
        let Some(cfg) = self.config.locale_config(locale) else {
            return self.active_route.clone();
        };
        let target_code = cfg.code.clone();
        let (_, unlocalized) = self.config.detect_locale_in_route(self.active_route.as_str());
        if self.locale != target_code {
            self.locale = target_code.clone();
            self.invalidate_async_entity_search();
        }
        let next_route = if self.custom_pages.contains(self.active_route.as_str()) {
            self.active_route.clone()
        } else {
            self.config.localized_docs_route(&target_code, &unlocalized)
        };
        if next_route != self.active_route {
            self.navigate(next_route.clone());
        }
        next_route
    }
}

impl crate::hooks::DocsState {
    /// Reactive active human locale code (e.g. `"en"`, `"de"`).
    #[must_use]
    pub fn locale(&self) -> String {
        self.signals.locale_signal().with_view(str::to_owned)
    }

    /// Reactive localized UI strings for the active human locale.
    #[must_use]
    pub fn ui_strings(&self) -> DocsUiStrings {
        let code = self.locale();
        self.with_untracked(|s| s.config.ui_strings(&code))
    }

    /// Reactive flag indicating whether the active page fell back to another locale.
    #[must_use]
    pub fn is_current_page_locale_fallback(&self) -> bool {
        let _ = self.active_route();
        let _ = self.locale();
        self.with_untracked(crate::state::DocsAppState::is_current_page_locale_fallback)
    }

    /// Switches the active human locale and synchronizes router + fine-grained signals.
    pub fn switch_locale(&self, locale: &str) {
        let target = self.update(|s| s.switch_locale(locale));
        if let Some(nav) = nativeview_router::view_ui::try_use_router::<crate::route::DocsRoute>()
            && nav.current_route() != target
        {
            let _ = nav.push(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_mdx::{CompileOptions, SiteSource, compile_site};

    use super::*;

    #[test]
    fn resolves_en_and_de_routes_with_fallback_and_nav_scoping() {
        let mut src = SiteSource::new();
        src.insert("index.mdx", "---\ntitle: Home\n---\n\nEnglish home.");
        src.insert("guides/auth.mdx", "---\ntitle: Auth\n---\n\nEnglish auth.");
        src.insert("guides/billing.mdx", "---\ntitle: Billing\n---\n\nEnglish billing.");
        src.insert("de/index.mdx", "---\ntitle: Startseite\n---\n\nDeutsche Startseite.");
        src.insert("de/guides/auth.mdx", "---\ntitle: Authentifizierung\n---\n\nDeutsche Auth.");
        let site = compile_site(&src, &CompileOptions::default());

        let locales = vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()];
        assert_eq!(
            strip_locale_prefix("/de/guides/auth", &locales),
            (Some("de"), "/guides/auth".to_owned())
        );
        assert_eq!(
            strip_locale_prefix("/guides/auth", &locales),
            (None, "/guides/auth".to_owned())
        );
        assert_eq!(
            apply_locale_prefix("/guides/auth", "en", Some("en"), false),
            "/guides/auth"
        );
        assert_eq!(
            apply_locale_prefix("/guides/auth", "de", Some("en"), false),
            "/de/guides/auth"
        );

        // Translated German page resolves directly without fallback.
        let (de_auth, fb) = resolve_localized_page(&site, &locales, Some("en"), false, "de", "/de/guides/auth")
            .expect("de auth");
        assert_eq!(de_auth.title, "Authentifizierung");
        assert!(!fb);

        // Missing German translation falls back cleanly to English with `is_fallback = true`.
        let (de_billing, fb) = resolve_localized_page(&site, &locales, Some("en"), false, "de", "/de/guides/billing")
            .expect("de billing fallback");
        assert_eq!(de_billing.title, "Billing");
        assert!(fb);

        // English sidebar hides the `de` folder; German sidebar unwraps `de`.
        let en_nav = filter_nav_for_locale(&site.nav.items, &locales, Some("en"), "en");
        assert!(!en_nav.iter().any(|n| matches!(n, NavNode::Folder { slug, .. } if slug == "de")));
        let de_nav = filter_nav_for_locale(&site.nav.items, &locales, Some("en"), "de");
        assert!(!de_nav.is_empty());
    }
}
