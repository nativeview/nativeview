<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-wire-core`

[![crates.io](https://img.shields.io/crates/v/nativeview-wire-core.svg)](https://crates.io/crates/nativeview-wire-core)
[![docs.rs](https://docs.rs/nativeview-wire-core/badge.svg)](https://docs.rs/nativeview-wire-core)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-wire-core) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/wire-core)

Sans-I/O `NvWireFrame` v2 binary network protocol, Bearer-token handshake, pairing URI
parser, host-capability RPC sub-protocol, and client session state machine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Fullstack Wire &amp; RPC Flow" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::wire_core` when `rpc-wire` or `sync` is
enabled). Depend on `nativeview-wire-core` directly when embedding Native View Engine's
transport-agnostic binary framing on `wasm32` browsers, FFI hosts, or custom sockets without
pulling in `tokio`, `quinn`, or `rustls`.

## Quick Start

Encode and validate an `XXH64`-checksummed [`NvWireFrame`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireFrame), parse a pairing [`NvWireUri`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireUri), and
drive a sans-I/O [`NvWireClientSession`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireClientSession):

```rust
use nativeview_wire_core::{
    parse_wire_uri, NvWireClientSession, NvWireFrame, NvWireFrameRef, NvWireHelloAck,
    NvWireIngestRef, NvWireKind, WireSessionId, DEFAULT_MAX_WIRE_FRAME_BYTES,
    DEFAULT_WIRE_SCHEMA_VERSION, NV_WIRE_CAP_SCENE_ARCHIVE,
};

// Frame round-trip with automatic XXH64 integrity trailer:
let wire = NvWireFrame::new(NvWireKind::Ping, 1, b"hi".to_vec()).encode().unwrap();
let decoded = NvWireFrameRef::decode(&wire, DEFAULT_MAX_WIRE_FRAME_BYTES).unwrap();
assert_eq!(decoded.header.kind, NvWireKind::Ping);
assert_eq!(decoded.payload, b"hi");

// Sans-I/O client session handshake:
let mut client = NvWireClientSession::new("secret-token", "demo-client");
let _hello_bytes = client.build_hello().unwrap();
let ack_payload = NvWireHelloAck {
    session_id: WireSessionId(7),
    schema_version: DEFAULT_WIRE_SCHEMA_VERSION,
    server_capabilities: NV_WIRE_CAP_SCENE_ARCHIVE,
}
.encode();
let ack_frame = NvWireFrame::new(NvWireKind::HelloAck, 1, ack_payload.to_vec())
    .encode()
    .unwrap();
match client.ingest_frame_ref(&ack_frame).unwrap() {
    NvWireIngestRef::Connected { session_id, .. } => assert_eq!(session_id, 7),
    other => panic!("unexpected event: {other:?}"),
}
assert!(client.is_connected());

// Pairing URI parser:
let uri = parse_wire_uri("nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=abc").unwrap();
assert_eq!(uri.host, "127.0.0.1");
assert_eq!(uri.quic_port, Some(8091));
```

## Architecture & Key Modules

- [`frame`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=frame) — 16-byte fixed little-endian [`NvWireHeader`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireHeader), [`NvWireFrame`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireFrame), zero-copy
  [`NvWireFrameRef`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireFrameRef), [`NvWireChannel`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireChannel), [`NvWireKind`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireKind), and `FrameAck` helpers.
- [`handshake`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=handshake) — [`NvWireHello`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireHello), [`NvWireHelloAck`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireHelloAck), [`NvWireRejectReason`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireRejectReason), and
  [`constant_time_eq`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=constant_time_eq) Bearer-token comparison.
- [`session`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=session) — Sans-I/O [`NvWireClientSession`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireClientSession) state machine and [`NvWireMetrics`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireMetrics).
- [`host_rpc`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=host_rpc) — Remote host capability [`HostRpcMsg`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=HostRpcMsg) framing over `Rpc` / `Push` lanes.
- [`uri`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=uri) — [`NvWireUri`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=NvWireUri), [`parse_wire_uri`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=parse_wire_uri), [`format_wire_uri`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/?search=format_wire_uri), and SHA-256 cert-hash
  pinning helpers.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
