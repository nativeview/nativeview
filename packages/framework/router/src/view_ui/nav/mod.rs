//! [`Navigator`], [`TabNavigator`] and the hooks that read the current place.

mod leave;
mod scope;
mod scroll;
mod tabs;

use std::any::Any;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::ServiceSlots;
use nativeview_reactive::{
    batch, create_effect_in_scope, on_cleanup, provide_context_in_scope, try_use_context, FlatStr,
    LocalSignal, Memo, ScopeId, Signal,
};

use crate::deeplink::{DeepLinkConfig, DeepLinkError, UnmatchedDeepLink};
use crate::drain::linking::{drain_matching_routes, drain_matching_routes_with_fallback};
use crate::guard::{guard_fn, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{HistoryMode, NavigationError, NavigationTransition, RouteEntry, ViewId};

use super::driver::{NavDriver, SharedDriver};

pub use leave::{use_leave_guard, use_leave_guard_while, LeaveAttempt};
pub(crate) use leave::{CurrentView, LeaveGuards};
pub(crate) use scope::{try_use_route_scope, Destination, RouteOps, RouteScope};
pub use scope::{use_params, use_route, use_url_state, RoutePart, UrlState};
pub(crate) use scroll::ScrollHistory;
pub use tabs::{try_use_tab_navigator, use_active_tab, use_tab_navigator, TabNavigator};

/// Edits of the address since the view last updated.
struct Turn<R> {
    entry_id: u64,
    before: R,
    pushed: bool,
}

/// State of one router beside its history.
struct Shared<R> {
    leave: LeaveGuards,
    scroll: ScrollHistory,
    turn: RefCell<Option<Turn<R>>>,
    links: Option<DeepLinkConfig>,
}

/// Copyable reactive navigation controller provided by [`super::RouterProvider`] and
/// [`super::Tabs`].
pub struct Navigator<R: Routable> {
    pub(crate) driver: LocalSignal<SharedDriver<R>>,
    pub(crate) rev: Signal<u64>,
    route_uri: Signal<FlatStr>,
    scope: RouteScope<R>,
    shared: LocalSignal<Rc<Shared<R>>>,
}

impl<R: Routable> Copy for Navigator<R> {}

impl<R: Routable> Clone for Navigator<R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

/// Why [`Navigator::open_link`] did not open a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenLinkError {
    /// The link does not lead to a place in this app.
    Link(DeepLinkError),
    /// The place exists, but a guard refused to go there.
    Navigation(NavigationError),
}

impl fmt::Display for OpenLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(err) => err.fmt(f),
            Self::Navigation(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for OpenLinkError {}

type NavResult<R> = Result<NavigationTransition<R>, NavigationError>;

impl<R: Routable> Navigator<R> {
    /// Creates the navigator of a router in `scope` and provides it, and everything a view reads
    /// its route from, to the subtree.
    pub(crate) fn provide_in_scope(
        scope: ScopeId,
        driver: LocalSignal<SharedDriver<R>>,
        route_uri: Signal<FlatStr>,
        links: Option<DeepLinkConfig>,
    ) -> Self {
        let entry = driver.with_untracked(|d| d.borrow().current_entry());
        let _ = route_uri.set_str(&entry.route.to_path());
        let shared = Rc::new(Shared {
            leave: LeaveGuards::default(),
            scroll: ScrollHistory::default(),
            turn: RefCell::new(None),
            links,
        });
        // The operations of the navigator need the navigator: tie the knot with its handles.
        let ops: LocalSignal<Rc<dyn RouteOps<R>>> = LocalSignal::new_in_scope(scope, Rc::new(NoOps));
        let nav = Self {
            driver,
            rev: Signal::new_in_scope(scope, 0),
            route_uri,
            scope: RouteScope { entry: LocalSignal::new_in_scope(scope, entry), ops },
            shared: LocalSignal::new_in_scope(scope, Rc::clone(&shared)),
        };
        ops.set(nav.ops_for(None));
        provide_context_in_scope(scope, nav);
        provide_context_in_scope(scope, nav.scope);
        provide_context_in_scope(scope, shared.leave.clone());
        create_effect_in_scope(scope, move || {
            let _ = nav.rev.get();
            shared.turn.take();
        });
        nav
    }

    /// What the screen showing `view` can do.
    pub(crate) fn ops_for(self, view: Option<ViewId>) -> Rc<dyn RouteOps<R>> {
        Rc::new(ScreenOps { nav: self, view })
    }

    fn shared(&self) -> Rc<Shared<R>> {
        self.shared.with_untracked(Rc::clone)
    }

    pub(crate) fn scroll(&self) -> ScrollHistory {
        self.shared().scroll.clone()
    }

    pub(super) fn notify_transition(&self) {
        let entry = self.current_entry();
        batch(|| {
            let _ = self.route_uri.set_str(&entry.route.to_path());
            self.scope.show(&entry);
            self.rev.set(self.rev.peek().wrapping_add(1));
        });
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn notify_external_sync(&self) {
        self.notify_transition();
    }

    pub(super) fn with_driver<Out>(&self, f: impl FnOnce(&(dyn NavDriver<R> + 'static)) -> Out) -> Out {
        let rc = self.driver.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&*borrowed)
    }

    /// Runs one step on the history and tells the views.
    pub(super) fn step<Out>(
        &self,
        f: impl FnOnce(&mut (dyn NavDriver<R> + 'static)) -> Result<Out, NavigationError>,
    ) -> Result<Out, NavigationError> {
        let rc = self.driver.with_untracked(Rc::clone);
        let (done, going) = {
            let mut driver = rc.borrow_mut();
            let done = f(&mut *driver);
            (done, driver.is_going())
        };
        if !going {
            self.shared().leave.close();
        }
        if done.is_ok() {
            self.notify_transition();
        }
        done
    }

    /// Whether the views may be left for `target`; `again` repeats the step otherwise.
    pub(super) fn may_leave(&self, target: Option<&R>, again: impl Fn(Self) + 'static) -> Result<(), NavigationError> {
        let nav = *self;
        match target {
            Some(to) if !self.shared().leave.may_leave(&self.current_entry(), to, move || again(nav)) => {
                Err(NavigationError::Blocked)
            }
            _ => Ok(()),
        }
    }

    /// Flat revision signal bumped on every committed transition.
    #[inline]
    pub fn rev_signal(&self) -> Signal<u64> {
        self.rev
    }

    /// Flat canonical route URI signal stored in `StateSlab` for SSR/hot-reload snapshots.
    #[inline]
    pub fn uri_signal(&self) -> Signal<FlatStr> {
        self.route_uri
    }

    /// Returns the currently active main-stack route.
    pub fn current_route(&self) -> R {
        self.current_entry().route
    }

    /// Returns the currently active main-stack [`RouteEntry`].
    pub fn current_entry(&self) -> RouteEntry<R> {
        self.with_driver(NavDriver::current_entry)
    }

    /// Returns the route immediately below the active entry, if any.
    pub fn previous_route(&self) -> Option<R> {
        self.previous_entry().map(|e| e.route)
    }

    /// Returns the [`RouteEntry`] immediately below the active entry, if any.
    pub fn previous_entry(&self) -> Option<RouteEntry<R>> {
        self.with_driver(|d| d.entry_at(-1))
    }

    pub(crate) fn retained_tab_views(&self) -> Vec<ViewId> {
        self.with_driver(NavDriver::retained_tab_views)
    }

    /// Returns the top-most open modal route, if any.
    pub fn active_modal(&self) -> Option<R> {
        self.with_driver(NavDriver::active_modal)
    }

    /// Returns `true` if at least one modal overlay is open.
    pub fn has_modal(&self) -> bool {
        self.active_modal().is_some()
    }

    /// Returns the active stack depth (`>= 1`).
    pub fn depth(&self) -> usize {
        self.with_driver(NavDriver::depth)
    }

    /// Returns `true` if back navigation is available.
    pub fn can_go_back(&self) -> bool {
        self.with_driver(NavDriver::can_go_back)
    }

    /// Synchronously predicts whether a Back action (`dismiss_modal` or `pop`) can succeed
    /// without mutating router state (evaluating synchronous guards when popping). A
    /// [`use_leave_guard`] does not count: it wants to be asked.
    pub fn can_pop_sync(&self) -> bool {
        self.with_driver(NavDriver::can_pop_sync)
    }

    /// Returns `true` if forward navigation is available.
    pub fn can_go_forward(&self) -> bool {
        self.with_driver(NavDriver::can_go_forward)
    }

    /// Returns a passive snapshot of the current router state.
    pub fn snapshot(&self) -> NavigationTransition<R> {
        self.with_driver(NavDriver::snapshot)
    }

    /// Goes to `route` as a new history entry. Views it has in common with the current route stay
    /// mounted.
    pub fn push(&self, route: R) -> NavResult<R> {
        let again = route.clone();
        self.may_leave(Some(&route), move |nav| drop(nav.push(again.clone())))?;
        self.step(|d| d.push(route))
    }

    /// Goes to `route` in place of the current history entry. Views it has in common with the
    /// current route stay mounted.
    pub fn replace(&self, route: R) -> NavResult<R> {
        let again = route.clone();
        self.may_leave(Some(&route), move |nav| drop(nav.replace(again.clone())))?;
        self.step(|d| d.replace(route))
    }

    /// Changes parts of the current route with `f` in one step.
    ///
    /// With [`HistoryMode::Push`], all edits made before the view next updates share one new
    /// history entry, and the entry they started from keeps what it showed.
    pub fn edit(&self, mode: HistoryMode, f: impl Fn(&mut R) + Clone + 'static) -> Result<(), NavigationError> {
        let current = self.current_entry();
        let mut next = current.route.clone();
        f(&mut next);
        self.apply_edit(mode, current, next)
    }

    fn apply_edit(&self, mode: HistoryMode, current: RouteEntry<R>, next: R) -> Result<(), NavigationError> {
        if next == current.route {
            return Ok(());
        }
        let again = next.clone();
        self.may_leave(Some(&next), move |nav| {
            let _ = match mode {
                HistoryMode::Replace => nav.replace(again.clone()),
                HistoryMode::Push => nav.push(again.clone()),
            };
        })?;
        let shared = self.shared();
        let turn = shared.turn.take().filter(|t| t.entry_id == current.entry_id);
        let (before, pushed) = match turn {
            Some(turn) => (turn.before, turn.pushed),
            None => (current.route, false),
        };
        let new_entry = mode == HistoryMode::Push && !pushed;
        // Updating the views ends the turn; whether that happened during the step tells whether
        // later edits still belong to this one.
        shared.turn.replace(Some(Turn { entry_id: current.entry_id, before: before.clone(), pushed }));
        let done = self.step(|d| {
            if new_entry && d.current_entry().route != before {
                d.replace(before.clone())?;
            }
            if new_entry { d.push(next) } else { d.replace(next) }
        })?;
        if let Some(turn) = shared.turn.borrow_mut().as_mut() {
            turn.entry_id = done.entry_id;
            turn.pushed |= new_entry;
        }
        Ok(())
    }

    /// Pops the top route from the history stack.
    pub fn pop(&self) -> NavResult<R> {
        self.may_leave(self.previous_route().as_ref(), |nav| drop(nav.pop()))?;
        self.step(NavDriver::pop)
    }

    /// Dismisses the top-most modal if one is open, otherwise pops the top route from the stack.
    pub fn pop_or_dismiss(&self) -> NavResult<R> {
        if self.has_modal() { self.dismiss_modal() } else { self.pop() }
    }

    /// Pops all entries above the root route.
    pub fn pop_to_root(&self) -> NavResult<R> {
        let root = self.with_driver(|d| d.entry_at(1 - d.depth() as isize));
        self.may_leave(root.map(|e| e.route).as_ref(), |nav| drop(nav.pop_to_root()))?;
        self.step(NavDriver::pop_to_root)
    }

    /// Moves the history cursor by `delta` without truncating forward history.
    pub fn go(&self, delta: isize) -> NavResult<R> {
        let target = self.with_driver(|d| d.entry_at(delta)).map(|e| e.route);
        self.may_leave(target.as_ref(), move |nav| drop(nav.go(delta)))?;
        self.step(|d| d.go(delta))
    }

    /// Applies an inbound deep-link route onto the stack.
    pub fn apply_deep_link(&self, route: R) -> NavResult<R> {
        let again = route.clone();
        self.may_leave(Some(&route), move |nav| drop(nav.apply_deep_link(again.clone())))?;
        self.step(|d| d.apply_deep_link(route))
    }

    /// The link to `route` for other people and devices.
    ///
    /// In a browser, its address. Elsewhere, what [`DeepLinkConfig::link_for`] makes of the
    /// configuration given to `with_deep_links`; without one, the bare path. [`Self::open_link`]
    /// reads all of them.
    pub fn link_to(&self, route: &R) -> String {
        if let Some(url) = self.with_driver(|d| d.url_for(route)) {
            return url;
        }
        let path = route.to_path();
        let links = &self.shared().links;
        links.as_ref().and_then(|links| links.link_for(&path)).unwrap_or(path)
    }

    /// The link to the current place: its view, selection and everything else in the address.
    pub fn current_link(&self) -> String {
        self.link_to(&self.current_route())
    }

    /// Goes to the place `link` leads to, as a new history entry.
    pub fn open_link(&self, link: &str) -> Result<NavigationTransition<R>, OpenLinkError> {
        let route = match self.with_driver(|d| d.route_of(link)) {
            Some(route) => route,
            None => {
                let shared = self.shared();
                let default = DeepLinkConfig::new();
                let links = shared.links.as_ref().unwrap_or(&default);
                links.match_uri::<R>(link).map_err(OpenLinkError::Link)?.route
            }
        };
        self.apply_deep_link(route).map_err(OpenLinkError::Navigation)
    }

    /// Drains up to [`crate::MAX_PENDING_URLS`] pending deep-link URLs (`take_pending_url()`, the
    /// linking queue only) from Direct-FFI or `ServiceSlots`, matches each against `config`, and
    /// applies every matched route via [`Self::apply_deep_link`]. Notification taps drain through
    /// [`crate::drain_notification_routes`] (automatic under `with_deep_links`).
    pub fn drain_pending_deep_links(
        &self,
        config: &DeepLinkConfig,
        host: Option<&DirectHostHandle>,
        slots: Option<&ServiceSlots>,
    ) -> usize {
        drain_matching_routes::<R>(config, host, slots, |route| drop(self.apply_deep_link(route)))
    }

    /// Like [`Self::drain_pending_deep_links`], invoking `on_unmatched` for any URL that fails to
    /// match a compiled-in route; returning `Some(route)` applies that fallback route.
    pub fn drain_pending_deep_links_with_fallback(
        &self,
        config: &DeepLinkConfig,
        host: Option<&DirectHostHandle>,
        slots: Option<&ServiceSlots>,
        on_unmatched: impl FnMut(&UnmatchedDeepLink) -> Option<R>,
    ) -> usize {
        drain_matching_routes_with_fallback::<R>(
            config,
            host,
            slots,
            |route| drop(self.apply_deep_link(route)),
            on_unmatched,
        )
    }

    /// Opens `route` inside the isolated modal overlay stack.
    pub fn open_modal(&self, route: R) -> NavResult<R> {
        self.step(|d| d.open_modal(route))
    }

    /// Dismisses the top-most modal overlay.
    pub fn dismiss_modal(&self) -> NavResult<R> {
        self.step(NavDriver::dismiss_modal)
    }

    /// Dismisses all open modal overlays, returning the count dismissed.
    pub fn dismiss_all_modals(&self) -> usize {
        let rc = self.driver.with_untracked(Rc::clone);
        let count = rc.borrow_mut().dismiss_all_modals();
        if count > 0 {
            self.notify_transition();
        }
        count
    }

    /// Registers a synchronous [`NavigationGuard`] for as long as the router lives, or until
    /// [`Self::remove_guard`]. [`use_guard`] registers one for as long as a view lives.
    pub fn add_guard(&self, guard: impl NavigationGuard<R> + 'static) -> GuardId {
        let rc = self.driver.with_untracked(Rc::clone);
        rc.borrow_mut().add_guard_boxed(Box::new(guard))
    }

    /// Registers a synchronous closure guard, see [`Self::add_guard`].
    pub fn add_guard_fn<F>(&self, f: F) -> GuardId
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.add_guard(guard_fn(f))
    }

    /// Removes a guard. Returns whether it was registered.
    pub fn remove_guard(&self, id: GuardId) -> bool {
        self.driver.try_with_untracked(Rc::clone).is_ok_and(|d| d.borrow_mut().remove_guard(id))
    }

    /// Synchronizes an external browser `popstate` event into the active history-backed driver.
    pub fn handle_popstate(&self) -> Option<R> {
        if let Some((target, distance)) = self.with_driver(NavDriver::popstate_target)
            && self.may_leave(Some(&target), move |nav| nav.travel(distance)).is_err()
        {
            let rc = self.driver.with_untracked(Rc::clone);
            rc.borrow_mut().travel(-distance);
            return None;
        }
        self.step(|d| d.handle_popstate().ok_or(NavigationError::Blocked)).ok()
    }

    /// Steps `distance` entries in the browser's history; `popstate` brings the result.
    fn travel(&self, distance: isize) {
        let rc = self.driver.with_untracked(Rc::clone);
        let going = {
            let mut driver = rc.borrow_mut();
            driver.travel(distance);
            driver.is_going()
        };
        if !going {
            let _ = self.handle_popstate();
        }
    }
}

struct NoOps;

impl<R: Routable> RouteOps<R> for NoOps {
    fn href(&self, route: &R) -> String {
        route.to_path()
    }
    fn navigate(&self, _: R, _: Destination) -> Result<(), NavigationError> {
        Err(NavigationError::Blocked)
    }
    fn edit(&self, _: HistoryMode, _: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        Err(NavigationError::Blocked)
    }
    fn part_of(&self, _: &dyn Any) -> Option<R> {
        None
    }
}

/// Operations of a screen of the outermost outlet, or of the frame around it (`view: None`).
struct ScreenOps<R: Routable> {
    nav: Navigator<R>,
    view: Option<ViewId>,
}

impl<R: Routable> RouteOps<R> for ScreenOps<R> {
    fn href(&self, route: &R) -> String {
        self.nav.with_driver(|d| d.href_for(route))
    }

    fn navigate(&self, route: R, to: Destination) -> Result<(), NavigationError> {
        match to {
            Destination::History(HistoryMode::Push) => self.nav.push(route),
            Destination::History(HistoryMode::Replace) => self.nav.replace(route),
            Destination::Modal => self.nav.open_modal(route),
        }
        .map(drop)
    }

    fn edit(&self, mode: HistoryMode, f: &mut dyn FnMut(&mut R)) -> Result<(), NavigationError> {
        let current = self.nav.current_entry();
        if self.view.is_some_and(|view| current.views.first() != Some(&view)) {
            // A late write of a screen in the background must not change another one's address.
            return Err(NavigationError::NotShown);
        }
        let mut next = current.route.clone();
        f(&mut next);
        self.nav.apply_edit(mode, current, next)
    }

    #[expect(clippy::disallowed_methods, reason = "leave guards of nested routes do not know the outermost type")]
    fn part_of(&self, outermost: &dyn Any) -> Option<R> {
        outermost.downcast_ref::<R>().cloned()
    }
}

/// Registers `guard` for as long as the current view lives. To ask before unsaved work is lost,
/// use [`use_leave_guard`].
pub fn use_guard<R: Routable>(guard: impl NavigationGuard<R> + 'static) {
    let nav = use_router::<R>();
    let id = nav.add_guard(guard);
    on_cleanup(move || {
        nav.remove_guard(id);
    });
}

/// Returns the [`Navigator<R>`] from the nearest enclosing [`RouterProvider`] or [`Tabs`].
pub fn use_router<R: Routable>() -> Navigator<R> {
    try_use_router::<R>().expect("use_router called outside a RouterProvider or Tabs scope")
}

/// Fallible variant of [`use_router`].
pub fn try_use_router<R: Routable>() -> Option<Navigator<R>> {
    try_use_context::<Navigator<R>>()
}

/// Returns a reactive [`Memo<Option<R>>`] tracking the top-most modal route.
pub fn use_active_modal<R: Routable>() -> Memo<Option<R>> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.active_modal()
    })
}

/// Returns a reactive [`Memo<bool>`] tracking synchronous [`Navigator::can_pop_sync`].
pub fn use_can_pop_sync<R: Routable>() -> Memo<bool> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.can_pop_sync()
    })
}
