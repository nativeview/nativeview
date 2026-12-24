//! Portable, binary FFI Browser History API adapter for `nativeview-router`.
//!
//! Provides [`HistoryBackend`], [`MemoryHistoryBackend`] (all targets), `BrowserHistoryBackend`
//! (`wasm32` `web-sys` with RAII `popstate` teardown on `Drop`), and [`WebHistoryAdapter`].
//!
//! Every browser entry carries an [`EntryState`], so the entry the browser went to is found by
//! identity and distance, never by guessing from its address. Going back in the router goes back in
//! the browser; an address the browser went to that a guard refuses is left again the same way.

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
mod browser;
mod entry_state;
mod memory;
#[cfg(any(test, all(target_arch = "wasm32", feature = "web-dom")))]
mod throttle;
mod url;

use std::fmt;
use std::marker::PhantomData;

use crate::query::{split_uri, QueryParams};
use crate::route::Routable;
use crate::stack::{
    HistoryMode, NavigationAction, NavigationTransition, RouteEntry, RouterState,
};

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use browser::BrowserHistoryBackend;
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub(crate) use browser::{on_page_hide, CloseQuestion};
pub use entry_state::EntryState;
pub use memory::MemoryHistoryBackend;
pub use url::normalize_base_path;
use url::{
    decode_anchor_from_href, extract_relative_part,
    extract_same_origin_relative, leading_scheme, parse_origin, repair_escapes, resolve_relative_reference,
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

/// Property of the browser's `history.state` holding an [`EntryState`]; other properties are left
/// alone.
pub const HISTORY_STATE_KEY: &str = "__nv_entry";

/// Cross-platform abstraction over browser location, History API, and viewport scrolling.
pub trait HistoryBackend {
    /// Returns the current location (`pathname + search + hash`).
    fn current_href(&self) -> String;
    /// The state stored with the current entry; `None` for an entry something else made.
    fn current_state(&self) -> Option<EntryState>;
    /// Adds an entry after the current one. `false` if the browser refused.
    fn push(&mut self, url: &str, state: &EntryState) -> bool;
    /// Changes the current entry. May be delayed while changes follow each other quickly.
    fn replace(&mut self, url: &str, state: &EntryState);
    /// Goes `delta` entries back or forward. The browser reports its arrival with `popstate`.
    fn go(&mut self, delta: isize);
    /// Whether a [`Self::go`] has not arrived yet.
    fn is_going(&self) -> bool {
        false
    }
    /// First [`RouteEntry::entry_id`] of this document. Above every id an earlier document used.
    fn first_entry_id(&self) -> u64 {
        1
    }
    /// Scrolls the element matching `id` into view, returning `true` if found.
    fn scroll_to_anchor(&mut self, id: &str) -> bool;
    /// Scrolls the viewport back to the top.
    fn scroll_to_top(&mut self);
    /// Returns the active origin (`"https://example.com"`), if known.
    fn origin(&self) -> Option<String> { None }
}

/// `base_path`-aware Browser History adapter synchronizing [`RouterState<R>`] with [`HistoryBackend`].
#[derive(Debug, Clone)]
pub struct WebHistoryAdapter<R: Routable, H: HistoryBackend> {
    base_path: String,
    backend: H,
    /// Position of every router entry that exists in the browser.
    positions: Vec<(u64, u32)>,
    position: u32,
    /// Views of the current entry, to tell a new view from a change of state.
    views: Vec<u64>,
    _route: PhantomData<fn() -> R>,
}

impl<R: Routable, H: HistoryBackend> WebHistoryAdapter<R, H> {
    /// Creates an adapter with normalized `base_path` wrapping `backend`.
    pub fn new(base_path: impl AsRef<str>, backend: H) -> Self {
        Self {
            base_path: normalize_base_path(base_path.as_ref()),
            backend,
            positions: Vec::new(),
            position: 0,
            views: Vec::new(),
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
    /// Whether the browser has an entry of this app before the current one.
    #[inline] pub fn has_earlier_entry(&self) -> bool { self.position > 0 }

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
    /// Strips `base_path` and parses `href` into `(route, optional_anchor)`. Damaged percent
    /// escapes are read literally, as browsers do.
    pub fn parse_href(&self, href: &str) -> Option<(R, Option<String>)> {
        let app_uri = self.strip_base_path(&repair_escapes(href))?;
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
    /// browser URL on redirect/block) and scrolling to any `#anchor`. An entry that carries the
    /// state of an earlier document (after a reload) keeps its identity.
    pub fn apply_initial_route(&mut self, router: &mut RouterState<R>) -> Option<R> {
        let found = self.initial_route_with_anchor();
        let resolved = found.as_ref().and_then(|(target, _)| {
            router.replace(target.clone()).ok().map(|tr| tr.route)
        });
        self.resume(router);
        // An address that leads nowhere stays as it is; one a guard redirected is rewritten.
        if found.as_ref().is_some_and(|(target, _)| target != router.current_route()) {
            self.write_current(router);
        } else {
            self.identify_current(router.current());
        }
        let (target, anchor) = found?;
        if router.current_route() == &target
            && let Some(id) = anchor
        {
            self.backend.scroll_to_anchor(&id);
        }
        resolved
    }

    /// Gives the current entry of `router` the identity the browser remembers for the page's entry
    /// from before a reload, or a new one no earlier document used. Writes nothing.
    pub fn resume(&mut self, router: &mut RouterState<R>) {
        let state = self.backend.current_state();
        self.position = state.as_ref().map_or(0, |s| s.position);
        router.resume_current(
            self.backend.first_entry_id(),
            state.map(|s| (s.entry_id, s.views)),
        );
        let entry = router.current();
        self.remember(entry.entry_id);
        self.views.clone_from(&entry.views);
    }

    /// Marks the current entry of the browser as `entry`, keeping its address.
    pub fn identify_current(&mut self, entry: &RouteEntry<R>) {
        let href = self.backend.current_href();
        self.backend.replace(&href, &self.state_of(entry.entry_id, &entry.views));
    }

    /// Writes the address of the router's current entry into the browser's current entry.
    pub(crate) fn write_current(&mut self, router: &RouterState<R>) {
        let entry = router.current();
        self.record(HistoryMode::Replace, &entry.route, entry.entry_id, &entry.views);
    }

    /// Synchronizes a committed [`NavigationTransition`] into browser history. Returns whether the
    /// transition made or changed an entry; steps through history are [`Self::step`]s.
    pub fn sync_transition(&mut self, transition: &NavigationTransition<R>) -> bool {
        let mode = match transition.action {
            NavigationAction::Replace => HistoryMode::Replace,
            NavigationAction::Push | NavigationAction::DeepLink => HistoryMode::Push,
            _ => return false,
        };
        self.record(mode, &transition.route, transition.entry_id, &transition.views)
    }

    /// Records an entry showing `route` in the browser, returning `false` if it already is there.
    /// The viewport moves to the top (or the anchor of `route`) only for a new view.
    pub fn record(&mut self, mode: HistoryMode, route: &R, entry_id: u64, views: &[u64]) -> bool {
        let url = self.href_for(route);
        let old_url = self.backend.current_href();
        let old_anchor = decode_anchor_from_href(&old_url);
        if extract_relative_part(&old_url) == url
            && self.backend.current_state().is_some_and(|s| s.entry_id == entry_id && s.views == views)
        {
            return false;
        }
        match mode {
            HistoryMode::Replace => {
                let position = self.position;
                self.positions.retain(|&(id, at)| at != position || id == entry_id);
                self.remember(entry_id);
                self.backend.replace(&url, &self.state_of(entry_id, views));
            }
            HistoryMode::Push => {
                let position = self.position;
                self.positions.retain(|&(_, at)| at <= position);
                self.position += 1;
                if self.backend.push(&url, &self.state_of(entry_id, views)) {
                    self.remember(entry_id);
                } else {
                    self.position = position;
                }
            }
        }
        let anchor = decode_anchor_from_href(&url);
        let new_view = self.views != views;
        self.views = views.to_vec();
        match anchor {
            Some(anchor) if new_view || old_anchor.as_ref() != Some(&anchor) => {
                self.backend.scroll_to_anchor(&anchor);
            }
            None if new_view => self.backend.scroll_to_top(),
            _ => {}
        }
        true
    }

    /// Follows a step of `router` through its history (`pop`, `go`) to entry `target` in the
    /// browser.
    pub(crate) fn step(&mut self, router: &RouterState<R>, target: Option<u64>) {
        let entry = router.current();
        if let Some(position) = target.and_then(|id| self.position_of(id)) {
            let delta = position as isize - self.position as isize;
            self.position = position;
            self.views.clone_from(&entry.views);
            if delta != 0 {
                self.backend.go(delta);
            }
            if target == Some(entry.entry_id) {
                return;
            }
        }
        // A guard led elsewhere, or the browser never had the entry (of a stack the app started
        // with).
        self.write_current(router);
    }

    /// Synchronizes browser Back/Forward `popstate` into `router` without re-pushing history.
    ///
    /// Returns the new route, or `None` when nothing changed or a guard refused; a refused step is
    /// undone in the browser.
    pub fn handle_popstate(&mut self, router: &mut RouterState<R>) -> Option<R> {
        if let Some(state) = self.backend.current_state()
            && state.entry_id == router.current().entry_id
        {
            // Our own step arrived, or the browser went between two entries it made for one place
            // (`#anchor` links on a route without a fragment).
            if std::mem::replace(&mut self.position, state.position) != state.position
                && let Some(id) = self.current_anchor()
            {
                self.backend.scroll_to_anchor(&id);
            }
            return None;
        }
        let Arrival { target, anchor, state } = self.arrival(router)?;
        let from = self.position;
        let outcome = match (state, target) {
            // The browser made this entry itself (an edited address, a `#hash` link).
            (None, target) => {
                let outcome = router.push(target.clone());
                if let Ok(tr) = &outcome {
                    self.position = from + 1;
                    self.positions.retain(|&(_, at)| at <= from);
                    self.remember(tr.entry_id);
                    self.backend.replace(
                        &self.landing_url(&tr.route, &target),
                        &self.state_of(tr.entry_id, &tr.views),
                    );
                } else {
                    self.backend.go(-1);
                }
                outcome.map(|tr| (tr, target))
            }
            (Some(state), target) => {
                let known = router.entries().iter().position(|e| e.entry_id == state.entry_id);
                let outcome = if let Some(index) = known {
                    router.go(index as isize - router.cursor() as isize)
                } else {
                    let index = self.index_for(router, state.position);
                    let entry = if state.views.len() == target.levels() {
                        RouteEntry { entry_id: state.entry_id, route: target.clone(), views: state.views }
                    } else {
                        RouteEntry::following(state.entry_id, target.clone(), None)
                    };
                    router.go_to_new(index, entry)
                };
                match outcome {
                    Ok(tr) => {
                        self.position = state.position;
                        self.remember(tr.entry_id);
                        // A guard redirected, or the last change of the entry was not written yet.
                        if tr.route != target || tr.entry_id != state.entry_id {
                            let url = self.href_for(&tr.route);
                            self.backend.replace(&url, &self.state_of(tr.entry_id, &tr.views));
                        }
                        Ok((tr, target))
                    }
                    Err(err) => {
                        self.backend.go(from as isize - state.position as isize);
                        Err(err)
                    }
                }
            }
        };
        let (tr, target) = outcome.ok()?;
        self.views.clone_from(&tr.views);
        if tr.route == target
            && let Some(id) = anchor
        {
            self.backend.scroll_to_anchor(&id);
        }
        Some(tr.route)
    }

    /// Where a `popstate` leads: the route and its distance in the router's history.
    pub(crate) fn popstate_target(&self, router: &RouterState<R>) -> Option<(R, isize)> {
        let arrival = self.arrival(router)?;
        let distance = arrival
            .state
            .map_or(1, |s| s.position as isize - self.position as isize);
        Some((arrival.target, distance))
    }

    /// The route `link` leads to, if it is an address of this app: a path below the base path, or
    /// a complete address with the origin of the page.
    pub fn route_of(&self, link: &str) -> Option<R> {
        if link.starts_with('/') && !link.starts_with("//") {
            return self.parse_href(link).map(|(route, _)| route);
        }
        let relative = extract_same_origin_relative(link, &self.backend.origin()?)?;
        self.parse_href(&relative).map(|(route, _)| route)
    }

    /// `None` when the browser is where the router already is.
    fn arrival(&self, router: &RouterState<R>) -> Option<Arrival<R>> {
        let state = self.backend.current_state();
        if state.as_ref().is_some_and(|s| s.entry_id == router.current().entry_id) {
            return None;
        }
        let (target, anchor) = self.parse_href(&self.backend.current_href())?;
        Some(Arrival { target, anchor, state })
    }

    /// The address of an entry the browser made: kept as it is unless a guard redirected.
    fn landing_url(&self, route: &R, target: &R) -> String {
        if route == target { self.backend.current_href() } else { self.href_for(route) }
    }

    /// Where an entry at browser position `position` belongs among the entries of `router`.
    fn index_for(&self, router: &RouterState<R>, position: u32) -> usize {
        router
            .entries()
            .iter()
            .rposition(|e| self.position_of(e.entry_id).is_some_and(|at| at < position))
            .map_or(0, |i| i + 1)
    }

    fn state_of(&self, entry_id: u64, views: &[u64]) -> EntryState {
        EntryState { entry_id, position: self.position, views: views.to_vec() }
    }

    fn position_of(&self, entry_id: u64) -> Option<u32> {
        self.positions.iter().find(|&&(id, _)| id == entry_id).map(|&(_, at)| at)
    }

    fn remember(&mut self, entry_id: u64) {
        self.positions.retain(|&(id, _)| id != entry_id);
        self.positions.push((entry_id, self.position));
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
}

struct Arrival<R> {
    target: R,
    anchor: Option<String>,
    state: Option<EntryState>,
}
