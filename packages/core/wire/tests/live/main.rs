//! Live loopback integration tests for `nativeview-wire`:
//! - Raw QUIC (`nv-wire-2` ALPN) handshake, `NV02` `SceneKeyframe` (`XXH64`), `CommandDelta`,
//!   `EventBatch` backchannel, and RFC 9221 datagram round-trip
//! - Real HTTP/3 WebTransport (`h3` ALPN) handshake on the SAME UDP socket with 13-day ECDSA P-256
//!   SHA-256 cert pinning + full stream & datagram round-trip
//! - Happy-Eyeballs automatic fallback: UDP/QUIC blocked (dead port) -> connects via `wss://`
//!   within ~250ms and completes full `NvWireFrame` round-trip
//! - Constant-time Bearer token rejection & automatic exponential-backoff reconnect + keyframe test

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_wire::{
    generate_bearer_token, parse_wire_uri, NvWireChannel, NvWireClient, NvWireClientConfig,
    NvWireFrame, NvWireKind, NvWireServer, NvWireServerConfig, NvWireTransportError,
    NvWireTransportKind, ReconnectConfig, ReconnectingWireClient, WireInboundItem,
    NV_WIRE_FLAG_XXH64,
};

fn build_sample_nv02_keyframe() -> Vec<u8> {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let label = tx.create();
    tx.set_children(NodeId::ROOT, &[label]);
    tx.edit::<TextContent>(label).text("Hello QUIC/WebTransport");
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    WireEncoder::default().encode_full(&store, &mut out);
    out
}


mod backpressure;
mod reconnect;
mod server_policy;
mod transport;
mod zero_rtt_auth;
