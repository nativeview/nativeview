//! Declarative per-screen navigation chrome metadata ([`ScreenChrome`], [`ResolvedScreenChrome`],
//! [`ToolbarItem`], [`SearchableConfig`], [`LargeTitleMode`], [`BackHistoryEntry`]).

use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use nativeview_reactive::{FlatStr, Signal};

/// Title display style for a navigation bar header (SwiftUI `NavigationBarTitleDisplayMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LargeTitleMode {
    /// Inherit from navigation stack position (large at root, inline on pushed details).
    #[default]
    Automatic,
    /// Compact inline title inside the navigation bar.
    Inline,
    /// Expanded large title collapsing into inline on scroll.
    Large,
}

/// Placement slot for a [`ToolbarItem`] inside navigation chrome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ToolbarPlacement {
    /// Leading edge (left in LTR, right in RTL).
    Leading,
    /// Trailing edge (right in LTR, left in RTL).
    #[default]
    Trailing,
    /// Center / principal title area.
    Principal,
    /// Bottom toolbar bar.
    BottomBar,
}

/// Declarative descriptor for one toolbar action button in [`ScreenChrome`].
#[derive(Clone)]
pub struct ToolbarItem {
    /// Stable item identifier.
    pub id: Cow<'static, str>,
    /// Human-readable button label (also used for accessibility).
    pub label: Cow<'static, str>,
    /// Optional icon identifier or symbol name.
    pub icon: Option<Cow<'static, str>>,
    /// Toolbar placement slot.
    pub placement: ToolbarPlacement,
    /// Whether the item is currently enabled.
    pub enabled: bool,
    /// Whether the action represents a destructive operation.
    pub destructive: bool,
    /// Optional badge text (e.g. unread count).
    pub badge: Option<Cow<'static, str>>,
    /// Optional press handler callback.
    pub on_press: Option<Rc<dyn Fn()>>,
}

impl fmt::Debug for ToolbarItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolbarItem")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("icon", &self.icon)
            .field("placement", &self.placement)
            .field("enabled", &self.enabled)
            .field("destructive", &self.destructive)
            .field("badge", &self.badge)
            .field("has_on_press", &self.on_press.is_some())
            .finish()
    }
}

impl PartialEq for ToolbarItem {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.icon == other.icon
            && self.placement == other.placement
            && self.enabled == other.enabled
            && self.destructive == other.destructive
            && self.badge == other.badge
            && match (&self.on_press, &other.on_press) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for ToolbarItem {}

impl ToolbarItem {
    /// Creates an enabled trailing [`ToolbarItem`] with `id` and `label`.
    pub fn new(id: impl Into<Cow<'static, str>>, label: impl Into<Cow<'static, str>>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            placement: ToolbarPlacement::Trailing,
            enabled: true,
            destructive: false,
            badge: None,
            on_press: None,
        }
    }

    /// Sets an icon identifier/symbol name.
    pub fn icon(mut self, icon: impl Into<Cow<'static, str>>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets the [`ToolbarPlacement`].
    #[inline]
    pub const fn placement(mut self, placement: ToolbarPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets whether this item is enabled.
    #[inline]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Marks this item as destructive.
    #[inline]
    pub const fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Attaches a badge label.
    pub fn badge(mut self, badge: impl Into<Cow<'static, str>>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Attaches an activation callback.
    pub fn on_press(mut self, cb: impl Fn() + 'static) -> Self {
        self.on_press = Some(Rc::new(cb));
        self
    }

    /// Invokes `on_press` if enabled and present.
    pub fn trigger(&self) {
        if self.enabled
            && let Some(cb) = &self.on_press
        {
            cb();
        }
    }
}

/// Filter scope option shown inside a `.searchable` navigation header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchScope {
    /// Stable scope identifier.
    pub id: Cow<'static, str>,
    /// Display label.
    pub label: Cow<'static, str>,
}

impl SearchScope {
    /// Creates a search scope with `id` and `label`.
    pub fn new(id: impl Into<Cow<'static, str>>, label: impl Into<Cow<'static, str>>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// Autocomplete suggestion item surfaced by a `.searchable` navigation header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSuggestion {
    /// Stable suggestion identifier.
    pub id: Cow<'static, str>,
    /// Visible label.
    pub label: Cow<'static, str>,
    /// Query text written when the user picks this suggestion.
    pub completion: Cow<'static, str>,
}

impl SearchSuggestion {
    /// Creates a search suggestion with `id`, `label`, and `completion`.
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        label: impl Into<Cow<'static, str>>,
        completion: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            completion: completion.into(),
        }
    }
}

/// Callback invoked when the user submits a `.searchable` navigation header query.
pub type SearchSubmitHandler = Rc<dyn Fn(&str)>;

/// Declarative `.searchable` header metadata (SwiftUI `.searchable` parity).
#[derive(Clone)]
pub struct SearchableConfig {
    /// Reactive search query text signal.
    pub query: Signal<FlatStr>,
    /// Input placeholder text.
    pub placeholder: Cow<'static, str>,
    /// Optional reactive search-field presentation signal.
    pub is_presented: Option<Signal<bool>>,
    /// Filter scopes displayed under the search field.
    pub scopes: Vec<SearchScope>,
    /// Optional reactive selected scope index signal.
    pub active_scope: Option<Signal<u32>>,
    /// Autocomplete suggestions.
    pub suggestions: Vec<SearchSuggestion>,
    /// Optional submit handler invoked with the current query string.
    pub on_submit: Option<SearchSubmitHandler>,
}

impl fmt::Debug for SearchableConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchableConfig")
            .field("placeholder", &self.placeholder)
            .field("scopes", &self.scopes)
            .field("suggestions", &self.suggestions)
            .field("has_on_submit", &self.on_submit.is_some())
            .finish()
    }
}

impl PartialEq for SearchableConfig {
    fn eq(&self, other: &Self) -> bool {
        self.query == other.query
            && self.placeholder == other.placeholder
            && self.is_presented == other.is_presented
            && self.scopes == other.scopes
            && self.active_scope == other.active_scope
            && self.suggestions == other.suggestions
            && match (&self.on_submit, &other.on_submit) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for SearchableConfig {}

impl SearchableConfig {
    /// Creates a `.searchable` config bound to reactive `query` signal.
    pub fn new(query: Signal<FlatStr>) -> Self {
        Self {
            query,
            placeholder: Cow::Borrowed("Search"),
            is_presented: None,
            scopes: Vec::new(),
            active_scope: None,
            suggestions: Vec::new(),
            on_submit: None,
        }
    }

    /// Sets the search input placeholder.
    pub fn placeholder(mut self, text: impl Into<Cow<'static, str>>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Binds an `is_presented` signal.
    #[inline]
    pub const fn is_presented(mut self, presented: Signal<bool>) -> Self {
        self.is_presented = Some(presented);
        self
    }

    /// Sets search scopes and an optional active scope index signal.
    pub fn scopes(mut self, scopes: Vec<SearchScope>, active_scope: Option<Signal<u32>>) -> Self {
        self.scopes = scopes;
        self.active_scope = active_scope;
        self
    }

    /// Sets search autocomplete suggestions.
    pub fn suggestions(mut self, suggestions: Vec<SearchSuggestion>) -> Self {
        self.suggestions = suggestions;
        self
    }

    /// Attaches a submit callback.
    pub fn on_submit(mut self, cb: impl Fn(&str) + 'static) -> Self {
        self.on_submit = Some(Rc::new(cb));
        self
    }

    /// Applies a suggestion's completion into `self.query`.
    pub fn apply_suggestion(&self, suggestion: &SearchSuggestion) {
        let _ = self.query.set_str(&suggestion.completion);
    }

    /// Triggers `on_submit` with the current query string.
    pub fn submit(&self) {
        if let Some(cb) = &self.on_submit {
            let _ = self.query.try_peek_view(|q| cb(q));
        }
    }
}

/// One entry in the back-button long-press history menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackHistoryEntry {
    /// Unique history entry identifier.
    pub entry_id: u64,
    /// Number of back steps (`1` = immediate previous screen, `2` = two screens back, ...).
    pub steps_back: usize,
    /// Resolved human-readable title for this back entry.
    pub title: String,
    /// Canonical route URI path.
    pub path: String,
}

/// Declarative per-screen navigation bar, toolbar, and search metadata registered via
/// [`use_screen_chrome`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenChrome {
    /// Hide the horizontal tab bar when an input method is visible.
    pub tab_bar_hide_on_keyboard: bool,
    /// Preferred scroll response for the bottom tab bar.
    pub tab_bar_minimize_behavior: crate::TabBarMinimizeBehavior,
    /// Screen title (falls back to `Routable::title()` when `None`).
    pub title: Option<Cow<'static, str>>,
    /// Optional subtitle shown beneath the title.
    pub subtitle: Option<Cow<'static, str>>,
    /// Large-title display mode (`Automatic`, `Inline`, or `Large`).
    pub large_title: LargeTitleMode,
    /// Renders a transparent header bar overlapping top scroll content.
    pub transparent: bool,
    /// Enables translucent material/vibrancy header chrome.
    pub vibrancy: bool,
    /// Hides the navigation bar chrome entirely (fullscreen media/canvas screens).
    pub hidden: bool,
    /// Hides the back button even when `can_go_back` is true.
    pub back_button_hidden: bool,
    /// Overrides the back-button label (when `None`, derived from the previous screen's title).
    pub back_button_title: Option<Cow<'static, str>>,
    /// Toolbar item descriptors (leading, trailing, principal, bottom bar).
    pub toolbar: Vec<ToolbarItem>,
    /// Optional `.searchable` configuration attached to this screen's header.
    pub searchable: Option<SearchableConfig>,
}

impl ScreenChrome {
    /// Hide horizontal navigation while the software keyboard is visible.
    pub const fn tab_bar_hide_on_keyboard(mut self, hide: bool) -> Self {
        self.tab_bar_hide_on_keyboard = hide;
        self
    }

    /// Choose how bottom chrome reacts to scrolling on this screen.
    pub const fn tab_bar_minimize_behavior(mut self, behavior: crate::TabBarMinimizeBehavior) -> Self {
        self.tab_bar_minimize_behavior = behavior;
        self
    }

    /// Creates default empty navigation chrome.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the navigation bar title.
    pub fn title(mut self, title: impl Into<Cow<'static, str>>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets an optional subtitle.
    pub fn subtitle(mut self, subtitle: impl Into<Cow<'static, str>>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the [`LargeTitleMode`].
    #[inline]
    pub const fn large_title(mut self, mode: LargeTitleMode) -> Self {
        self.large_title = mode;
        self
    }

    /// Sets transparent header bar mode.
    #[inline]
    pub const fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    /// Sets translucent vibrancy header chrome.
    #[inline]
    pub const fn vibrancy(mut self, vibrancy: bool) -> Self {
        self.vibrancy = vibrancy;
        self
    }

    /// Hides or shows the navigation bar.
    #[inline]
    pub const fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// Hides or shows the back button.
    #[inline]
    pub const fn back_button_hidden(mut self, hidden: bool) -> Self {
        self.back_button_hidden = hidden;
        self
    }

    /// Overrides the back button label.
    pub fn back_button_title(mut self, title: impl Into<Cow<'static, str>>) -> Self {
        self.back_button_title = Some(title.into());
        self
    }

    /// Appends a [`ToolbarItem`] with its configured placement.
    pub fn toolbar_item(mut self, item: ToolbarItem) -> Self {
        self.toolbar.push(item);
        self
    }

    /// Appends a leading [`ToolbarItem`].
    pub fn leading_item(mut self, item: ToolbarItem) -> Self {
        self.toolbar.push(item.placement(ToolbarPlacement::Leading));
        self
    }

    /// Appends a trailing [`ToolbarItem`].
    pub fn trailing_item(mut self, item: ToolbarItem) -> Self {
        self.toolbar.push(item.placement(ToolbarPlacement::Trailing));
        self
    }

    /// Attaches `.searchable` metadata to this screen.
    pub fn searchable(mut self, config: SearchableConfig) -> Self {
        self.searchable = Some(config);
        self
    }
}

/// Active resolved navigation chrome computed from the frontmost focused screen and stack history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedScreenChrome {
    /// Hide the horizontal tab bar when an input method is visible.
    pub tab_bar_hide_on_keyboard: bool,
    /// Preferred scroll response for the bottom tab bar.
    pub tab_bar_minimize_behavior: crate::TabBarMinimizeBehavior,
    /// Effective screen title.
    pub title: String,
    /// Optional subtitle.
    pub subtitle: Option<String>,
    /// Effective large-title mode.
    pub large_title: LargeTitleMode,
    /// Whether the header is transparent.
    pub transparent: bool,
    /// Whether the header requests vibrancy/blur chrome.
    pub vibrancy: bool,
    /// Whether the header bar is hidden.
    pub hidden: bool,
    /// Whether the stack can navigate back.
    pub can_go_back: bool,
    /// Whether the back button is explicitly hidden.
    pub back_button_hidden: bool,
    /// Resolved back-button label (derived from previous screen title, or `"Back"`).
    pub back_button_title: Option<String>,
    /// Back-history menu entries ordered nearest-first (`steps_back = 1, 2, ...`).
    pub back_history: Vec<BackHistoryEntry>,
    /// Leading toolbar items.
    pub leading_items: Vec<ToolbarItem>,
    /// Trailing toolbar items.
    pub trailing_items: Vec<ToolbarItem>,
    /// Principal / center toolbar items.
    pub principal_items: Vec<ToolbarItem>,
    /// Bottom bar toolbar items.
    pub bottom_items: Vec<ToolbarItem>,
    /// Active `.searchable` config, if registered by the frontmost screen.
    pub searchable: Option<SearchableConfig>,
}
