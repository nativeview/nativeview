//! Unified live multiplayer and Server-Driven UI (SDUI) server for Native View
//! Engine.
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Overview
//!
//! `nativeview-sync-server` hosts authoritative [`nativeview_sync::Room`]
//! instances inside a thread-safe [`RoomRegistry`] and fans out real-time
//! updates across all three Native View Engine client tiers from a single
//! shared `nativeview-view` / `nativeview-sync-view` codebase:
//!
//! 1. **Offline-First CRDT Peers** over QUIC, WebTransport, and WebSocket via
//!    [`SyncWireServer`] and native [`WireSyncTransport`].
//! 2. **Thin `NV02` Native Clients** via [`UiHostPool`] + [`NvWireProjection`]
//!    encoding directly from `NodeStore` with zero `mirror_store`.
//! 3. **Zero-JS HTTP/2+ HTML Declarative Shadow DOM Browsers** via
//!    [`UiHostPool`] + [`HtmlDsdProjection`] + [`SyncLiveHttpService`]
//!    (`204 No Content` while live, `303 See Other` PRG fallback on HTTP/1.1 or
//!    after compaction).
//!
//! Applications typically assemble their server binary with `nativeview-server`,
//! `nativeview-http-hyper`, and `nativeview-sync-server` (or via the
//! `nativeview` umbrella crate).
//!
//! **Rust-only crate:** `nativeview-sync-server` is the Rust backend server runtime for
//! authoritative multiplayer rooms and SDUI projections, and does not ship Swift, Kotlin, Dart,
//! C++, or TypeScript client bindings. Multi-language client apps connect to
//! `nativeview-sync-server` using the wire-compatible
//! [`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
//! SDK (`SyncClient`); see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_sync::{RoomConfig, RoomId, SyncKey};
//! use nativeview_sync_server::{RoomRegistry, SyncPresenceTickScratch};
//!
//! const TITLE: SyncKey<String> = SyncKey::of("doc.title");
//!
//! let room_id = RoomId::of("roadmap");
//! let registry = RoomRegistry::new();
//! registry.create_default_room(RoomConfig::new(room_id))?;
//!
//! let mut outbound = Vec::new();
//! registry
//!     .mutate_room_doc(room_id, |doc| {
//!         Ok(vec![doc.set_lww(TITLE.state_key(), &"Q4 Launch".to_owned(), 1_000)?])
//!     }, &mut outbound)
//!     .unwrap();
//!
//! let title = registry.with_room_doc(room_id, |doc| {
//!     doc.read_lww_str(TITLE.state_key()).map(str::to_owned)
//! });
//! assert_eq!(title, Some(Some("Q4 Launch".to_owned())));
//!
//! // Steady-state 20-30 Hz presence ticks reuse pre-allocated scratch buffers:
//! let mut scratch = SyncPresenceTickScratch::with_capacity(64);
//! let (frames, _expired) = registry.tick_presence_into(1_033, &mut scratch, |_, _, _| {}).unwrap();
//! assert_eq!(frames, 0);
//! # Ok::<(), nativeview_sync_server::SyncServerError>(())
//! ```
//!
//! ## Key Types & Architecture
//!
//! - **Multi-Room Registry & Horizontal Broker**: [`RoomRegistry`], [`UiRoomSubscription`],
//!   [`PresenceSubscription`], [`RoomUiEvent`], [`SyncPresenceTickScratch`], and the pluggable
//!   [`RoomBroker`] subsystem ([`MemoryRoomBroker`], [`TcpRoomRelay`], [`TcpRoomBroker`], and the
//!   binary `NVSB` v2 codec) route CRDT deltas, zero-allocation presence ticks, partition-resilient
//!   anti-entropy resync, and overflow-safe UI subscriptions across single-node or multi-node
//!   clusters.
//! - **UI Host Pool & Projections**: [`UiHostPool`] drives `!Send`
//!   `ReactiveSurface` sessions on dedicated Tokio `LocalSet` workers for both
//!   [`NvWireProjection`] (`NV02` binary wire) and [`HtmlDsdProjection`]
//!   (Declarative Shadow DOM `<slot>` streaming).
//! - **People & Access**: [`SyncWireServerConfig::with_person_resolver`] says which person is
//!   behind a connection, [`SyncWireServer::recheck_access`] asks the room policy again after rights
//!   changed, and [`RoomRegistry::save_room`] keeps a room for the next start.
//! - **Wire & HTTP Transports**: [`SyncWireServer`], [`WireSyncTransport`],
//!   [`SyncWsUpgradePolicy`] (CSWSH-safe WebSocket upgrade auth), and
//!   [`SyncLiveHttpService`] / [`open_html_dsd_stream`] (HTTP/1.1 + HTTP/2
//!   zero-JS live streaming).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod broker;
pub mod error;
pub mod host_session;
pub mod http_live;
pub mod projection;
pub mod registry;
mod wire;
pub use wire::server as wire_server;
pub use wire::transport as wire_transport;
pub mod ws_policy;

pub use broker::{
    DEFAULT_TCP_FRAME_READ_TIMEOUT, DEFAULT_TCP_RESYNC_COOLDOWN, MAX_ROOM_BROKER_FRAME_BYTES,
    MAX_ROOM_BROKER_PAYLOAD_BYTES, MemoryRoomBroker, ROOM_BROKER_HEADER_LEN, ROOM_BROKER_MAGIC,
    ROOM_BROKER_STACK_BUF_LEN, ROOM_BROKER_VERSION, RoomBroker, RoomBrokerBridgeGuard,
    RoomBrokerCallback, RoomBrokerCodecError, RoomBrokerHeader, RoomBrokerKind,
    RoomBrokerNotification, RoomBrokerPacketView, RoomBrokerSubscription, TcpRoomBroker,
    TcpRoomBrokerConfig, TcpRoomRelay, TcpRoomRelayConfig, encode_room_packet,
    encode_room_packet_into, next_broker_node_id, with_encoded_room_packet,
};
pub use error::SyncServerError;
pub use host_session::{
    DEFAULT_UI_HOST_CHANNEL_CAP, UiHostControl, UiHostPool, UiHostPoolConfig, UiHostSessionHandle,
};
pub use host_session::{UiHostAppFactory, reconcile_surface_quiescent};
pub use http_live::SyncLiveHttpService;
pub use http_live::open_html_dsd_stream;
pub use http_live::{
    DEFAULT_LIVE_SESSION_COOKIE, DEFAULT_LIVE_SESSION_QUERY, DEFAULT_MAX_LIVE_SESSIONS,
    LiveSessionGuard, LiveSessionRegistry, LiveStreamHandle, SyncLiveHttpConfig,
    live_form_outcome_to_response,
};
pub use projection::{
    HtmlDsdConfig, HtmlDsdProjection, NvWireProjection, ProjectionOutput, UiProjection,
};
pub use registry::{
    PresenceSubscription, RoomRegistry, RoomUiEvent, SyncPresenceTickScratch, UiRoomSubscription,
    current_epoch_ms,
};
pub use wire_server::ThinClientSelector;
pub use wire_server::{
    DEFAULT_PRESENCE_TICK_MS, PeerConnectInfo, PersonResolver, SyncWireServer, SyncWireServerConfig,
};
pub use wire_transport::TransportPumpStats;
pub use wire_transport::WireSyncTransport;
pub use ws_policy::{SyncWsUpgradePolicy, UpgradePrincipal};
