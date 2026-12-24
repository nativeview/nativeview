//! Object-safe navigation drivers ([`NavDriver`], [`WebHistoryNavDriver`], [`SharedTabDriver`])
//! backing [`super::Navigator`].

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(feature = "devtools")]
use crate::devtools::RouterHistoryEvent;
use crate::guard::{GuardDecision, GuardId, NavigationContext, NavigationGuard};
use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, RouteEntry, RouterState, ViewId};
use crate::tabs::TabRouterState;
use crate::web::{HistoryBackend, WebHistoryAdapter};

pub(crate) struct BoxedGuard<R>(pub(crate) Box<dyn NavigationGuard<R>>);

impl<R> NavigationGuard<R> for BoxedGuard<R> {
    fn check(&self, ctx: &NavigationContext<'_, R>) -> GuardDecision<R> {
        self.0.check(ctx)
    }
}

/// Object-safe navigation state machine interface backing [`super::Navigator<R>`].
pub trait NavDriver<R: Routable> {
    /// Returns the currently active main-stack [`RouteEntry`].
    fn current_entry(&self) -> RouteEntry<R>;
    /// Returns the entry `delta` steps from the active one, if any.
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>>;
    /// Returns the outermost views of all tabs' current entries (just the current one for
    /// non-tabbed routers) for [`super::RetentionPolicy::KeepTabs`].
    fn retained_tab_views(&self) -> Vec<ViewId> {
        vec![self.current_entry().views[0]]
    }
    /// Returns the top-most active modal route, if any.
    fn active_modal(&self) -> Option<R>;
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
    /// Pushes `route` onto the stack.
    fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    /// Replaces the current route entry in place.
    fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    /// Pops the top route entry.
    fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    /// Pops all entries back to the root route.
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    /// Moves the history cursor by `delta`.
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError>;
    /// Applies an inbound deep-link route.
    fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    /// Opens `route` on the modal overlay stack.
    fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    /// Dismisses the top-most modal overlay.
    fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    /// Dismisses all open modal overlays, returning the count dismissed.
    fn dismiss_all_modals(&mut self) -> usize;
    /// Registers a boxed synchronous [`NavigationGuard`].
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId;
    /// Removes a guard. Returns whether it was registered.
    fn remove_guard(&mut self, id: GuardId) -> bool;

    /// Synchronizes an external browser `popstate` transition if this driver wraps a history adapter.
    fn handle_popstate(&mut self) -> Option<R> {
        None
    }
    /// The route a `popstate` that was not handled yet leads to, and its distance in history.
    fn popstate_target(&self) -> Option<(R, isize)> {
        None
    }
    /// Steps `distance` entries in the browser's history only; `popstate` brings the result.
    fn travel(&mut self, _distance: isize) {}
    /// Whether the browser is still on its way to an entry.
    fn is_going(&self) -> bool {
        false
    }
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

    /// Releases any platform listeners (e.g. `wasm32` `window` `"popstate"`) on router scope dispose.
    fn teardown(&mut self) {}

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
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        self.entry_at(delta).cloned()
    }
    fn active_modal(&self) -> Option<R> {
        self.active_modal().map(|e| e.route.clone())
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
    fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.push(route)
    }
    fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.replace(route)
    }
    fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop()
    }
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.pop_to_root()
    }
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.go(delta)
    }
    fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.apply_deep_link(route)
    }
    fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.open_modal(route)
    }
    fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.dismiss_modal()
    }
    fn dismiss_all_modals(&mut self) -> usize {
        self.dismiss_all_modals()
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
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        self.router.entry_at(delta).cloned()
    }
    fn active_modal(&self) -> Option<R> {
        self.router.active_modal().map(|e| e.route.clone())
    }
    fn depth(&self) -> usize {
        self.router.depth()
    }
    fn can_go_back(&self) -> bool {
        self.router.can_go_back() || self.adapter.has_earlier_entry()
    }
    fn can_pop_sync(&self) -> bool {
        self.router.can_pop_sync()
    }
    fn can_go_forward(&self) -> bool {
        self.router.can_go_forward()
    }
    fn snapshot(&self) -> NavigationTransition<R> {
        self.router.snapshot()
    }
    fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let tr = self.router.push(route)?;
        self.adapter.sync_transition(&tr);
        Ok(tr)
    }
    fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let tr = self.router.replace(route)?;
        self.adapter.sync_transition(&tr);
        Ok(tr)
    }
    fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        if !self.router.can_go_back() && self.adapter.has_earlier_entry() {
            // An entry of an earlier document: the browser knows it, `popstate` brings it.
            self.adapter.backend_mut().go(-1);
            self.handle_popstate();
            return Ok(self.router.snapshot());
        }
        let target = self.router.entry_at(-1).map(|e| e.entry_id);
        let tr = self.router.pop()?;
        self.adapter.step(&self.router, target);
        Ok(tr)
    }
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        let target = self.router.entries().first().map(|e| e.entry_id);
        let tr = self.router.pop_to_root()?;
        self.adapter.step(&self.router, target);
        Ok(tr)
    }
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        let target = self.router.entry_at(delta).map(|e| e.entry_id);
        let tr = self.router.go(delta)?;
        self.adapter.step(&self.router, target);
        Ok(tr)
    }
    fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let tr = self.router.apply_deep_link(route)?;
        self.adapter.sync_transition(&tr);
        Ok(tr)
    }
    fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.router.open_modal(route)
    }
    fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.router.dismiss_modal()
    }
    fn dismiss_all_modals(&mut self) -> usize {
        self.router.dismiss_all_modals()
    }
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) -> GuardId {
        self.router.add_guard(BoxedGuard(guard))
    }
    fn remove_guard(&mut self, id: GuardId) -> bool {
        self.router.guards_mut().remove(id)
    }
    fn handle_popstate(&mut self) -> Option<R> {
        self.adapter.handle_popstate(&mut self.router)
    }
    fn popstate_target(&self) -> Option<(R, isize)> {
        self.adapter.popstate_target(&self.router)
    }
    fn travel(&mut self, distance: isize) {
        self.adapter.backend_mut().go(distance);
    }
    fn is_going(&self) -> bool {
        self.adapter.backend().is_going()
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
    fn teardown(&mut self) {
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

pub(crate) struct SharedTabDriver<T: Copy + Eq + Ord + 'static, R: Routable>(
    pub(crate) Rc<RefCell<TabRouterState<T, R>>>,
);

impl<T: Copy + Eq + Ord + 'static, R: Routable> NavDriver<R> for SharedTabDriver<T, R> {
    fn current_entry(&self) -> RouteEntry<R> {
        self.0.borrow().current().clone()
    }
    fn entry_at(&self, delta: isize) -> Option<RouteEntry<R>> {
        self.0.borrow().active_stack().entry_at(delta).cloned()
    }
    fn retained_tab_views(&self) -> Vec<ViewId> {
        self.0.borrow().tab_current_views()
    }
    fn active_modal(&self) -> Option<R> {
        self.0.borrow().active_modal().map(|e| e.route.clone())
    }
    fn depth(&self) -> usize {
        self.0.borrow().depth()
    }
    fn can_go_back(&self) -> bool {
        self.0.borrow().can_go_back()
    }
    fn can_pop_sync(&self) -> bool {
        self.0.borrow().can_pop_sync()
    }
    fn can_go_forward(&self) -> bool {
        self.0.borrow().can_go_forward()
    }
    fn snapshot(&self) -> NavigationTransition<R> {
        self.0.borrow().snapshot()
    }
    fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().push(route)
    }
    fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().replace(route)
    }
    fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().pop()
    }
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().pop_to_root()
    }
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().go(delta)
    }
    fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().apply_deep_link(route)
    }
    fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().open_modal(route)
    }
    fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        self.0.borrow_mut().dismiss_modal()
    }
    fn dismiss_all_modals(&mut self) -> usize {
        self.0.borrow_mut().dismiss_all_modals()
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
