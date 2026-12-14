//! Portable, binary FFI Browser History API adapter for `nativeview-router`.
//!
//! Provides [`HistoryBackend`], [`MemoryHistoryBackend`] (all targets), `BrowserHistoryBackend`
//! (`wasm32` `web-sys` with RAII `popstate` teardown on `Drop`), and [`WebHistoryAdapter`].

mod url;

use std::fmt;
use std::marker::PhantomData;

use crate::query::{split_uri, QueryParams};
use crate::route::Routable;
use crate::stack::{NavigationAction, NavigationError, NavigationTransition, RouterState};

pub use url::normalize_base_path;
use url::{
    append_or_replace_anchor, decode_anchor_from_href, extract_relative_part,
    extract_same_origin_relative, leading_scheme, parse_origin, resolve_relative_reference,
    strip_base_from_relative,
};

/// Errors returned by browser History API operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebHistoryError {
    /// No global `window` object was available.
    NoWindow,
    /// `window.history` could not be accessed.
    HistoryUnavailable,
    /// Registering the `"popstate"` event listener failed.
    PopStateRegistrationFailed,
}

impl fmt::Display for WebHistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoWindow => "browser window object is unavailable",
            Self::HistoryUnavailable => "browser window.history is unavailable",
            Self::PopStateRegistrationFailed => "failed to register popstate listener",
        })
    }
}

impl std::error::Error for WebHistoryError {}

/// Recorded viewport scroll action for [`MemoryHistoryBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrollTarget {
    /// Scrolled viewport to `(0, 0)`.
    Top,
    /// Scrolled element with the given anchor ID into view.
    Anchor(String),
}

/// Maximum exact integer representable in JS `Number` (`2^53 - 1`) for `history.state` entry IDs.
pub const MAX_SAFE_JS_ENTRY_ID: u64 = (1u64 << 53) - 1;

/// Property name used inside browser `history.state` to store `RouteEntry::entry_id` without
/// clobbering unrelated application state fields.
pub const HISTORY_STATE_ENTRY_ID_KEY: &str = "__nv_entry_id";

/// Cross-platform abstraction over browser location, History API, and viewport scrolling.
pub trait HistoryBackend {
    /// Returns the current location (`pathname + search + hash`).
    fn current_href(&self) -> String;
    /// Pushes a new browser history entry via `history.pushState`.
    fn push_state(&mut self, url: &str);
    /// Replaces the active browser history entry via `history.replaceState`.
    fn replace_state(&mut self, url: &str);
    /// Returns the `RouteEntry::entry_id` persisted in the active `history.state`, if present.
    fn current_entry_id(&self) -> Option<u64> {
        None
    }
    /// Pushes a new browser history entry carrying `entry_id` in `history.state`.
    fn push_state_with_entry_id(&mut self, url: &str, _entry_id: u64) {
        self.push_state(url);
    }
    /// Replaces the active browser history entry carrying `entry_id` in `history.state`.
    fn replace_state_with_entry_id(&mut self, url: &str, _entry_id: u64) {
        self.replace_state(url);
    }
    /// Scrolls the element matching `id` into view, returning `true` if found.
    fn scroll_to_anchor(&mut self, id: &str) -> bool;
    /// Scrolls the viewport back to the top.
    fn scroll_to_top(&mut self);
    /// Returns the active origin (`"https://example.com"`), if known.
    fn origin(&self) -> Option<String> { None }
}

/// Deterministic in-memory [`HistoryBackend`] available on all targets for native host tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryHistoryBackend {
    entries: Vec<String>,
    entry_ids: Vec<Option<u64>>,
    cursor: usize,
    origin: Option<String>,
    push_count: usize,
    replace_count: usize,
    scroll_events: Vec<ScrollTarget>,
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
            entry_ids: vec![None],
            cursor: 0,
            origin: None,
            push_count: 0,
            replace_count: 0,
            scroll_events: Vec::new(),
        }
    }

    /// Sets the simulated browser origin (e.g. `"https://example.com"`).
    pub fn with_origin(mut self, origin: impl Into<String>) -> Self {
        let raw = origin.into();
        self.origin = (!raw.is_empty()).then_some(raw);
        self
    }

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
    /// Total `push_state` calls recorded.
    #[inline] pub fn push_count(&self) -> usize { self.push_count }
    /// Total `replace_state` calls recorded.
    #[inline] pub fn replace_count(&self) -> usize { self.replace_count }
    /// All recorded viewport scroll targets.
    #[inline] pub fn scroll_events(&self) -> &[ScrollTarget] { &self.scroll_events }
    /// Most recently recorded viewport scroll target.
    #[inline] pub fn last_scroll(&self) -> Option<&ScrollTarget> { self.scroll_events.last() }
    /// Clears all recorded viewport scroll events.
    pub fn clear_scroll_events(&mut self) { self.scroll_events.clear(); }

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
        self.entry_ids.truncate(self.cursor + 1);
        self.entries.push(href.into());
        self.entry_ids.push(None);
        self.cursor = self.entries.len() - 1;
    }
}

impl HistoryBackend for MemoryHistoryBackend {
    fn current_href(&self) -> String { self.entries[self.cursor].clone() }
    fn push_state(&mut self, url: &str) { self.navigate_browser(url); self.push_count += 1; }
    fn replace_state(&mut self, url: &str) {
        self.entries[self.cursor] = url.to_owned();
        self.replace_count += 1;
    }
    fn current_entry_id(&self) -> Option<u64> {
        self.entry_ids.get(self.cursor).copied().flatten()
    }
    fn push_state_with_entry_id(&mut self, url: &str, entry_id: u64) {
        self.navigate_browser(url);
        self.entry_ids[self.cursor] = Some(entry_id & MAX_SAFE_JS_ENTRY_ID);
        self.push_count += 1;
    }
    fn replace_state_with_entry_id(&mut self, url: &str, entry_id: u64) {
        self.entries[self.cursor] = url.to_owned();
        self.entry_ids[self.cursor] = Some(entry_id & MAX_SAFE_JS_ENTRY_ID);
        self.replace_count += 1;
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        let id = id.strip_prefix('#').unwrap_or(id);
        if id.is_empty() { return false; }
        self.scroll_events.push(ScrollTarget::Anchor(id.to_owned()));
        true
    }
    fn scroll_to_top(&mut self) { self.scroll_events.push(ScrollTarget::Top); }
    fn origin(&self) -> Option<String> { self.origin.clone() }
}

/// Browser `wasm32` [`HistoryBackend`] backed by `web_sys::Window`, `History`, `Location`,
/// `Document::get_element_by_id().scroll_into_view()`, and RAII `popstate` teardown on `Drop`.
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub struct BrowserHistoryBackend {
    window: web_sys::Window,
    history: web_sys::History,
    location: web_sys::Location,
    popstate_listener: Option<wasm_bindgen::closure::Closure<dyn FnMut(web_sys::PopStateEvent)>>,
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl BrowserHistoryBackend {
    /// Creates a backend attached to the global `window`.
    pub fn new() -> Result<Self, WebHistoryError> {
        Self::from_window(web_sys::window().ok_or(WebHistoryError::NoWindow)?)
    }
    /// Creates a backend attached to an explicit `web_sys::Window`, setting
    /// `history.scrollRestoration = "manual"` so `StateSlab` + `ScrollProps` owns scroll
    /// restoration deterministically.
    pub fn from_window(window: web_sys::Window) -> Result<Self, WebHistoryError> {
        let history = window.history().map_err(|_| WebHistoryError::HistoryUnavailable)?;
        let _ = history.set_scroll_restoration(web_sys::ScrollRestoration::Manual);
        let location = window.location();
        Ok(Self { window, history, location, popstate_listener: None })
    }

    fn merge_entry_id_state(&self, entry_id: u64) -> wasm_bindgen::JsValue {
        use wasm_bindgen::JsCast;
        let obj = js_sys::Object::new();
        if let Ok(existing) = self.history.state()
            && existing.is_object()
            && !existing.is_null()
        {
            let _ = js_sys::Object::assign(&obj, existing.unchecked_ref());
        }
        let safe_id = entry_id & MAX_SAFE_JS_ENTRY_ID;
        let _ = js_sys::Reflect::set(
            &obj,
            &wasm_bindgen::JsValue::from_str(HISTORY_STATE_ENTRY_ID_KEY),
            &wasm_bindgen::JsValue::from_f64(safe_id as f64),
        );
        obj.into()
    }
    /// Registers a `window` `"popstate"` listener, detaching any previous listener first.
    pub fn register_popstate<F>(&mut self, mut callback: F) -> Result<(), WebHistoryError>
    where
        F: FnMut() + 'static,
    {
        use wasm_bindgen::JsCast;
        self.unregister_popstate();
        let closure = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::PopStateEvent)>::new(
            move |_ev: web_sys::PopStateEvent| callback(),
        );
        self.window
            .add_event_listener_with_callback("popstate", closure.as_ref().unchecked_ref())
            .map_err(|_| WebHistoryError::PopStateRegistrationFailed)?;
        self.popstate_listener = Some(closure);
        Ok(())
    }
    /// Detaches the active `"popstate"` listener, if any.
    pub fn unregister_popstate(&mut self) {
        use wasm_bindgen::JsCast;
        if let Some(closure) = self.popstate_listener.take() {
            let _ = self
                .window
                .remove_event_listener_with_callback("popstate", closure.as_ref().unchecked_ref());
        }
    }
    /// Returns `true` if a `"popstate"` listener is currently registered.
    #[inline] pub fn has_popstate_listener(&self) -> bool { self.popstate_listener.is_some() }
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl Drop for BrowserHistoryBackend {
    fn drop(&mut self) { self.unregister_popstate(); }
}

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
impl HistoryBackend for BrowserHistoryBackend {
    fn current_href(&self) -> String {
        let path = self.location.pathname().unwrap_or_else(|_| "/".to_owned());
        let search = self.location.search().unwrap_or_default();
        let hash = self.location.hash().unwrap_or_default();
        format!("{path}{search}{hash}")
    }
    fn push_state(&mut self, url: &str) {
        let _ = self.history.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(url));
    }
    fn replace_state(&mut self, url: &str) {
        let _ = self.history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(url));
    }
    fn current_entry_id(&self) -> Option<u64> {
        let state = self.history.state().ok()?;
        if !state.is_object() || state.is_null() {
            return None;
        }
        let raw = js_sys::Reflect::get(
            &state,
            &wasm_bindgen::JsValue::from_str(HISTORY_STATE_ENTRY_ID_KEY),
        )
        .ok()?;
        let f = raw.as_f64()?;
        (f.is_finite() && f >= 1.0 && f <= MAX_SAFE_JS_ENTRY_ID as f64 && f.fract() == 0.0)
            .then_some(f as u64)
    }
    fn push_state_with_entry_id(&mut self, url: &str, entry_id: u64) {
        let state = self.merge_entry_id_state(entry_id);
        let _ = self.history.push_state_with_url(&state, "", Some(url));
    }
    fn replace_state_with_entry_id(&mut self, url: &str, entry_id: u64) {
        let state = self.merge_entry_id_state(entry_id);
        let _ = self.history.replace_state_with_url(&state, "", Some(url));
    }
    fn scroll_to_anchor(&mut self, id: &str) -> bool {
        let id = id.strip_prefix('#').unwrap_or(id);
        let Some(el) = (!id.is_empty())
            .then(|| self.window.document().and_then(|d| d.get_element_by_id(id)))
            .flatten()
        else { return false; };
        el.scroll_into_view();
        true
    }
    fn scroll_to_top(&mut self) { self.window.scroll_to_with_x_and_y(0.0, 0.0); }
    fn origin(&self) -> Option<String> {
        self.location.origin().ok().filter(|o| !o.is_empty() && o != "null")
    }
}

/// `base_path`-aware Browser History adapter synchronizing [`RouterState<R>`] with [`HistoryBackend`].
#[derive(Debug, Clone)]
pub struct WebHistoryAdapter<R: Routable, H: HistoryBackend> {
    base_path: String,
    backend: H,
    _route: PhantomData<fn() -> R>,
}

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Creates an adapter with normalized `base_path` wrapping `backend`.
    pub fn new(base_path: impl AsRef<str>, backend: H) -> Self {
        Self {
            base_path: normalize_base_path(base_path.as_ref()),
            backend,
            _route: PhantomData,
        }
    }

    /// Normalized deployment base path (`""` or `"/prefix"`).
    #[inline] pub fn base_path(&self) -> &str { &self.base_path }
    /// Shared reference to the underlying [`HistoryBackend`].
    #[inline] pub fn backend(&self) -> &H { &self.backend }
    /// Mutable reference to the underlying [`HistoryBackend`].
    #[inline] pub fn backend_mut(&mut self) -> &mut H { &mut self.backend }
    /// Consumes the adapter and returns the underlying [`HistoryBackend`].
    #[inline] pub fn into_backend(self) -> H { self.backend }

    /// Formats the browser-facing `href` for `route`, prefixing `base_path` consistently for SSR
    /// `<a href="...">` links and client History API updates.
    pub fn href_for(&self, route: &R) -> String { self.href_for_path(&route.to_path()) }
    /// Prefixes `app_path` with `self.base_path()`.
    pub fn href_for_path(&self, app_path: &str) -> String {
        if app_path.starts_with('/') {
            format!("{}{app_path}", self.base_path)
        } else {
            format!("{}/{app_path}", self.base_path)
        }
    }
    /// Strips `self.base_path()` from `href`, returning an app-relative URI if it matches.
    pub fn strip_base_path(&self, href: &str) -> Option<String> {
        strip_base_from_relative(&self.base_path, extract_relative_part(href))
    }
    /// Strips `base_path` and parses `href` into `(route, optional_anchor)`.
    pub fn parse_href(&self, href: &str) -> Option<(R, Option<String>)> {
        let app_uri = self.strip_base_path(href)?;
        let (path, query) = QueryParams::from_uri(&app_uri).ok()?;
        let anchor = query.fragment().filter(|f| !f.is_empty()).map(str::to_owned);
        Some((R::parse_path(path, &query)?, anchor))
    }
    /// Parses current `pathname + search + hash` (stripping `base_path`) into the initial route.
    pub fn initial_route(&self) -> Option<R> { self.initial_route_with_anchor().map(|(r, _)| r) }
    /// Parses the current browser location into `(initial_route, optional_anchor)`.
    pub fn initial_route_with_anchor(&self) -> Option<(R, Option<String>)> {
        self.parse_href(&self.backend.current_href())
    }
    /// Decodes the active `#anchor` fragment from the current location, if non-empty.
    pub fn current_anchor(&self) -> Option<String> {
        decode_anchor_from_href(&self.backend.current_href())
    }
    /// Applies current location onto `router` via `router.replace`, running guards (updating
    /// browser URL via `replace_state` on redirect/block) and scrolling to any `#anchor`.
    pub fn apply_initial_route(&mut self, router: &mut RouterState<R>) -> Option<R> {
        let (target, anchor) = self.initial_route_with_anchor()?;
        let outcome = router.replace(target.clone());
        let resolved = self.reconcile_browser_transition(router, &target, anchor, outcome);
        if resolved.is_some() {
            let entry_id = router.current().entry_id;
            if self.backend.current_entry_id() != Some(entry_id & MAX_SAFE_JS_ENTRY_ID) {
                let href = self.backend.current_href();
                self.backend.replace_state_with_entry_id(&href, entry_id);
            }
        }
        resolved
    }
    /// Pushes `route` into browser history unless already at that exact URL.
    pub fn sync_push(&mut self, route: &R) -> bool { self.apply_history_url(&self.href_for(route), false, None) }
    /// Pushes `route` with an explicit `#anchor` override into browser history.
    pub fn sync_push_with_anchor(&mut self, route: &R, anchor: Option<&str>) -> bool {
        self.apply_history_url(&append_or_replace_anchor(self.href_for(route), anchor), false, None)
    }
    /// Replaces the current browser history entry with `route` unless already at that exact URL.
    pub fn sync_replace(&mut self, route: &R) -> bool { self.apply_history_url(&self.href_for(route), true, None) }
    /// Replaces the current browser history entry with `route` and an explicit `#anchor` override.
    pub fn sync_replace_with_anchor(&mut self, route: &R, anchor: Option<&str>) -> bool {
        self.apply_history_url(&append_or_replace_anchor(self.href_for(route), anchor), true, None)
    }
    /// Synchronizes a committed [`NavigationTransition`] into browser history, persisting
    /// `transition.entry_id` into `history.state`.
    pub fn sync_transition(&mut self, transition: &NavigationTransition<R>) -> bool {
        match transition.action {
            NavigationAction::Replace => {
                self.apply_history_url(&self.href_for(&transition.route), true, Some(transition.entry_id))
            }
            NavigationAction::Push | NavigationAction::DeepLink => {
                self.apply_history_url(&self.href_for(&transition.route), false, Some(transition.entry_id))
            }
            _ => false,
        }
    }

    /// Synchronizes browser Back/Forward `popstate` into `router` without re-pushing history.
    ///
    /// Matches by `entry_id` from `history.state` first so visiting the same URL multiple times
    /// at different scroll positions resolves to the exact history entry, falling back to nearest
    /// matching URL when `history.state` carries no `entry_id`.
    pub fn handle_popstate(&mut self, router: &mut RouterState<R>) -> Option<R> {
        let (target, anchor) = self.parse_href(&self.backend.current_href())?;
        if let Some(target_entry_id) = self.backend.current_entry_id()
            && let Some(idx) = router
                .entries()
                .iter()
                .position(|e| (e.entry_id & MAX_SAFE_JS_ENTRY_ID) == target_entry_id)
        {
            if idx == router.cursor() {
                if let Some(id) = anchor {
                    self.backend.scroll_to_anchor(&id);
                }
                return Some(router.current_route().clone());
            }
            let delta = idx as isize - router.cursor() as isize;
            let outcome = router.go(delta);
            return self.reconcile_browser_transition(router, &target, anchor, outcome);
        }
        if router.current_route() == &target {
            if let Some(id) = anchor { self.backend.scroll_to_anchor(&id); }
            return Some(target);
        }
        let outcome = match find_nearest_history_delta(router, &target) {
            Some(delta) => router.go(delta),
            None => router.replace(target.clone()),
        };
        self.reconcile_browser_transition(router, &target, anchor, outcome)
    }

    /// Evaluates browser SPA link-click interception rules, returning the normalized app-relative
    /// URI when safe to intercept, or `None` to let the browser handle the click natively.
    #[allow(clippy::too_many_arguments)]
    pub fn should_intercept_link_click(
        &self,
        href: &str,
        ctrl: bool,
        meta: bool,
        shift: bool,
        alt: bool,
        button: i16,
        target: Option<&str>,
    ) -> Option<String> {
        if ctrl || meta || shift || alt || button != 0 { return None; }
        if let Some(t) = target.map(str::trim)
            && !t.is_empty()
            && !t.eq_ignore_ascii_case("_self")
        {
            return None;
        }
        let trimmed = href.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
        {
            return None;
        }

        let current_href = self.backend.current_href();
        let current_parts = split_uri(extract_relative_part(&current_href));
        let current_path = if current_parts.path.is_empty() { "/" } else { current_parts.path };

        let resolved = if let Some(after_slashes) = trimmed.strip_prefix("//") {
            let active_origin = self.backend.origin()?;
            let (scheme, _, _) = parse_origin(&active_origin)?;
            extract_same_origin_relative(&format!("{scheme}://{after_slashes}"), &active_origin)?
        } else if let Some(scheme) = leading_scheme(trimmed) {
            if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
                extract_same_origin_relative(trimmed, &self.backend.origin()?)?
            } else {
                return None;
            }
        } else if trimmed.starts_with('?') {
            format!("{current_path}{trimmed}")
        } else if trimmed.starts_with('/') {
            trimmed.to_owned()
        } else {
            resolve_relative_reference(current_path, trimmed)
        };

        let rp = split_uri(&resolved);
        if rp.raw_fragment.is_some()
            && rp.path == current_path
            && rp.raw_query == current_parts.raw_query
        {
            return None;
        }
        strip_base_from_relative(&self.base_path, &resolved)
    }

    /// Delegates anchor scrolling to the underlying [`HistoryBackend`].
    pub fn scroll_to_anchor(&mut self, id: &str) -> bool { self.backend.scroll_to_anchor(id) }
    /// Delegates top-of-page scrolling to the underlying [`HistoryBackend`].
    pub fn scroll_to_top(&mut self) { self.backend.scroll_to_top(); }

    fn reconcile_browser_transition(
        &mut self,
        router: &RouterState<R>,
        requested: &R,
        anchor: Option<String>,
        outcome: Result<NavigationTransition<R>, NavigationError>,
    ) -> Option<R> {
        match outcome {
            Ok(tr) => {
                if &tr.route != requested {
                    self.apply_history_url(&self.href_for(&tr.route), true, Some(tr.entry_id));
                } else if let Some(id) = anchor {
                    self.backend.scroll_to_anchor(&id);
                }
                Some(tr.route)
            }
            Err(_) => {
                let cur = router.current();
                self.apply_history_url(&self.href_for(&cur.route), true, Some(cur.entry_id));
                None
            }
        }
    }

    fn apply_history_url(&mut self, target_url: &str, replace: bool, entry_id: Option<u64>) -> bool {
        let same_url = extract_relative_part(&self.backend.current_href()) == target_url;
        let same_entry = entry_id.is_none() || self.backend.current_entry_id() == entry_id;
        if same_url && same_entry {
            return false;
        }
        match (replace, entry_id) {
            (true, Some(id)) => self.backend.replace_state_with_entry_id(target_url, id),
            (false, Some(id)) => self.backend.push_state_with_entry_id(target_url, id),
            (true, None) => self.backend.replace_state(target_url),
            (false, None) => self.backend.push_state(target_url),
        }
        if let Some(anchor) = decode_anchor_from_href(target_url) {
            self.backend.scroll_to_anchor(&anchor);
        } else {
            self.backend.scroll_to_top();
        }
        true
    }
}

fn find_nearest_history_delta<R: Routable>(router: &RouterState<R>, target: &R) -> Option<isize> {
    let (entries, cursor) = (router.entries(), router.cursor());
    let max_dist = cursor.max(entries.len().saturating_sub(1).saturating_sub(cursor));
    for dist in 1..=max_dist {
        if dist <= cursor && &entries[cursor - dist].route == target { return Some(-(dist as isize)); }
        if cursor + dist < entries.len() && &entries[cursor + dist].route == target { return Some(dist as isize); }
    }
    None
}
