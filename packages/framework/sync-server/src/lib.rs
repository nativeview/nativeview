//! Unified live multiplayer & Server-Driven UI (SDUI) server (`nativeview-sync-server`).
//!
//! Coordinates one authoritative [`nativeview_sync::Room`] per `RoomId` across all three client
//! tiers, supporting both Dioxus (`feature = "dioxus"`, enabled by default) and zero-Dioxus
//! `nativeview-view` / `nativeview-sync-view` (`feature = "view"`):
//! 1. Offline-first CRDT peers via [`SyncWireServer`] and native transport adapters.
//! 2. Thin `NV02` native clients via [`UiHostPool`] + [`NvWireProjection`] (zero `mirror_store`).
//! 3. Zero-JS HTTP/2+ HTML Declarative Shadow DOM browsers via [`UiHostPool`] +
//!    [`HtmlDsdProjection`] + `nativeview-server` `FormRoute` (`204 No Content` while live,
//!    `303 See Other` after compaction cap or on HTTP/1.1).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod error;
pub mod host_session;
pub mod http_live;
pub mod projection;
pub mod registry;
mod wire;
pub use wire::server as wire_server;
pub use wire::transport as wire_transport;
pub mod ws_policy;

pub use error::SyncServerError;
#[cfg(feature = "view")]
pub use host_session::{reconcile_reactive_surface_quiescent, ViewUiHostAppFactory};
#[cfg(feature = "dioxus")]
pub use host_session::{reconcile_surface_quiescent, UiHostAppFactory};
pub use host_session::{
    UiHostControl, UiHostPool, UiHostPoolConfig, UiHostSessionHandle, DEFAULT_UI_HOST_CHANNEL_CAP,
};
#[cfg(feature = "dioxus")]
pub use http_live::open_html_dsd_stream;
#[cfg(feature = "view")]
pub use http_live::open_html_dsd_stream_view;
#[cfg(any(feature = "dioxus", feature = "view"))]
pub use http_live::SyncLiveHttpService;
pub use http_live::{
    live_form_outcome_to_response, LiveSessionGuard, LiveSessionRegistry, LiveStreamHandle,
    SyncLiveHttpConfig, DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY,
    DEFAULT_MAX_LIVE_SESSIONS,
};
pub use projection::{
    HtmlDsdConfig, HtmlDsdProjection, NvWireProjection, ProjectionOutput, UiProjection,
};
#[cfg(feature = "dioxus")]
pub use registry::UiRoomSubscription;
#[cfg(feature = "view")]
pub use registry::ViewUiRoomSubscription;
pub use registry::{PresenceSubscription, RoomRegistry, RoomUiEvent, SyncPresenceTickScratch};
#[cfg(feature = "dioxus")]
pub use wire_server::ThinClientSelector;
#[cfg(feature = "view")]
pub use wire_server::ViewThinClientSelector;
pub use wire_server::{
    PeerConnectInfo, SyncWireServer, SyncWireServerConfig, DEFAULT_PRESENCE_TICK_MS,
};
pub use wire_transport::TransportPumpStats;
#[cfg(feature = "view")]
pub use wire_transport::ViewWireSyncTransport;
#[cfg(feature = "dioxus")]
pub use wire_transport::WireSyncTransport;
pub use ws_policy::{extract_upgrade_principal, SyncWsUpgradePolicy, UpgradePrincipal};

/// Zero-Dioxus `nativeview-view` + `nativeview-sync-view` server host adapters (`feature = "view"`).
#[cfg(feature = "view")]
pub mod view {
    pub use crate::host_session::{
        reconcile_reactive_surface_quiescent as reconcile_surface_quiescent,
        ViewUiHostAppFactory as UiHostAppFactory,
    };
    pub use crate::http_live::open_html_dsd_stream_view as open_html_dsd_stream;
    pub use crate::registry::ViewUiRoomSubscription as UiRoomSubscription;
    pub use crate::wire_server::ViewThinClientSelector as ThinClientSelector;
    pub use crate::wire_transport::ViewWireSyncTransport as WireSyncTransport;
}
