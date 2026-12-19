//! Multiplexed binary RPC transport and real-time server-push `Tag64` invalidation hub over
//! `nativeview-wire` (QUIC, HTTP/3 WebTransport, and TLS WebSocket).
//!
//! `nativeview-rpc-wire` replaces HTTP request/response overhead on native and streaming
//! connections with a compact little-endian binary sub-protocol multiplexed alongside `NV02` UI
//! frames. It pairs [`nativeview_rpc`] contracts and `nativeview-server` registries with live
//! `Tag64` cache invalidation pushes, reconnect catch-up rings, and per-call drop cancellation.
//!
//! Most fullstack applications access this crate through the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-wire` feature.
//!
//! **Rust-only crate:** `nativeview-rpc-wire` is a Rust QUIC/WebTransport/WebSocket RPC wire
//! transport and server-side `Tag64` invalidation hub with no Swift, Kotlin, Dart, C++, or
//! TypeScript client bindings. Multi-language client apps should use
//! [`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
//! (`QueryClient`) or [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`);
//! see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_rpc::{ProcId, ReplyKind, Tag64};
//! use nativeview_rpc_wire::codec::{
//!     encode_rpc_call_into, encode_rpc_reply_into, RpcMessageView,
//! };
//!
//! let mut buf = Vec::new();
//! let proc_id = ProcId::of("issues.v1.Issues/List");
//! encode_rpc_call_into(7, proc_id, &[("x-req", b"abc")], b"\x01\x02", &mut buf).unwrap();
//!
//! let RpcMessageView::Call(call) = RpcMessageView::decode(&buf, 1024).unwrap() else {
//!     unreachable!("expected RpcMessageView::Call");
//! };
//! assert_eq!(call.call_id, 7);
//! assert_eq!(call.proc_id, proc_id);
//! assert_eq!(call.body, b"\x01\x02");
//!
//! let tag = Tag64::of("issues.list");
//! encode_rpc_reply_into(7, 200, ReplyKind::Ok, &[tag], false, b"ok", &mut buf).unwrap();
//! let RpcMessageView::Reply(reply) = RpcMessageView::decode(&buf, 1024).unwrap() else {
//!     unreachable!("expected RpcMessageView::Reply");
//! };
//! assert_eq!(reply.tags().collect::<Vec<_>>(), vec![tag]);
//! assert_eq!(reply.body, b"ok");
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Enables |
//! | :--- | :---: | :--- |
//! | *(none)* | — | Sans-I/O [`codec`] & [`broker::codec`] (`wasm32-unknown-unknown` and `wasm32-wasip2` clean) |
//! | `client` | yes | `WireTransport`, `WireTransportConfig`, and `attach_query_client` |
//! | `server` | yes | `TagInvalidationHub`, `TagAuthorizer`, `WireRpcServer`, and horizontal [`broker`] (`InvalidationBroker`, `MemoryInvalidationBroker`, `TcpInvalidationRelay`, `TcpInvalidationBroker`) |
//!
//! ## Key Types & Architecture
//!
//! - [`codec`] & [`broker::codec`]: Zero-allocation borrowed views ([`RpcCallView`], [`RpcReplyView`],
//!   [`PushInvalidateView`], [`BrokerEventView`]) and reusable/stack-buffered encoders for `RpcOp`,
//!   `PushOp`, and `NVIB` v1 horizontal broker packets.
//! - `WireTransport` (`client` feature): Implements [`nativeview_rpc::Transport`] over an
//!   attached or standalone `ReconnectingWireClient` with per-call timeouts and drop cancellation.
//! - `attach_query_client` (`client` feature): Streams active `QueryClient` tag deltas and applies
//!   pushed `Tag64` invalidations plus reconnect catch-up watermarks.
//! - `WireRpcServer`, `TagInvalidationHub`, & `broker` (`server` feature): Executes
//!   `Server::execute_raw_rpc` directly, enforces per-peer call limits, suppresses self-echo
//!   invalidations, maintains a 1,024-entry `(server_epoch, seq)` catch-up ring, and fans out
//!   cluster-wide invalidations horizontally via `TagInvalidationHub::attach_broker` with
//!   fail-closed `ResyncRequired` reconnect recovery.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![forbid(unsafe_code)]

use core::fmt;

pub mod broker;
pub mod codec;
mod codec_calls;

#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "client")]
pub mod invalidation_bridge;
#[cfg(feature = "client")]
mod push_mailbox;

#[cfg(feature = "server")]
pub mod hub;
#[cfg(feature = "server")]
mod hub_index;
#[cfg(feature = "server")]
pub mod server;

pub use codec::{
    encode_push_invalidate_into, encode_push_subscribe_into, encode_push_sync_into,
    encode_push_unsubscribe_into, encode_rpc_call_into, encode_rpc_cancel, encode_rpc_cancel_into,
    encode_rpc_reply_into, frame_push_payload_into, frame_rpc_payload_into,
    frame_rpc_payload_limited_into, HeaderIter,
    PushInvalidateView, PushMessageView, PushOp, PushSyncView, RpcCallView, RpcMessageView, RpcOp,
    RpcReplyView, TagIter, TagSliceView, WireCodecError, MAX_PUSH_DELTA_TAGS,
    MAX_PUSH_INVALIDATE_TAGS, MAX_PUSH_SYNC_TAGS, MAX_RPC_CALL_HEADERS, MAX_RPC_HEADER_NAME_BYTES,
    MAX_RPC_HEADER_VALUE_BYTES, MAX_RPC_REPLY_TAGS, PUSH_DELTA_HEADER_SIZE,
    PUSH_INVALIDATE_FLAG_ALL, PUSH_INVALIDATE_HEADER_SIZE, PUSH_SYNC_FLAG_SUBSCRIBE_ALL,
    PUSH_SYNC_HEADER_SIZE, RPC_CALL_HEADER_SIZE, RPC_CANCEL_SIZE, RPC_REPLY_FLAG_HAS_MORE_CHUNKS,
    RPC_REPLY_FLAG_INVALIDATE_ALL, RPC_REPLY_HEADER_SIZE,
};

#[cfg(feature = "client")]
pub use client::{WireTransport, WireTransportConfig};
#[cfg(feature = "client")]
pub use invalidation_bridge::{attach_query_client, InvalidationBridgeGuard};

pub use broker::{
    encode_broker_event_into, with_encoded_broker_event, BrokerEventView, MAX_BROKER_FRAME_BYTES,
    NVIB_FLAG_INVALIDATE_ALL, NVIB_HEADER_SIZE, NVIB_MAGIC, NVIB_VERSION,
};
#[cfg(feature = "server")]
pub use broker::{
    BrokerBridgeGuard, BrokerCallback, BrokerNotification, BrokerSubscription, InvalidationBroker,
    MemoryInvalidationBroker, TcpBrokerConfig, TcpInvalidationBroker, TcpInvalidationRelay,
    TcpRelayConfig, DEFAULT_BROKER_OUTBOUND_CAPACITY,
};
#[cfg(feature = "server")]
pub use hub::{
    CatchUpOutcome, PublishTargets, TagAuthorizer, TagInvalidationHub, TagInvalidationHubConfig,
    CATCHUP_RING_LEN, DEFAULT_MAX_SUBSCRIBED_TAGS_PER_PEER,
};
#[cfg(feature = "server")]
pub use server::{WireRpcServer, WireRpcServerConfig, DEFAULT_MAX_CONCURRENT_CALLS_PER_PEER};

/// Errors produced when attaching or driving `nativeview-rpc-wire` endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireRpcError {
    /// Binary RPC or push payload encoding/decoding error.
    Codec(WireCodecError),
    /// Outer `NvWireFrame` framing error.
    Wire(nativeview_wire_core::NvWireError),
    /// Underlying QUIC, WebTransport, or WebSocket transport error.
    #[cfg(any(feature = "client", feature = "server"))]
    Transport(nativeview_wire::NvWireTransportError),
    /// Attempted to attach a second consumer to a single-owner wire lane.
    LaneAlreadyTaken(&'static str),
    /// Invalid transport, header, or hub configuration parameter.
    InvalidConfig(&'static str),
}

impl From<WireCodecError> for WireRpcError {
    #[inline]
    fn from(err: WireCodecError) -> Self {
        Self::Codec(err)
    }
}

impl From<nativeview_wire_core::NvWireError> for WireRpcError {
    #[inline]
    fn from(err: nativeview_wire_core::NvWireError) -> Self {
        Self::Wire(err)
    }
}

#[cfg(any(feature = "client", feature = "server"))]
impl From<nativeview_wire::NvWireTransportError> for WireRpcError {
    #[inline]
    fn from(err: nativeview_wire::NvWireTransportError) -> Self {
        Self::Transport(err)
    }
}

impl fmt::Display for WireRpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(err) => write!(f, "rpc-wire codec error: {err}"),
            Self::Wire(err) => write!(f, "wire framing error: {err}"),
            #[cfg(any(feature = "client", feature = "server"))]
            Self::Transport(err) => write!(f, "wire transport error: {err}"),
            Self::LaneAlreadyTaken(what) => write!(f, "{what} has already been attached"),
            Self::InvalidConfig(msg) => write!(f, "invalid rpc-wire configuration: {msg}"),
        }
    }
}

impl std::error::Error for WireRpcError {}
