<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-wire`

[![crates.io](https://img.shields.io/crates/v/nativeview-wire.svg)](https://crates.io/crates/nativeview-wire)
[![docs.rs](https://docs.rs/nativeview-wire/badge.svg)](https://docs.rs/nativeview-wire)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-wire) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/wire)

Unified QUIC (`nv-wire-2`), HTTP/3 WebTransport (`h3`), and TLS WebSocket (`wss://`)
Happy-Eyeballs wire transport for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Fullstack Wire &amp; RPC Flow" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::wire` when `rpc-wire` or `sync-server` is
enabled). Depend on `nativeview-wire` directly when embedding the native QUIC / WebTransport /
WebSocket client or server transport for live device pairing (`nv pair`), multiplayer CRDT
rooms, or streaming RPC.

## Quick Start

Generate a Bearer token and resolve a pairing URI before launching [`NvWireServer`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireServer) or
connecting [`NvWireClient`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireClient):

```rust
use nativeview_wire::{
    generate_bearer_token, verify_bearer_token, NvWireTransportKind, PairConnectConfig,
};

let token = generate_bearer_token();
assert!(verify_bearer_token(&token, &token));

let cfg = PairConnectConfig::new("127.0.0.1:8091", &token, NvWireTransportKind::Auto);
let uri = cfg.resolve_uri().expect("valid pairing URI");
assert_eq!(uri.host, "127.0.0.1");
assert_eq!(uri.quic_port, Some(8091));
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `client` | Yes | [`NvWireClient`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireClient), [`ReconnectingWireClient`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=ReconnectingWireClient), [`RpcLane`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=RpcLane), [`WireResyncState`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=WireResyncState), client SHA-256 TLS pinning |
| `server` | Yes | [`NvWireServer`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireServer), [`NvDevCertificate`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvDevCertificate), [`NvWireRpcHandle`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireRpcHandle), [`WsUpgradePolicy`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=WsUpgradePolicy), Bearer token generation |

## Architecture & Key Types

- [`client`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=client) & [`reconnect`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=reconnect) — Single-connection [`NvWireClient`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireClient) and auto-reconnecting
  [`ReconnectingWireClient`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=ReconnectingWireClient) with Happy-Eyeballs QUIC-to-WSS racing (`250ms`).
- [`server`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=server) — Dual-ALPN (`h3` + `nv-wire-2`) QUIC/WebTransport and WSS [`NvWireServer`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=NvWireServer) with
  bounded per-peer lanes and slow-peer eviction.
- [`rpc_lane`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=rpc_lane) — Lossless `Rpc | Push` channel demuxed off the lossy UI queue (riding a
  dedicated QUIC/WebTransport bidi stream when negotiated).
- [`tls`](https://docs.rs/nativeview-wire/latest/nativeview_wire/?search=tls) — 13-day ECDSA P-256 self-signed dev certificates (`<= 14 days` browser WebTransport
  rule) and constant-time SHA-256 certificate pinning.
- Re-exports all sans-I/O framing primitives from [`nativeview_wire_core`](https://docs.rs/nativeview-wire-core/latest/nativeview_wire_core/).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
