//! Optional ambient [`MarkdownHostContext`] extension seam allowing host frameworks (such as
//! `nativeview-docs`) to supply link/image resolution, scroll-spy heading tracking, API inline
//! code popovers, clipboard copy state, tab group persistence, and live demo blocks without
//! coupling `nativeview-markdown` to any shell crate.

use std::fmt;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_island::IslandTrigger;
use nativeview_mdx::{Block, CodeHighlighter, ComponentNode, is_safe_url};
use nativeview_reactive::{provide_context, try_use_context};
use nativeview_view::{AnyView, Prop};

/// Link resolution result returned by [`MarkdownHost::resolve_link`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMarkdownLink {
    /// Final href attribute emitted for browser/platform link semantics.
    pub href: String,
    /// When `true`, emits `data-nv-hard-nav="true"` so external/non-SPA links keep native
    /// browser navigation instead of SPA click interception.
    pub is_hard_nav: bool,
    /// Optional stable `test_id` attached to inline link nodes (e.g. `docs-inline-link-<slug>`).
    pub test_id: Option<String>,
}

impl ResolvedMarkdownLink {
    /// Default external/passthrough link resolution (`is_hard_nav = true`, `test_id = None`).
    #[must_use]
    pub fn external(href: String) -> Self {
        Self {
            href,
            is_hard_nav: true,
            test_id: None,
        }
    }
}

/// Image resolution result returned by [`MarkdownHost::resolve_image`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMarkdownImage {
    /// Resolved URL for single-variant images.
    pub url: String,
    /// Optional `(dark_url, light_url)` pair for appearance-reactive images (e.g. themed SVGs).
    pub themed_pair: Option<(String, String)>,
}

impl ResolvedMarkdownImage {
    /// Single-variant resolved image URL.
    #[must_use]
    pub fn single(url: String) -> Self {
        Self {
            url,
            themed_pair: None,
        }
    }

    /// Appearance-reactive `(dark_url, light_url)` pair with a fallback default `url`.
    #[must_use]
    pub fn themed(url: String, dark_url: String, light_url: String) -> Self {
        Self {
            url,
            themed_pair: Some((dark_url, light_url)),
        }
    }
}

/// Clickable range of a code block's source returned by [`MarkdownHost::code_references`]
/// (e.g. an identifier naming a documented API item).
#[derive(Clone)]
pub struct CodeReference {
    /// Byte range in the code block's source.
    pub range: Range<usize>,
    /// Wraps the range's syntax-colored token views in the host's link (and hover) chrome. The
    /// wrapper must not change the token's box, so code layout stays identical.
    pub wrap: Rc<dyn Fn(AnyView) -> AnyView>,
}

impl fmt::Debug for CodeReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeReference")
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

/// Test-id prefix used when no [`MarkdownHost`] overrides [`MarkdownHost::test_id_prefix`].
pub const DEFAULT_TEST_ID_PREFIX: &str = "md";

/// Host integration trait implemented by frameworks embedding `nativeview-markdown`.
///
/// Every method has a standalone no-op/passthrough default so hosts only override the hooks they
/// need.
pub trait MarkdownHost: 'static {
    /// Prefix of every stable `test_id` / `data-<prefix>-heading-id` attribute emitted by
    /// Markdown renderers (`"<prefix>-heading-<id>"`, `"<prefix>-code-block-<key>"`, ...).
    fn test_id_prefix(&self) -> &'static str {
        DEFAULT_TEST_ID_PREFIX
    }

    /// Font weight used for bold runs and headings (`700` by default; docs hosts use `600`).
    fn bold_weight(&self) -> u16 {
        700
    }

    /// Resolves a raw Markdown link URL into an emitted href, hard-nav flag, and optional test id.
    fn resolve_link(&self, raw_href: &str) -> ResolvedMarkdownLink {
        ResolvedMarkdownLink::external(raw_href.to_owned())
    }

    /// Handles a link press for `raw_href`. Returns `true` if handled internally by the host.
    fn on_link(&self, _raw_href: &str) -> bool {
        false
    }

    /// Handles a heading anchor (`#id`) press. Returns `true` if handled internally by the host.
    fn on_anchor(&self, _anchor_id: &str) -> bool {
        false
    }

    /// Reports the vertical surface-space layout offset of a ToC heading (`H2`/`H3`).
    fn on_heading_layout(&self, _heading_id: &str, _y: f32) {}

    /// Resolves an image URL (e.g. applying a site `base_path` or themed dark/light SVG pair).
    fn resolve_image(&self, raw_url: &str) -> ResolvedMarkdownImage {
        ResolvedMarkdownImage::single(raw_url.trim().to_owned())
    }

    /// Optional custom inline-code renderer (e.g. API symbol cross-reference popover links).
    /// Returning `None` keeps the default inline code run. A returned view replaces that run
    /// inside the paragraph text: build it from inline runs (`Text`, inline `Node`s); overlays it
    /// opens (`HoverCard`, `Tooltip`: `nv.overlay` is out of flow) stay out of the text.
    fn render_inline_code(&self, _code: &str, _font_size: Prop<u32>) -> Option<AnyView> {
        None
    }

    /// Clickable references in a code block (`lang`, highlighted source `code`), sorted and
    /// non-overlapping, e.g. identifiers linked to API docs. Empty keeps every token plain.
    fn code_references(&self, _lang: Option<&str>, _code: &str) -> Vec<CodeReference> {
        Vec::new()
    }

    /// Reactive revision of the data [`Self::render_inline_code`] and
    /// [`Self::code_references`] resolve against (e.g. an API index loaded after mount).
    /// Paragraphs with inline code and code blocks read it and re-render when it changes.
    fn inline_code_revision(&self) -> u64 {
        0
    }

    /// Returns whether code block `key` is currently marked copied (`None` uses local block state).
    fn is_code_copied(&self, _key: &str) -> Option<bool> {
        None
    }

    /// Handles copying `code` for block `key`. Returns `true` if handled by the host.
    fn copy_code(&self, _key: &str, _code: &str) -> bool {
        false
    }

    /// Reads the active tab label for `group` (`None` falls back to local tab state).
    fn active_tab(&self, _group: &str, _fallback: &str) -> Option<String> {
        None
    }

    /// Updates the active tab label for `group`. Returns `true` if stored by the host.
    fn set_active_tab(&self, _group: &str, _next: String) -> bool {
        false
    }

    /// Optional renderer for `:::demo` / `<LiveDemo />` blocks.
    #[allow(clippy::too_many_arguments)]
    fn render_demo(
        &self,
        _id: String,
        _hydrate: IslandTrigger,
        _height: Option<u32>,
        _title: Option<String>,
        _code_override: Option<String>,
        _fallback_blocks: Vec<Block>,
        _scope_key: String,
    ) -> Option<AnyView> {
        None
    }

    /// Optional host-level fallback [`CodeHighlighter`] when no enclosing `MarkdownCallbacks` or
    /// `AmbientCodeHighlighter` is present.
    fn code_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        None
    }

    /// Optional renderer for host-defined block MDX components not handled natively by
    /// `nativeview-markdown` (e.g. `<ModuleBento />`).
    fn render_component(&self, _comp: &ComponentNode, _scope_key: &str) -> Option<AnyView> {
        None
    }

    /// Optional vector icon for the code-block copy action (`copied == true` renders a check).
    fn code_copy_icon(&self, _copied: bool) -> Option<AnyView> {
        None
    }

    /// Optional vector icon for heading anchor links (`#` text fallback when `None`).
    fn heading_anchor_icon(&self) -> Option<AnyView> {
        None
    }
}

/// Cloneable ambient handle wrapping a [`MarkdownHost`] implementation, provided via
/// [`provide_markdown_host_context`] and read via [`try_use_markdown_host_context`].
#[derive(Clone)]
pub struct MarkdownHostContext {
    inner: Rc<dyn MarkdownHost>,
}

impl fmt::Debug for MarkdownHostContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MarkdownHostContext")
            .finish_non_exhaustive()
    }
}

impl MarkdownHostContext {
    /// Wraps a [`MarkdownHost`] implementation in a shareable context handle.
    #[must_use]
    pub fn new(host: impl MarkdownHost) -> Self {
        Self {
            inner: Rc::new(host),
        }
    }

    /// Stable test-id prefix of this host.
    #[inline]
    pub fn test_id_prefix(&self) -> &'static str {
        self.inner.test_id_prefix()
    }

    /// Reactive revision of inline-code override inputs.
    #[inline]
    pub fn inline_code_revision(&self) -> u64 {
        self.inner.inline_code_revision()
    }

    /// Font weight used for bold runs and headings (`700` by default).
    #[inline]
    pub fn bold_weight(&self) -> u16 {
        self.inner.bold_weight()
    }

    /// Optional vector icon for the code-block copy action.
    #[inline]
    pub fn code_copy_icon(&self, copied: bool) -> Option<AnyView> {
        self.inner.code_copy_icon(copied)
    }

    /// Optional vector icon for heading anchor links.
    #[inline]
    pub fn heading_anchor_icon(&self) -> Option<AnyView> {
        self.inner.heading_anchor_icon()
    }

    /// Resolves a raw Markdown link URL.
    #[inline]
    pub fn resolve_link(&self, raw_href: &str) -> ResolvedMarkdownLink {
        self.inner.resolve_link(raw_href)
    }

    /// Dispatches a link press; returns `true` when handled by the host.
    #[inline]
    pub fn on_link(&self, raw_href: &str) -> bool {
        self.inner.on_link(raw_href)
    }

    /// Dispatches a heading anchor press; returns `true` when handled by the host.
    #[inline]
    pub fn on_anchor(&self, anchor_id: &str) -> bool {
        self.inner.on_anchor(anchor_id)
    }

    /// Reports a heading's layout Y coordinate for scroll-spy tracking.
    #[inline]
    pub fn on_heading_layout(&self, heading_id: &str, y: f32) {
        self.inner.on_heading_layout(heading_id, y);
    }

    /// Resolves a Markdown image URL.
    #[inline]
    pub fn resolve_image(&self, raw_url: &str) -> ResolvedMarkdownImage {
        self.inner.resolve_image(raw_url)
    }

    /// Optional host override for inline code spans.
    #[inline]
    pub fn render_inline_code(&self, code: &str, font_size: Prop<u32>) -> Option<AnyView> {
        self.inner.render_inline_code(code, font_size)
    }

    /// Clickable references of a code block (see [`MarkdownHost::code_references`]).
    #[inline]
    pub fn code_references(&self, lang: Option<&str>, code: &str) -> Vec<CodeReference> {
        self.inner.code_references(lang, code)
    }

    /// Optional host-tracked copied state for code block `key`.
    #[inline]
    pub fn is_code_copied(&self, key: &str) -> Option<bool> {
        self.inner.is_code_copied(key)
    }

    /// Dispatches a code-block copy request; returns `true` when handled by the host.
    #[inline]
    pub fn copy_code(&self, key: &str, code: &str) -> bool {
        self.inner.copy_code(key, code)
    }

    /// Optional host-tracked active tab label for `group`.
    #[inline]
    pub fn active_tab(&self, group: &str, fallback: &str) -> Option<String> {
        self.inner.active_tab(group, fallback)
    }

    /// Dispatches a tab selection change; returns `true` when persisted by the host.
    #[inline]
    pub fn set_active_tab(&self, group: &str, next: String) -> bool {
        self.inner.set_active_tab(group, next)
    }

    /// Optional host renderer for `:::demo` / `<LiveDemo />` blocks.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn render_demo(
        &self,
        id: String,
        hydrate: IslandTrigger,
        height: Option<u32>,
        title: Option<String>,
        code_override: Option<String>,
        fallback_blocks: Vec<Block>,
        scope_key: String,
    ) -> Option<AnyView> {
        self.inner.render_demo(
            id,
            hydrate,
            height,
            title,
            code_override,
            fallback_blocks,
            scope_key,
        )
    }

    /// Optional host-level fallback [`CodeHighlighter`].
    #[inline]
    pub fn code_highlighter(&self) -> Option<Arc<dyn CodeHighlighter>> {
        self.inner.code_highlighter()
    }

    /// Optional host renderer for custom block MDX components.
    #[inline]
    pub fn render_component(&self, comp: &ComponentNode, scope_key: &str) -> Option<AnyView> {
        self.inner.render_component(comp, scope_key)
    }
}

/// Provides a [`MarkdownHostContext`] to descendant Markdown renderers in the current reactive scope.
#[inline]
pub fn provide_markdown_host_context(ctx: MarkdownHostContext) {
    provide_context(ctx);
}

/// Reads the nearest enclosing [`MarkdownHostContext`], if any.
#[must_use]
#[inline]
pub fn try_use_markdown_host_context() -> Option<MarkdownHostContext> {
    try_use_context::<MarkdownHostContext>()
}

/// Test-id prefix of the nearest [`MarkdownHostContext`] (or [`DEFAULT_TEST_ID_PREFIX`]).
#[must_use]
pub(crate) fn test_id_prefix() -> &'static str {
    try_use_markdown_host_context().map_or(DEFAULT_TEST_ID_PREFIX, |h| h.test_id_prefix())
}

/// Resolves `raw_href` through the nearest host (or as an external passthrough), returning `None`
/// when either the raw or the host-rewritten href uses an unsafe scheme (`javascript:`,
/// `vbscript:`, non-raster `data:`), so such targets never become `AriaRole::Link` nodes.
pub(crate) fn resolve_safe_link(
    host: Option<&MarkdownHostContext>,
    raw_href: &str,
) -> Option<ResolvedMarkdownLink> {
    if !is_safe_url(raw_href) {
        return None;
    }
    let resolved = host.map_or_else(
        || ResolvedMarkdownLink::external(raw_href.to_owned()),
        |h| h.resolve_link(raw_href),
    );
    is_safe_url(&resolved.href).then_some(resolved)
}
