//! `nativeview-reactive` + `nativeview-view` router integration.
//!
//! Provides zero-VDOM reactive routing primitives:
//! - [`NavDriver`], [`WebHistoryNavDriver`], [`Navigator`], and [`TabNavigator`] backed by
//!   `StateSlab` (`Signal<FlatStr>` / `Signal<u32>` / `Signal<u64>`) and `use_local_from`
//!   rehydration with `on_cleanup` history teardown.
//! - Reactive hooks: [`use_router`], [`try_use_router`], [`use_route`], [`use_params`],
//!   [`use_url_state`], [`use_guard`], [`use_leave_guard`], [`use_active_modal`],
//!   [`use_tab_navigator`], [`try_use_tab_navigator`], and [`use_active_tab`].
//! - Declarative `View` components: [`RouterProvider`], [`Tabs`],
//!   [`Outlet`], [`NestedOutlet`], [`ModalHost`], and [`Link`].

mod back;
mod closing;
mod components;
mod driver;
mod elements;
mod hero;
mod hero_transition;
mod mount;
mod nav;
mod prefetch;
mod retention;
mod split;

use std::rc::Rc;

use nativeview_view::{AnyView, View};

use crate::route::Routable;

pub use back::{try_use_back_gesture_state, use_back_gesture_state, BackGestureState};
pub use components::{RouterProvider, Tabs};
pub(crate) use driver::{SharedDriver, SharedTabDriver};
pub use driver::{NavDriver, WebHistoryNavDriver};
pub use elements::{Link, ModalHost, Outlet};
pub use hero::{try_use_hero_registry, use_hero_registry, HeroRegistry};
pub use hero_transition::Hero;
pub use nav::{
    try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab, use_can_pop_sync,
    use_forbidden_route, use_guard, use_leave_guard, use_leave_guard_while, use_params,
    use_query_state, use_route, use_router, use_search_param, use_tab_navigator, use_url_param,
    use_url_state, LeaveAttempt, Navigator, OpenLinkError, QueryState, RoutePart, SearchParam,
    TabNavigator, UrlParam, UrlState,
};
pub use retention::NestedOutlet;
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

/// Convenient prelude for `nativeview-view` routing apps.
pub mod prelude {
    pub use super::{
        lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
        try_use_back_gesture_state, try_use_hero_registry, try_use_router, try_use_tab_navigator,
        use_active_modal, use_active_tab, use_back_gesture_state, use_can_pop_sync,
        use_forbidden_route, use_hero_registry, use_guard, use_leave_guard, use_leave_guard_while,
        use_params, use_query_state, use_route, use_router, use_search_param, use_tab_navigator,
        use_url_param, use_url_state, BackGestureState, Hero, HeroRegistry, LeaveAttempt, Link,
        ModalHost, NavDriver, Navigator, NestedOutlet, OpenLinkError, Outlet, QueryState,
        RouteRenderer, RouterProvider, SearchParam, TabNavigator, Tabs, UrlParam, UrlState,
        WebHistoryNavDriver,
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
    pub use crate::route::{
        HydrationMode, PrefetchStrategy, RenderMode, Routable, RouteMeta, RoutePresentation,
    };
    pub use crate::segment::Segment;
    pub use crate::stack::{HistoryMode, NavigationAction, NavigationError, NavigationTransition, RouterState};
    pub use crate::tabs::{TabRouterState, TabSpec};
    pub use crate::web::{
        is_safe_external_url, is_same_origin, normalize_base_path, sanitize_external_url,
        EntryState, HistoryBackend, MemoryHistoryBackend, ScrollTarget, WebHistoryAdapter,
        WebHistoryError, ROUTE_META_ATTR,
    };
}
