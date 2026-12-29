//! Site configuration and top-bar navigation sections for `nativeview-docs`.

mod options;

pub use options::{DocsBranding, DocsShellConfig, DocsShellOptions};

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use nativeview_mdx::{CodeHighlighter, NavNode, normalize_route};
use nativeview_view::View;

use crate::locale::DocsLocaleConfig;
use crate::registry::{DocsComponentContext, DocsComponentRegistry};
use crate::route::DocsRoute;
use crate::scroll_spy::DEFAULT_COPY_RESET_MS;
use crate::search_provider::AsyncSearchProvider;
use crate::state::DocsStateHandle;

/// Top-level documentation section displayed in the sticky navbar tab bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsNavSection {
    /// Stable identifier used for keys and `test_id` attributes.
    pub id: String,
    /// Human-readable tab label (e.g. `"Guides"`, `"Architecture"`, `"Hosts"`, `"Reference"`).
    pub label: String,
    /// Route prefix that activates this section (e.g. `"/guides"`, `"/architecture"`).
    pub prefix: String,
    /// Target route navigated to when clicking this section tab.
    pub default_route: String,
    /// Optional pill badge displayed next to the label.
    pub badge: Option<String>,
    /// Optional top-level navigation folder slug (e.g. `"modules"`) whose children populate the
    /// sidebar exclusively while this section is active. Folders claimed by a section are hidden
    /// from sections without a `sidebar_root_slug`.
    pub sidebar_root_slug: Option<String>,
    /// Placeholder of an in-place filter input shown above this section's sidebar tree
    /// (`None` hides the input).
    pub sidebar_filter: Option<String>,
    /// When `true`, visiting this section's `default_route` starts with the desktop sidebar
    /// collapsed so hub / overview pages breathe at full width.
    pub collapse_sidebar_on_index: bool,
}

impl DocsNavSection {
    /// Create a new top-bar navigation section.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        prefix: impl Into<String>,
        default_route: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            prefix: normalize_route(&prefix.into()),
            default_route: normalize_route(&default_route.into()),
            badge: None,
            sidebar_root_slug: None,
            sidebar_filter: None,
            collapse_sidebar_on_index: false,
        }
    }

    /// Collapse the desktop sidebar by default when viewing this section's index (`default_route`).
    pub const fn with_collapsed_index_sidebar(mut self, collapsed: bool) -> Self {
        self.collapse_sidebar_on_index = collapsed;
        self
    }

    /// Show an in-place filter input with `placeholder` above this section's sidebar tree.
    pub fn with_sidebar_filter(mut self, placeholder: impl Into<String>) -> Self {
        self.sidebar_filter = Some(placeholder.into());
        self
    }

    /// Attach an optional badge pill (e.g. `"New"` or `"v5"`).
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Scope the left sidebar to the top-level folder matching `slug` whenever this section is
    /// active, and hide that folder from unscoped documentation sections.
    pub fn with_sidebar_root(mut self, slug: impl Into<String>) -> Self {
        self.sidebar_root_slug = crate::non_blank(slug);
        self
    }

    /// Returns `true` when `route` falls under this section's prefix.
    pub fn matches_route(&self, route: &str) -> bool {
        let norm = normalize_route(route);
        if self.prefix == "/" {
            return norm == "/";
        }
        norm == self.prefix
            || norm
                .strip_prefix(&self.prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

/// Top-level configuration for a documentation site rendered by `nativeview-docs`.
#[derive(Clone)]
pub struct DocsSiteConfig {
    /// Display title rendered in the navbar and HTML `<title>`.
    pub site_title: String,
    /// Short subtitle or site tagline.
    pub site_tagline: String,
    /// Compact brand mark glyph or monogram rendered beside `site_title`.
    pub brand_mark: String,
    /// Optional GitHub repository URL for the navbar icon/link.
    pub github_repo_url: Option<String>,
    /// Optional base URL for "Edit this page on GitHub" links (joined with `page.source_path`).
    pub edit_base_url: Option<String>,
    /// Optional per-`source_path` explicit "Edit this page" URLs for colocated docs living outside
    /// `edit_base_url` (for example `packages/modules/<cap>/docs/*.mdx`).
    pub edit_url_overrides: BTreeMap<String, String>,
    /// Optional deployment base path (e.g. `""` or `"/nativeview"`).
    pub base_path: String,
    /// Optional route prefix under which compiled MDX docs pages live (e.g. `""` for standalone
    /// docs sites, or `"/docs"` when mounted alongside a `/` landing page and `/examples` gallery).
    pub docs_prefix: String,
    /// Fallback scheme when the host's `nativeview-system-env` reports no color scheme (the site
    /// otherwise follows the OS appearance).
    pub default_dark: bool,
    /// Duration (ms) before `"✓ Copied"` feedback auto-resets to `"Copy"`.
    pub copy_reset_ms: u32,
    /// Shared host handle bound to the mounted reactive [`DocsState`](crate::DocsState).
    pub state_handle: DocsStateHandle,
    /// Top-bar section switcher tabs (e.g. `Docs`, `Examples`, `Benchmarks`).
    pub sections: Vec<DocsNavSection>,
    /// Optional pluggable syntax highlighter overriding `limn-hl` across fenced code blocks,
    /// `LiveDemo` code tabs, and API signature boxes.
    pub code_highlighter: Option<Arc<dyn CodeHighlighter>>,
    /// Cargo package of the site's native app (`cargo nv run -p <package>`); when set, the
    /// workbench lists its native run commands.
    pub native_package: Option<String>,
    /// Public origin of the deployed site (`https://example.org`); when set, pages offer a QR
    /// code and Companion handoff opening their public URL on another device.
    pub site_url: Option<String>,
    /// Optional internal route (e.g. `"/download"`) or external URL for downloading the Native View
    /// Companion Shell (defaults to `<github_repo_url>/releases` when unset).
    pub companion_download_url: Option<String>,
    /// Additional same-origin URLs whose `/assets/...` image links rewrite to local base-path assets.
    pub asset_origins: Vec<String>,
    /// User-registered custom MDX component renderers invoked by [`crate::DocsMarkdownHost`].
    pub custom_components: Arc<DocsComponentRegistry>,
    /// Configured human language locales (`en`, `de`, …). Empty for single-locale sites.
    pub locales: Vec<DocsLocaleConfig>,
    /// Default human locale code (defaults to the first entry in [`Self::locales`] or `"en"`).
    pub default_locale: Option<String>,
    /// Whether the default locale also carries a `/<locale>` URL prefix (default `false`).
    pub prefix_default_locale: bool,
    /// Pluggable async entity search providers queried alongside full-text and API search.
    pub search_providers: Vec<Arc<dyn AsyncSearchProvider>>,
    /// White-label branding and chrome overrides for embedded and standalone docs.
    pub branding: DocsBranding,
    /// Debounce delay in milliseconds before dispatching asynchronous search providers (`0` dispatches
    /// immediately without timer delay).
    pub async_search_debounce_ms: u32,
}

impl fmt::Debug for DocsSiteConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocsSiteConfig")
            .field("site_title", &self.site_title).field("site_tagline", &self.site_tagline)
            .field("brand_mark", &self.brand_mark).field("github_repo_url", &self.github_repo_url)
            .field("edit_base_url", &self.edit_base_url).field("edit_url_overrides", &self.edit_url_overrides)
            .field("base_path", &self.base_path).field("docs_prefix", &self.docs_prefix)
            .field("default_dark", &self.default_dark).field("copy_reset_ms", &self.copy_reset_ms)
            .field("state_handle", &self.state_handle).field("sections", &self.sections)
            .field("code_highlighter", &self.code_highlighter.as_ref().map(|_| "<CodeHighlighter>"))
            .field("native_package", &self.native_package).field("site_url", &self.site_url)
            .field("companion_download_url", &self.companion_download_url)
            .field("asset_origins", &self.asset_origins).field("custom_components", &self.custom_components)
            .field("locales", &self.locales).field("default_locale", &self.default_locale)
            .field("prefix_default_locale", &self.prefix_default_locale)
            .field("search_providers", &self.search_providers.len())
            .field("branding", &self.branding)
            .field("async_search_debounce_ms", &self.async_search_debounce_ms)
            .finish()
    }
}

impl PartialEq for DocsSiteConfig {
    fn eq(&self, other: &Self) -> bool {
        let same_hl = match (&self.code_highlighter, &other.code_highlighter) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.site_title == other.site_title && self.site_tagline == other.site_tagline
            && self.brand_mark == other.brand_mark && self.github_repo_url == other.github_repo_url
            && self.edit_base_url == other.edit_base_url && self.edit_url_overrides == other.edit_url_overrides
            && self.base_path == other.base_path && self.docs_prefix == other.docs_prefix
            && self.default_dark == other.default_dark && self.copy_reset_ms == other.copy_reset_ms
            && self.state_handle == other.state_handle && self.sections == other.sections
            && self.native_package == other.native_package && self.site_url == other.site_url
            && self.companion_download_url == other.companion_download_url
            && self.asset_origins == other.asset_origins
            && Arc::ptr_eq(&self.custom_components, &other.custom_components)
            && self.locales == other.locales && self.default_locale == other.default_locale
            && self.prefix_default_locale == other.prefix_default_locale
            && self.search_providers.len() == other.search_providers.len()
            && self.search_providers.iter().zip(&other.search_providers).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.branding == other.branding
            && self.async_search_debounce_ms == other.async_search_debounce_ms
            && same_hl
    }
}

impl Eq for DocsSiteConfig {}

impl Default for DocsSiteConfig {
    fn default() -> Self {
        Self {
            site_title: "Documentation".to_string(), site_tagline: String::new(),
            brand_mark: String::new(), github_repo_url: None, edit_base_url: None,
            edit_url_overrides: BTreeMap::new(), base_path: String::new(), docs_prefix: String::new(),
            default_dark: true, copy_reset_ms: DEFAULT_COPY_RESET_MS, state_handle: DocsStateHandle::default(),
            sections: Vec::new(), code_highlighter: None, native_package: None, site_url: None,
            companion_download_url: None, asset_origins: Vec::new(),
            custom_components: Arc::new(DocsComponentRegistry::new()),
            locales: Vec::new(), default_locale: None, prefix_default_locale: false,
            search_providers: Vec::new(), branding: DocsBranding::standalone(),
            async_search_debounce_ms: 0,
        }
    }
}

impl DocsSiteConfig {
    /// Create a new dark-first site configuration with the given title.
    pub fn new(site_title: impl Into<String>) -> Self {
        Self {
            site_title: site_title.into(),
            ..Self::default()
        }
    }

    /// Sets the short site tagline.
    pub fn with_tagline(mut self, tagline: impl Into<String>) -> Self {
        self.site_tagline = tagline.into();
        self
    }

    /// Sets the compact brand monogram or glyph shown beside the site title.
    pub fn with_brand_mark(mut self, mark: impl Into<String>) -> Self {
        self.brand_mark = mark.into();
        self
    }

    /// Sets the Cargo package of the site's native app for the workbench run commands.
    pub fn with_native_package(mut self, package: impl Into<String>) -> Self {
        self.native_package = crate::non_blank(package);
        self
    }

    /// Sets the public origin of the deployed site (see [`Self::public_url`]).
    pub fn with_site_url(mut self, url: impl Into<String>) -> Self {
        let s = url.into();
        let s = s.trim().trim_end_matches('/');
        self.site_url = (!s.is_empty()).then(|| s.to_owned());
        self
    }

    /// Sets the Companion download page route (e.g. `"/download"`) or external URL.
    pub fn with_companion_download_url(mut self, url: impl Into<String>) -> Self {
        let s = url.into();
        let trimmed = s.trim();
        self.companion_download_url = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self
    }

    /// Resolved href for downloading the Native View Companion Shell: explicit
    /// [`Self::companion_download_url`], or `<github_repo_url>/releases` when configured.
    pub fn companion_download_href(&self) -> Option<String> {
        if let Some(url) = &self.companion_download_url {
            return Some(self.resolve_href(url));
        }
        self.github_repo_url
            .as_ref()
            .map(|repo| format!("{}/releases", repo.trim_end_matches('/')))
    }

    /// Absolute public URL of `route` on the deployed site (`None` without [`Self::site_url`]).
    pub fn public_url(&self, route: &str) -> Option<String> {
        self.site_url.as_ref().map(|origin| format!("{origin}{}", self.resolve_href(route)))
    }

    /// Sets the optional GitHub repository URL shown in the navbar.
    pub fn with_github_repo(mut self, url: impl Into<String>) -> Self {
        self.github_repo_url = crate::non_blank(url);
        self
    }

    /// Sets the optional base URL for "Edit this page" footer links.
    pub fn with_edit_base_url(mut self, url: impl Into<String>) -> Self {
        self.edit_base_url = crate::non_blank(url);
        self
    }

    /// Registers explicit "Edit this page" URLs for colocated source files mapped from virtual
    /// `source_path` (e.g. `"modules/camera/index.mdx"`) to repository-relative path
    /// (e.g. `"packages/modules/camera/docs/index.mdx"`), joined under `repo_edit_base`
    /// (e.g. `"https://github.com/org/repo/edit/main"`).
    pub fn with_edit_repo_paths<'a>(
        mut self,
        repo_edit_base: &str,
        pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        let base = repo_edit_base.trim().trim_end_matches('/');
        if !base.is_empty() {
            for (source_path, repo_path) in pairs {
                let key = source_path.trim_start_matches('/').to_string();
                let rel = repo_path.trim_start_matches('/');
                if !key.is_empty() && !rel.is_empty() {
                    self.edit_url_overrides.insert(key, format!("{base}/{rel}"));
                }
            }
        }
        self
    }

    /// Sets the deployment base path prefix (e.g. `"/nativeview"`).
    pub fn with_base_path(mut self, base_path: impl Into<String>) -> Self {
        self.base_path = normalize_base_path(&base_path.into());
        self
    }

    /// Mount compiled MDX documentation pages under a sub-path prefix (e.g. `"/docs"`).
    ///
    /// Leave empty (`""`, the default) for standalone docs sites rooted at `"/"`.
    pub fn with_docs_prefix(mut self, docs_prefix: impl Into<String>) -> Self {
        self.docs_prefix = normalize_base_path(&docs_prefix.into());
        self
    }

    /// Sets the fallback scheme when the host reports no OS color scheme.
    pub fn with_default_dark(mut self, default_dark: bool) -> Self {
        self.default_dark = default_dark;
        self
    }

    /// Sets the delay in milliseconds before `"Copied"` button feedback resets.
    pub fn with_copy_reset_ms(mut self, ms: u32) -> Self {
        self.copy_reset_ms = ms;
        self
    }

    /// Attaches a caller-owned [`DocsStateHandle`] to bind when mounted.
    pub fn with_state_handle(mut self, state_handle: DocsStateHandle) -> Self {
        self.state_handle = state_handle;
        self
    }

    /// Replaces the top-bar navigation sections list.
    pub fn with_sections(mut self, sections: Vec<DocsNavSection>) -> Self {
        self.sections = sections;
        self
    }

    /// Appends a single top-bar navigation section.
    pub fn add_section(mut self, section: DocsNavSection) -> Self {
        self.sections.push(section);
        self
    }

    /// Attaches a pluggable [`CodeHighlighter`] overriding `limn-hl` across fenced code blocks,
    /// `LiveDemo` code tabs, and API signatures rendered inside [`crate::DocsShell`].
    pub fn with_code_highlighter(mut self, highlighter: impl CodeHighlighter + 'static) -> Self {
        self.code_highlighter = Some(Arc::new(highlighter));
        self
    }

    /// Attaches a shared [`CodeHighlighter`] overriding `limn-hl` across [`crate::DocsShell`].
    pub fn with_shared_code_highlighter(mut self, highlighter: Arc<dyn CodeHighlighter>) -> Self {
        self.code_highlighter = Some(highlighter);
        self
    }

    /// Registers an additional same-origin URL whose `/assets/...` paths rewrite to local assets.
    pub fn with_asset_origin(mut self, origin: impl Into<String>) -> Self {
        let s = origin.into();
        let trimmed = s.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            self.asset_origins.push(trimmed.to_owned());
        }
        self
    }

    /// Attaches a custom MDX component renderer registry invoked by [`crate::DocsMarkdownHost`].
    pub fn with_custom_components(mut self, registry: Arc<DocsComponentRegistry>) -> Self {
        self.custom_components = registry;
        self
    }

    /// Registers one custom MDX component renderer directly on this configuration.
    pub fn with_custom_component<V, F>(mut self, name: impl Into<String>, render: F) -> Self
    where
        V: View + 'static,
        F: Fn(&DocsComponentContext<'_>) -> V + Send + Sync + 'static,
    {
        Arc::make_mut(&mut self.custom_components).register_fn(name, render);
        self
    }

    /// Applies white-label [`DocsBranding`] overrides (home route, companion handoff visibility).
    pub fn with_branding(mut self, branding: DocsBranding) -> Self {
        self.branding = branding;
        self
    }

    /// Overrides the navbar brand link destination route (defaults to `"/"`).
    pub fn with_brand_home_route(mut self, route: impl Into<DocsRoute>) -> Self {
        self.branding.home_route = Some(route.into());
        self
    }

    /// Enables or disables the workbench Companion app handoff section.
    pub const fn with_companion_handoff(mut self, show: bool) -> Self {
        self.branding.show_companion_handoff = show;
        self
    }

    /// Configures debounce delay (in milliseconds) before dispatching async entity search providers.
    pub const fn with_async_search_debounce_ms(mut self, ms: u32) -> Self {
        self.async_search_debounce_ms = ms;
        self
    }

    /// Build the "Edit this page" URL for a compiled page's `source_path`, if configured.
    ///
    /// Checks [`Self::edit_url_overrides`] first so colocated module docs resolve straight to
    /// their repository source file, falling back to [`Self::edit_base_url`].
    pub fn edit_url_for(&self, source_path: &str) -> Option<String> {
        let rel = source_path.trim_start_matches('/');
        if rel.is_empty() {
            return None;
        }
        if let Some(override_url) = self.edit_url_overrides.get(rel) {
            return Some(override_url.clone());
        }
        let base = self.edit_base_url.as_deref()?.trim_end_matches('/');
        if base.is_empty() {
            return None;
        }
        Some(format!("{base}/{rel}"))
    }

    /// Map a compiled MDX content route (e.g. `"/"` or `"/guides/ui-components"`) to its
    /// public application [`DocsRoute`] under [`Self::docs_prefix`].
    ///
    /// Idempotent when `content_route` already starts with `docs_prefix`.
    pub fn docs_route_for_content(&self, content_route: &str) -> DocsRoute {
        let norm = normalize_route(content_route);
        if self.docs_prefix.is_empty() {
            return DocsRoute(norm);
        }
        if norm == "/" {
            return DocsRoute(self.docs_prefix.clone());
        }
        if norm == self.docs_prefix
            || norm
                .strip_prefix(&self.docs_prefix)
                .is_some_and(|rest| rest.starts_with('/'))
        {
            return DocsRoute(norm);
        }
        DocsRoute(format!("{}{}", self.docs_prefix, norm))
    }

    /// Strip [`Self::docs_prefix`] from a public application route to recover the compiled
    /// MDX content route (e.g. `"/docs"` -> `Some("/")`, `"/docs/guides/x"` -> `Some("/guides/x")`).
    ///
    /// Returns `None` when `docs_prefix` is non-empty and `app_route` lies outside the docs prefix
    /// (such as `"/"` or `"/examples"`).
    pub fn content_route_for(&self, app_route: &str) -> Option<String> {
        let norm = normalize_route(app_route);
        if self.docs_prefix.is_empty() {
            return Some(norm);
        }
        if norm == self.docs_prefix {
            return Some("/".to_string());
        }
        norm.strip_prefix(&self.docs_prefix)
            .filter(|rest| rest.starts_with('/'))
            .map(str::to_string)
    }

    /// Resolve a compiled MDX content route (plus optional `#anchor`) to a full `href`
    /// combining `base_path` and `docs_prefix`.
    pub fn resolve_docs_href(&self, content_route_or_url: &str) -> String {
        let trimmed = content_route_or_url.trim();
        if trimmed.is_empty() {
            return self.resolve_href(self.docs_route_for_content("/").as_str());
        }
        if trimmed.starts_with('#')
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("mailto:")
        {
            return trimmed.to_string();
        }
        let (path_part, anchor) = match trimmed.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (trimmed, None),
        };
        let app_route = self.docs_route_for_content(path_part);
        let joined = self.resolve_href(app_route.as_str());
        match anchor {
            Some(a) if !a.is_empty() => format!("{joined}#{a}"),
            _ => joined,
        }
    }

    /// Resolve a static asset path (e.g. `"/assets/docs/bento/camera-dark.png"`) against
    /// [`Self::base_path`], preserving file extensions and query strings while passing absolute
    /// URLs (`http://`, `https://`, `asset://`, `data:`, `//`) through unchanged.
    #[must_use]
    pub fn resolve_asset_href(&self, asset_path: &str) -> String {
        let trimmed = asset_path.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("data:")
            || trimmed.starts_with("//")
            || trimmed.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("asset://"))
        {
            return trimmed.to_owned();
        }
        let rel = if trimmed.starts_with('/') {
            trimmed.to_owned()
        } else {
            format!("/{trimmed}")
        };
        let base = normalize_base_path(&self.base_path);
        if base.is_empty()
            || rel == base
            || rel
                .strip_prefix(&base)
                .is_some_and(|rest| matches!(rest.as_bytes().first(), Some(b'/' | b'?' | b'#')))
        {
            return rel;
        }
        format!("{base}{rel}")
    }

    /// Resolve a site-internal route (and optional `#anchor`) against `base_path` for SSR `href`.
    pub fn resolve_href(&self, route_or_url: &str) -> String {
        let trimmed = route_or_url.trim();
        if trimmed.is_empty() {
            return if self.base_path.is_empty() {
                "/".to_string()
            } else {
                format!("{}/", self.base_path)
            };
        }
        if trimmed.starts_with('#')
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("mailto:")
        {
            return trimmed.to_string();
        }
        let (path_part, anchor) = match trimmed.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (trimmed, None),
        };
        let norm = normalize_route(path_part);
        let base = normalize_base_path(&self.base_path);
        let joined = if base.is_empty() {
            norm
        } else if norm == "/" {
            format!("{base}/")
        } else {
            format!("{base}{norm}")
        };
        match anchor {
            Some(a) if !a.is_empty() => format!("{joined}#{a}"),
            _ => joined,
        }
    }

    fn unlocalized_public_route(&self, route: &str) -> String {
        if self.locales.is_empty() { return normalize_route(route); }
        match self.unlocalized_content_route(route) {
            Some(unloc) => self.docs_route_for_content(&unloc).0,
            None => normalize_route(route),
        }
    }

    /// Return the most specific matching top-bar section for `route` (stripping any configured
    /// locale prefix under `docs_prefix` so `/docs/de/modules` matches `/docs/modules`).
    pub fn active_section_for(&self, route: &str) -> Option<&DocsNavSection> {
        let norm = self.unlocalized_public_route(route);
        self.sections.iter().filter(|s| s.matches_route(&norm)).max_by_key(|s| s.prefix.len())
    }

    /// Returns `true` when `route` defaults to a collapsed desktop sidebar (e.g. a hub index).
    pub fn sidebar_collapsed_by_default(&self, route: &str) -> bool {
        let norm = self.unlocalized_public_route(route);
        self.active_section_for(&norm)
            .is_some_and(|s| s.collapse_sidebar_on_index && norm == s.default_route)
    }

    /// Filter or scope top-level sidebar `nav_items` for the active section's `sidebar_root_slug`.
    ///
    /// - When `root_slug` is `Some(slug)`, returns the matching top-level folder's children
    ///   (preceded by an `"All <Title>"` overview link if the folder has an `index_route`).
    /// - When `root_slug` is `None`, omits any top-level folder claimed by another section's
    ///   `sidebar_root_slug`.
    pub fn scoped_sidebar_items(&self, nav_items: &[NavNode], root_slug: Option<&str>) -> Vec<NavNode> {
        if let Some(target_slug) = root_slug {
            for node in nav_items {
                if let NavNode::Folder { slug, index_route, children, .. } = node
                    && slug == target_slug
                {
                    let mut scoped = Vec::with_capacity(children.len() + 1);
                    if let Some(route) = index_route {
                        scoped.push(NavNode::Page {
                            title: "Overview".to_owned(), route: route.clone(),
                            badge: None, icon: None,
                        });
                    }
                    scoped.extend(children.iter().cloned());
                    return scoped;
                }
            }
        }
        let claimed: Vec<&str> = self.sections.iter().filter_map(|s| s.sidebar_root_slug.as_deref()).collect();
        nav_items
            .iter()
            .filter(|node| match node {
                NavNode::Folder { slug, .. } => !claimed.contains(&slug.as_str()),
                _ => true,
            })
            .cloned()
            .collect()
    }
}

/// Normalize a deployment base path (`""` for root, or `"/docs"` with no trailing slash).
pub use nativeview_router::web::normalize_base_path;

#[cfg(test)]
mod tests;
