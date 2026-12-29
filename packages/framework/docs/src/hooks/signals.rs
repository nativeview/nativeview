//! Fine-grained reactive UI projection (`DocsUiSignals`) of [`crate::DocsAppState`].

use nativeview_reactive::FlatStr;
use nativeview_ui::Appearance;
use nativeview_view::ReactiveStore;

/// Fine-grained reactive UI projection of [`crate::DocsAppState`] via `#[derive(ReactiveStore)]`.
///
/// Each field has its own reactive signal/trigger so updating `search_query`, `active_anchor`,
/// `copied_code_key`, or `mobile_drawer_open` notifies strictly its dependent views.
#[derive(ReactiveStore)]
pub struct DocsUiSignals {
    /// Active normalized route path.
    pub route: FlatStr,
    /// Active human locale code (`"en"`, `"de"`, …).
    pub locale: FlatStr,
    /// Whether the `⌘K` search modal is open.
    pub search_open: bool,
    /// Current text entered in the search input.
    pub search_query: FlatStr,
    /// Zero-based selected search hit index.
    pub search_selected: u32,
    /// Whether the mobile slide-over sidebar drawer is open.
    pub mobile_drawer_open: bool,
    /// Whether the desktop left sidebar is collapsed.
    pub sidebar_collapsed: bool,
    /// Monotonic counter bumped whenever a code block is copied.
    pub copied_code_seq: u64,
    /// Monotonic counter bumped whenever an anchor jump is triggered.
    pub anchor_nav_seq: u64,
    /// Monotonic sequence number for declarative scroll requests.
    pub requested_scroll_seq: u32,
    /// Encoded [`nativeview_ui::ThemeMode`] preference byte.
    pub theme_mode_u8: u8,
    /// Sanitized Dynamic Type text scale multiplier.
    pub text_scale: f32,
    /// Encoded [`nativeview_ui::PlatformLook`] byte.
    pub platform_look_u8: u8,
    /// Encoded [`crate::DocsLanguage`] byte.
    pub language_u8: u8,
    /// Whether motion is reduced.
    pub reduced_motion: bool,
    /// Whether the layout inspector overlay is shown.
    pub inspector_open: bool,
    /// Revision counter bumped when an active tab changes.
    pub tabs_rev: u64,
    /// Mirror of [`crate::SidebarDisclosure::rev`]: bumped when a sidebar folder or category
    /// opens or closes or the sidebar filter changes.
    pub sidebar_rev: u64,
    /// Revision counter bumped when the search index is replaced.
    pub search_index_rev: u64,
    /// Revision counter bumped when async entity search hits update.
    pub entity_search_rev: u64,
    /// Whether an async search provider request is currently in flight.
    pub entity_search_loading: bool,
    /// Revision counter bumped when the API reference index is replaced.
    pub api_index_rev: u64,
    /// Revision counter bumped when a remote `*.nv-page` finishes loading.
    pub page_rev: u64,
    /// Revision counter bumped when viewport dimensions change.
    pub viewport_rev: u64,
    /// Active [`nativeview_router::RouteEntry::entry_id`] for scoped `StateSlab` scroll restoration.
    pub history_entry_id: u64,
    /// Last known host color scheme and contrast appearance.
    #[ephemeral]
    pub appearance: Appearance,
    /// Currently active ToC heading anchor slug.
    #[ephemeral]
    pub active_anchor: Option<String>,
    /// Key of the code block currently displaying `"Copied"` feedback.
    #[ephemeral]
    pub copied_code_key: Option<String>,
    /// Target vertical scroll offset for the latest scroll request.
    #[ephemeral]
    pub requested_scroll_y: Option<f32>,
    /// Last error reported by an async search provider for the current query.
    #[ephemeral]
    pub entity_search_error: Option<String>,
}
