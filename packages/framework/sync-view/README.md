<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-sync-view`

[![crates.io](https://img.shields.io/crates/v/nativeview-sync-view.svg)](https://crates.io/crates/nativeview-sync-view)
[![docs.rs](https://docs.rs/nativeview-sync-view/badge.svg)](https://docs.rs/nativeview-sync-view)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-sync-view) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync-view)

Reactive multiplayer and live Server-Driven UI (SDUI) hooks for
[`nativeview-view`](https://docs.rs/nativeview-view) and
[`nativeview-sync`](https://docs.rs/nativeview-sync).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Overview

`nativeview-sync-view` bridges a sans-I/O [`RoomHandle`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=RoomHandle) into
`nativeview-reactive` without polling timers or tombstone pools. Mounting a
[`RoomProvider`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=RoomProvider) wires a pre-poll drain hook to the active `SurfaceWaker`
and recycles per-slot detached `Trigger`s the instant a hook unmounts or
rebinds.

Presence hooks are split across independent metadata and cursor triggers so
20–30 Hz pointer movements never re-render components that only read
[`UsePresenceReader::online_count`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UsePresenceReader%3A%3Aonline_count) or [`UsePresenceReader::peers_meta`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UsePresenceReader%3A%3Apeers_meta).
The crate is portable across native hosts, server-side `UiHostPool`
sessions, and `wasm32-unknown-unknown` with zero async-runtime or browser
dependencies.

Most applications access these primitives through the `nativeview` umbrella
crate or import `nativeview_sync_view::prelude::*`.

**Rust-only crate:** `nativeview-sync-view` provides Rust `nativeview-reactive` and `view!`
hook bindings (`RoomProvider`, `use_synced_state`, `use_synced_list`, `use_synced_counter`,
`use_presence`, `LiveSlot`) and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
bindings. Multi-language apps should use the headless
[`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
SDK (`SyncClient`) and subscribe to its push events (`doc_changed`, `presence_changed`,
`outbound_ready`) in their native UI layer; see [Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

```rust
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_sync_view::prelude::*;
use nativeview_view::{ReactiveSurface, Text};

const TITLE: SyncKey<String> = SyncKey::of("doc.title");
const LIKES: SyncCounterKey = SyncCounterKey::of("doc.likes");

let room = RoomHandle::local_client(RoomId::of("lobby"), &SystemSyncRandom).unwrap();
room.set_lww(TITLE, &"Roadmap".to_owned()).unwrap();

let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
    RoomProvider::new(room.clone(), || {
        let title = use_synced_state(TITLE, String::new);
        let likes = use_synced_counter(LIKES);
        likes.increment(1);

        LiveSlot::new("summary").children((
            Text(move || title.get().as_str().to_owned()),
            Text(move || format!("Likes: {}", likes.value())),
        ))
    })
});
surface.reconcile(FrameId(1));
```

## Key Types & Architecture

- **Room Context & Bridge**: [`RoomProvider`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=RoomProvider) installs a [`SyncBridge`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=SyncBridge) in
  the reactive scope; [`ReactiveRoomProvider`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=ReactiveRoomProvider) cleanly tears down and
  remounts subtrees when switching rooms. Read the ambient room with
  [`use_room`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_room) / [`use_room_status`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_room_status).
- **Synced CRDT Hooks**: [`use_synced_state`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_synced_state) / [`use_synced_value`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_synced_value)
  ([`UseSyncedState`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UseSyncedState)), [`use_synced_list`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_synced_list) ([`UseSyncedList`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UseSyncedList)), and
  [`use_synced_counter`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_synced_counter) ([`UseSyncedCounter`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UseSyncedCounter)) return `Copy` handles with
  optimistic writes and zero-allocation warm reads.
- **Collaborative Text**: [`use_synced_text`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_synced_text) ([`UseSyncedText`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UseSyncedText)) edits a text
  that merges by character, reports changes as ranges so an editor keeps its
  caret, and turns selections into stable [`SyncedSelection`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=SyncedSelection)s for presence.
- **Split-Trigger Presence**: [`use_presence`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_presence) ([`UsePresence`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UsePresence)) and
  [`use_presence_reader`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=use_presence_reader) ([`UsePresenceReader`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=UsePresenceReader)) separate coarse
  membership/metadata updates from high-frequency cursor ticks.
- **Zero-JS Streaming Slots**: [`LiveSlot`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=LiveSlot) and [`LiveInputSlot`](https://docs.rs/nativeview-sync-view/latest/nativeview_sync_view/?search=LiveInputSlot) mark
  Declarative Shadow DOM output and protected input boundaries for
  `nativeview-sync-server`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
