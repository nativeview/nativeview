//! Unified live multiplayer & Server-Driven UI (SDUI) server (`nativeview-sync-server`).
//!
//! Coordinates one authoritative [`nativeview_sync::Room`] per `RoomId` across all three client
//! tiers, hosting `nativeview-view` / `nativeview-sync-view` surfaces:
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
pub use host_session::{reconcile_surface_quiescent, UiHostAppFactory};
pub use host_session::{
    UiHostControl, UiHostPool, UiHostPoolConfig, UiHostSessionHandle, DEFAULT_UI_HOST_CHANNEL_CAP,
};
pub use http_live::open_html_dsd_stream;
pub use http_live::SyncLiveHttpService;
pub use http_live::{
    live_form_outcome_to_response, LiveSessionGuard, LiveSessionRegistry, LiveStreamHandle,
    SyncLiveHttpConfig, DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY,
    DEFAULT_MAX_LIVE_SESSIONS,
};
pub use projection::{
    HtmlDsdConfig, HtmlDsdProjection, NvWireProjection, ProjectionOutput, UiProjection,
};
pub use registry::{
    current_epoch_ms, PresenceSubscription, RoomRegistry, RoomUiEvent, SyncPresenceTickScratch,
    UiRoomSubscription,
};
pub use wire_server::ThinClientSelector;
pub use wire_server::{
    PeerConnectInfo, SyncWireServer, SyncWireServerConfig, DEFAULT_PRESENCE_TICK_MS,
};
pub use wire_transport::TransportPumpStats;
pub use wire_transport::WireSyncTransport;
pub use ws_policy::{extract_upgrade_principal, SyncWsUpgradePolicy, UpgradePrincipal};
