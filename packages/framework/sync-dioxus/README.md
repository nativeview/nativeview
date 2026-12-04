# `nativeview-sync-dioxus`

Dioxus 0.7 reactive multiplayer and live SDUI bridge built on `nativeview-sync` and `nativeview-dioxus`.

## Role & Architecture

- **Pluggable `RoomHandle`**: Wraps `Shared<SyncRoomRuntime>` (`Arc` native / `Rc` `wasm32`) backing both a local-first `SyncClient` (with transport wake/outbound hooks) and an in-process server/SSR `SyncDoc` + `PresenceTable` so identical components mount in browser, native, and server sessions.
- **Dense Recycled Slot Signals (`DioxusSyncBridge` & `<RoomProvider>`)**: Allocates one `Signal<u32>` per active `SyncSlotId` inside `<RoomProvider>`'s scope, recycles dropped slots via `manually_drop()`, and flushes dirty slots on the UI thread with zero polling and zero steady-state heap allocations.
- **Split Presence Signals**: Separates `presence_meta_signal` (join/leave/metadata changes) from `presence_cursor_signal` (20–30 Hz cursor moves). Calling `use_presence` never subscribes the caller; `.online_count()` and `.peers_meta()` read only `presence_meta_signal`, while `.others()`, `.all()`, and `.cursors()` read `presence_cursor_signal`.
- **Ergonomic `Copy` Hooks & Streaming Slots**: `use_synced_state`, `use_synced_list`, `use_synced_counter`, `use_presence`, `use_presence_reader`, `use_room_status`, plus `<LiveSlot>` and `<LiveInputSlot>` emitting `StreamBoundary` with `StreamSlotRole::{Output, Input}`.

```rust
use nativeview_sync::{PeerId, RoomId, SyncKey};
use nativeview_sync_dioxus::{ManualSyncClock, RoomHandle, Shared};

const ROOM: RoomId = RoomId::of("docs.demo.room");
const TITLE: SyncKey<String> = SyncKey::of("doc.title");

let clock = Shared::new(ManualSyncClock::new(1_000));
let room = RoomHandle::local_client_with_clock(ROOM, PeerId::new(1), clock);
room.set_lww(TITLE, &"Hello NV Sync".to_owned()).unwrap();

let slot = room.ensure_slot(TITLE.state_key(), nativeview_sync::SyncSlotKind::Lww).unwrap().0;
let val = room.read_lww_typed_slot::<String>(slot).unwrap().unwrap();
assert_eq!(val.as_str(), "Hello NV Sync");
```

## Invariants

- Strict dependency hygiene: depends only on `nativeview-sync`, `nativeview-dioxus`, `nativeview-tables`, `dioxus-core`, `dioxus-signals`, and `dioxus-core-macro`; zero `tokio`, `hyper`, `axum`, `web-sys`, `wasm-bindgen`, or `serde_json`.
- Zero steady-state heap allocations in `DioxusSyncBridge::flush_dirty_slots` and throttled `presence.set_cursor(x, y)`.

## Verification

```bash
cargo test --locked -p nativeview-sync-dioxus
cargo test --locked -p nativeview-sync-dioxus --test zero_alloc -- --test-threads=1
cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-sync-dioxus --lib -- -D warnings
cargo bench --locked -p nativeview-sync-dioxus -- --test
```
