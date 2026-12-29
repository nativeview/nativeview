//! [`Navigator`], [`TabNavigator`] and the hooks that read the current place.

mod leave;
mod ops;
mod scope;
mod scroll;
mod tabs;

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::ServiceSlots;
use nativeview_reactive::{
    batch, create_effect_in_scope, provide_context_in_scope, FlatStr, LocalSignal, ScopeId, Signal,
};

use crate::deeplink::{DeepLinkConfig, DeepLinkError, UnmatchedDeepLink};
use crate::drain::linking::{drain_matching_routes, drain_matching_routes_with_fallback};
use crate::guard::{guard_fn, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{HistoryMode, NavigationError, NavigationTransition, Plan, RouteEntry, Step, ViewId};

use super::driver::{NavDriver, SharedDriver};

pub use leave::{use_leave_guard, use_leave_guard_while, LeaveAttempt};
pub(crate) use leave::{CurrentView, LeaveGuards, Leaving};
use ops::{NoOps, ScreenOps};
pub use ops::{
    try_use_router, use_active_modal, use_can_pop_sync, use_forbidden_route, use_guard, use_router,
};
pub(crate) use scope::{try_use_route_scope, Destination, RouteOps, RouteScope};
pub use scope::{
    use_params, use_query_state, use_route, use_search_param, use_url_param, use_url_state,
    QueryState, RoutePart, SearchParam, UrlParam, UrlState,
};
pub(crate) use scroll::ScrollHistory;
pub use tabs::{try_use_tab_navigator, use_active_tab, use_tab_navigator, TabNavigator};

/// Edits of the address since the view last updated.
struct Turn<R> {
    entry_id: u64,
    before: R,
    pushed: bool,
}

/// State of one router beside its history.
struct Shared<R: Routable> {
    leave: LeaveGuards,
    scroll: ScrollHistory,
    turn: RefCell<Option<Turn<R>>>,
    links: Option<DeepLinkConfig>,
    tab_index: Option<Signal<u32>>,
    prefetch: RefCell<Option<super::prefetch::RouterPrefetch<R>>>,
}

/// Copyable reactive navigation controller provided by [`super::RouterProvider`] and
/// [`super::Tabs`].
pub struct Navigator<R: Routable> {
    pub(crate) driver: LocalSignal<SharedDriver<R>>,
    pub(crate) rev: Signal<u64>,
    pub(crate) action: LocalSignal<crate::NavigationAction>,
    pub(crate) forbidden: LocalSignal<Option<R>>,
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

/// What the user agreed to: the place, and what is gone there.
#[derive(Clone, PartialEq)]
struct Leads<R> {
    to: R,
    left: Vec<ViewId>,
}

type NavResult<R> = Result<NavigationTransition<R>, NavigationError>;

impl<R: Routable> Navigator<R> {
    /// Creates the navigator of a router in `scope` and provides it, and everything a view reads
    /// its route from, to the subtree.
    pub(crate) fn provide_in_scope(
        scope: ScopeId,
        driver: LocalSignal<SharedDriver<R>>,
        route_uri: Signal<FlatStr>,
        links: Option<DeepLinkConfig>,
        tab_index: Option<Signal<u32>>,
        initial_forbidden: Option<R>,
    ) -> Self {
        let entry = driver.with_untracked(|d| d.borrow().current_entry());
        let _ = route_uri.set_str(&entry.route.to_path());
        let shared = Rc::new(Shared {
            leave: LeaveGuards::new_in_scope(scope),
            scroll: ScrollHistory::default(),
            turn: RefCell::new(None),
            links,
            tab_index,
            prefetch: RefCell::new(None),
        });
        // The operations of the navigator need the navigator: tie the knot with its handles.
        let ops: LocalSignal<Rc<dyn RouteOps<R>>> = LocalSignal::new_in_scope(scope, Rc::new(NoOps));
        let nav = Self {
            driver,
            rev: Signal::new_in_scope(scope, 0),
            action: LocalSignal::new_in_scope(scope, crate::NavigationAction::Snapshot),
            forbidden: LocalSignal::new_in_scope(scope, initial_forbidden),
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
            if let Some(tab_index) = self.shared().tab_index {
                tab_index.set(self.with_driver(NavDriver::active_tab_index));
            }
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

    /// Goes where `step` leads once every guard of what is left agrees.
    pub(super) fn run(&self, step: Step<R>) -> NavResult<R> {
        let attempted = self.target_of_step(&step);
        let plan = match self.plan(step) {
            Ok(plan) => plan,
            Err(NavigationError::Forbidden) => {
                if let Some(route) = attempted {
                    self.forbidden.set(Some(route));
                }
                return Err(NavigationError::Forbidden);
            }
            Err(err) => return Err(err),
        };
        self.go_on(Vec::new(), None, plan)
    }

    fn target_of_step(&self, step: &Step<R>) -> Option<R> {
        match step {
            Step::Push(r)
            | Step::Replace(r)
            | Step::DeepLink(r)
            | Step::Adopt(r)
            | Step::OpenModal(r) => Some(r.clone()),
            Step::Branch { next, .. } => Some(next.clone()),
            Step::Pop => self.previous_route(),
            Step::PopToRoot => Some(self.with_driver(NavDriver::root_entry).route),
            Step::SwitchTab(idx) => {
                if *idx == self.with_driver(NavDriver::active_tab_index) as usize {
                    Some(self.with_driver(NavDriver::root_entry).route)
                } else {
                    self.with_driver(|d| d.tab_entry(*idx)).map(|e| e.route)
                }
            }
            Step::Go(delta) => self.with_driver(|d| d.entry_at(*delta)).map(|e| e.route),
            Step::Visit(v) => Some(v.entry.route.clone()),
            _ => None,
        }
    }

    fn plan(&self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        self.driver.with_untracked(Rc::clone).borrow_mut().plan(step)
    }

    /// Carries out `plan`, after asking the leave guards that did not agree yet. They agreed to
    /// `agreed_to`; a plan that leads elsewhere by now asks everyone again.
    fn go_on(
        &self,
        mut agreed: Vec<u64>,
        agreed_to: Option<&Leads<R>>,
        plan: Plan<R>,
    ) -> NavResult<R> {
        let driver = self.driver.with_untracked(Rc::clone);
        let shown = self.shown();
        let left = plan.left(shown.iter());
        let stay: Vec<ViewId> = shown.iter().flat_map(|e| e.views.iter()).filter(|v| !left.contains(v)).copied().collect();
        let to = if plan.is_modal() { shown[0].route.clone() } else { plan.route().clone() };
        let leads = Leads { to: plan.route().clone(), left };
        if agreed_to.is_some_and(|before| *before != leads) {
            agreed.clear();
        }
        let (nav, before) = (*self, self.rev.peek());
        let again: Rc<dyn Fn(Vec<u64>) -> bool> = {
            let (step, leads) = (plan.again.clone(), leads.clone());
            Rc::new(move |agreed| nav.plan(step.clone()).and_then(|plan| nav.go_on(agreed, Some(&leads), plan)).is_ok())
        };
        let shared = self.shared();
        let leaving = Leaving { left: &leads.left, stay: &stay, to: &to };
        if !shared.leave.all_agree(&leaving, &mut agreed, &again) {
            driver.borrow_mut().refuse(&plan);
            return Err(NavigationError::Held);
        }
        if self.rev.peek() != before {
            // A guard went somewhere itself while it was asked: the plan is of the past.
            driver.borrow_mut().refuse(&plan);
            return Err(NavigationError::Blocked);
        }
        let done = driver.borrow_mut().commit(plan);
        self.action.set(done.action);
        if self.forbidden.with_untracked(Option::is_some) {
            self.forbidden.set(None);
        }
        if !leads.left.is_empty() {
            shared.leave.has_left(&leads.left);
        }
        self.notify_transition();
        Ok(done)
    }

    /// The current entry, then the open modals.
    fn shown(&self) -> Vec<RouteEntry<R>> {
        self.with_driver(|d| std::iter::once(d.current_entry()).chain(d.modals()).collect())
    }

    fn shown_views(&self) -> Vec<ViewId> {
        self.shown().iter().flat_map(|e| e.views.iter()).copied().collect()
    }

    /// Whether a [`use_leave_guard`] of anything on screen would ask before it is left. Tracks the
    /// reader.
    pub fn has_unsaved(&self) -> bool {
        let _ = self.rev.get();
        self.shared().leave.holding(&self.shown_views())
    }

    /// Runs `end`, which ends the app or closes its window, once every [`use_leave_guard`] of what is
    /// on screen agrees. Returns whether it ran right away.
    ///
    /// System Back and the close button of a window get here by themselves; call it for a "Quit"
    /// of your own.
    pub fn end_app(&self, end: impl Fn() + 'static) -> bool {
        self.end_with(Vec::new(), Rc::new(end))
    }

    fn end_with(&self, mut agreed: Vec<u64>, end: Rc<dyn Fn()>) -> bool {
        let (nav, left, to) = (*self, self.shown_views(), self.current_route());
        let again: Rc<dyn Fn(Vec<u64>) -> bool> = {
            let end = Rc::clone(&end);
            Rc::new(move |agreed| nav.end_with(agreed, Rc::clone(&end)))
        };
        let leave = self.shared().leave.clone();
        if !leave.all_agree(&Leaving { left: &left, stay: &[], to: &to }, &mut agreed, &again) {
            return false;
        }
        leave.let_go(agreed);
        end();
        true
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
        self.top_modal_entry().map(|e| e.route)
    }

    pub(crate) fn top_modal_entry(&self) -> Option<RouteEntry<R>> {
        self.with_driver(NavDriver::modals).pop()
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
        self.run(Step::Push(route))
    }

    /// Goes to `route` in place of the current history entry. Views it has in common with the
    /// current route stay mounted.
    pub fn replace(&self, route: R) -> NavResult<R> {
        self.run(Step::Replace(route))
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
        let done = self.run(match new_entry {
            true => Step::Branch { before, next },
            false => Step::Replace(next),
        })?;
        if let Some(turn) = shared.turn.borrow_mut().as_mut() {
            turn.entry_id = done.entry_id;
            turn.pushed |= new_entry;
        }
        Ok(())
    }

    /// Goes back by one entry.
    pub fn pop(&self) -> NavResult<R> {
        self.run(Step::Pop)
    }

    /// Dismisses the top-most modal if one is open, otherwise pops the top route from the stack.
    pub fn pop_or_dismiss(&self) -> NavResult<R> {
        if self.has_modal() { self.dismiss_modal() } else { self.pop() }
    }

    /// Goes back to the first entry.
    pub fn pop_to_root(&self) -> NavResult<R> {
        self.run(Step::PopToRoot)
    }

    /// Goes back (`delta < 0`) or forward by a number of entries.
    pub fn go(&self, delta: isize) -> NavResult<R> {
        self.run(Step::Go(delta))
    }

    /// Applies an inbound deep-link route onto the stack.
    pub fn apply_deep_link(&self, route: R) -> NavResult<R> {
        self.run(Step::DeepLink(route))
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
        self.run(Step::OpenModal(route))
    }

    /// Dismisses the top-most modal overlay.
    pub fn dismiss_modal(&self) -> NavResult<R> {
        self.run(Step::DismissModal)
    }

    /// Dismisses all open modal overlays, returning the count dismissed.
    pub fn dismiss_all_modals(&self) -> usize {
        let count = self.with_driver(NavDriver::modals).len();
        self.run(Step::DismissAllModals).map_or(0, |_| count)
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

    /// Route denied with 403 Forbidden by a guard, if the outlet is currently showing a 403 state.
    #[inline]
    pub fn forbidden_route(&self) -> Option<R> {
        self.forbidden.get()
    }

    /// Returns `true` when the last navigation was denied with [`NavigationError::Forbidden`].
    #[inline]
    pub fn is_forbidden(&self) -> bool {
        self.forbidden.with(Option::is_some)
    }

    /// Clears the active 403 Forbidden state without changing the underlying route stack.
    #[inline]
    pub fn clear_forbidden(&self) {
        if self.forbidden.with_untracked(Option::is_some) {
            self.forbidden.set(None);
        }
    }

    /// Navigates to a validated cross-origin HTTP(S) URL via the attached history backend.
    /// Rejects same-origin URLs, relative paths, credentials, and dangerous schemes
    /// (`javascript:`, `vbscript:`, `data:`, etc.).
    pub fn open_external(&self, href: &str) -> bool {
        self.driver
            .with_untracked(Rc::clone)
            .borrow_mut()
            .navigate_external(href)
    }

    pub(crate) fn set_prefetch(&self, prefetch: super::prefetch::RouterPrefetch<R>) {
        *self.shared().prefetch.borrow_mut() = Some(prefetch);
    }

    /// Triggers split-chunk and router-level `on_prefetch` warming for `route` (deduplicated per
    /// route within the current navigation revision).
    pub fn prefetch(&self, route: &R) {
        if let Some(rp) = self.shared().prefetch.borrow().clone() {
            rp.prefetch(route);
        } else if let Some(chunk_id) = route.split_chunk_id() {
            nativeview_view::prefetch_split_chunk(chunk_id);
        }
    }

    /// Follows the browser to where it went by itself (`popstate`).
    pub fn handle_popstate(&self) -> Option<R> {
        let driver = self.driver.with_untracked(Rc::clone);
        let attempted = driver.borrow().arrival_route();
        let plan = match driver.borrow_mut().plan_arrival()? {
            Ok(plan) => plan,
            Err(NavigationError::Forbidden) => {
                if let Some(route) = attempted {
                    self.forbidden.set(Some(route));
                }
                return None;
            }
            Err(_) => return None,
        };
        self.go_on(Vec::new(), None, plan).ok().map(|done| done.route)
    }
}
