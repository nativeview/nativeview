//! [`Navigator`], [`TabNavigator`] and the hooks that read the current place.

mod actions;
mod bubble;
mod chrome;
mod header;
mod leave;
mod lifecycle;
mod ops;
mod preload;
mod scope;
mod scroll;
mod tabs;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{
    batch, create_effect_in_scope, provide_context_in_scope, FlatStr, LocalSignal, ScopeId, Signal,
};

use crate::deeplink::DeepLinkConfig;
use crate::guard::{guard_fn, GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::{Routable, RoutePresentation};
use crate::stack::{
    HistoryMode, NavDirection, NavigationError, NavigationTransition, Plan, RouteEntry, Step,
    ViewId,
};

use super::driver::{NavDriver, SharedDriver};

pub use actions::OpenLinkError;

pub(crate) use bubble::{BubbleOutcome, NavigatorNode};
pub use bubble::{
    register_drawer_back_handler, try_use_navigation_bubbling, use_navigation_bubbling,
    BubbleNavigator, BubbleResult, NavigatorKind, MAX_NAVIGATOR_BUBBLE_DEPTH,
};
pub(crate) use header::ScreenChromeRegistry;
pub use chrome::{
    BackHistoryEntry, LargeTitleMode, ResolvedScreenChrome, ScreenChrome, SearchScope,
    SearchSubmitHandler, SearchSuggestion, SearchableConfig, ToolbarItem, ToolbarPlacement,
};
pub use header::{
    try_use_active_screen_chrome, use_active_screen_chrome, use_screen_chrome,
    use_screen_chrome_static,
};
pub use leave::{use_leave_guard, use_leave_guard_while, LeaveAttempt};
pub(crate) use leave::{CurrentView, LeaveGuards, Leaving};
pub(crate) use lifecycle::ScreenLifecycleHandle;
pub use lifecycle::{
    on_transition_end, on_transition_start, try_use_is_focused, use_focus_effect, use_is_focused,
    TransitionEvent, TransitionKind,
};
use ops::{NoOps, ScreenOps};
pub use ops::{
    try_use_router, use_active_modal, use_can_pop_sync, use_forbidden_route, use_guard, use_router,
};
pub(crate) use preload::{route_preload_key, PreloadQueue};
pub(crate) use scope::{primary_of, try_use_route_scope, Destination, RouteOps, RouteScope};
pub use scope::{
    use_params, use_query_state, use_route, use_route_instance_id, use_search_param, use_url_param,
    use_url_state, QueryState, RoutePart, SearchParam, UrlParam, UrlState,
};
pub(crate) use scroll::ScrollHistory;
pub(crate) use tabs::TabReselectContext;
pub use tabs::{
    try_use_tab_navigator, use_active_tab, use_tab_navigator, use_tab_reselect,
    use_tab_reselect_for, TabNavigator,
};

/// Edits of the address since the view last updated.
struct Turn<R> {
    entry_id: u64,
    before: R,
    pushed: bool,
}

/// State of one router beside its history.
pub(super) struct Shared<R: Routable> {
    leave: LeaveGuards,
    scroll: ScrollHistory,
    turn: RefCell<Option<Turn<R>>>,
    pub(super) links: Option<DeepLinkConfig>,
    tab_index: Option<Signal<u32>>,
    prefetch: RefCell<Option<super::prefetch::RouterPrefetch<R>>>,
    pub(super) preload: PreloadQueue<R>,
    pub(super) node: RefCell<Option<Rc<NavigatorNode>>>,
    pub(super) shell_lifecycle: ScreenLifecycleHandle,
    pub(super) modal_lifecycle: RefCell<Option<ScreenLifecycleHandle>>,
    pub(super) tab_reselect: RefCell<Option<TabReselectContext>>,
}

/// Copyable reactive navigation controller provided by [`super::RouterProvider`] and
/// [`super::Tabs`].
pub struct Navigator<R: Routable> {
    pub(crate) driver: LocalSignal<SharedDriver<R>>,
    pub(crate) rev: Signal<u64>,
    pub(crate) action: LocalSignal<crate::NavigationAction>,
    pub(crate) direction: LocalSignal<NavDirection>,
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

/// What the user agreed to: the place, and what is gone there.
#[derive(Clone, PartialEq)]
pub(super) struct Leads<R> {
    to: R,
    left: Vec<ViewId>,
}

pub(super) type NavResult<R> = Result<NavigationTransition<R>, NavigationError>;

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
        let has_initial_modal = driver.with_untracked(|d| !d.borrow().modals().is_empty());
        let _ = route_uri.set_str(&entry.route.to_path());
        let shell_lifecycle = ScreenLifecycleHandle::new_in_scope(scope, !has_initial_modal);
        let preload = PreloadQueue::new_in_scope(scope);
        let shared = Rc::new(Shared {
            leave: LeaveGuards::new_in_scope(scope),
            scroll: ScrollHistory::default(),
            turn: RefCell::new(None),
            links,
            tab_index,
            prefetch: RefCell::new(None),
            preload,
            node: RefCell::new(None),
            shell_lifecycle: shell_lifecycle.clone(),
            modal_lifecycle: RefCell::new(None),
            tab_reselect: RefCell::new(None),
        });
        // The operations of the navigator need the navigator: tie the knot with its handles.
        let ops: LocalSignal<Rc<dyn RouteOps<R>>> = LocalSignal::new_in_scope(scope, Rc::new(NoOps));
        let nav = Self {
            driver,
            rev: Signal::new_in_scope(scope, 0),
            action: LocalSignal::new_in_scope(scope, crate::NavigationAction::Snapshot),
            direction: LocalSignal::new_in_scope(scope, NavDirection::Replace),
            forbidden: LocalSignal::new_in_scope(scope, initial_forbidden),
            route_uri,
            scope: RouteScope { entry: LocalSignal::new_in_scope(scope, entry), ops },
            shared: LocalSignal::new_in_scope(scope, Rc::clone(&shared)),
        };
        ops.set(nav.ops_for(None));
        let kind = if shared.tab_index.is_some() {
            NavigatorKind::Tabs
        } else {
            NavigatorKind::Stack
        };
        let node = NavigatorNode::register_in_scope(
            scope,
            kind,
            move || nav.driver.try_with_untracked(|_| ()).is_ok() && nav.can_pop_sync(),
            move || nav.try_local_back(),
            move |uri| nav.try_local_navigate_uri(uri),
        );
        *shared.node.borrow_mut() = Some(node);
        provide_context_in_scope(scope, nav);
        provide_context_in_scope(scope, nav.scope);
        provide_context_in_scope(scope, shared.leave.clone());
        provide_context_in_scope(scope, shell_lifecycle);
        provide_context_in_scope(scope, ScreenChromeRegistry::new_in_scope(scope));
        create_effect_in_scope(scope, move || {
            let _ = nav.rev.get();
            shared.turn.take();
            shared.shell_lifecycle.set_focused(!nav.has_modal());
        });
        nav
    }

    /// What the screen showing `view` can do.
    pub(crate) fn ops_for(self, view: Option<ViewId>) -> Rc<dyn RouteOps<R>> {
        Rc::new(ScreenOps { nav: self, view })
    }

    pub(super) fn shared(&self) -> Rc<Shared<R>> {
        self.shared.with_untracked(Rc::clone)
    }

    pub(crate) fn scroll(&self) -> ScrollHistory {
        self.shared().scroll.clone()
    }

    pub(crate) fn preload_queue(&self) -> PreloadQueue<R> {
        self.shared().preload.clone()
    }

    pub(crate) fn shell_lifecycle(&self) -> ScreenLifecycleHandle {
        self.shared().shell_lifecycle.clone()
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
            | Step::PushWithId { route: r, .. }
            | Step::Replace(r)
            | Step::DeepLink(r)
            | Step::Adopt(r)
            | Step::OpenModal(r) => Some(r.clone()),
            Step::Branch { next, .. } => Some(next.clone()),
            Step::Pop => self.previous_route(),
            Step::PopToRoot => Some(self.with_driver(NavDriver::root_entry).route),
            Step::Reset { routes, .. } | Step::HydrateTab { routes, .. } => routes.last().cloned(),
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
    pub(super) fn go_on(
        &self,
        mut agreed: Vec<u64>,
        agreed_to: Option<&Leads<R>>,
        plan: Plan<R>,
    ) -> NavResult<R> {
        let driver = self.driver.with_untracked(Rc::clone);
        let (stack_entries, cursor, modals) = {
            let d = driver.borrow();
            let (entries, cursor) = d.stack_entries_and_cursor();
            (entries, cursor, d.modals())
        };
        let shown: Vec<RouteEntry<R>> = stack_entries
            .get(cursor)
            .cloned()
            .into_iter()
            .chain(modals.iter().cloned())
            .collect();
        let left = plan.left(&stack_entries, cursor, &modals);
        let stay: Vec<ViewId> = shown
            .iter()
            .flat_map(|e| e.views.iter())
            .filter(|v| !left.contains(v))
            .copied()
            .collect();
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
        let prev_active_tab = self.with_driver(NavDriver::active_tab_index) as usize;
        let is_tab_reselect = matches!(plan.again, Step::SwitchTab(idx) if idx == prev_active_tab);
        let prev_top_modal = self.top_modal_entry().map(|e| e.entry_id);
        let done = driver.borrow_mut().commit(plan);
        let next_top_modal = self.top_modal_entry().map(|e| e.entry_id);
        if prev_top_modal.is_some()
            && prev_top_modal != next_top_modal
            && let Some(modal_lc) = shared.modal_lifecycle.borrow_mut().take()
        {
            modal_lc.set_focused(false);
        }
        self.action.set(done.action);
        self.direction.set(done.direction);
        if self.forbidden.with_untracked(Option::is_some) {
            self.forbidden.set(None);
        }
        if !leads.left.is_empty() {
            shared.leave.has_left(&leads.left);
        }
        self.notify_transition();
        if is_tab_reselect
            && let Some(reselect) = shared.tab_reselect.borrow().clone()
        {
            reselect.emit(prev_active_tab);
        }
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

    /// Returns the route that stays beside the active one, or comes back beside the next, if the active one is a
    /// [`RoutePresentation::Split`] detail. People who came from outside have none.
    pub fn primary_route(&self) -> Option<R> {
        let is_detail = self.current_route().presentation() == RoutePresentation::Split;
        is_detail.then(|| self.primary_entry()).flatten().map(|entry| entry.route)
    }

    /// The entry that stays beside the active one if that is a detail, see [`primary_of`].
    pub(crate) fn primary_entry(&self) -> Option<RouteEntry<R>> {
        self.with_driver(|d| primary_of(|steps| d.entry_at(-steps)))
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
