//! Typed `<head>` metadata, `<html>` root attribute, and CSP-safe no-FOUC theme hydration
//! builders on [`SsrPageOptions`], backed directly by [`DocumentHead`].

use crate::{DocumentHead, SsrError, SsrPageOptions};
use nativeview_backend_web::is_safe_web_url;

// Resource URLs are a subset of navigable URLs. Only image links accept the
// raster data URLs checked by the web backend.
fn resource_url(raw: &str, image: bool) -> bool {
    let url = raw.trim();
    if raw.chars().any(char::is_control) || url.contains('\\') || !is_safe_web_url(url) {
        return false;
    }
    let first = url.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((scheme, _)) = first.split_once(':') else {
        return true;
    };
    if image && scheme.eq_ignore_ascii_case("data") {
        return true;
    }
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    url.split_once("://").is_some_and(|(_, rest)| {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        !authority.is_empty() && !authority.chars().any(char::is_whitespace)
    })
}

fn optional_resource_url(raw: &str) -> bool {
    if raw.chars().any(char::is_control) {
        return false;
    }
    let trimmed = raw.trim();
    trimmed.is_empty() || resource_url(trimmed, false)
}

// CSP3 base64-value permits the standard and URL-safe alphabets and up to two
// trailing padding characters. Entropy is supplied by generate_csp_nonce.
fn valid_nonce(value: &str) -> bool {
    let raw = value.trim_end_matches('=');
    !raw.is_empty()
        && value.len() - raw.len() <= 2
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_'))
}

/// Typed `<head>` metadata and root `<html>` attribute builder shared by [`SsrPageOptions`] and
/// [`crate::StreamingDocumentOptions`].
pub type HeadMeta = DocumentHead;

impl SsrPageOptions {
    // All document paths enter shell() before mounting or emitting bytes. Validate
    // here so public field edits and manifest-derived fields follow the same rules.
    pub(crate) fn validate_resources(&self) -> Result<(), SsrError> {
        if self.style_nonce.as_deref().is_some_and(|s| !valid_nonce(s)) {
            return Err(SsrError::Render("invalid CSP nonce".into()));
        }
        let mut optional_urls = self
            .stylesheet_links
            .iter()
            .chain(&self.modulepreload_src)
            .chain(&self.extra_modulepreload_srcs)
            .chain(&self.wasm_preload_src)
            .chain(&self.async_boot_src)
            .chain(
                self.boot_plan
                    .iter()
                    .filter(|plan| !plan.islands.is_empty())
                    .map(|plan| &plan.base_path),
            );
        if optional_urls.any(|url| !optional_resource_url(url)) {
            return Err(SsrError::Render("invalid document resource URL".into()));
        }
        if self
            .font_preloads
            .iter()
            .any(|font| !resource_url(&font.href, false) || font.mime.chars().any(char::is_control))
        {
            return Err(SsrError::Render("invalid document resource URL".into()));
        }
        if let Some(plan) = &self.boot_plan {
            let invalid_island = plan.islands.iter().any(|island| {
                !resource_url(&island.js_path, false)
                    || island
                        .wasm_path
                        .as_deref()
                        .is_some_and(|wasm| !resource_url(wasm, false))
            });
            let invalid_resolved = plan
                .island_head_link_entries()
                .into_iter()
                .any(|(href, _, _)| !resource_url(&href, false));
            if invalid_island || invalid_resolved {
                return Err(SsrError::Render("invalid document resource URL".into()));
            }
        }
        Ok(())
    }

    pub(crate) fn favicon_href(&self) -> Option<String> {
        self.favicon
            .as_ref()
            .filter(|url| resource_url(url, true))
            .cloned()
    }

    /// Sets `<link rel="canonical" href="...">` (invalidates any cached SSG bytes).
    pub fn with_canonical(mut self, url: impl Into<String>) -> Self {
        self.generated = None;
        let url = url.into();
        if resource_url(&url, false) {
            self.head = self.head.canonical(url);
        }
        self
    }

    /// Appends an OpenGraph `<meta property="og:{key}" content="...">` tag.
    pub fn with_open_graph(mut self, key: &str, value: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.open_graph(key, value);
        self
    }

    /// Appends `<meta property="og:title" content="...">`.
    pub fn with_og_title(self, value: impl Into<String>) -> Self {
        self.with_open_graph("title", value)
    }

    /// Appends `<meta property="og:description" content="...">`.
    pub fn with_og_description(self, value: impl Into<String>) -> Self {
        self.with_open_graph("description", value)
    }

    /// Appends `<meta property="og:image" content="...">`.
    pub fn with_og_image(self, url: impl Into<String>) -> Self {
        self.with_open_graph("image", url)
    }

    /// Appends `<meta property="og:url" content="...">`.
    pub fn with_og_url(self, url: impl Into<String>) -> Self {
        self.with_open_graph("url", url)
    }

    /// Appends `<meta property="og:type" content="...">`.
    pub fn with_og_type(self, value: impl Into<String>) -> Self {
        self.with_open_graph("type", value)
    }

    /// Appends `<meta property="og:site_name" content="...">`.
    pub fn with_og_site_name(self, value: impl Into<String>) -> Self {
        self.with_open_graph("site_name", value)
    }

    /// Appends a Twitter card `<meta name="twitter:{key}" content="...">` tag.
    pub fn with_twitter(mut self, key: &str, value: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.twitter(key, value);
        self
    }

    /// Appends `<meta name="twitter:card" content="...">`.
    pub fn with_twitter_card(self, value: impl Into<String>) -> Self {
        self.with_twitter("card", value)
    }

    /// Appends `<meta name="twitter:title" content="...">`.
    pub fn with_twitter_title(self, value: impl Into<String>) -> Self {
        self.with_twitter("title", value)
    }

    /// Appends `<meta name="twitter:description" content="...">`.
    pub fn with_twitter_description(self, value: impl Into<String>) -> Self {
        self.with_twitter("description", value)
    }

    /// Appends `<meta name="twitter:image" content="...">`.
    pub fn with_twitter_image(self, url: impl Into<String>) -> Self {
        self.with_twitter("image", url)
    }

    /// Appends `<meta name="robots" content="...">`.
    pub fn with_robots(mut self, value: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.robots(value);
        self
    }

    /// Appends `<link rel="apple-touch-icon" href="...">`.
    pub fn with_apple_touch_icon(mut self, url: impl Into<String>) -> Self {
        self.generated = None;
        let url = url.into();
        if resource_url(&url, false) {
            self.head = self.head.apple_touch_icon(url);
        }
        self
    }

    /// Appends `<meta name="apple-mobile-web-app-{key}" content="...">` (e.g. `"capable"`,
    /// `"status-bar-style"`, `"title"`).
    pub fn with_apple_mobile(mut self, key: &str, value: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.apple_mobile(key, value);
        self
    }

    /// Appends `<meta name="theme-color" content="..." [media="..."]>`.
    pub fn with_theme_color(
        mut self,
        value: impl Into<String>,
        media: Option<&str>,
    ) -> Self {
        self.generated = None;
        self.head = self.head.theme_color(value, media);
        self
    }

    /// Appends `<link rel="manifest" href="...">`.
    pub fn with_manifest(mut self, url: impl Into<String>) -> Self {
        self.generated = None;
        let url = url.into();
        if resource_url(&url, false) {
            self.head = self.head.manifest(url);
        }
        self
    }

    /// Sets the root `<html class="...">` attribute value.
    pub fn with_html_class(mut self, class: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.html_class(class);
        self
    }

    /// Sets the root `<html class="...">` attribute by joining non-empty class tokens with spaces.
    /// An empty or whitespace-only list clears any previously configured `html_class` and
    /// invalidates cached SSG bytes.
    pub fn with_html_classes<I, S>(self, classes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut joined = String::new();
        for token in classes {
            let trimmed = token.as_ref().trim();
            if trimmed.is_empty() {
                continue;
            }
            if !joined.is_empty() {
                joined.push(' ');
            }
            joined.push_str(trimmed);
        }
        self.with_html_class(joined)
    }

    /// Sets a validated root `<html data-{key}="...">` attribute, rejecting markup or invalid names.
    pub fn with_html_data(
        mut self,
        key: &str,
        value: impl Into<String>,
    ) -> Result<Self, &'static str> {
        self.generated = None;
        self.head = self.head.html_data(key, value)?;
        Ok(self)
    }

    /// Enables CSP-safe pre-first-paint theme/skin/brand hydration (`<script data-nv-theme>`).
    /// Pass `None` to authorize via [`crate::THEME_SCRIPT_CSP`] in `script-src`, or `Some(nonce)`
    /// with a fresh >= 128-bit base64 CSP nonce.
    pub fn with_theme_hydration(mut self, nonce: Option<&str>) -> Result<Self, &'static str> {
        self.generated = None;
        self.head = self.head.hydrate_theme(nonce)?;
        Ok(self)
    }
}
