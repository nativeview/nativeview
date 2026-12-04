//! `nativeview-reactive` + `nativeview-view` router integration (`feature = "view"`).
//!
//! Provides zero-VDOM reactive routing primitives:
//! - [`NavDriver`], [`WebHistoryNavDriver`], [`Navigator`], and [`TabNavigator`] backed by
//!   `StateSlab` (`Signal<FlatStr>` / `Signal<u64>`) and `use_local_from` rehydration with
//!   `on_cleanup` history teardown.
//! - Reactive hooks: [`use_router`] / [`use_navigator`], [`try_use_router`] / [`try_use_navigator`],
//!   [`use_route`], [`use_params`], [`use_query`], [`use_active_modal`], [`use_tab_navigator`],
//!   [`try_use_tab_navigator`], and [`use_active_tab`].
//! - Declarative `View` components: [`RouterProvider`], [`Tabs`] (alias [`TabRouterProvider`]),
//!   [`Outlet`], [`ModalHost`], and [`Link`].

mod components;
mod elements;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{
    batch, try_use_context, FlatStr, LocalSignal, Memo, Signal,
};
use nativeview_view::{AnyView, View};

use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::query::QueryParams;
use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, RouterState};
use crate::tabs::TabRouterState;
use crate::web::{HistoryBackend, WebHistoryAdapter};

pub use components::{RouterProvider, TabRouterProvider, Tabs};
pub use elements::{Link, ModalHost, Outlet};

/// Cloneable route-rendering closure for [`RouterProvider`], [`Tabs`], and [`ModalHost`].
pub struct RouteRenderer<R: Routable>(Rc<dyn Fn(&R) -> AnyView>);

impl<R: Routable> RouteRenderer<R> {
    pub fn new<V: View + 'static>(f: impl Fn(&R) -> V + 'static) -> Self {
        Self(Rc::new(move |route| AnyView::new(f(route))))
    }

    #[inline]
    pub fn render(&self, route: &R) -> AnyView {
        (self.0)(route)
    }
}

impl<R: Routable> Clone for RouteRenderer<R> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<R: Routable> PartialEq for RouteRenderer<R> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

struct BoxedGuard<R>(Box<dyn NavigationGuard<R>>);

impl<R> NavigationGuard<R> for BoxedGuard<R> {
    fn check(&self, ctx: &NavigationContext<'_, R>) -> GuardDecision<R> {
        self.0.check(ctx)
    }
}

/// Object-safe navigation state machine interface backing [`Navigator<R>`].
pub trait NavDriver<R: Routable> {
    fn current_route(&self) -> R;
    fn active_modal(&self) -> Option<R>;
    fn depth(&self) -> usize;
    fn can_go_back(&self) -> bool;
    fn can_go_forward(&self) -> bool;
    fn snapshot(&self) -> NavigationTransition<R>;
    fn push(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn replace(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn pop(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError>;
    fn apply_deep_link(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn open_modal(&mut self, route: R) -> Result<NavigationTransition<R>, NavigationError>;
    fn dismiss_modal(&mut self) -> Result<NavigationTransition<R>, NavigationError>;
    fn dismiss_all_modals(&mut self) -> usize;
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>);

    /// Synchronizes an external browser `popstate` transition if this driver wraps a history adapter.
    fn handle_popstate(&mut self) -> Option<R> {
        None
    }

    /// Releases any platform listeners (e.g. `wasm32` `window` `"popstate"`) on router scope dispose.
    fn teardown(&mut self) {}
}

impl<R: Routable> NavDriver<R> for RouterState<R> {
    fn current_route(&self) -> R {
        self.current_route().clone()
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
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) {
        self.add_guard(BoxedGuard(guard));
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
    pub fn new(router: RouterState<R>, adapter: WebHistoryAdapter<R, H>) -> Self {
        Self {
            router,
            adapter,
            on_teardown: None,
        }
    }

    pub fn with_teardown(
        mut self,
        f: impl FnOnce(&mut WebHistoryAdapter<R, H>) + 'static,
    ) -> Self {
        self.on_teardown = Some(Box::new(f));
        self
    }

    #[inline]
    pub fn router(&self) -> &RouterState<R> {
        &self.router
    }

    #[inline]
    pub fn adapter(&self) -> &WebHistoryAdapter<R, H> {
        &self.adapter
    }

    #[inline]
    pub fn adapter_mut(&mut self) -> &mut WebHistoryAdapter<R, H> {
        &mut self.adapter
    }
}

impl<R: Routable, H: HistoryBackend> NavDriver<R> for WebHistoryNavDriver<R, H> {
    fn current_route(&self) -> R {
        self.router.current_route().clone()
    }
    fn active_modal(&self) -> Option<R> {
        self.router.active_modal().map(|e| e.route.clone())
    }
    fn depth(&self) -> usize {
        self.router.depth()
    }
    fn can_go_back(&self) -> bool {
        self.router.can_go_back()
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
        let tr = self.router.pop()?;
        self.adapter.sync_replace(&tr.route);
        Ok(tr)
    }
    fn pop_to_root(&mut self) -> Result<NavigationTransition<R>, NavigationError> {
        let tr = self.router.pop_to_root()?;
        self.adapter.sync_replace(&tr.route);
        Ok(tr)
    }
    fn go(&mut self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        let tr = self.router.go(delta)?;
        self.adapter.sync_replace(&tr.route);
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
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) {
        self.router.add_guard(BoxedGuard(guard));
    }
    fn handle_popstate(&mut self) -> Option<R> {
        self.adapter.handle_popstate(&mut self.router)
    }
    fn teardown(&mut self) {
        if let Some(f) = self.on_teardown.take() {
            f(&mut self.adapter);
        }
    }
}

pub(crate) struct SharedTabDriver<T: Copy + Eq + Ord + 'static, R: Routable>(
    pub(crate) Rc<RefCell<TabRouterState<T, R>>>,
);

impl<T: Copy + Eq + Ord + 'static, R: Routable> NavDriver<R> for SharedTabDriver<T, R> {
    fn current_route(&self) -> R {
        self.0.borrow().current_route().clone()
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
    fn add_guard_boxed(&mut self, guard: Box<dyn NavigationGuard<R>>) {
        self.0.borrow_mut().add_guard(BoxedGuard(guard));
    }
}

pub(crate) type SharedDriver<R> = Rc<RefCell<dyn NavDriver<R>>>;

/// Copyable reactive navigation controller provided by [`RouterProvider`] and [`Tabs`].
pub struct Navigator<R: Routable> {
    pub(crate) driver: LocalSignal<SharedDriver<R>>,
    pub(crate) rev: Signal<u64>,
    pub(crate) route_uri: Signal<FlatStr>,
}

impl<R: Routable> Copy for Navigator<R> {}

impl<R: Routable> Clone for Navigator<R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Routable> Navigator<R> {
    fn notify_transition(&self) {
        let path = self.current_route().to_path();
        batch(|| {
            let _ = self.route_uri.set_str(&path);
            let next = self.rev.peek().wrapping_add(1);
            self.rev.set(next);
        });
    }

    fn with_driver<Out>(&self, f: impl FnOnce(&(dyn NavDriver<R> + 'static)) -> Out) -> Out {
        let rc = self.driver.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        f(&*borrowed)
    }

    fn with_driver_mut<Out>(
        &self,
        f: impl FnOnce(&mut (dyn NavDriver<R> + 'static)) -> Out,
    ) -> Out {
        let rc = self.driver.with_untracked(Rc::clone);
        let mut borrowed = rc.borrow_mut();
        f(&mut *borrowed)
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

    pub fn current_route(&self) -> R {
        self.with_driver(NavDriver::current_route)
    }

    pub fn active_modal(&self) -> Option<R> {
        self.with_driver(NavDriver::active_modal)
    }

    pub fn has_modal(&self) -> bool {
        self.with_driver(|d| d.active_modal().is_some())
    }

    pub fn depth(&self) -> usize {
        self.with_driver(NavDriver::depth)
    }

    pub fn can_go_back(&self) -> bool {
        self.with_driver(NavDriver::can_go_back)
    }

    pub fn can_go_forward(&self) -> bool {
        self.with_driver(NavDriver::can_go_forward)
    }

    pub fn snapshot(&self) -> NavigationTransition<R> {
        self.with_driver(NavDriver::snapshot)
    }

    pub fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.push(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.replace(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn pop(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::pop);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn pop_to_root(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::pop_to_root);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.go(delta));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.apply_deep_link(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn open_modal(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.open_modal(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::dismiss_modal);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    pub fn dismiss_all_modals(&self) -> usize {
        let count = self.with_driver_mut(NavDriver::dismiss_all_modals);
        if count > 0 {
            self.notify_transition();
        }
        count
    }

    pub fn add_guard(&self, guard: impl NavigationGuard<R> + 'static) {
        self.with_driver_mut(|d| d.add_guard_boxed(Box::new(guard)));
    }

    pub fn add_guard_fn<F>(&self, f: F)
    where
        F: Fn(&NavigationContext<'_, R>) -> GuardDecision<R> + Send + Sync + 'static,
    {
        self.add_guard(guard_fn(f));
    }

    /// Synchronizes an external browser `popstate` event into the active history-backed driver.
    pub fn handle_popstate(&self) -> Option<R> {
        let res = self.with_driver_mut(NavDriver::handle_popstate);
        if res.is_some() {
            self.notify_transition();
        }
        res
    }
}

/// Tab-aware reactive navigation handle provided by [`Tabs`] / [`TabRouterProvider`].
pub struct TabNavigator<T: Copy + Eq + Ord + 'static, R: Routable> {
    pub(crate) state: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>>,
    pub(crate) rev: Signal<u64>,
    pub(crate) route_uri: Signal<FlatStr>,
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> Copy for TabNavigator<T, R> {}

impl<T: Copy + Eq + Ord + 'static, R: Routable> Clone for TabNavigator<T, R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Copy + Eq + Ord + 'static, R: Routable> TabNavigator<T, R> {
    fn notify_transition(&self) {
        let path = {
            let rc = self.state.with_untracked(Rc::clone);
            rc.borrow().current_route().to_path()
        };
        batch(|| {
            let _ = self.route_uri.set_str(&path);
            let next = self.rev.peek().wrapping_add(1);
            self.rev.set(next);
        });
    }

    pub fn active_tab(&self) -> T {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.active_tab()
    }

    pub fn active_tab_index(&self) -> usize {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.active_tab_index()
    }

    pub fn select_tab(&self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let rc = self.state.with_untracked(Rc::clone);
        let res = rc.borrow_mut().select_tab(tab);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }
}

/// Returns the [`Navigator<R>`] from the nearest enclosing [`RouterProvider`] or [`Tabs`].
pub fn use_router<R: Routable>() -> Navigator<R> {
    try_use_router::<R>().expect("use_router called outside a RouterProvider or Tabs scope")
}

/// Fallible variant of [`use_router`].
pub fn try_use_router<R: Routable>() -> Option<Navigator<R>> {
    try_use_context::<Navigator<R>>()
}

/// Alias for [`use_router`] matching the Dioxus router API.
#[inline]
pub fn use_navigator<R: Routable>() -> Navigator<R> {
    use_router::<R>()
}

/// Fallible alias for [`try_use_router`].
#[inline]
pub fn try_use_navigator<R: Routable>() -> Option<Navigator<R>> {
    try_use_router::<R>()
}

/// Returns a reactive [`Memo<R>`] tracking the active route of the enclosing router.
pub fn use_route<R: Routable>() -> Memo<R> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.current_route()
    })
}

/// Returns a reactive [`Memo<P>`] extracting typed parameters from the active route `R`.
pub fn use_params<R: Routable, P: PartialEq + Clone + 'static>(
    extract: impl Fn(&R) -> P + 'static,
) -> Memo<P> {
    let route = use_route::<R>();
    Memo::new(move || route.with(&extract))
}

/// Returns a reactive [`Memo<QueryParams>`] parsed from the active route's canonical URI.
pub fn use_query<R: Routable>() -> Memo<QueryParams> {
    let nav = use_router::<R>();
    Memo::new(move || {
        nav.route_uri.with_view(|uri| {
            QueryParams::from_uri(uri)
                .map(|(_, q)| q)
                .unwrap_or_default()
        })
    })
}

/// Returns a reactive [`Memo<Option<R>>`] tracking the top-most modal route.
pub fn use_active_modal<R: Routable>() -> Memo<Option<R>> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.active_modal()
    })
}

/// Returns the [`TabNavigator<T, R>`] from the nearest enclosing [`Tabs`] / [`TabRouterProvider`].
pub fn use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> TabNavigator<T, R> {
    try_use_tab_navigator::<T, R>()
        .expect("use_tab_navigator called outside a Tabs / TabRouterProvider scope")
}

/// Fallible variant of [`use_tab_navigator`].
pub fn try_use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> Option<TabNavigator<T, R>> {
    try_use_context::<TabNavigator<T, R>>()
}

/// Returns a reactive [`Memo<T>`] tracking the active tab key `T`.
pub fn use_active_tab<T: Copy + Eq + Ord + 'static, R: Routable>() -> Memo<T> {
    let tabs = use_tab_navigator::<T, R>();
    Memo::new(move || {
        let _ = tabs.rev.get();
        tabs.active_tab()
    })
}

/// Convenient prelude for `nativeview-view` routing apps.
pub mod prelude {
    pub use super::{
        try_use_navigator, try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
        use_navigator, use_params, use_query, use_route, use_router, use_tab_navigator, Link,
        ModalHost, NavDriver, Navigator, Outlet, RouteRenderer, RouterProvider, TabNavigator,
        TabRouterProvider, Tabs, WebHistoryNavDriver,
    };
    pub use crate::deeplink::{DeepLinkConfig, DeepLinkError, DeepLinkMatch, DeepLinkOrigin};
    pub use crate::define_routes;
    pub use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
    pub use crate::query::QueryParams;
    pub use crate::route::Routable;
    pub use crate::stack::{NavigationAction, NavigationError, NavigationTransition, RouterState};
    pub use crate::tabs::{TabRouterState, TabSpec};
    pub use crate::web::{
        normalize_base_path, HistoryBackend, MemoryHistoryBackend, ScrollTarget, WebHistoryAdapter,
        WebHistoryError,
    };
}
