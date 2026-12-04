//! Multiplexed binary RPC transport and server-push `Tag64` invalidation hub over `nativeview-wire`.
//!
//! Feature split:
//! - `--no-default-features`: sans-I/O [`wire_codec`] (`wasm32-unknown-unknown` & `wasm32-wasip2` clean).
//! - `client`: [`WireTransport`], [`WireTransportConfig`], and [`attach_query_client`].
//! - `server`: [`TagInvalidationHub`], [`TagAuthorizer`], and [`WireRpcServer`].

#![forbid(unsafe_code)]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use core::fmt;

pub mod wire_codec;
mod wire_codec_rpc;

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

pub use wire_codec::{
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
    Codec(WireCodecError),
    Wire(nativeview_wire_core::NvWireError),
    #[cfg(any(feature = "client", feature = "server"))]
    Transport(nativeview_wire::NvWireTransportError),
    LaneAlreadyTaken(&'static str),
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
