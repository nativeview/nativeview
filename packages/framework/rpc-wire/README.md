# `nativeview-rpc-wire`

Multiplexed binary RPC transport (`WireTransport`) and real-time `Tag64` server-push invalidation hub (`TagInvalidationHub`, `WireRpcServer`) over `nativeview-wire` (raw QUIC `nv-wire-2`, HTTP/3 WebTransport `h3`, and TLS WebSocket `wss://`).

## Architecture

- **Sans-I/O binary wire codec (`wire_codec`, `--no-default-features`)**: Compiles cleanly on `wasm32-unknown-unknown` and `wasm32-wasip2`. Defines fixed little-endian headers for `RpcOp::{Call, Reply, Cancel}` and `PushOp::{Subscribe, Unsubscribe, Sync, Invalidate}` with zero-allocation borrowed views (`RpcCallView`, `RpcReplyView`, `PushInvalidateView`) and raw 8-byte `Tag64` lists.
- **Server (`server` feature)**: `WireRpcServer` attaches to `NvWireServer` and `nativeview_server::Server` via `execute_raw_rpc` (no `http::Response` allocation or ASCII-hex tag round-trip), enforces per-peer call concurrency limits, aborts handlers on `RpcOp::Cancel` or disconnect, and publishes committed invalidations through `TagInvalidationHub` with `exclude_session` to avoid self-echo double-refetch.
- **Client (`client` feature)**: `WireTransport` implements `nativeview_rpc::Transport` on top of an existing `ReconnectingWireClient` (sharing one connection alongside `NV02` UI frames on dedicated QUIC/WebTransport stream 1) or standalone, with per-call timeouts, drop-cancellation, fail-fast disconnect handling, and `attach_query_client` live tag-delta + reconnect catch-up synchronization.

## Codec Example

```rust
use nativeview_rpc::{ProcId, ReplyKind, Tag64};
use nativeview_rpc_wire::wire_codec::{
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
