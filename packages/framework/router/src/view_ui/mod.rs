//! `nativeview-reactive` + `nativeview-view` router integration.
//!
//! Provides zero-VDOM reactive routing primitives:
//! - [`NavDriver`], [`WebHistoryNavDriver`], [`Navigator`], and [`TabNavigator`] backed by
//!   `StateSlab` (`Signal<FlatStr>` / `Signal<u32>` / `Signal<u64>`) and `use_local_from`
//!   rehydration with `on_cleanup` history teardown.
//! - Reactive hooks: [`use_router`], [`try_use_router`],
//!   [`use_route`], [`use_params`], [`use_query`], [`use_active_modal`], [`use_tab_navigator`],
//!   [`try_use_tab_navigator`], and [`use_active_tab`].
//! - Declarative `View` components: [`RouterProvider`], [`Tabs`],
//!   [`Outlet`], [`ModalHost`], and [`Link`].

mod back;
mod components;
mod driver;
mod elements;
mod hero;
mod hero_transition;
mod mount;
mod retention;
mod split;

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_app::DirectHostHandle;
use nativeview_host_services::ServiceSlots;
use nativeview_reactive::{batch, try_use_context, FlatStr, LocalSignal, Memo, Signal};
use nativeview_view::{AnyView, View};

use crate::deeplink::{DeepLinkConfig, UnmatchedDeepLink};
use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
use crate::drain::linking::{drain_matching_routes, drain_matching_routes_with_fallback};
use crate::query::QueryParams;
use crate::route::Routable;
use crate::stack::{NavigationError, NavigationTransition, RouteEntry};
use crate::tabs::TabRouterState;

pub use back::{try_use_back_gesture_state, use_back_gesture_state, BackGestureState};
pub use components::{RouterProvider, Tabs};
pub(crate) use driver::{SharedDriver, SharedTabDriver};
pub use driver::{NavDriver, WebHistoryNavDriver};
pub use elements::{Link, ModalHost, Outlet};
pub use hero::{try_use_hero_registry, use_hero_registry, HeroRegistry};
pub use hero_transition::Hero;
pub use retention::{RetentionPolicy, DEFAULT_KEEP_STACK_MAX_ALIVE};
pub use split::{lazy_route, lazy_route_with_fallback, lazy_route_with_suspense};

/// Cloneable route-rendering closure for [`RouterProvider`], [`Tabs`], and [`ModalHost`].
pub struct RouteRenderer<R: Routable>(Rc<dyn Fn(&R) -> AnyView>);

impl<R: Routable> RouteRenderer<R> {
    /// Wraps a route-to-view closure in a cloneable [`RouteRenderer`].
    pub fn new<V: View + 'static>(f: impl Fn(&R) -> V + 'static) -> Self {
        Self(Rc::new(move |route| AnyView::new(f(route))))
    }

    /// Invokes the renderer for `route` and returns a type-erased [`AnyView`].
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

    #[cfg(feature = "devtools")]
    pub(crate) fn notify_external_sync(&self) {
        self.notify_transition();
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

    /// Returns the currently active main-stack route.
    pub fn current_route(&self) -> R {
        self.with_driver(NavDriver::current_route)
    }

    /// Returns the currently active main-stack [`RouteEntry`] (`entry_id` + `route`).
    pub fn current_entry(&self) -> RouteEntry<R> {
        self.with_driver(NavDriver::current_entry)
    }

    /// Returns the route immediately below the active entry, if any.
    pub fn previous_route(&self) -> Option<R> {
        self.with_driver(NavDriver::previous_route)
    }

    /// Returns the [`RouteEntry`] immediately below the active entry, if any.
    pub fn previous_entry(&self) -> Option<RouteEntry<R>> {
        self.with_driver(NavDriver::previous_entry)
    }

    pub(crate) fn retained_tab_entry_ids(&self) -> Vec<u64> {
        self.with_driver(NavDriver::retained_tab_entry_ids)
    }

    /// Returns the top-most open modal route, if any.
    pub fn active_modal(&self) -> Option<R> {
        self.with_driver(NavDriver::active_modal)
    }

    /// Returns `true` if at least one modal overlay is open.
    pub fn has_modal(&self) -> bool {
        self.with_driver(|d| d.active_modal().is_some())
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
    /// without mutating router state (evaluating synchronous guards when popping).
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

    /// Pushes `route` onto the active history stack.
    pub fn push(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.push(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Replaces the current route entry in place.
    pub fn replace(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.replace(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Pops the top route from the history stack.
    pub fn pop(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::pop);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Dismisses the top-most modal if one is open, otherwise pops the top route from the stack.
    pub fn pop_or_dismiss(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::pop_or_dismiss);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Pops all entries above the root route.
    pub fn pop_to_root(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::pop_to_root);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Moves the history cursor by `delta` without truncating forward history.
    pub fn go(&self, delta: isize) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.go(delta));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Applies an inbound deep-link route onto the stack.
    pub fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.apply_deep_link(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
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
        drain_deep_links_into(config, host, slots, |r| self.apply_deep_link(r))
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
        drain_deep_links_with_fallback(config, host, slots, |r| self.apply_deep_link(r), on_unmatched)
    }

    /// Opens `route` inside the isolated modal overlay stack.
    pub fn open_modal(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(|d| d.open_modal(route));
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Dismisses the top-most modal overlay.
    pub fn dismiss_modal(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let res = self.with_driver_mut(NavDriver::dismiss_modal);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Dismisses all open modal overlays, returning the count dismissed.
    pub fn dismiss_all_modals(&self) -> usize {
        let count = self.with_driver_mut(NavDriver::dismiss_all_modals);
        if count > 0 {
            self.notify_transition();
        }
        count
    }

    /// Registers a synchronous [`NavigationGuard`] on the active router driver.
    pub fn add_guard(&self, guard: impl NavigationGuard<R> + 'static) {
        self.with_driver_mut(|d| d.add_guard_boxed(Box::new(guard)));
    }

    /// Registers a synchronous closure guard on the active router driver.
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

/// Tab-aware reactive navigation handle provided by [`Tabs`].
pub struct TabNavigator<T: Copy + Eq + Ord + 'static, R: Routable> {
    pub(crate) state: LocalSignal<Rc<RefCell<TabRouterState<T, R>>>>,
    pub(crate) rev: Signal<u64>,
    pub(crate) route_uri: Signal<FlatStr>,
    pub(crate) active_tab_index: Signal<u32>,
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
        let (path, tab_idx) = {
            let rc = self.state.with_untracked(Rc::clone);
            let borrowed = rc.borrow();
            (
                borrowed.current_route().to_path(),
                borrowed.active_tab_index() as u32,
            )
        };
        batch(|| {
            let _ = self.route_uri.set_str(&path);
            self.active_tab_index.set(tab_idx);
            let next = self.rev.peek().wrapping_add(1);
            self.rev.set(next);
        });
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn notify_external_sync(&self) {
        self.notify_transition();
    }

    /// Flat active tab index signal stored in `StateSlab` for SSR/hot-reload snapshots.
    #[inline]
    pub fn active_tab_index_signal(&self) -> Signal<u32> {
        self.active_tab_index
    }

    /// Returns the currently active tab key.
    pub fn active_tab(&self) -> T {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.active_tab()
    }

    /// Returns the zero-based registration index of the active tab.
    pub fn active_tab_index(&self) -> usize {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.active_tab_index()
    }

    /// Returns `true` if the active tab or shared modal stack can synchronously pop or dismiss.
    pub fn can_pop_sync(&self) -> bool {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.can_pop_sync()
    }

    /// Returns the route immediately below the active tab's current entry, if any.
    pub fn previous_route(&self) -> Option<R> {
        let rc = self.state.with_untracked(Rc::clone);
        let borrowed = rc.borrow();
        borrowed.previous_route().cloned()
    }

    /// Dismisses the top-most shared modal if open, otherwise pops the active tab's stack.
    pub fn pop_or_dismiss(&self) -> Result<NavigationTransition<R>, NavigationError> {
        let rc = self.state.with_untracked(Rc::clone);
        let res = rc.borrow_mut().pop_or_dismiss();
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Switches to `tab` (or pops the active tab to root when re-selected).
    pub fn select_tab(&self, tab: T) -> Result<NavigationTransition<R>, NavigationError> {
        let rc = self.state.with_untracked(Rc::clone);
        let res = rc.borrow_mut().select_tab(tab);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Switches to the tab at zero-based registration `index`.
    pub fn switch_tab_by_index(
        &self,
        index: usize,
    ) -> Result<NavigationTransition<R>, NavigationError> {
        let rc = self.state.with_untracked(Rc::clone);
        let res = rc.borrow_mut().switch_tab_by_index(index);
        if res.is_ok() {
            self.notify_transition();
        }
        res
    }

    /// Applies a deep-link route onto the active tab's stack and syncs `route_uri`,
    /// `active_tab_index`, and `rev`.
    pub fn apply_deep_link(&self, route: R) -> Result<NavigationTransition<R>, NavigationError> {
        let rc = self.state.with_untracked(Rc::clone);
        let res = rc.borrow_mut().apply_deep_link(route);
        if res.is_ok() {
            self.notify_transition();
        }
        res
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
        drain_deep_links_into(config, host, slots, |r| self.apply_deep_link(r))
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
        drain_deep_links_with_fallback(config, host, slots, |r| self.apply_deep_link(r), on_unmatched)
    }
}

fn drain_deep_links_into<R: Routable, T>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    mut apply: impl FnMut(R) -> T,
) -> usize {
    drain_matching_routes::<R>(config, host, slots, |route| {
        let _ = apply(route);
    })
}

fn drain_deep_links_with_fallback<R: Routable, T>(
    config: &DeepLinkConfig,
    host: Option<&DirectHostHandle>,
    slots: Option<&ServiceSlots>,
    mut apply: impl FnMut(R) -> T,
    on_unmatched: impl FnMut(&UnmatchedDeepLink) -> Option<R>,
) -> usize {
    drain_matching_routes_with_fallback::<R>(
        config,
        host,
        slots,
        |route| {
            let _ = apply(route);
        },
        on_unmatched,
    )
}

/// Returns the [`Navigator<R>`] from the nearest enclosing [`RouterProvider`] or [`Tabs`].
pub fn use_router<R: Routable>() -> Navigator<R> {
    try_use_router::<R>().expect("use_router called outside a RouterProvider or Tabs scope")
}

/// Fallible variant of [`use_router`].
pub fn try_use_router<R: Routable>() -> Option<Navigator<R>> {
    try_use_context::<Navigator<R>>()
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

/// Returns a reactive [`Memo<bool>`] tracking synchronous [`Navigator::can_pop_sync`].
pub fn use_can_pop_sync<R: Routable>() -> Memo<bool> {
    let nav = use_router::<R>();
    Memo::new(move || {
        let _ = nav.rev.get();
        nav.can_pop_sync()
    })
}

/// Returns the [`TabNavigator<T, R>`] from the nearest enclosing [`Tabs`].
pub fn use_tab_navigator<T: Copy + Eq + Ord + 'static, R: Routable>() -> TabNavigator<T, R> {
    try_use_tab_navigator::<T, R>()
        .expect("use_tab_navigator called outside a Tabs scope")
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
        lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
        try_use_back_gesture_state, try_use_hero_registry, try_use_router, try_use_tab_navigator,
        use_active_modal, use_active_tab, use_back_gesture_state, use_can_pop_sync,
        use_hero_registry, use_params, use_query, use_route, use_router, use_tab_navigator,
        BackGestureState, Hero, HeroRegistry, Link, ModalHost, NavDriver, Navigator, Outlet,
        RouteRenderer, RouterProvider, TabNavigator, Tabs, WebHistoryNavDriver,
    };
    pub use crate::define_split_route;
    pub use crate::hero::{FlipTransform, FlipFlight4D, HeroRect, HeroStore, HeroTag, SpringSpec};
    pub use crate::gesture::{
        EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipePhase, EdgeSwipeVisual, InteractiveBackGesture,
    };
    pub use crate::deeplink::{
        DeepLinkConfig, DeepLinkError, DeepLinkMatch, DeepLinkOrigin, UnmatchedDeepLink,
    };
    pub use crate::drain::{
        drain_notification_routes, drain_pending_urls, match_notification_event,
        poll_notification_events, take_pending_url, LaunchNotificationSync, LaunchSync,
        LaunchUrlSync, NotificationDeepLinkMatch, NotificationEventKind, NotificationEventRecord,
        EVENT_NOTIFICATION_CLICKED, EVENT_NOTIFICATION_DISMISSED, EVENT_URL_RECEIVED,
        MAX_NOTIFICATION_PENDING_EVENTS, MAX_PENDING_URLS, NV_MOD_LINKING_SERVICE_ID,
        NV_MOD_NOTIFICATIONS_SERVICE_ID,
    };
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
