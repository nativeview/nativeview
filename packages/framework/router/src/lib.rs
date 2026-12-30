//! Type-safe stack, tab, modal, and deep-link router for Native View Engine.
//!
//! `nativeview-router` provides zero-VDOM reactive routing (`RouterProvider`, `Tabs`, `Outlet`,
//! `ModalHost`, `Link`), synchronous cycle-checked [`NavigationGuard`]s, RFC 3986 [`QueryParams`],
//! custom-scheme & universal [`DeepLinkConfig`] matching, Browser History API synchronization
//! ([`WebHistoryAdapter`]), and a compact binary navigation wire protocol ([`NavPacket`]) bridged
//! over `nativeview-interop::NvChannelBus`. Re-exported from the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate as `nativeview::router`.
//!
//! ![Native View Router Architecture](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-router` directly or use the default `router` feature on `nativeview`:
//!
//! ```toml
//! [dependencies]
//! nativeview-router = "0.1"
//! ```
//!
//! Define typed routes with [`define_routes!`], parse URIs with typed path and query parameters,
//! and drive history + modal stacks with [`RouterState`]:
//!
//! ```rust
//! use nativeview_router::{RouterState, Routable, define_routes};
//!
//! define_routes! {
//!     pub enum AppRoute {
//!         #[route("/", title = "Home")]
//!         Home,
//!         #[route("/issues/:id", title = "Issue")]
//!         Issue {
//!             id: u64,
//!             #[query]
//!             tab: Option<String>,
//!         },
//!         #[route("/docs/*slug", title = "Docs")]
//!         Docs { slug: String },
//!     }
//! }
//!
//! # fn main() -> Result<(), nativeview_router::NavigationError> {
//! let parsed = AppRoute::parse_uri("/issues/42?tab=comments").expect("valid route");
//! assert_eq!(parsed, AppRoute::Issue { id: 42, tab: Some("comments".into()) });
//! assert_eq!(parsed.to_path(), "/issues/42?tab=comments");
//!
//! let mut router = RouterState::new(AppRoute::Home);
//! router.push(parsed)?;
//! assert!(router.can_go_back());
//! router.pop()?;
//! assert_eq!(router.current_route(), &AppRoute::Home);
//! # Ok(())
//! # }
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - **Typed Routes** ([`route`], [`define_routes!`]): zero-proc-macro [`Routable`] enums with
//!   `:param`, `*wildcard`, `#[query]`, and `#[fragment]` capture plus [`normalize_path`].
//! - **History & Tab Stacks** ([`stack`], [`tabs`]): [`RouterState`] (cursor history + isolated
//!   modal stack) and [`TabRouterState`] (independent per-tab back-stacks + shared modals).
//! - **Reactive View Integration** ([`view_ui`]): [`RouterProvider`], [`Tabs`], [`Outlet`],
//!   [`ModalHost`], [`Link`], [`Navigator`], and hooks ([`use_router`], [`use_route`],
//!   [`use_params`], [`use_active_modal`]).
//! - **Drawers & Tab Pagers** ([`DrawerNavigator`], [`TopTabNavigator`]): containers that follow a
//!   finger, pen, or mouse. A swipe may start on a card or link; a control that captures the
//!   pointer keeps its drag. Closing a drawer returns the focus to the control that had it when
//!   the drawer opened. A control that a `Show` or `Match` builds later takes part with
//!   `.with(drawer.focus_source())` ([`DrawerController::focus_source`]).
//! - **State in the Address** ([`use_url_state`], [`Outlet::nested`], [`use_leave_guard`]): the
//!   path identifies a view, query and fragment are its state. Changing state updates its readers
//!   and builds nothing; Back restores views, state, and scroll offsets.
//! - **Navigation Guards** ([`guard`]): synchronous [`NavigationGuard`] / [`GuardChain`] with
//!   automatic redirect-cycle and hop-limit protection.
//! - **Deep Links & Host Drain** ([`deeplink`], [`drain`]): [`DeepLinkConfig`] matching
//!   custom schemes, HTTPS universal links, and web paths plus bounded draining of pending URLs
//!   and notification taps ([`NotificationDeepLinkMatch`]).
//! - **Web History & Channel Bridge** ([`web`], [`channel`], [`nav_codec`]): [`WebHistoryAdapter`]
//!   (`MemoryHistoryBackend` + `wasm32` `BrowserHistoryBackend`) and [`RouterChannelBridge`] for
//!   cross-surface binary [`NavPacket`] sync.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

#[cfg(feature = "cdylib")]
mod cdylib_exports;
pub mod channel;
pub mod deeplink;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod direct;
pub mod drain;
pub mod gesture;
pub mod guard;
pub mod hero;
pub mod nav_codec;
pub mod query;
pub mod route;
mod segment;
mod route_macro;
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
pub mod stack;
pub mod tabs;
pub mod view_ui;
pub mod web;
pub mod url;

pub use url::{canonical_path, canonical_uri, slugify, InvalidSlugId, SlugId};
pub use gesture::PageSwipe;
pub use tabs::{TabBadge, TabBarAccessory, TabBarAdaptation, TabBarMinimizeBehavior, TabBarScroll};

#[doc(hidden)]
pub use nativeview_view as __nativeview_view;

pub use direct::DirectRouterEngine;
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    register_router_direct_service, router_runtime_service, unregister_router_direct_service,
    wire_to_direct_router_service, RouterRuntimeServiceHandle, RouterRuntimeServiceOps,
};
pub use channel::{
    decode_nav_packet, decode_nav_packet_ref, encode_nav_packet, encode_nav_packet_into,
    BridgeError, InboundApplyOutcome, InboundNavCommand, NavDecodeError, NavEncodeError, NavPacket,
    NavPacketRef, RouterChannelBridge, NAV_FLAG_CAN_GO_BACK, NAV_FLAG_CAN_GO_FORWARD,
    NAV_FLAG_IS_MODAL, NAV_PACKET_MAGIC, NAV_PACKET_MIN_BYTES, NAV_PACKET_VERSION,
};
pub use deeplink::{
    hydrate_deep_link_stack, hydrate_deep_link_tabs, DeepLinkConfig, DeepLinkError,
    DeepLinkHydrationError, DeepLinkHydrationLimits, DeepLinkMatch, DeepLinkOrigin, DeepLinkPlan,
    DeepLinkPlanResolver, DeepLinkSegment, UnmatchedDeepLink,
    DEFAULT_MAX_DEEP_LINK_HIERARCHY_DEPTH, DEFAULT_MAX_DEEP_LINK_MODALS,
    DEFAULT_MAX_DEEP_LINK_STACK_DEPTH,
};
#[cfg(feature = "devtools")]
pub use devtools::{
    router_devtools_plugin, router_devtools_plugin_with_deeplink, track_router_node,
    untrack_router_node, HistoryEntrySnapshot, IntoRouterHandle, ModalEntrySnapshot,
    ReactiveRouterHandle, RouteDetails, RouterDevToolsHandle, RouterDevToolsPlugin,
    RouterEventKind, RouterEventLog, RouterHistoryEvent, RouterNodeKind, RouterNodeMeta,
    RouterSnapshotData, TabInfoSnapshot, DEFAULT_EVENT_LOG_CAPACITY, ROUTER_PLUGIN_ID,
};
pub use gesture::{
    EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipePhase, EdgeSwipeVisual, InteractiveBackGesture,
};
pub use hero::{
    FlipFlight4D, FlipTransform, HeroRect, HeroStore, HeroTag,
    HeroTransitionMode, SharedTransitionRole, SpringSpec,
};
pub use drain::{
    drain_notification_routes, drain_pending_urls, match_notification_event,
    poll_notification_events, take_pending_url, LaunchNotificationSync, LaunchSync,
    LaunchUrlSync, NotificationDeepLinkMatch, NotificationEventKind, NotificationEventRecord,
    EVENT_NOTIFICATION_CLICKED, EVENT_NOTIFICATION_DISMISSED, EVENT_URL_RECEIVED,
    MAX_NOTIFICATION_PENDING_EVENTS, MAX_PENDING_URLS, NV_MOD_LINKING_SERVICE_ID,
    NV_MOD_NOTIFICATIONS_SERVICE_ID,
};
pub use view_ui::{MaterialTopTabNavigator, TopTabNavigator, TabBarController, try_use_tab_bar};
pub use view_ui::{DrawerConfig, DrawerController, DrawerEdge, DrawerGeometry, DrawerNavigator, DrawerType, try_use_drawer};
pub use view_ui::{
    compute_split_geometry, lazy_route, lazy_route_with_fallback, lazy_route_with_suspense,
    on_transition_end, on_transition_start, register_drawer_back_handler,
    try_use_active_screen_chrome, try_use_back_gesture, try_use_back_gesture_state, try_use_hero_registry,
    try_use_is_focused, try_use_navigation_bubbling, try_use_router, try_use_split_view,
    try_use_tab_navigator, use_active_modal, use_active_screen_chrome, use_active_tab,
    use_back_gesture, use_back_gesture_state, use_can_pop_sync, use_focus_effect, use_forbidden_route, use_guard,
    use_hero_registry, use_is_focused, use_leave_guard, use_leave_guard_while,
    use_navigation_bubbling, use_params, use_query_state, use_route, use_route_instance_id,
    use_router, use_screen_chrome, use_screen_chrome_static, use_screen_place, use_search_param, use_split_view,
    use_tab_navigator, use_tab_reselect, use_tab_reselect_for, use_url_param, use_url_state,
    BackGestureState, BackHistoryEntry, EdgeSwipeBack, BubbleNavigator, BubbleResult, Hero, HeroRegistry,
    LargeTitleMode, LeaveAttempt, Link, ModalHost, NavDriver, NavigationSplitView, Navigator,
    NavigatorKind, NestedOutlet, OpenLinkError, Outlet, QueryState, ResolvedScreenChrome,
    RetentionPolicy, RoutePart, RouteRenderer, RouterProvider, ScreenChrome, ScreenPlace, SearchParam,
    SearchScope, SearchSubmitHandler, SearchSuggestion, SearchableConfig, SplitBreakpoints,
    SplitColumn,
    SplitColumnVisibility, SplitColumnWidths, SplitLayoutGeometry, SplitLayoutStyle,
    SplitSizeClass, SplitViewController, TabNavigator, Tabs, ToolbarItem, ToolbarPlacement,
    TransitionEvent, TransitionKind, UrlParam, UrlState, WebHistoryNavDriver,
    DEFAULT_KEEP_STACK_MAX_ALIVE, DEFAULT_SPLIT_COMPACT_BREAKPOINT_PX,
    DEFAULT_SPLIT_EXPANDED_BREAKPOINT_PX, MAX_NAVIGATOR_BUBBLE_DEPTH,
};
pub use guard::{
    guard_fn, FnGuard, GuardChain, GuardDecision, GuardId, GuardOutcome, NavigationContext, NavigationGuard,
    DEFAULT_MAX_REDIRECT_HOPS,
};
pub use query::{
    is_unreserved, percent_decode, percent_encode, percent_encode_into, split_uri,
    PercentDecodeError, QueryParams, RawQueryIter, UriParts,
};
pub use route::{
    normalize_path, HydrationMode, LinkActivation, PrefetchStrategy, RenderMode, Routable,
    RouteMeta, RoutePresentation, RouteTransition,
};
pub use segment::{NoSegment, Segment};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use stack::WebPathStorage;
pub use stack::{
    decode_navigation_path, decode_navigation_path_with_limits, decode_path_hex,
    encode_navigation_path, encode_navigation_path_with_limits, encode_path_hex, HistoryMode,
    MemoryPathStorage, NavDirection, NavigationAction, NavigationError, NavigationPath,
    NavigationPathEntry, NavigationTransition, PathDecodeError, PathEncodeError, PathLimits,
    PathPersistence, PathStorage, Plan, RouteEntry, RouterState, Step, ViewId, Views, Visit,
    DEFAULT_MAX_PATH_BYTES, DEFAULT_MAX_PATH_DEPTH, DEFAULT_MAX_PATH_ID_BYTES,
    DEFAULT_MAX_PATH_MODALS, DEFAULT_MAX_PATH_URI_BYTES, NAVIGATION_PATH_MAGIC,
    NAVIGATION_PATH_VERSION,
};
pub use tabs::{TabRouterState, TabSpec};
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub use web::BrowserHistoryBackend;
pub use web::{
    is_safe_external_url, is_same_origin, normalize_base_path, sanitize_external_url, EntryState,
    HistoryBackend, MemoryHistoryBackend, ScrollTarget, TabHistoryMode, WebHistoryAdapter,
    WebHistoryError, HISTORY_STATE_KEY, ROUTE_META_ATTR,
};

/// Convenient prelude re-exporting everyday router types, macros, hooks, and components.
pub mod prelude {
    pub use crate::{MaterialTopTabNavigator, TopTabNavigator, TabBarController, try_use_tab_bar};
    pub use crate::{DrawerConfig, DrawerController, DrawerEdge, DrawerGeometry, DrawerNavigator, DrawerType, try_use_drawer};
    pub use crate::url::{canonical_path, canonical_uri, slugify, InvalidSlugId, SlugId};
    pub use crate::{PageSwipe, TabBadge, TabBarAccessory, TabBarAdaptation, TabBarMinimizeBehavior, TabBarScroll};
    pub use crate::channel::{NavPacket, RouterChannelBridge};
    pub use crate::deeplink::{
        hydrate_deep_link_stack, hydrate_deep_link_tabs, DeepLinkConfig, DeepLinkError,
        DeepLinkHydrationError, DeepLinkHydrationLimits, DeepLinkMatch, DeepLinkOrigin,
        DeepLinkPlan, DeepLinkPlanResolver, DeepLinkSegment, UnmatchedDeepLink,
    };
    #[cfg(feature = "devtools")]
    pub use crate::devtools::{
        router_devtools_plugin, router_devtools_plugin_with_deeplink, ReactiveRouterHandle,
        RouterDevToolsHandle, RouterDevToolsPlugin, RouterEventKind, RouterEventLog,
        RouterHistoryEvent, RouterNodeKind, ROUTER_PLUGIN_ID,
    };
    pub use crate::gesture::{
        EdgeSwipeConfig, EdgeSwipeOutcome, EdgeSwipePhase, EdgeSwipeVisual, InteractiveBackGesture,
    };
    pub use crate::hero::{
        FlipFlight4D, FlipTransform, HeroRect, HeroStore, HeroTag,
        HeroTransitionMode, SharedTransitionRole, SpringSpec,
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
    pub use crate::define_split_route;
    pub use crate::view_ui::{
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
        RetentionPolicy, RouteRenderer, RouterProvider, ScreenChrome, ScreenPlace, SearchParam, SearchScope,
        SearchSubmitHandler, SearchSuggestion, SearchableConfig, SplitBreakpoints, SplitColumn,
        SplitColumnVisibility,
        SplitColumnWidths, SplitLayoutGeometry, SplitLayoutStyle, SplitSizeClass,
        SplitViewController, TabNavigator, Tabs, ToolbarItem, ToolbarPlacement, TransitionEvent,
        TransitionKind, UrlParam, UrlState, WebHistoryNavDriver, DEFAULT_KEEP_STACK_MAX_ALIVE,
    };
    pub use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
    pub use crate::query::QueryParams;
    pub use crate::route::{
        HydrationMode, LinkActivation, PrefetchStrategy, RenderMode, Routable, RouteMeta,
        RoutePresentation, RouteTransition,
    };
    pub use crate::segment::Segment;
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub use crate::stack::WebPathStorage;
    pub use crate::stack::{
        decode_navigation_path, encode_navigation_path, HistoryMode, MemoryPathStorage,
        NavDirection, NavigationAction, NavigationError, NavigationPath, NavigationPathEntry,
        NavigationTransition, PathDecodeError, PathEncodeError, PathLimits, PathPersistence,
        PathStorage, RouterState,
    };
    pub use crate::tabs::{TabRouterState, TabSpec};
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    pub use crate::web::BrowserHistoryBackend;
    pub use crate::web::{
        is_safe_external_url, is_same_origin, normalize_base_path, sanitize_external_url,
        EntryState, HistoryBackend, MemoryHistoryBackend, ScrollTarget, TabHistoryMode,
        WebHistoryAdapter, WebHistoryError, ROUTE_META_ATTR,
    };
}

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}
