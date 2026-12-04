# `nativeview-sync`

Runtime-agnostic, sans-I/O unified SDUI and multiplayer room engine for `native-view-engine`.

## Role & Architecture

- **Typed Domain Handles & Compile-Time Identity**: `#[repr(transparent)]` handles (`RoomId`, `StateKey`, `SyncSlotId`, non-zero `SessionId`, reusing `PeerId`) with `const fn` `XXH64` key derivation and `IdentityBuildHasher` indexing.
- **DOD `SyncDoc` Hot/Cold Slab**: 64-byte cache-line-aligned `SyncSlotMeta` + cold `SyncSlotPayload` (`LwwRegister`, 0-alloc linearized `RgaList`, `OrSet`, `PnCounter`, `GCounter`), `dirty_slots` + bitset O(changed) draining, and `SyncValue` encoding (primitives directly into `CrdtValue`, user structs via bounded RFC 8949 CBOR `minicbor`).
- **Hard-Bounded Zero-Alloc `PresenceTable` & `PresenceThrottler`**: 48-byte `#[repr(C)]` `PresenceSlotMeta` + pre-allocated `max_peers * 256 B` flat arena, `u64` dirty bitset (`trailing_zeros()`), MTU-bounded (`<= 1,180 B`) `PresenceFrame` batching, RFC 1982 wrapping `seq` stale-datagram rejection, TTL expiration sweep, and reliable `PresenceOp::PeerLeft` cleanup.
- **Strictly Bounded Binary Wire Codecs (`nativeview-codec`, binary-only)**: `SyncFrame` v1 (`JoinRoom`, `JoinAck`, `LeaveRoom`, `SyncDigest`, `SyncDelta`, `SyncAck`, `SyncReject`) and zero-alloc `PresenceFrame` v1 (`SliceWriter` encode + `PresenceFrameView` decode).
- **Authoritative Sans-I/O `Room`, `SyncClient` & `MemorySyncHub`**: Enforces peer-ID binding and HLC clock drift bounds (`<= 60_000 ms`), supports `AuthorityMode::{CrdtPeer, ServerValidated}` with monotone compensating CRDT records, and bounds per-peer outbound queues with automatic `SyncDigest` anti-entropy recovery.

```rust
use nativeview_sync::{MemorySyncHub, PeerId, RoomConfig, RoomId, StateKey, SyncClient};

const ROOM: RoomId = RoomId::of("demo.board.1");
const TITLE: StateKey = StateKey::of("doc.title");

let mut hub = MemorySyncHub::new(RoomConfig::new(ROOM));
let s1 = hub.add_client(SyncClient::new(ROOM, PeerId::new(1)));
let s2 = hub.add_client(SyncClient::new(ROOM, PeerId::new(2)));
hub.pump_until_idle(1_000, 16).unwrap();

hub.client_mut(s1)
    .unwrap()
    .set_lww(TITLE, &"Multiplayer NV".to_owned(), 1_010)
    .unwrap();
hub.pump_until_idle(1_020, 16).unwrap();

assert_eq!(
    hub.client(s2).unwrap().doc().read_lww_str(TITLE),
    Some("Multiplayer NV")
);
```

## Invariants

- Strictly sans-I/O: zero `tokio`, `hyper`, `axum`, `dioxus`, `web-sys`, `wasm-bindgen`, or `serde_json` dependencies; compiles cleanly on native, `wasm32-unknown-unknown`, and `wasm32-wasip2`.
- Compile-time layout locks enforce `SyncSlotMeta == 64 B (align 64)`, `PresenceSlotMeta == 48 B`, `PresenceFrameHeader == 16 B`, and `PresenceEntryHeader == 24 B`.

## Verification

```bash
cargo test --locked -p nativeview-sync
cargo test --locked -p nativeview-sync --test zero_alloc -- --test-threads=1
cargo clippy --locked --target wasm32-unknown-unknown -p nativeview-sync --lib -- -D warnings
cargo clippy --locked --target wasm32-wasip2 -p nativeview-sync --lib -- -D warnings
cargo bench --locked -p nativeview-sync -- --test
```
