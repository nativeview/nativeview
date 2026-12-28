//! Deterministic in-memory [`HistoryBackend`].

use crate::route::RouteMeta;

use super::url::is_safe_external_url;
use super::{EntryState, HistoryBackend, ScrollTarget};

/// Deterministic in-memory [`HistoryBackend`] available on all targets for native host tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryHistoryBackend {
    entries: Vec<String>,
    states: Vec<Option<EntryState>>,
    cursor: usize,
    origin: Option<String>,
    window: Option<(i32, i32)>,
    push_count: usize,
    replace_count: usize,
    scroll_events: Vec<ScrollTarget>,
    title: Option<String>,
    title_history: Vec<String>,
    meta: Vec<RouteMeta>,
    meta_history: Vec<Vec<RouteMeta>>,
    external_navigations: Vec<String>,
}

impl Default for MemoryHistoryBackend {
    fn default() -> Self { Self::new("/") }
}

impl MemoryHistoryBackend {
    /// Creates an in-memory history backend starting at `initial_href`.
    pub fn new(initial_href: impl Into<String>) -> Self {
        let initial = initial_href.into();
        Self {
            entries: vec![if initial.is_empty() { "/".to_owned() } else { initial }],
            states: vec![None],
            cursor: 0,
            origin: None,
            window: None,
            push_count: 0,
            replace_count: 0,
            scroll_events: Vec::new(),
            title: None,
            title_history: Vec::new(),
            meta: Vec::new(),
            meta_history: Vec::new(),
            external_navigations: Vec::new(),
        }
    }

    /// Sets the simulated browser origin (e.g. `"https://example.com"`).
    pub fn with_origin(mut self, origin: impl Into<String>) -> Self {
        let raw = origin.into();
        self.origin = (!raw.is_empty()).then_some(raw);
        self
    }

    /// Simulate a user scrolling the window.
    pub fn scroll_window(&mut self, x: i32, y: i32) { self.window = Some((x, y)); }

    /// All recorded history entries.
    #[inline] pub fn entries(&self) -> &[String] { &self.entries }
    /// Current zero-based history cursor index.
    #[inline] pub fn cursor(&self) -> usize { self.cursor }
    /// Total number of history entries.
    #[inline] pub fn len(&self) -> usize { self.entries.len() }
    /// Returns `true` if the history list is empty.
    #[inline] pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    /// Returns `true` if a previous entry exists.
    #[inline] pub fn can_go_back(&self) -> bool { self.cursor > 0 }
    /// Returns `true` if a forward entry exists.
    #[inline] pub fn can_go_forward(&self) -> bool { self.cursor + 1 < self.entries.len() }
    /// Total `push` calls recorded.
    #[inline] pub fn push_count(&self) -> usize { self.push_count }
    /// Total `replace` calls recorded.
    #[inline] pub fn replace_count(&self) -> usize { self.replace_count }
    /// All recorded viewport scroll targets.
    #[inline] pub fn scroll_events(&self) -> &[ScrollTarget] { &self.scroll_events }
    /// Most recently recorded viewport scroll target.
    #[inline] pub fn last_scroll(&self) -> Option<&ScrollTarget> { self.scroll_events.last() }
    /// Clears all recorded viewport scroll events.
    pub fn clear_scroll_events(&mut self) { self.scroll_events.clear(); }
    /// Current synced document title, if any.
    #[inline] pub fn current_title(&self) -> Option<&str> { self.title.as_deref() }
    /// Every document title written via [`HistoryBackend::set_title`] in chronological order.
    #[inline] pub fn title_history(&self) -> &[String] { &self.title_history }
    /// Simulates an external document title mutation (e.g. third-party script setting
    /// `document.title`) without adding to router-initiated [`Self::title_history`].
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }
    /// Clears recorded document title history.
    pub fn clear_title_history(&mut self) { self.title_history.clear(); }
    /// Currently active router-managed `<head>` metadata tags.
    #[inline] pub fn current_meta(&self) -> &[RouteMeta] { &self.meta }
    /// Chronological history of every [`HistoryBackend::sync_meta`] snapshot written.
    #[inline] pub fn meta_history(&self) -> &[Vec<RouteMeta>] { &self.meta_history }
    /// Clears recorded `<meta>` sync history.
    pub fn clear_meta_history(&mut self) { self.meta_history.clear(); }
    /// All safe external cross-origin URLs passed to [`HistoryBackend::navigate_external`].
    #[inline] pub fn external_navigations(&self) -> &[String] { &self.external_navigations }
    /// Clears recorded external navigations.
    pub fn clear_external_navigations(&mut self) { self.external_navigations.clear(); }

    /// Simulates clicking browser Back (`go(-1)`) before `popstate`.
    pub fn go_back(&mut self) -> Option<&str> { self.go(-1) }
    /// Simulates clicking browser Forward (`go(1)`) before `popstate`.
    pub fn go_forward(&mut self) -> Option<&str> { self.go(1) }

    /// Moves the simulated browser history cursor by `delta`.
    pub fn go(&mut self, delta: isize) -> Option<&str> {
        let target = self.cursor.checked_add_signed(delta)?;
        (target < self.entries.len()).then(|| {
            self.cursor = target;
            self.entries[self.cursor].as_str()
        })
    }

    /// Simulates a browser-initiated URL/hash jump prior to `popstate`.
    pub fn navigate_browser(&mut self, href: impl Into<String>) {
        self.entries.truncate(self.cursor + 1);
        self.states.truncate(self.cursor + 1);
        self.entries.push(href.into());
        self.states.push(None);
        self.cursor = self.entries.len() - 1;
    }
}

impl HistoryBackend for MemoryHistoryBackend {
    fn current_href(&self) -> String { self.entries[self.cursor].clone() }
    fn current_state(&self) -> Option<EntryState> { self.states[self.cursor].clone() }
    fn push(&mut self, url: &str, state: &EntryState) -> bool {
        self.navigate_browser(url);
        self.states[self.cursor] = Some(state.clone());
        self.push_count += 1;
        true
    }
    fn replace(&mut self, url: &str, state: &EntryState) {
        self.entries[self.cursor] = url.to_owned();
        self.states[self.cursor] = Some(state.clone());
        self.replace_count += 1;
    }
    fn go(&mut self, delta: isize) { Self::go(self, delta); }
    fn first_entry_id(&self) -> u64 {
        self.states.iter().flatten().map(|s| s.entry_id + 1).max().unwrap_or(1)
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        let id = id.strip_prefix('#').unwrap_or(id);
        if id.is_empty() { return false; }
        self.scroll_events.push(ScrollTarget::Anchor(id.to_owned()));
        true
    }
    fn window_offset(&self) -> Option<(f64, f64)> {
        self.window.map(|(x, y)| (f64::from(x), f64::from(y)))
    }
    fn restore_window(&mut self, x: f64, y: f64) { self.scroll_window(x as i32, y as i32); }
    fn scroll_to_top(&mut self) {
        if self.window.is_some() { self.scroll_window(0, 0); }
        self.scroll_events.push(ScrollTarget::Top);
    }
    fn origin(&self) -> Option<String> { self.origin.clone() }
    fn current_title(&self) -> Option<std::borrow::Cow<'_, str>> {
        self.title.as_deref().map(std::borrow::Cow::Borrowed)
    }
    fn set_title(&mut self, title: &str) {
        self.title = Some(title.to_owned());
        self.title_history.push(title.to_owned());
    }
    fn sync_meta(&mut self, meta: &[RouteMeta]) {
        let valid: Vec<RouteMeta> = meta.iter().filter(|m| m.is_valid()).cloned().collect();
        self.meta = valid.clone();
        self.meta_history.push(valid);
    }
    fn navigate_external(&mut self, url: &str) -> bool {
        if !is_safe_external_url(url) {
            return false;
        }
        self.external_navigations.push(url.to_owned());
        true
    }
}
