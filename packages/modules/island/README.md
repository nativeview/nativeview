<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-island`

[![crates.io](https://img.shields.io/crates/v/nativeview-island.svg)](https://crates.io/crates/nativeview-island)
[![docs.rs](https://docs.rs/nativeview-island/badge.svg)](https://docs.rs/nativeview-island)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-island) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/island)

Lazy interactive island boundaries for streaming SSR and partial hydration in **Native View Engine**.

`nativeview-island` provides the data-oriented tables, Astro-style client hydration directives,
percent-encoded configuration codec, collision-free persistence keys, and lifecycle state
machine shared between server rendering (`nativeview-ssr`) and browser hydration controllers.

Most applications use islands through the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["web"]` or `features = ["ssr"]`), or depend on `nativeview-island`
directly to author custom island loaders or SSR pipelines.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Streaming SSR and Partial Hydration Flow" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Two Island Models

- [`Island`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=Island) (`nv.island`): an independently built ES/WASM module lazily loaded and mounted into
  a host leaf node (`mount_island(app, mountId, config)`). The host never links the island's code.
- [`IslandRegion`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandRegion) (`nv.island.region`): an in-tree subtree of the host app (such as a live
  documentation demo) that stays static until its [`IslandTrigger`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandTrigger) fires.

## Quick Start

Parse an island configuration safely, compute an unambiguous persistence key, and drive the
controller lifecycle state machine:

```rust
use nativeview_island::{
    island_storage_key, IslandAction, IslandCommand, IslandConfig, IslandState, IslandTrigger,
};

// Parse client hydration directives.
let trigger = IslandTrigger::parse_or("viewport", IslandTrigger::Load);
assert_eq!(trigger, IslandTrigger::Visible);
assert_eq!(trigger.as_str(), "visible");

// Parse opaque config strings without query-injection hazards.
let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fsync.example.com%2Fws&room=lobby&reset=1");
assert_eq!(
    cfg.effective_ws_url().as_deref(),
    Some("wss://sync.example.com/ws?room=lobby"),
);
assert!(cfg.reset);

// Unambiguous per-instance persistence keys.
assert_eq!(island_storage_key("studio", Some("demo-1")), "studio:demo-1");

// Drive the mount controller lifecycle (Destroyed is absorbing).
let mut state = IslandState::Active;
assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
assert_eq!(state.transition(IslandCommand::Unmount), IslandAction::Unmount);
assert_eq!(state.transition(IslandCommand::Resume), IslandAction::Noop);
```

## Key Types

- [`Island`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=Island) / [`IslandValue`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandValue) — External lazily loaded ES/WASM island table (`nv.island`).
- [`IslandRegion`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandRegion) / [`IslandRegionValue`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandRegionValue) — In-tree deferred-hydration region (`nv.island.region`).
- [`IslandTrigger`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandTrigger) — Activation strategy (`Load`, `Visible`, `Idle`, `Interaction`).
- [`IslandConfig`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandConfig) — Query-encoded configuration parser and WebSocket URL builder.
- [`IslandState`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandState) / [`IslandCommand`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandCommand) / [`IslandAction`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandAction) — Deterministic controller lifecycle machine.
- [`attr`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=attr) — Canonical `data-nv-*` DOM attributes and `nv:island-hydrated` event name.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
