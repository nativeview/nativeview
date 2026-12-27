<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-sync-server`

[![crates.io](https://img.shields.io/crates/v/nativeview-sync-server.svg)](https://crates.io/crates/nativeview-sync-server)
[![docs.rs](https://docs.rs/nativeview-sync-server/badge.svg)](https://docs.rs/nativeview-sync-server)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-sync-server) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync-server)

Unified live multiplayer and Server-Driven UI (SDUI) server for Native View
Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Overview

`nativeview-sync-server` hosts authoritative [`nativeview_sync::Room`](https://docs.rs/nativeview-sync/latest/nativeview_sync/?search=Room)
instances inside a thread-safe [`RoomRegistry`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=RoomRegistry) and fans out real-time
updates across all three Native View Engine client tiers from a single
shared `nativeview-view` / `nativeview-sync-view` codebase:

1. **Offline-First CRDT Peers** over QUIC, WebTransport, and WebSocket via
   [`SyncWireServer`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncWireServer) and native [`WireSyncTransport`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=WireSyncTransport).
2. **Thin `NV02` Native Clients** via [`UiHostPool`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=UiHostPool) + [`NvWireProjection`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=NvWireProjection)
   encoding directly from `NodeStore` with zero `mirror_store`.
3. **Zero-JS HTTP/2+ HTML Declarative Shadow DOM Browsers** via
   [`UiHostPool`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=UiHostPool) + [`HtmlDsdProjection`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=HtmlDsdProjection) + [`SyncLiveHttpService`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncLiveHttpService)
   (`204 No Content` while live, `303 See Other` PRG fallback on HTTP/1.1 or
   after compaction).

Applications typically assemble their server binary with `nativeview-server`,
`nativeview-http-hyper`, and `nativeview-sync-server` (or via the
`nativeview` umbrella crate).

**Rust-only crate:** `nativeview-sync-server` is the Rust backend server runtime for
authoritative multiplayer rooms and SDUI projections, and does not ship Swift, Kotlin, Dart,
C++, or TypeScript client bindings. Multi-language client apps connect to
`nativeview-sync-server` using the wire-compatible
[`nativeview-sync`](https://github.com/nativeview/nativeview/tree/main/packages/framework/sync)
SDK (`SyncClient`); see [Language SDKs](https://nativeview.org/docs/sdks).

## Quick Start

```rust
use nativeview_sync::{RoomConfig, RoomId, SyncKey};
use nativeview_sync_server::{RoomRegistry, SyncPresenceTickScratch};

const TITLE: SyncKey<String> = SyncKey::of("doc.title");

let room_id = RoomId::of("roadmap");
let registry = RoomRegistry::new();
registry.create_default_room(RoomConfig::new(room_id))?;

let mut outbound = Vec::new();
registry
    .mutate_room_doc(room_id, |doc| {
        Ok(vec![doc.set_lww(TITLE.state_key(), &"Q4 Launch".to_owned(), 1_000)?])
    }, &mut outbound)
    .unwrap();

let title = registry.with_room_doc(room_id, |doc| {
    doc.read_lww_str(TITLE.state_key()).map(str::to_owned)
});
assert_eq!(title, Some(Some("Q4 Launch".to_owned())));

// Steady-state 20-30 Hz presence ticks reuse pre-allocated scratch buffers:
let mut scratch = SyncPresenceTickScratch::with_capacity(64);
let (frames, _expired) = registry.tick_presence_into(1_033, &mut scratch, |_, _, _| {}).unwrap();
assert_eq!(frames, 0);
Ok::<(), nativeview_sync_server::SyncServerError>(())
```

## Key Types & Architecture

- **Multi-Room Registry & Horizontal Broker**: [`RoomRegistry`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=RoomRegistry), [`UiRoomSubscription`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=UiRoomSubscription),
  [`PresenceSubscription`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=PresenceSubscription), [`RoomUiEvent`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=RoomUiEvent), [`SyncPresenceTickScratch`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncPresenceTickScratch), and the pluggable
  [`RoomBroker`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=RoomBroker) subsystem ([`MemoryRoomBroker`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=MemoryRoomBroker), [`TcpRoomRelay`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=TcpRoomRelay), [`TcpRoomBroker`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=TcpRoomBroker), and the
  binary `NVSB` v2 codec) route CRDT deltas, zero-allocation presence ticks, partition-resilient
  anti-entropy resync, and overflow-safe UI subscriptions across single-node or multi-node
  clusters.
- **UI Host Pool & Projections**: [`UiHostPool`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=UiHostPool) drives `!Send`
  `ReactiveSurface` sessions on dedicated Tokio `LocalSet` workers for both
  [`NvWireProjection`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=NvWireProjection) (`NV02` binary wire) and [`HtmlDsdProjection`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=HtmlDsdProjection)
  (Declarative Shadow DOM `<slot>` streaming).
- **People & Access**: [`SyncWireServerConfig::with_person_resolver`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncWireServerConfig%3A%3Awith_person_resolver) says which person is
  behind a connection, [`SyncWireServer::recheck_access`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncWireServer%3A%3Arecheck_access) asks the room policy again after rights
  changed, and [`RoomRegistry::save_room`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=RoomRegistry%3A%3Asave_room) keeps a room for the next start.
- **Wire & HTTP Transports**: [`SyncWireServer`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncWireServer), [`WireSyncTransport`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=WireSyncTransport),
  [`SyncWsUpgradePolicy`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncWsUpgradePolicy) (CSWSH-safe WebSocket upgrade auth), and
  [`SyncLiveHttpService`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=SyncLiveHttpService) / [`open_html_dsd_stream`](https://docs.rs/nativeview-sync-server/latest/nativeview_sync_server/?search=open_html_dsd_stream) (HTTP/1.1 + HTTP/2
  zero-JS live streaming).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
