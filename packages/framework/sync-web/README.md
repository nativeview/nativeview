# `nativeview-sync-web`

Browser WebSocket / HTTP/3 WebTransport sync driver and `wasm32` bindings connecting `nativeview-sync` + `nativeview-wire-core` to `nativeview-sync-dioxus`'s `RoomHandle`.

## Role & Architecture

- **Target-Independent Sans-I/O `WebSyncDriver`**: Drives `NvWireHello` handshake, `SyncFrame` / `PresenceFrame` mux/demux over `NvWireFrame` v2 (reliable stream vs RFC 9221 `NV_WIRE_FLAG_DATAGRAM` datagrams), bounded `WireStreamDeframer` stream reassembly, exponential + deterministic jitter `ReconnectBackoff`, idle Ping/Pong heartbeats, 20–30 Hz presence tick scheduling, and `visibilitychange` / `pagehide` clean `LeaveRoom` + `PresenceOp::PeerLeft` teardown — exhaustively tested and zero-alloc guarded on native hosts.
- **Minimal-WASM Browser Bindings (`wasm32`)**: `BrowserSyncClient`, `BrowserSyncClock`, binary `ArrayBuffer` `WebSocket` transport, `WebTransport` feature detection + RFC 9221 datagram stream connector with automatic fallback to `WebSocket`, `window`/`document` `pagehide` & `visibilitychange` listeners with RAII `Drop` teardown, `requestAnimationFrame` / `setInterval` presence flush loop, and direct `RoomHandle` integration.

```rust
use nativeview_sync::{PeerId, RoomId, SyncClient};
use nativeview_sync_web::{BrowserCapabilities, WebSyncConfig, WebSyncDriver};

let room_id = RoomId::of("docs.web.driver");
let cfg = WebSyncConfig::new("wss://example.invalid/nativeview-wire").with_bearer_token("demo-token");
let mut driver = WebSyncDriver::new(cfg, BrowserCapabilities::websocket_only());
let mut client = SyncClient::new(room_id, PeerId::new(1));

let transport = driver.begin_connect().unwrap();
let hello = driver.on_transport_open(transport, 1_000).unwrap();
assert!(!hello.is_empty());
assert_eq!(client.room_id(), room_id);
```

## Invariants

- Zero `tokio`, `hyper`, `axum`, or `serde_json` dependencies across all targets; `wasm-bindgen`, `js-sys`, and `web-sys` are strictly `cfg(target_arch = "wasm32")` gated.
- Zero steady-state heap allocations in `WebSyncDriver` presence datagram encode/decode and inbound `PresenceFrame` dispatch.

## Verification

```bash
cargo test --locked -p nativeview-sync-web
cargo test --locked -p nativeview-sync-web --test zero_alloc -- --test-threads=1
cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-sync-web --lib -- -D warnings
cargo bench --locked -p nativeview-sync-web -- --test
```
