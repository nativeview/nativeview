//! Responsive viewport geometry and search-index provenance metadata for `nativeview-docs`.

/// Viewport width threshold (pt) below which the sidebar collapses into a slide-over drawer.
pub const MOBILE_BREAKPOINT_PT: f32 = 960.0;

/// Viewport width threshold (pt) below which the sticky right "On This Page" TOC hides.
pub const TOC_BREAKPOINT_PT: f32 = 1200.0;

/// Provenance of the active [`nativeview_mdx::SearchIndex`] backing `⌘K` search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchIndexSource {
    /// Compiled directly into the [`nativeview_mdx::CompiledSite`] bundle.
    #[default]
    Embedded,
    /// Decoded asynchronously from a fetched `search.nv-idx` binary payload.
    BinaryFetched,
    /// Supplied programmatically via [`crate::DocsAppState::replace_search_index`].
    Custom,
}

impl SearchIndexSource {
    /// Returns the diagnostic attribute string (`"embedded"`, `"binary-fetched"`, or `"custom"`).
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::BinaryFetched => "binary-fetched",
            Self::Custom => "custom",
        }
    }
}

/// Logical viewport dimensions driving the responsive 3-column Fumadocs shell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocsViewport {
    /// Logical viewport width in points.
    pub width: f32,
    /// Logical viewport height in points.
    pub height: f32,
}

impl Default for DocsViewport {
    fn default() -> Self {
        Self::desktop_default()
    }
}

impl DocsViewport {
    /// Creates a viewport with explicit logical `width` and `height` in points.
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Standard desktop viewport preset (`1280 × 800 pt`).
    pub const fn desktop_default() -> Self {
        Self {
            width: 1280.0,
            height: 800.0,
        }
    }

    /// Standard mobile viewport preset (`390 × 844 pt`).
    pub const fn mobile_default() -> Self {
        Self {
            width: 390.0,
            height: 844.0,
        }
    }

    /// True when the viewport collapses the left sidebar into a mobile drawer (`< 960pt`).
    pub fn is_mobile(&self) -> bool {
        self.width < MOBILE_BREAKPOINT_PT
    }

    /// True when the sticky right "On This Page" TOC should render (`>= 1200pt`).
    pub fn show_toc(&self) -> bool {
        self.width >= TOC_BREAKPOINT_PT
    }

    /// Diagnostic label emitted on the root node as `"viewport-mode"`.
    pub fn mode_label(&self) -> &'static str {
        if self.is_mobile() {
            "mobile"
        } else if self.show_toc() {
            "desktop"
        } else {
            "tablet"
        }
    }
}
