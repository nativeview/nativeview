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
mod contact;
mod components;
mod driver;
mod elements;
mod hero;
mod hero_transition;
mod insets;
mod link;
mod mount;
mod nav;
mod navigation;
pub use navigation::*;
mod prefetch;
mod retention;
mod split;

use std::rc::Rc;

use nativeview_view::{AnyView, View};

use crate::route::Routable;

pub use back::{try_use_back_gesture, try_use_back_gesture_state, use_back_gesture, use_back_gesture_state, BackGestureState, EdgeSwipeBack};
pub use components::{RouterProvider, Tabs};
pub(crate) use driver::{SharedDriver, SharedTabDriver};
pub use driver::{NavDriver, WebHistoryNavDriver};
pub use elements::{ModalHost, Outlet};
pub use hero::{try_use_hero_registry, use_hero_registry, HeroRegistry};
pub use hero_transition::Hero;
pub use link::Link;
pub use nav::{
    on_transition_end, on_transition_start, register_drawer_back_handler,
    try_use_active_screen_chrome, try_use_is_focused, try_use_navigation_bubbling, try_use_router,
    try_use_tab_navigator, use_active_modal, use_active_screen_chrome, use_active_tab,
    use_can_pop_sync, use_focus_effect, use_forbidden_route, use_guard, use_is_focused,
    use_leave_guard, use_leave_guard_while, use_navigation_bubbling, use_params, use_query_state,
    use_route, use_route_instance_id, use_router, use_screen_chrome, use_screen_chrome_static,
    use_search_param, use_tab_navigator, use_tab_reselect, use_tab_reselect_for, use_url_param,
    use_url_state, BackHistoryEntry, BubbleNavigator, BubbleResult, LargeTitleMode, LeaveAttempt,
    Navigator, NavigatorKind, OpenLinkError, QueryState, ResolvedScreenChrome, RoutePart,
    ScreenChrome, SearchParam, SearchScope, SearchSubmitHandler, SearchSuggestion,
    SearchableConfig, TabNavigator,
    ToolbarItem, ToolbarPlacement, TransitionEvent, TransitionKind, UrlParam, UrlState,
    MAX_NAVIGATOR_BUBBLE_DEPTH,
};
pub use retention::{NestedOutlet, ScreenPlace, use_screen_place};
pub use retention::{RetentionPolicy, DEFAULT_KEEP_STACK_MAX_ALIVE};
pub use split::{
    compute_split_geometry, lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
    try_use_split_view, use_split_view, NavigationSplitView, SplitBreakpoints, SplitColumn,
    SplitColumnVisibility, SplitColumnWidths, SplitLayoutGeometry, SplitLayoutStyle,
    SplitSizeClass, SplitViewController, DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX,
    DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX,
};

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
    pub use super::navigation::*;
    pub use crate::{PageSwipe, TabBadge, TabBarAccessory, TabBarAdaptation, TabBarMinimizeBehavior, TabBarScroll};
    pub use super::{
        compute_split_geometry, lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
        on_transition_end, on_transition_start, register_drawer_back_handler,
        try_use_active_screen_chrome, try_use_back_gesture, try_use_back_gesture_state, try_use_hero_registry,
        try_use_is_focused, try_use_navigation_bubbling, try_use_router, try_use_split_view,
        try_use_tab_navigator, use_active_modal, use_active_screen_chrome, use_active_tab,
        use_back_gesture, use_back_gesture_state, use_can_pop_sync, use_focus_effect, use_forbidden_route,
        use_guard, use_hero_registry, use_is_focused, use_leave_guard, use_leave_guard_while,
        use_navigation_bubbling, use_params, use_query_state, use_route, use_route_instance_id,
        use_router, use_screen_chrome, use_screen_chrome_static, use_screen_place, use_search_param, use_split_view,
        use_tab_navigator, use_tab_reselect, use_tab_reselect_for, use_url_param, use_url_state,
        BackGestureState, BackHistoryEntry, EdgeSwipeBack, BubbleNavigator, BubbleResult, Hero, HeroRegistry,
        LargeTitleMode, LeaveAttempt, Link, ModalHost, NavDriver, NavigationSplitView, Navigator,
        NavigatorKind, NestedOutlet, OpenLinkError, Outlet, QueryState, ResolvedScreenChrome,
        RouteRenderer, RouterProvider, ScreenChrome, ScreenPlace, SearchParam, SearchScope, SearchSuggestion,
        SearchableConfig, SplitBreakpoints, SplitColumn, SplitColumnVisibility, SplitColumnWidths,
        SplitLayoutGeometry, SplitLayoutStyle, SplitSizeClass, SplitViewController, TabNavigator,
        Tabs, ToolbarItem, ToolbarPlacement, TransitionEvent, TransitionKind, UrlParam, UrlState,
        WebHistoryNavDriver,
    };
    pub use crate::define_split_route;
    pub use crate::hero::{FlipTransform, FlipFlight4D, HeroRect, HeroStore, HeroTag, SpringSpec};
    pub use crate::gesture::{
        EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipePhase, EdgeSwipeVisual, InteractiveBackGesture,
    };
    pub use crate::deeplink::{
        hydrate_deep_link_stack, hydrate_deep_link_tabs, DeepLinkConfig, DeepLinkError,
        DeepLinkHydrationError, DeepLinkHydrationLimits, DeepLinkMatch, DeepLinkOrigin,
        DeepLinkPlan, DeepLinkPlanResolver, DeepLinkSegment, UnmatchedDeepLink,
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
        HydrationMode, LinkActivation, PrefetchStrategy, RenderMode, Routable, RouteMeta,
        RoutePresentation, RouteTransition,
    };
    pub use crate::segment::Segment;
    pub use crate::stack::{
        decode_navigation_path, encode_navigation_path, HistoryMode, MemoryPathStorage,
        NavDirection, NavigationAction, NavigationError, NavigationPath, NavigationPathEntry,
        NavigationTransition, PathDecodeError, PathEncodeError, PathLimits, PathPersistence,
        PathStorage, RouterState,
    };
    pub use crate::tabs::{TabRouterState, TabSpec};
    pub use crate::web::{
        is_safe_external_url, is_same_origin, normalize_base_path, sanitize_external_url,
        EntryState, HistoryBackend, MemoryHistoryBackend, ScrollTarget, TabHistoryMode,
        WebHistoryAdapter, WebHistoryError, ROUTE_META_ATTR,
    };
}
