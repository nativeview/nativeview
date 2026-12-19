<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-island`

[![crates.io](https://img.shields.io/crates/v/nativeview-island.svg)](https://crates.io/crates/nativeview-island)
[![docs.rs](https://docs.rs/nativeview-island/badge.svg)](https://docs.rs/nativeview-island)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/island) · [API Reference](https://docs.rs/nativeview-island) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/island)

Lazy interactive island boundaries for streaming SSR and partial hydration in **Native View Engine**.

`nativeview-island` provides the sparse `NvTable` schemas ([`Island`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=Island) and [`IslandRegion`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandRegion)),
Astro-style hydration directives ([`IslandTrigger`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandTrigger)), percent-encoded configuration parser
([`IslandConfig`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandConfig)), collision-free persistence keys ([`island_storage_key`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=island_storage_key)), deterministic
lifecycle state machine ([`IslandState`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandState)), and single-source DOM vocabulary ([`attr`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=attr)). Most
apps access it through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
(`features = ["web"]` or `features = ["docs"]`) or depend on `nativeview-island` directly.

**Rust-only crate:** `nativeview-island` defines Web SSR and `wasm32` partial-hydration tables
realized only by `nativeview-island-web`; native hosts ignore island tables and ship no foreign
client bindings. To embed Native View surfaces in Swift, Kotlin, Dart, C++, or TypeScript apps,
see [Language SDKs](https://nativeview.org/docs/sdks) and
[Islands & Web Embedding](https://nativeview.org/docs/interop/islands).

## Quick Start

```rust
use nativeview_island::{
    island_storage_key, IslandAction, IslandCommand, IslandConfig, IslandState, IslandTrigger,
};

let trigger = IslandTrigger::parse_or("viewport", IslandTrigger::Load);
assert_eq!(trigger, IslandTrigger::Visible);

let cfg = IslandConfig::parse("sync=wss%3A%2F%2Fsync.example.test%2Fws&room=lobby&reset=1");
assert_eq!(
    cfg.effective_ws_url().as_deref(),
    Some("wss://sync.example.test/ws?room=lobby"),
);
assert!(cfg.reset);

assert_eq!(island_storage_key("studio", Some("demo-1")), "studio:demo-1");

let mut state = IslandState::Active;
assert_eq!(state.transition(IslandCommand::Suspend), IslandAction::SuspendLive);
assert_eq!(state.transition(IslandCommand::Unmount), IslandAction::Unmount);
assert_eq!(state.transition(IslandCommand::Resume), IslandAction::Noop);
```

## Platforms & Guides

`nativeview-island` compiles on all Rust targets for SSR servers and headless tests; the
companion `nativeview-island-web` leaf provides SSR HTML emission and `wasm32` browser trigger
watching, ES module loading, and `IslandController` lifecycle management.

See the full guides in [`docs/`](https://nativeview.org/docs/modules/island) (`index.mdx`,
`getting-started.mdx`, `lifecycle-and-config.mdx`, and `testing-and-platforms.mdx`) and the
runnable Web/SSR showcase in `packages/modules/island/example/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
