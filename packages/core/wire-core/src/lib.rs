//! Sans-I/O core wire framing (`NvWireFrame` v2), Bearer-token handshake, URI parser, and
//! client state machine.
//!
//! Zero async/runtime dependencies (`tokio`/`quinn`/`rustls`-free) and 100% `wasm32`-clean so
//! browser WebTransport/WebSocket clients, native QUIC/WSS peers, and C/Swift/Dart FFI adapters
//! share a single canonical wire format.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod frame;
pub mod handshake;
pub mod host_rpc;
pub mod session;
#[cfg(test)]
mod tests;
pub mod uri;

pub use frame::{
    decode_frame_ack_payload, encode_frame_ack_frame, encode_frame_ack_payload,
    encode_wire_frame_into_slice, encode_wire_frame_into_vec, NvWireChannel, NvWireError,
    NvWireFrame, NvWireFrameRef, NvWireHeader, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES,
    FRAME_ACK_PAYLOAD_LEN, FRAME_ACK_STATUS_APPLIED, FRAME_ACK_STATUS_DECODE_ERROR,
    FRAME_ACK_WIRE_LEN, MAX_WIRE_FRAME_BYTES, NV_WIRE_FLAG_DATAGRAM, NV_WIRE_FLAG_XXH64,
    NV_WIRE_HEADER_SIZE, NV_WIRE_MAGIC, NV_WIRE_TRAILER_SIZE, NV_WIRE_VERSION,
    NV_WIRE_XXH64_SEED,
};
pub use handshake::{
    constant_time_eq, NvWireHello, NvWireHelloAck, NvWireRejectReason,
    DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_DATAGRAMS, NV_WIRE_CAP_DEDICATED_RPC_STREAM,
    NV_WIRE_CAP_PUSH, NV_WIRE_CAP_RPC, NV_WIRE_CAP_SCENE_ARCHIVE,
};
pub use host_rpc::{
    decode_host_rpc_msg, encode_host_rpc_frame, encode_host_rpc_msg, HostRpcMsg, HostRpcTag,
    ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES, MAX_HOST_RPC_PAYLOAD_BYTES,
};
pub use session::{
    NvWireClientSession, NvWireClientState, NvWireIngestEvent, NvWireIngestOutcome,
    NvWireIngestRef, NvWireMetrics, WireSessionId,
};
pub use uri::{
    format_cert_hash_hex, format_wire_uri, parse_cert_hash_hex, parse_wire_uri,
    NvWireTransportKind, NvWireUri, DEFAULT_WIRE_QUIC_ALPN, DEFAULT_WIRE_QUIC_PORT,
    DEFAULT_WIRE_WSS_PATH, DEFAULT_WIRE_WSS_PORT,
};

/// Self-documenting alias for an encoded incremental `NV02` frame batch.
pub type NvCommandBatch = Vec<u8>;
/// Self-documenting alias for an encoded `EventRing` input event batch.
pub type NvEventBatch = Vec<u8>;
