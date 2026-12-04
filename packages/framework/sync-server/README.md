# `nativeview-sync-server`

Unified live multiplayer and Server-Driven UI (SDUI) server built over one authoritative `nativeview-sync::Room` state machine (`packages/framework/sync-server`).

## Key Capabilities

- **`RoomRegistry` & `SyncWireServer`**: Manages rooms by `RoomId`, drives a single 20–30 Hz zero-allocation steady-state presence tick loop, enforces `CsrfPolicy` + `AuthResolver` on WebSocket upgrades (`SyncWsUpgradePolicy`), and broadcasts reliable `PeerLeft` immediately on abrupt disconnect.
- **`UiHostPool` & `UiHostSession`**: Runs `!Send` Dioxus `DioxusSurface` trees mounted inside `<RoomProvider>` on dedicated `LocalSet` workers, projecting commits through either:
  - **`NvWireProjection`**: Direct `NV02` `SceneKeyframe` / `CommandDelta` streaming (`WireEncoder`) + `EventBatch` upstream dispatch + `KeyframeRequest` resync (zero `mirror_store`).
  - **`HtmlDsdProjection`**: Zero-JS HTTP/2+ Declarative Shadow DOM `<slot>` streaming walking ONLY dirty `StreamBoundary { slot_role: Some(Output) }` slots (never overwriting `Input` slots, never waking on 30 Hz cursor ticks, bounded by `max_live_updates` compaction cap paired with `nativeview-server` `FormRoute` `204` -> `303`).
- **`WireSyncTransport`**: Native `ReconnectingWireClient` adapter for `SyncClient` / `RoomHandle`.

```rust
use nativeview_sync::{RoomConfig, RoomId};
use nativeview_sync_server::{RoomRegistry, SyncPresenceTickScratch};

let registry = RoomRegistry::new();
let room_id = RoomId::of("board:demo");
registry.create_default_room(RoomConfig::new(room_id));
let mut scratch = SyncPresenceTickScratch::with_capacity(64);
let (frames, any_expired) = registry
    .tick_presence_into(1_000, &mut scratch, |_, _, _| {})
    .expect("tick");
assert_eq!((frames, any_expired), (0, false));
```

## Dependency Invariants

- **Zero runtime `axum`** and **zero runtime `serde_json`** (enforced mechanically by `nativeview-arch-invariants`).

## Verification

```bash
cargo test --locked -p nativeview-sync-server
cargo test --locked -p nativeview-sync-server --test zero_alloc -- --test-threads=1
cargo bench --locked -p nativeview-sync-server -- --test
```
