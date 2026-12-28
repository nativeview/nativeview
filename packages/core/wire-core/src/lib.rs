//! Sans-I/O `NvWireFrame` v2 binary network protocol, Bearer-token handshake, pairing URI
//! parser, host-capability RPC sub-protocol, and client session state machine.
//!
//! ![Fullstack Wire & RPC Flow](https://nativeview.org/assets/docs/fullstack-flow.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::wire_core` when `rpc-wire` or `sync` is
//! enabled). Depend on `nativeview-wire-core` directly when embedding Native View Engine's
//! transport-agnostic binary framing on `wasm32` browsers, FFI hosts, or custom sockets without
//! pulling in `tokio`, `quinn`, or `rustls`.
//!
//! ## Quick Start
//!
//! Encode and validate an `XXH64`-checksummed [`NvWireFrame`], parse a pairing [`NvWireUri`], and
//! drive a sans-I/O [`NvWireClientSession`]:
//!
//! ```rust
//! use nativeview_wire_core::{
//!     parse_wire_uri, NvWireClientSession, NvWireFrame, NvWireFrameRef, NvWireHelloAck,
//!     NvWireIngestRef, NvWireKind, WireSessionId, DEFAULT_MAX_WIRE_FRAME_BYTES,
//!     DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_SCENE_ARCHIVE,
//! };
//!
//! // Frame round-trip with automatic XXH64 integrity trailer:
//! let wire = NvWireFrame::new(NvWireKind::Ping, 1, b"hi".to_vec()).encode().unwrap();
//! let decoded = NvWireFrameRef::decode(&wire, DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
//! assert_eq!(decoded.header.kind, NvWireKind::Ping);
//! assert_eq!(decoded.payload, b"hi");
//!
//! // Sans-I/O client session handshake:
//! let mut client = NvWireClientSession::new("secret-token", "demo-client");
//! let _hello_bytes = client.build_hello().unwrap();
//! let ack_payload = NvWireHelloAck {
//!     session_id: WireSessionId(7),
//!     schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
//!     server_capabilities: NV_WIRE_CAP_SCENE_ARCHIVE,
//! }
//! .encode();
//! let ack_frame = NvWireFrame::new(NvWireKind::HelloAck, 1, ack_payload.to_vec())
//!     .encode()
//!     .unwrap();
//! match client.ingest_frame_ref(&ack_frame).unwrap() {
//!     NvWireIngestRef::Connected { session_id, .. } => assert_eq!(session_id, 7),
//!     other => panic!("unexpected event: {other:?}"),
//! }
//! assert!(client.is_connected());
//!
//! // Pairing URI parser:
//! let uri = parse_wire_uri("nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=abc").unwrap();
//! assert_eq!(uri.host, "127.0.0.1");
//! assert_eq!(uri.quic_port, Some(8091));
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`frame`] — 16-byte fixed little-endian [`NvWireHeader`], [`NvWireFrame`], zero-copy
//!   [`NvWireFrameRef`], [`NvWireChannel`], [`NvWireKind`], and `FrameAck` helpers.
//! - [`handshake`] — [`NvWireHello`], [`NvWireHelloAck`], [`NvWireRejectReason`], and
//!   [`constant_time_eq`] Bearer-token comparison.
//! - [`session`] — Sans-I/O [`NvWireClientSession`] state machine and [`NvWireMetrics`].
//! - [`host_rpc`] — Remote host capability [`HostRpcMsg`] framing over `Rpc` / `Push` lanes.
//! - [`uri`] — [`NvWireUri`], [`parse_wire_uri`], [`format_wire_uri`], and SHA-256 cert-hash
//!   pinning helpers.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod dispatch_outcome;
pub mod frame;
pub mod handshake;
pub mod host_rpc;
pub mod session;
#[cfg(test)]
mod tests;
pub mod uri;
pub mod ws_auth;

pub use dispatch_outcome::{
    decode_dispatch_outcome_payload, encode_dispatch_outcome_frame,
    encode_dispatch_outcome_payload, DISPATCH_OUTCOME_PAYLOAD_LEN, DISPATCH_OUTCOME_WIRE_LEN,
};
pub use nativeview_abi::{ByteLen, DispatchResult};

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
pub use ws_auth::{
    encode_ws_auth_subprotocols, extract_cookie_value, extract_cookie_value_checked,
    extract_cookie_value_from_headers, is_valid_ws_subprotocol_token, is_ws_subprotocol_tchar,
    parse_ws_subprotocol_values, parse_ws_subprotocols, CookieAuthError, WsSubprotocolInfo,
    MAX_WS_AUTH_TICKET_BYTES, NV_WS_AUTH_SUBPROTOCOL_PREFIX, NV_WS_SUBPROTOCOL,
};

/// Self-documenting alias for an encoded incremental `NV02` frame batch.
pub type NvCommandBatch = Vec<u8>;
/// Self-documenting alias for an encoded `EventRing` input event batch.
pub type NvEventBatch = Vec<u8>;
