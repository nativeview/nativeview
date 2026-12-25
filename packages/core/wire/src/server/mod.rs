//! Dual-ALPN QUIC (`nv-wire-2`) / HTTP/3 WebTransport (`h3`) + TLS WebSocket (`wss://`) server
//! runtime ([`NvWireServer`]), per-peer RPC handles, and upgrade policies.

mod ops;
mod outbound;
mod peers;
pub mod policy;
mod rpc;
mod runtime;
pub(crate) mod state;

pub use runtime::*;
