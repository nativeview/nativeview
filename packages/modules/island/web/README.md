<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-island-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-island-web.svg)](https://crates.io/crates/nativeview-island-web)
[![docs.rs](https://docs.rs/nativeview-island-web/badge.svg)](https://docs.rs/nativeview-island-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-island-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/island/web)

Web leaf of the island module. Both island kinds carry the shared [`attr`](https://docs.rs/nativeview-island-web/latest/nativeview_island_web/?search=attr) vocabulary and are
activated by one browser controller (`loader`):

- [`IslandWebSystem`](https://docs.rs/nativeview-island-web/latest/nativeview_island_web/?search=IslandWebSystem) renders an [`Island`](https://docs.rs/nativeview-island-web/latest/nativeview_island_web/?search=Island) node as a host `<div>` wrapping the island's own
  mount root (`<div data-nv-root id=instance data-nv-scope=instance>`) and, in the browser,
  loads the island's ES module per [`nativeview_island::IslandTrigger`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandTrigger) and drives its
  lifecycle (mount, suspend/resume, reset in place on a generation bump, unmount on removal).
- [`IslandRegionWebSystem`](https://docs.rs/nativeview-island-web/latest/nativeview_island_web/?search=IslandRegionWebSystem) marks an [`nativeview_island::IslandRegion`](https://docs.rs/nativeview-island/latest/nativeview_island/?search=IslandRegion) node and activates it
  when its trigger fires.

The host renderer never pairs, reconciles or removes anything below the node
([`WebTableSystem::owns_children`](https://docs.rs/nativeview-island-web/latest/nativeview_island_web/?search=WebTableSystem%3A%3Aowns_children)); the island module hydrates its server-rendered Frame-0
inside the mount root and coordinates with the host through the document host
(`nativeview_backend_web::document_host`): shared cascade, child-first keys, channels.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
