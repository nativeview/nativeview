//! Typed `<head>` metadata, `<html>` root attribute, and CSP-safe no-FOUC theme hydration
//! builders on [`SsrPageOptions`], backed directly by [`DocumentHead`].

use crate::{DocumentHead, SsrPageOptions};

/// Typed `<head>` metadata and root `<html>` attribute builder shared by [`SsrPageOptions`] and
/// [`crate::StreamingDocumentOptions`].
pub type HeadMeta = DocumentHead;

impl SsrPageOptions {
    /// Sets `<link rel="canonical" href="...">` (invalidates any cached SSG bytes).
    pub fn with_canonical(mut self, url: impl Into<String>) -> Self {
        self.generated = None;
        self.head = self.head.canonical(url);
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
        self.head = self.head.apple_touch_icon(url);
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
        self.head = self.head.manifest(url);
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
