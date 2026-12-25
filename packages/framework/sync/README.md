<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-sync`

[![crates.io](https://img.shields.io/crates/v/nativeview-sync.svg)](https://crates.io/crates/nativeview-sync)
[![docs.rs](https://docs.rs/nativeview-sync/badge.svg)](https://docs.rs/nativeview-sync)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/sync) · [API Reference](https://docs.rs/nativeview-sync) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)

Sans-I/O unified Server-Driven UI (SDUI) and multiplayer room engine for
Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Overview

`nativeview-sync` is the portable protocol and state core shared across
native desktop/mobile clients, `wasm32-unknown-unknown` browsers,
`wasm32-wasip2` edge hosts, and authoritative servers. It has zero async
runtime, UI, or browser dependencies.

Rooms combine convergent CRDT state in [`SyncDoc`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncDoc) (64-byte cache-line
aligned hot metadata paired with cold CRDT payloads) with hard-bounded,
zero-allocation ephemeral presence in [`PresenceTable`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceTable). Both travel over
strictly bounded binary wire codecs ([`SyncFrame`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncFrame) and [`PresenceFrame`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceFrame))
compatible with `nativeview-wire-core` reliable streams and RFC 9221 QUIC
datagrams.

Most applications interact with this layer via `nativeview-sync-view`
(`RoomProvider`, `use_synced_state`, `use_presence`), `nativeview-sync-web`
(`BrowserSyncClient`), `nativeview-sync-server` (`SyncWireServer`,
`RoomRegistry`), or the top-level `nativeview` umbrella crate.

Texts that several people edit at once live in slots of their own
([`SyncTextKey`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncTextKey), [`TextCommand`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=TextCommand)): typing merges by character, observers
read changes as ranges, and a refused edit is taken back without touching
what was typed around it.

## Quick Start

```rust
use nativeview_sync::{
    MemorySyncHub, RoomConfig, RoomId, SyncClient, SyncKey,
    SystemSyncRandom,
};

const TITLE: SyncKey<String> = SyncKey::of("doc.title");

let room_id = RoomId::of("design-review");
let mut hub = MemorySyncHub::new(RoomConfig::new(room_id));

let alice = hub.add_client(SyncClient::new(room_id, &SystemSyncRandom).unwrap());
let bob = hub.add_client(SyncClient::new(room_id, &SystemSyncRandom).unwrap());
hub.pump_until_idle(1_000, 8).unwrap();

hub.client_mut(alice)
    .unwrap()
    .set_lww(TITLE.state_key(), &"Launch Plan".to_owned(), 1_010)
    .unwrap();
hub.pump_until_idle(1_020, 8).unwrap();

let bob_title = hub.client(bob).unwrap().doc().read_lww_str(TITLE.state_key());
assert_eq!(bob_title, Some("Launch Plan"));
```

## Key Types & Architecture

- **Typed Handles & Values**: Compile-time `XXH64` keys ([`RoomId`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=RoomId),
  [`StateKey`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=StateKey), [`SyncKey`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncKey), [`SyncListKey`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncListKey), [`SyncCounterKey`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncCounterKey),
  [`SyncKeyScope`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncKeyScope)) and primitive or bounded-CBOR [`SyncValue`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncValue)
  encoding ([`CborSync`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=CborSync), [`impl_sync_value_cbor!`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=impl_sync_value_cbor)).
- **CRDT Document**: [`SyncDoc`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncDoc) stores LWW registers, RGA ordered lists,
  OR-Sets, and PN/G-Counters with CSPRNG-seeded lookup maps and O(changed)
  dirty-slot draining.
- **Bounded Presence**: [`PresenceTable`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceTable), [`PresenceThrottler`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceThrottler), and
  [`PresenceTickScratch`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceTickScratch) pack 20–30 Hz cursor and metadata updates into
  MTU-bounded (`<= 1,180 B`) frames with zero steady-state allocations.
- **People**: the server says which [`Person`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=Person) is behind a [`PeerId`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PeerId), and the room keeps it for
  good ([`People`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=People)), so everyone can name the author of any piece of text.
  [`Room::recheck_access`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=Room%3A%3Arecheck_access) changes or ends access while people are connected.
- **Room & Client State Machines**: [`Room`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=Room) enforces [`RoomPolicy`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=RoomPolicy),
  [`AuthorityMode`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=AuthorityMode), HLC drift bounds, and per-peer outbox caps;
  [`SyncClient`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncClient) provides local-first optimistic writes and rollback;
  [`RoomHandle`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=RoomHandle) wraps either in a zero-polling runtime shared by UI hooks.
- **Wire Codecs & Testing**: [`SyncFrame`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=SyncFrame), [`PresenceFrame`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceFrame),
  [`PresenceFrameView`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=PresenceFrameView), [`ManualSyncClock`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=ManualSyncClock), and fault-injecting
  [`MemorySyncHub`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=MemorySyncHub).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
