<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-rpc-wire`

[![crates.io](https://img.shields.io/crates/v/nativeview-rpc-wire.svg)](https://crates.io/crates/nativeview-rpc-wire)
[![docs.rs](https://docs.rs/nativeview-rpc-wire/badge.svg)](https://docs.rs/nativeview-rpc-wire)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-rpc-wire) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/rpc-wire)

Multiplexed binary RPC transport and real-time server-push `Tag64` invalidation hub over
`nativeview-wire` (QUIC, HTTP/3 WebTransport, and TLS WebSocket).

`nativeview-rpc-wire` replaces HTTP request/response overhead on native and streaming
connections with a compact little-endian binary sub-protocol multiplexed alongside `NV02` UI
frames. It pairs [`nativeview_rpc`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/) contracts and `nativeview-server` registries with live
`Tag64` cache invalidation pushes, reconnect catch-up rings, and per-call drop cancellation.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-wire` feature.

**Rust-only crate:** `nativeview-rpc-wire` is a Rust QUIC/WebTransport/WebSocket RPC wire
transport and server-side `Tag64` invalidation hub with no Swift, Kotlin, Dart, C++, or
TypeScript client bindings. Multi-language client apps should use
[`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
(`QueryClient`) or [`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`);
see [Language SDKs](https://nativeview.org/docs/sdks).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_rpc::{ProcId, ReplyKind, Tag64};
use nativeview_rpc_wire::codec::{
    encode_rpc_call_into, encode_rpc_reply_into, RpcMessageView,
};

let mut buf = Vec::new();
let proc_id = ProcId::of("issues.v1.Issues/List");
encode_rpc_call_into(7, proc_id, &[("x-req", b"abc")], b"\x01\x02", &mut buf).unwrap();

let RpcMessageView::Call(call) = RpcMessageView::decode(&buf, 1024).unwrap() else {
    unreachable!("expected RpcMessageView::Call");
};
assert_eq!(call.call_id, 7);
assert_eq!(call.proc_id, proc_id);
assert_eq!(call.body, b"\x01\x02");

let tag = Tag64::of("issues.list");
encode_rpc_reply_into(7, 200, ReplyKind::Ok, &[tag], false, b"ok", &mut buf).unwrap();
let RpcMessageView::Reply(reply) = RpcMessageView::decode(&buf, 1024).unwrap() else {
    unreachable!("expected RpcMessageView::Reply");
};
assert_eq!(reply.tags().collect::<Vec<_>>(), vec![tag]);
assert_eq!(reply.body, b"ok");
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| *(none)* | — | Sans-I/O [`codec`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=codec) & [`broker::codec`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=broker%3A%3Acodec) (`wasm32-unknown-unknown` and `wasm32-wasip2` clean) |
| `client` | yes | `WireTransport`, `WireTransportConfig`, and `attach_query_client` |
| `server` | yes | `TagInvalidationHub`, `TagAuthorizer`, `WireRpcServer`, and horizontal [`broker`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=broker) (`InvalidationBroker`, `MemoryInvalidationBroker`, `TcpInvalidationRelay`, `TcpInvalidationBroker`) |

## Key Types & Architecture

- [`codec`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=codec) & [`broker::codec`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=broker%3A%3Acodec): Zero-allocation borrowed views ([`RpcCallView`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=RpcCallView), [`RpcReplyView`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=RpcReplyView),
  [`PushInvalidateView`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=PushInvalidateView), [`BrokerEventView`](https://docs.rs/nativeview-rpc-wire/latest/nativeview_rpc_wire/?search=BrokerEventView)) and reusable/stack-buffered encoders for `RpcOp`,
  `PushOp`, and `NVIB` v1 horizontal broker packets.
- `WireTransport` (`client` feature): Implements [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) over an
  attached or standalone `ReconnectingWireClient` with per-call timeouts and drop cancellation.
- `attach_query_client` (`client` feature): Streams active `QueryClient` tag deltas and applies
  pushed `Tag64` invalidations plus reconnect catch-up watermarks.
- `WireRpcServer`, `TagInvalidationHub`, & `broker` (`server` feature): Executes
  `Server::execute_raw_rpc` directly, enforces per-peer call limits, suppresses self-echo
  invalidations, maintains a 1,024-entry `(server_epoch, seq)` catch-up ring, and fans out
  cluster-wide invalidations horizontally via `TagInvalidationHub::attach_broker` with
  fail-closed `ResyncRequired` reconnect recovery.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
