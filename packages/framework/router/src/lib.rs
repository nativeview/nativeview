//! Type-safe stack, tab, modal, and deep-link router (`nativeview-router`) for `nativeview-dioxus`, natively
//! bridged to `nativeview-interop::NvChannelBus` (`CHANNEL_ID_NAVIGATION = 4`) via compact binary
//! navigation packets (`nav_codec`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod channel;
pub mod deeplink;
#[cfg(feature = "dioxus")]
pub mod dioxus_ui;
pub mod guard;
pub mod nav_codec;
pub mod query;
pub mod route;
mod route_macro;
pub mod stack;
pub mod tabs;
#[cfg(feature = "view")]
pub mod view_ui;
pub mod web;

pub use channel::{
    decode_nav_packet, decode_nav_packet_ref, encode_nav_packet, encode_nav_packet_into,
    BridgeError, InboundApplyOutcome, InboundNavCommand, NavDecodeError, NavEncodeError, NavPacket,
    NavPacketRef, RouterChannelBridge, NAV_FLAG_CAN_GO_BACK, NAV_FLAG_CAN_GO_FORWARD,
    NAV_FLAG_IS_MODAL, NAV_PACKET_MAGIC, NAV_PACKET_MIN_BYTES, NAV_PACKET_VERSION,
};
pub use deeplink::{DeepLinkConfig, DeepLinkError, DeepLinkMatch, DeepLinkOrigin};
#[cfg(feature = "dioxus")]
pub use dioxus_ui::{
    try_use_navigator, use_active_modal, use_active_tab, use_navigator, use_route,
    use_tab_navigator, Link, Navigator, Outlet, RouteRenderer, RouterProvider, TabNavigator,
    TabRouterProvider,
};
#[cfg(all(feature = "view", not(feature = "dioxus")))]
pub use view_ui::{
    try_use_navigator, try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
    use_navigator, use_params, use_query, use_route, use_router, use_tab_navigator, Link,
    ModalHost, NavDriver, Navigator, Outlet, RouteRenderer, RouterProvider, TabNavigator,
    TabRouterProvider, Tabs, WebHistoryNavDriver,
};
pub use guard::{
    guard_fn, FnGuard, GuardChain, GuardDecision, GuardOutcome, NavigationContext, NavigationGuard,
    DEFAULT_MAX_REDIRECT_HOPS,
};
pub use query::{
    is_unreserved, percent_decode, percent_encode, percent_encode_into, split_uri,
    PercentDecodeError, QueryParams, RawQueryIter, UriParts,
};
pub use route::{normalize_path, Routable};
pub use stack::{
    NavigationAction, NavigationError, NavigationTransition, RouteEntry, RouterState,
};
pub use tabs::{TabRouterState, TabSpec};
#[cfg(target_arch = "wasm32")]
pub use web::BrowserHistoryBackend;
pub use web::{
    normalize_base_path, HistoryBackend, MemoryHistoryBackend, ScrollTarget, WebHistoryAdapter,
    WebHistoryError,
};

pub mod prelude {
    pub use crate::channel::{NavPacket, RouterChannelBridge};
    pub use crate::deeplink::{DeepLinkConfig, DeepLinkError, DeepLinkMatch, DeepLinkOrigin};
    pub use crate::define_routes;
    #[cfg(feature = "dioxus")]
    pub use crate::dioxus_ui::{
        try_use_navigator, use_active_modal, use_active_tab, use_navigator, use_route,
        use_tab_navigator, Link, Navigator, Outlet, RouteRenderer, RouterProvider, TabNavigator,
        TabRouterProvider,
    };
    #[cfg(all(feature = "view", not(feature = "dioxus")))]
    pub use crate::view_ui::{
        try_use_navigator, try_use_router, try_use_tab_navigator, use_active_modal, use_active_tab,
        use_navigator, use_params, use_query, use_route, use_router, use_tab_navigator, Link,
        ModalHost, NavDriver, Navigator, Outlet, RouteRenderer, RouterProvider, TabNavigator,
        TabRouterProvider, Tabs, WebHistoryNavDriver,
    };
    pub use crate::guard::{guard_fn, GuardDecision, NavigationContext, NavigationGuard};
    pub use crate::query::QueryParams;
    pub use crate::route::Routable;
    pub use crate::stack::{NavigationAction, NavigationError, NavigationTransition, RouterState};
    pub use crate::tabs::{TabRouterState, TabSpec};
    #[cfg(target_arch = "wasm32")]
    pub use crate::web::BrowserHistoryBackend;
    pub use crate::web::{
        normalize_base_path, HistoryBackend, MemoryHistoryBackend, ScrollTarget, WebHistoryAdapter,
        WebHistoryError,
    };
}
