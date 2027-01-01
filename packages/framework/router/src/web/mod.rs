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
mod arrival;
mod entry_state;
mod memory;
mod tabs;
mod title;
pub(crate) use tabs::TabHistory;
pub use tabs::TabHistoryMode;
#[cfg(any(test, all(target_arch = "wasm32", feature = "web-dom")))]
mod outbox;
#[cfg(any(test, all(target_arch = "wasm32", feature = "web-dom")))]
mod throttle;
mod url;

use std::borrow::Cow;
use std::marker::PhantomData;

use crate::query::{split_uri, QueryParams};
use crate::route::{Routable, RouteMeta};
use crate::stack::{
    Edit, HistoryMode, NavigationAction, NavigationError, NavigationTransition, Plan, RouteEntry,
    RouterState, Step, Views, Visit,
};

#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use browser::BrowserHistoryBackend;
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub(crate) use browser::{on_page_hide, CloseQuestion};
pub use arrival::HistoryArrival;
pub use entry_state::{EntryState, ScrollTarget, WebHistoryError};
pub use memory::MemoryHistoryBackend;
pub use title::ROUTE_META_ATTR;
pub use url::{is_safe_external_url, is_same_origin, normalize_base_path, sanitize_external_url};
use url::{
    decode_anchor_from_href, extract_relative_part,
    extract_same_origin_relative, leading_scheme, parse_origin, repair_escapes, resolve_relative_reference,
    strip_base_from_relative,
};

/// Maximum number of entries retained for each scroll history.
pub(crate) const MAX_SCROLL_ENTRIES: usize = 100;

/// Property of the browser's `history.state` holding an [`EntryState`]; other properties are left
/// alone.
pub const HISTORY_STATE_KEY: &str = "__nv_entry";

/// Cross-platform abstraction over browser location, History API, and viewport scrolling.
pub trait HistoryBackend {
    /// Mount the browser's history listener for the lifetime of a navigation driver.
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    fn listen(&mut self, _wake: Box<dyn FnMut()>) -> Result<(), WebHistoryError> { Ok(()) }
    /// Detach the mounted history listener.
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    fn unlisten(&mut self) {}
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
    /// Current window offset in CSS pixels. Hosts without window scrolling skip it.
    fn window_offset(&self) -> Option<(f64, f64)> { None }
    /// Restore the viewport once the destination has laid out.
    fn restore_window(&mut self, _x: f64, _y: f64) {}
    /// Returns the active origin (`"https://example.com"`), if known.
    fn origin(&self) -> Option<String> { None }
    /// Returns the live host document title (e.g. `document.title`), if observable.
    fn current_title(&self) -> Option<Cow<'_, str>> { None }
    /// Updates the host document title (e.g. `document.title` in browsers). Default no-op.
    fn set_title(&mut self, _title: &str) {}
    /// Replaces router-managed `<head>` metadata tags (`data-nv-route-meta`) with `meta`,
    /// leaving static document `<head>` tags untouched. Default no-op.
    fn sync_meta(&mut self, _meta: &[RouteMeta]) {}
    /// Navigates the browser/host to a validated external HTTP(S) URL (`location.assign`).
    /// Returns `false` if unsupported or if `url` fails safety validation.
    fn navigate_external(&mut self, _url: &str) -> bool { false }
}

/// `base_path`-aware Browser History adapter synchronizing [`RouterState<R>`] with [`HistoryBackend`].
#[derive(Debug, Clone)]
pub struct WebHistoryAdapter<R: Routable, H: HistoryBackend> {
    base_path: String,
    backend: H,
    /// Position of every router entry that exists in the browser.
    positions: Vec<(u64, u32)>,
    position: u32,
    /// Position of the last entry of this app.
    last: u32,
    /// Views of the current entry, to tell a new view from a change of state.
    views: Option<Views>,
    offsets: std::collections::VecDeque<(u64, (f64, f64))>,
    last_title: Option<Cow<'static, str>>,
    last_meta: Option<Cow<'static, [RouteMeta]>>,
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
            last: 0,
            views: None,
            offsets: Default::default(),
            last_title: None,
            last_meta: None,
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
    /// Whether the browser has an entry of this app after the current one.
    #[inline] pub fn has_later_entry(&self) -> bool { self.position < self.last }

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
        self.apply_initial_route_checked(router).ok().flatten()
    }

    /// Like [`Self::apply_initial_route`], but preserves a guard failure `(target, err)` without
    /// re-evaluating guards a second time.
    pub(crate) fn apply_initial_route_checked(
        &mut self,
        router: &mut RouterState<R>,
    ) -> Result<Option<R>, (R, NavigationError)> {
        let found = self.initial_route_with_anchor();
        let outcome = match found.as_ref() {
            Some((target, _)) => match router.replace(target.clone()) {
                Ok(tr) => Ok(Some(tr.route)),
                Err(err) => Err((target.clone(), err)),
            },
            None => Ok(None),
        };
        self.resume(router);
        // An address that leads nowhere stays as it is; one a guard redirected is rewritten.
        if found.as_ref().is_some_and(|(target, _)| target != router.current_route()) {
            self.write_current(router);
        } else {
            self.identify_current(router.current());
        }
        self.sync_effective_head(router.modals(), router.current_route());
        if let Some((target, Some(id))) = found
            && router.current_route() == &target
        {
            self.backend.scroll_to_anchor(&id);
        }
        outcome
    }

    /// Gives the current entry of `router` the identity the browser remembers for the page's entry
    /// from before a reload, or a new one no earlier document used. Writes nothing.
    pub fn resume(&mut self, router: &mut RouterState<R>) {
        let state = self.backend.current_state();
        self.position = state.as_ref().map_or(0, |s| s.position);
        self.last = state.as_ref().map_or(0, |s| s.last.max(s.position));
        router.resume_current(
            self.backend.first_entry_id(),
            state.map(|s| (s.entry_id, s.serials)),
        );
        let entry = router.current();
        self.remember(entry.entry_id);
        self.views = Some(entry.views.clone());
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
    pub fn record(&mut self, mode: HistoryMode, route: &R, entry_id: u64, views: &Views) -> bool {
        let url = self.href_for(route);
        let old_url = self.backend.current_href();
        let old_anchor = decode_anchor_from_href(&old_url);
        if extract_relative_part(&old_url) == url
            && self.backend.current_state().is_some_and(|s| s.entry_id == entry_id && s.serials == views.serials())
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
                let last = std::mem::replace(&mut self.last, position + 1);
                self.position += 1;
                if self.backend.push(&url, &self.state_of(entry_id, views)) {
                    self.remember(entry_id);
                } else {
                    (self.position, self.last) = (position, last);
                }
            }
        }
        let anchor = decode_anchor_from_href(&url);
        let new_view = self.views.as_ref() != Some(views);
        self.views = Some(views.clone());
        match anchor {
            Some(anchor) if new_view || old_anchor.as_ref() != Some(&anchor) => {
                self.backend.scroll_to_anchor(&anchor);
            }
            None if new_view => self.backend.scroll_to_top(),
            _ => {}
        }
        true
    }

    /// Where `step` leads in the history of the browser, which may have entries `router` has not
    /// (those of the page before a reload). Changes nothing.
    pub fn plan(&self, router: &mut RouterState<R>, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        let (delta, step) = match step {
            Step::Pop => (-1, step),
            Step::Go(delta) if delta != 0 => (delta, step),
            // The app may have started with entries the browser does not have.
            Step::PopToRoot if self.position_of(router.entries()[0].entry_id).is_some() && self.position > 0 => {
                (-(self.position as isize), step)
            }
            Step::PopToIndex(index)
                if index < router.cursor()
                    && self
                        .position_of(router.entries()[index].entry_id)
                        .is_some() =>
            {
                let target_pos = self.position_of(router.entries()[index].entry_id).unwrap_or(self.position);
                (target_pos as isize - self.position as isize, step)
            }
            Step::PopN(count) if count > 0 => {
                let target_idx = router.cursor().saturating_sub(count);
                if target_idx < router.cursor()
                    && let Some(target_pos) = self.position_of(router.entries()[target_idx].entry_id)
                {
                    (target_pos as isize - self.position as isize, step)
                } else {
                    return router.plan(step);
                }
            }
            Step::Visit(visit) => return self.plan_visit(router, visit),
            step => return router.plan(step),
        };
        let target = i64::from(self.position) + delta as i64;
        let known = self.entry_at(router, delta).map(|e| e.entry_id);
        if let Some(position) = known.and_then(|id| self.position_of(id)) {
            let index = router.entries().iter().position(|e| Some(e.entry_id) == known).unwrap_or(router.cursor());
            let mut plan = router.plan(Step::Go(index as isize - router.cursor() as isize))?;
            plan.position = Some(position);
            return Ok(plan);
        }
        if known.is_none() && (0..=i64::from(self.last)).contains(&target) {
            let mut plan = router.plan(Step::Go(0))?;
            plan.edit = Edit::Travel(delta);
            return Ok(plan);
        }
        router.plan(step)
    }

    /// The entry `delta` steps from the current one in the browser, if `router` knows it.
    pub(crate) fn entry_at<'a>(&self, router: &'a RouterState<R>, delta: isize) -> Option<&'a RouteEntry<R>> {
        let target = i64::from(self.position) + delta as i64;
        let entries = router.entries();
        entries.iter().find(|e| self.position_of(e.entry_id).is_some_and(|p| i64::from(p) == target)).or_else(|| {
            router.entry_at(delta).filter(|e| self.position_of(e.entry_id).is_none())
        })
    }

    fn plan_visit(&self, router: &mut RouterState<R>, mut visit: Visit<R>) -> Result<Plan<R>, NavigationError> {
        let id = visit.entry.entry_id;
        if let Some(position) = self.position_of(id) {
            visit.position = Some(position);
        } else if let Some(position) = visit.position {
            // Something else may stand there by now.
            let gone = position > self.last || self.positions.iter().any(|&(_, at)| at == position);
            visit.index = (!gone).then(|| self.index_for(router, position));
        }
        let position = visit.position;
        let mut plan = router.plan(Step::Visit(visit))?;
        plan.position = position;
        if let Step::Visit(again) = &mut plan.again {
            again.position = position;
        }
        Ok(plan)
    }

    /// Where the browser went by itself, as a plan. `None` if it is where the router already is, or
    /// at an address of someone else. A step the guards refuse is undone in the browser.
    pub fn plan_arrival(&mut self, router: &mut RouterState<R>) -> Option<Result<Plan<R>, NavigationError>> {
        if self.backend.is_going() {
            return None;
        }
        let state = self.backend.current_state();
        if state.as_ref().is_some_and(|s| s.entry_id == router.current().entry_id) {
            // Our own step has arrived.
            self.note_last(router.current());
            return None;
        }
        let (target, anchor) = self.parse_href(&self.backend.current_href())?;
        // An entry without a state is one the browser made after the current one.
        let position = state.as_ref().map_or(self.position + 1, |s| s.position);
        let plan = match state {
            None => router.plan(Step::Adopt(target.clone())),
            Some(state) => {
                let instance_id = router
                    .get_id_ref()
                    .and_then(|f| f(&target))
                    .or_else(|| target.route_instance_id().map(Cow::into_owned));
                let views = Views::of_with_id(&target, instance_id.as_deref(), &state.serials, state.entry_id);
                let entry = RouteEntry { entry_id: state.entry_id, route: target.clone(), instance_id, views };
                let index = Some(self.index_for(router, position));
                router.plan(Step::Visit(Visit { entry, position: Some(position), index, truncate: false }))
            }
        };
        Some(match plan {
            Ok(mut plan) => {
                plan.position = Some(position);
                if let Step::Visit(again) = &mut plan.again {
                    again.position = Some(position);
                }
                // What the browser has may be older than what the router knows.
                plan.redirected |= plan.entry.route != target;
                plan.arrived = Some(anchor);
                Ok(plan)
            }
            Err(err) => {
                self.travel_from(position);
                Err(err)
            }
        })
    }

    /// Notes in the entry the browser shows how many follow it. After a reload nothing else tells,
    /// and what is written while a page goes away may be lost.
    fn note_last(&mut self, entry: &RouteEntry<R>) {
        if self.backend.current_state().is_some_and(|s| s.last != self.last) {
            self.identify_current(entry);
        }
    }

    /// Leaves the entry of a plan nobody carries out, if the browser is there already.
    pub fn refuse(&mut self, plan: &Plan<R>) {
        if let (Some(_), Some(position)) = (&plan.arrived, plan.position) {
            self.travel_from(position);
        }
    }

    fn travel_from(&mut self, position: u32) {
        let delta = self.position as isize - position as isize;
        if delta != 0 {
            self.backend.go(delta);
        }
    }

    fn save_window(&mut self, entry: &RouteEntry<R>) {
        if let Some((x, y)) = self.backend.window_offset().filter(|(x, y)| x.is_finite() && y.is_finite()) {
            let key = entry.state_key();
            self.offsets.retain(|(id, _)| *id != key);
            self.offsets.push_back((key, (x, y)));
            if self.offsets.len() > MAX_SCROLL_ENTRIES { self.offsets.pop_front(); }
        }
    }

    fn restore_window(&mut self, entry: &RouteEntry<R>) -> bool {
        let key = entry.state_key();
        if let Some((_, (x, y))) = self.offsets.iter().find(|(id, _)| *id == key) {
            self.backend.restore_window(*x, *y);
            return true;
        }
        false
    }

    /// Carries out a plan in `router` and in the browser.
    pub fn commit(&mut self, router: &mut RouterState<R>, plan: Plan<R>) -> NavigationTransition<R> {
        let switching = !plan.is_modal() && plan.entry.state_key() != router.current().state_key();
        if switching { self.save_window(router.current()); }
        if let Edit::Append { before: Some(before) } = &plan.edit {
            let entry = router.current().clone();
            self.record(HistoryMode::Replace, before, entry.entry_id, &entry.views);
        }
        let (edit, position, redirected, arrived) =
            (plan.edit.clone(), plan.position, plan.redirected, plan.arrived.clone());
        let transition = router.commit(plan);
        match edit {
            Edit::Travel(delta) => self.backend.go(delta),
            Edit::OpenModal | Edit::CloseModals(_) => {}
            Edit::Append { .. } if arrived.is_some() => {
                self.positions.retain(|&(_, at)| at <= self.position);
                self.position += 1;
                self.last = self.position;
                // The address stays as the browser made it, `#part` included.
                let url = if redirected { self.href_for(&transition.route) } else { self.backend.current_href() };
                self.remember(transition.entry_id);
                self.backend.replace(&url, &self.state_of(transition.entry_id, &transition.views));
            }
            Edit::Append { .. } | Edit::Set | Edit::Stay => {
                self.sync_transition(&transition);
            }
            Edit::Reset { .. } => {
                self.positions.clear();
                let entry = router.current().clone();
                self.record(HistoryMode::Replace, &entry.route, entry.entry_id, &entry.views);
            }
            Edit::Move { .. } | Edit::Insert { .. } => {
                let Some(position) = position else {
                    // The browser never had the entry (of a stack the app started with).
                    let entry = router.current().clone();
                    let url = self.href_for(&entry.route);
                    let pos = self.position;
                    self.positions.retain(|&(id, at)| at != pos || id == entry.entry_id);
                    self.remember(entry.entry_id);
                    self.backend.replace(&url, &self.state_of(entry.entry_id, &entry.views));
                    if !(switching && self.restore_window(&entry)) {
                        if let Some(anchor) = decode_anchor_from_href(&url) {
                            let _ = self.backend.scroll_to_anchor(&anchor);
                        } else {
                            self.backend.scroll_to_top();
                        }
                    }
                    self.views = Some(entry.views);
                    self.sync_effective_head(router.modals(), router.current_route());
                    return transition;
                };
                let delta = position as isize - std::mem::replace(&mut self.position, position) as isize;
                if arrived.is_none() && delta != 0 {
                    self.backend.go(delta);
                }
                self.positions.retain(|&(id, at)| at != position || id == transition.entry_id);
                self.remember(transition.entry_id);
                if redirected {
                    let url = self.href_for(&transition.route);
                    self.backend.replace(&url, &self.state_of(transition.entry_id, &transition.views));
                } else if arrived.is_some() {
                    self.note_last(router.current());
                }
            }
        }
        if !(switching && self.restore_window(router.current()))
            && let Some(anchor) = arrived.flatten().filter(|_| !redirected) {
            self.backend.scroll_to_anchor(&anchor);
        }
        if !transition.is_modal {
            self.views = Some(router.current().views.clone());
        }
        if !matches!(edit, Edit::Travel(_)) {
            self.sync_effective_head(router.modals(), router.current_route());
        }
        transition
    }

    /// Follows the browser to where it went by itself (`popstate`). Returns the new route, or `None`
    /// when nothing changed or a guard refused.
    pub fn handle_popstate(&mut self, router: &mut RouterState<R>) -> Option<R> {
        self.handle_popstate_arrival(router).map(|a| a.route)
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

    /// Where an entry at browser position `position` belongs among the entries of `router`.
    fn index_for(&self, router: &RouterState<R>, position: u32) -> usize {
        router
            .entries()
            .iter()
            .rposition(|e| self.position_of(e.entry_id).is_some_and(|at| at < position))
            .map_or(0, |i| i + 1)
    }

    fn state_of(&self, entry_id: u64, views: &Views) -> EntryState {
        EntryState { entry_id, position: self.position, last: self.last, serials: views.serials().to_vec() }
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
