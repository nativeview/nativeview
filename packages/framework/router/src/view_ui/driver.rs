//! Object-safe navigation drivers ([`NavDriver`], [`WebHistoryNavDriver`], [`SharedTabDriver`])
//! backing [`super::Navigator`].

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "devtools")]
use crate::devtools::RouterHistoryEvent;
use crate::guard::{GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{
    NavigationError, NavigationPath, NavigationTransition, Plan, RouteEntry, RouterState, Step,
    ViewId,
};
use crate::tabs::TabRouterState;
use crate::web::{HistoryBackend, TabHistoryMode, WebHistoryAdapter};

pub(crate) struct BoxedGuard<R>(pub(crate) Box<dyn NavigationGuard<R>>);

impl<R> NavigationGuard<R> for BoxedGuard<R> {
    fn check(&self, ctx: &NavigationContext<'_, R>) -> GuardDecision<R> {
        self.0.check(ctx)
    }
}

/// Object-safe navigation state machine interface backing [`super::Navigator<R>`].
///
/// Every navigation is a [`Step`]: [`Self::plan`] says where it leads, [`Self::commit`] goes there.
/// In between, whoever has to agree is asked.
pub trait NavDriver<R: Routable> {
    /// Returns the currently active main-stack [`RouteEntry`].
    fn current_entry(&self) -> RouteEntry<R>;
    /// Returns the root [`RouteEntry`] of the active stack.
    fn root_entry(&self) -> RouteEntry<R>;
    /// Returns the current [`RouteEntry`] of tab `index`, if this driver manages tabs.
    fn tab_entry(&self, _index: usize) -> Option<RouteEntry<R>> {
        None
    }
    /// Returns the entry `delta` steps from the active one, if it is known.
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>>;
    /// Finds the nearest entry index in `0..=cursor` matching `predicate`.
    fn find_pop_to_index(&self, predicate: &dyn Fn(&R) -> bool) -> Option<usize>;
    /// Returns all stack entries strictly behind the active cursor (`0..cursor`, root first).
    fn back_stack_entries(&self) -> Vec<RouteEntry<R>>;
    /// Returns the active stack's entries slice and cursor index for leave-guard accounting.
    fn stack_entries_and_cursor(&self) -> (Vec<RouteEntry<R>>, usize);
    /// Resolves the effective per-instance identity key (`get_id` or `Routable::route_instance_id`)
    /// for `route`.
    fn resolve_instance_id(&self, route: &R) -> Option<String> {
        route.route_instance_id().map(std::borrow::Cow::into_owned)
    }
    /// Captures a versioned [`NavigationPath`] snapshot for cold-restart persistence.
    fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R>;
    /// Returns the outermost views of all tabs' current entries (just the current one for
    /// non-tabbed routers) for [`super::RetentionPolicy::KeepTabs`].
    fn retained_tab_views(&self) -> Vec<ViewId> {
        vec![self.current_entry().views[0]]
    }
    /// Zero-based index of the active tab; `0` without tabs.
    fn active_tab_index(&self) -> u32 {
        0
    }
    /// Returns the open modals, bottom to top.
    fn modals(&self) -> Vec<RouteEntry<R>>;
    /// Returns the active stack depth (`>= 1`).
    fn depth(&self) -> usize;
    /// Returns `true` if back navigation is available.
    fn can_go_back(&self) -> bool;
    /// Synchronously predicts whether a Back action (`dismiss_modal` or `pop`) can succeed
    /// without mutating state (evaluating synchronous guards when popping).
    fn can_pop_sync(&self) -> bool;
    /// Returns `true` if forward navigation is available.
    fn can_go_forward(&self) -> bool;
    /// Returns a passive snapshot of the current navigation state.
    fn snapshot(&self) -> NavigationTransition<R>;
    /// Where `step` leads, with every [`NavigationGuard`] asked. Changes nothing.
    fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError>;
    /// Carries out a plan made for the history as it is.
    fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R>;
    /// Hears that a plan will not be carried out.
    fn refuse(&mut self, _plan: &Plan<R>) {}
    /// Where the browser went by itself, if this driver wraps a history adapter.
    fn plan_arrival(&mut self) -> Option<Result<Plan<R>, NavigationError>> {
        None
    }
    /// Parses the browser's current location route before `plan_arrival` may rewind on refusal.
    fn arrival_route(&self) -> Option<R> {
        None
    }
    /// Position in the browser's history, if this driver follows one.
    fn history_position(&self) -> Option<u32> {
        None
    }
    /// Plans and commits `step` without asking any leave guard.
    fn step(&mut self, step: Step<R>) -> Result<NavigationTransition<R>, NavigationError> {
        let plan = self.plan(step)?;
        Ok(self.commit(plan))
    }
    /// Registers a boxed synchronous [`NavigationGuard`].
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId;
    /// Removes a guard. Returns whether it was registered.
    fn remove_guard(&mut self, id: GuardId) -> bool;

    /// The `href` of a link to `route` inside the app.
    fn href_for(&self, route: &R) -> String {
        route.to_path()
    }
    /// The complete address of `route`, if the app has one of its own.
    fn url_for(&self, _route: &R) -> Option<String> {
        None
    }
    /// The route an address of this app leads to.
    fn route_of(&self, _link: &str) -> Option<R> {
        None
    }
    /// Navigates to a validated cross-origin HTTP(S) URL via the underlying history backend.
    fn navigate_external(&mut self, _href: &str) -> bool {
        false
    }

    /// Browser history for the shared mount and teardown hooks.
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    fn history_backend(&mut self) -> Option<&mut dyn HistoryBackend> { None }

    /// Releases any platform listeners (e.g. `wasm32` `window` `"popstate"`) on router scope dispose.
    fn teardown(&mut self) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
        if let Some(backend) = self.history_backend() { backend.unlisten(); }
    }

    /// Returns a cloned snapshot of history entries for DevTools inspection (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_entries(&self) -> Vec<RouteEntry<R>>;

    /// Returns the active history cursor index for DevTools inspection (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_cursor(&self) -> usize;

    /// Returns a cloned snapshot of open modal entries for DevTools inspection (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_modals(&self) -> Vec<RouteEntry<R>>;

    /// Returns a cloned snapshot of the bounded navigation event log (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_event_log_snapshot(&self) -> Vec<RouterHistoryEvent>;

    /// Clears the bounded navigation event log (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_clear_event_log(&mut self);

    /// Returns optional `(active_tab_index, active_tab_id, tab_count)` for tabbed drivers
    /// (`devtools` feature).
    #[cfg(feature = "devtools")]
    fn devtools_tab_info(&self) -> Option<(usize, String, usize)> {
        None
    }
}

impl<R: Routable> NavDriver<R> for RouterState<R> {
    fn current_entry(&self) -> RouteEntry<R> {
        self.current().clone()
    }
    fn root_entry(&self) -> RouteEntry<R> {
        self.entries()[0].clone()
    }
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        self.entry_at(delta).cloned()
    }
    fn find_pop_to_index(&self, predicate: &dyn Fn(&R) -> bool) -> Option<usize> {
        self.find_pop_to_index(predicate)
    }
    fn back_stack_entries(&self) -> Vec<RouteEntry<R>> {
        self.entries()[..self.cursor()].to_vec()
    }
    fn stack_entries_and_cursor(&self) -> (Vec<RouteEntry<R>>, usize) {
        (self.entries().to_vec(), self.cursor())
    }
    fn resolve_instance_id(&self, route: &R) -> Option<String> {
        RouterState::resolve_instance_id(self, route)
    }
    fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        self.to_navigation_path(schema_version)
    }
    fn modals(&self) -> Vec<RouteEntry<R>> {
        self.modals().to_vec()
    }
    fn depth(&self) -> usize {
        self.depth()
    }
    fn can_go_back(&self) -> bool {
        self.can_go_back()
    }
    fn can_pop_sync(&self) -> bool {
        self.can_pop_sync()
    }
    fn can_go_forward(&self) -> bool {
        self.can_go_forward()
    }
    fn snapshot(&self) -> NavigationTransition<R> {
        self.snapshot()
    }
    fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        self.plan(step)
    }
    fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R> {
        self.commit(plan)
    }
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId {
        self.add_guard(BoxedGuard(guard))
    }
    fn remove_guard(&mut self, id: GuardId) -> bool {
        self.guards_mut().remove(id)
    }
    #[cfg(feature = "devtools")]
    fn devtools_entries(&self) -> Vec<RouteEntry<R>> {
        self.entries().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_cursor(&self) -> usize {
        self.cursor()
    }
    #[cfg(feature = "devtools")]
    fn devtools_modals(&self) -> Vec<RouteEntry<R>> {
        self.modals().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_event_log_snapshot(&self) -> Vec<RouterHistoryEvent> {
        self.event_log().snapshot_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_clear_event_log(&mut self) {
        self.clear_event_log();
    }
}

type HistoryTeardownFn<R, H> = Box<dyn FnOnce(&mut WebHistoryAdapter<R, H>)>;

/// [`NavDriver`] pairing a [`RouterState<R>`] with a [`WebHistoryAdapter<R, H>`].
pub struct WebHistoryNavDriver<R: Routable, H: HistoryBackend> {
    router: RouterState<R>,
    adapter: WebHistoryAdapter<R, H>,
    on_teardown: Option<HistoryTeardownFn<R, H>>,
}

impl<R: Routable, H: HistoryBackend> WebHistoryNavDriver<R, H> {
    /// Pairs a [`RouterState`] with a [`WebHistoryAdapter`].
    pub fn new(router: RouterState<R>, adapter: WebHistoryAdapter<R, H>) -> Self {
        Self {
            router,
            adapter,
            on_teardown: None,
        }
    }

    /// Registers a teardown hook executed when the router scope disposes.
    pub fn with_teardown(
        mut self,
        f: impl FnOnce(&mut WebHistoryAdapter<R, H>) + 'static,
    ) -> Self {
        self.on_teardown = Some(Box::new(f));
        self
    }

    /// Returns a shared reference to the inner [`RouterState`].
    #[inline]
    pub fn router(&self) -> &RouterState<R> {
        &self.router
    }

    /// Returns a shared reference to the inner [`WebHistoryAdapter`].
    #[inline]
    pub fn adapter(&self) -> &WebHistoryAdapter<R, H> {
        &self.adapter
    }

    /// Returns a mutable reference to the inner [`WebHistoryAdapter`].
    #[inline]
    pub fn adapter_mut(&mut self) -> &mut WebHistoryAdapter<R, H> {
        &mut self.adapter
    }
}

impl<R: Routable, H: HistoryBackend> NavDriver<R> for WebHistoryNavDriver<R, H> {
    fn current_entry(&self) -> RouteEntry<R> {
        self.router.current().clone()
    }
    fn root_entry(&self) -> RouteEntry<R> {
        self.router.entries()[0].clone()
    }
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        self.adapter.entry_at(&self.router, delta).cloned()
    }
    fn find_pop_to_index(&self, predicate: &dyn Fn(&R) -> bool) -> Option<usize> {
        self.router.find_pop_to_index(predicate)
    }
    fn back_stack_entries(&self) -> Vec<RouteEntry<R>> {
        self.router.entries()[..self.router.cursor()].to_vec()
    }
    fn stack_entries_and_cursor(&self) -> (Vec<RouteEntry<R>>, usize) {
        (self.router.entries().to_vec(), self.router.cursor())
    }
    fn resolve_instance_id(&self, route: &R) -> Option<String> {
        self.router.resolve_instance_id(route)
    }
    fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        self.router.to_navigation_path(schema_version)
    }
    fn modals(&self) -> Vec<RouteEntry<R>> {
        self.router.modals().to_vec()
    }
    fn depth(&self) -> usize {
        self.router.depth()
    }
    fn can_go_back(&self) -> bool {
        self.router.can_go_back() || self.adapter.has_earlier_entry()
    }
    fn can_pop_sync(&self) -> bool {
        // What an entry of an earlier document needs is only known once the browser is there.
        self.router.can_pop_sync() || (self.adapter.has_earlier_entry() && self.adapter.entry_at(&self.router, -1).is_none())
    }
    fn can_go_forward(&self) -> bool {
        self.router.can_go_forward() || self.adapter.has_later_entry()
    }
    fn snapshot(&self) -> NavigationTransition<R> {
        self.router.snapshot()
    }
    fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        self.adapter.plan(&mut self.router, step)
    }
    fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R> {
        let mut transition = self.adapter.commit(&mut self.router, plan);
        transition.can_go_back = self.can_go_back();
        transition.can_go_forward = self.can_go_forward();
        transition
    }
    fn refuse(&mut self, plan: &Plan<R>) {
        self.adapter.refuse(plan);
    }
    fn plan_arrival(&mut self) -> Option<Result<Plan<R>, NavigationError>> {
        self.adapter.plan_arrival(&mut self.router)
    }
    fn arrival_route(&self) -> Option<R> {
        self.adapter.initial_route()
    }
    fn history_position(&self) -> Option<u32> {
        Some(self.adapter.position())
    }
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId {
        self.router.add_guard(BoxedGuard(guard))
    }
    fn remove_guard(&mut self, id: GuardId) -> bool {
        self.router.guards_mut().remove(id)
    }
    fn href_for(&self, route: &R) -> String {
        self.adapter.href_for(route)
    }
    fn url_for(&self, route: &R) -> Option<String> {
        Some(self.adapter.backend().origin()? + &self.adapter.href_for(route))
    }
    fn route_of(&self, link: &str) -> Option<R> {
        self.adapter.route_of(link)
    }
    fn navigate_external(&mut self, href: &str) -> bool {
        self.adapter.navigate_external(href)
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    fn history_backend(&mut self) -> Option<&mut dyn HistoryBackend> {
        Some(self.adapter.backend_mut())
    }
    fn teardown(&mut self) {
        #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
        self.adapter.backend_mut().unlisten();
        if let Some(f) = self.on_teardown.take() {
            f(&mut self.adapter);
        }
    }
    #[cfg(feature = "devtools")]
    fn devtools_entries(&self) -> Vec<RouteEntry<R>> {
        self.router.entries().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_cursor(&self) -> usize {
        self.router.cursor()
    }
    #[cfg(feature = "devtools")]
    fn devtools_modals(&self) -> Vec<RouteEntry<R>> {
        self.router.modals().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_event_log_snapshot(&self) -> Vec<RouterHistoryEvent> {
        self.router.event_log().snapshot_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_clear_event_log(&mut self) {
        self.router.clear_event_log();
    }
}

pub(crate) struct SharedTabDriver<T: Copy + Eq + Ord + 'static, R: Routable, H: HistoryBackend>(
    pub(crate) Rc<RefCell<TabRouterState<T, R>>>,
    pub(crate) Option<crate::web::TabHistory<T, R, H>>,
);

impl<T: Copy + Eq + Ord + 'static, R: Routable, H: HistoryBackend> NavDriver<R> for SharedTabDriver<T, R, H> {
    fn current_entry(&self) -> RouteEntry<R> {
        self.0.borrow().current().clone()
    }
    fn root_entry(&self) -> RouteEntry<R> {
        self.0.borrow().active_stack().entries()[0].clone()
    }
    fn tab_entry(&self, index: usize) -> Option<RouteEntry<R>> {
        self.0.borrow().tab_current_entry(index).cloned()
    }
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        match &self.1 {
            Some(history) if history.mode() != TabHistoryMode::PerTabStack => {
                history.entry_at(delta).cloned()
            }
            _ => self.0.borrow().active_stack().entry_at(delta).cloned(),
        }
    }
    fn find_pop_to_index(&self, predicate: &dyn Fn(&R) -> bool) -> Option<usize> {
        self.0.borrow().active_stack().find_pop_to_index(predicate)
    }
    fn back_stack_entries(&self) -> Vec<RouteEntry<R>> {
        let tabs = self.0.borrow();
        let stack = tabs.active_stack();
        stack.entries()[..stack.cursor()].to_vec()
    }
    fn stack_entries_and_cursor(&self) -> (Vec<RouteEntry<R>>, usize) {
        let tabs = self.0.borrow();
        let stack = tabs.active_stack();
        (stack.entries().to_vec(), stack.cursor())
    }
    fn resolve_instance_id(&self, route: &R) -> Option<String> {
        self.0.borrow().resolve_instance_id(route)
    }
    fn to_navigation_path(&self, schema_version: u32) -> NavigationPath<R> {
        self.0.borrow().to_navigation_path(schema_version)
    }
    fn retained_tab_views(&self) -> Vec<ViewId> {
        self.0.borrow().tab_current_views()
    }
    fn active_tab_index(&self) -> u32 {
        self.0.borrow().active_tab_index() as u32
    }
    fn modals(&self) -> Vec<RouteEntry<R>> {
        self.0.borrow().modals().to_vec()
    }
    fn depth(&self) -> usize {
        self.0.borrow().depth()
    }
    fn can_go_back(&self) -> bool {
        let cross_tab = self
            .1
            .as_ref()
            .is_some_and(|h| h.mode() != TabHistoryMode::PerTabStack && h.adapter.has_earlier_entry());
        cross_tab || self.0.borrow().can_go_back()
    }
    fn can_pop_sync(&self) -> bool {
        let tabs = self.0.borrow();
        if let Some(h) = &self.1
            && h.mode() != TabHistoryMode::PerTabStack
            && h.adapter.has_earlier_entry()
            && !tabs.has_modal()
        {
            return h.entry_at(-1).is_none_or(|e| tabs.guards().evaluate(
                Some(tabs.current_route()), e.route.clone(), crate::NavigationAction::Pop,
            ).into_result().is_ok());
        }
        tabs.can_pop_sync()
    }
    fn can_go_forward(&self) -> bool {
        match &self.1 {
            Some(h) if h.mode() != TabHistoryMode::PerTabStack => h.adapter.has_later_entry(),
            _ => self.0.borrow().can_go_forward(),
        }
    }
    fn snapshot(&self) -> NavigationTransition<R> {
        let mut snapshot = self.0.borrow().snapshot();
        snapshot.can_go_back = self.can_go_back();
        snapshot.can_go_forward = self.can_go_forward();
        snapshot
    }
    fn plan(&mut self, step: Step<R>) -> Result<Plan<R>, NavigationError> {
        let mut tabs = self.0.borrow_mut();
        match &self.1 {
            Some(history) => history.plan(&mut tabs, step),
            None => tabs.plan(step),
        }
    }
    fn commit(&mut self, plan: Plan<R>) -> NavigationTransition<R> {
        let mut tabs = self.0.borrow_mut();
        match &mut self.1 {
            Some(history) => history.commit(&mut tabs, plan),
            None => tabs.commit(plan),
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    fn history_backend(&mut self) -> Option<&mut dyn HistoryBackend> {
        Some(self.1.as_mut()?.adapter.backend_mut())
    }
    fn plan_arrival(&mut self) -> Option<Result<Plan<R>, NavigationError>> {
        self.1.as_mut()?.arrival(&mut self.0.borrow_mut())
    }
    fn arrival_route(&self) -> Option<R> {
        self.1.as_ref()?.adapter.initial_route()
    }
    fn history_position(&self) -> Option<u32> {
        self.1.as_ref().map(|h| h.adapter.position())
    }
    fn refuse(&mut self, plan: &Plan<R>) {
        if let Some(history) = &mut self.1 { history.adapter.refuse(plan); }
    }
    fn href_for(&self, route: &R) -> String {
        self.1.as_ref().map_or_else(|| route.to_path(), |h| h.adapter.href_for(route))
    }
    fn url_for(&self, route: &R) -> Option<String> {
        let adapter = &self.1.as_ref()?.adapter;
        Some(adapter.backend().origin()? + &adapter.href_for(route))
    }
    fn route_of(&self, link: &str) -> Option<R> {
        self.1.as_ref()?.adapter.route_of(link)
    }
    fn navigate_external(&mut self, href: &str) -> bool {
        self.1.as_mut().is_some_and(|h| h.adapter.navigate_external(href))
    }
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId {
        self.0.borrow_mut().add_guard(BoxedGuard(guard))
    }
    fn remove_guard(&mut self, id: GuardId) -> bool {
        self.0.borrow_mut().remove_guard(id)
    }
    #[cfg(feature = "devtools")]
    fn devtools_entries(&self) -> Vec<RouteEntry<R>> {
        self.0.borrow().active_stack().entries().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_cursor(&self) -> usize {
        self.0.borrow().active_stack().cursor()
    }
    #[cfg(feature = "devtools")]
    fn devtools_modals(&self) -> Vec<RouteEntry<R>> {
        self.0.borrow().modals().to_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_event_log_snapshot(&self) -> Vec<RouterHistoryEvent> {
        self.0.borrow().event_log().snapshot_vec()
    }
    #[cfg(feature = "devtools")]
    fn devtools_clear_event_log(&mut self) {
        self.0.borrow_mut().clear_event_log();
    }
    #[cfg(feature = "devtools")]
    fn devtools_tab_info(&self) -> Option<(usize, String, usize)> {
        let r = self.0.borrow();
        Some((r.active_tab_index(), r.active_tab_id().to_owned(), r.tab_count()))
    }
}

pub(crate) type SharedDriver<R> = Rc<RefCell<dyn NavDriver<R>>>;
