# `nativeview-island`

Pure-spec capability module for islands: parts of a page that activate on a trigger.

## Exports

- `Island` / `IslandValue` (generated, `nv.island`) — an independently built, lazily loaded application mounted into a host node: `app`, `src`, `instance`, `config`, `trigger`, `generation`, and `suspended`.
- `IslandRegion` / `IslandRegionValue` (generated, `nv.island.region`) — an in-tree subtree of the host app (e.g. a docs `<LiveDemo>`) activated by its `trigger`.
- `IslandTrigger` — single canonical trigger enum (`Load`, `Visible`, `Idle`, `Interaction`) shared across `nativeview-island`, `nativeview-mdx`, and `nativeview-docs`.
- `attr` — the one DOM vocabulary of both island kinds (`data-nv-island`, `data-nv-hydrate`, `data-nv-hydrated`, `data-nv-island-state`, `nv:island-hydrated`).
- `IslandConfig`, `percent_encode`, `percent_decode`, and `island_storage_key` — injection-safe config and storage-key codecs.
- `IslandState`, `IslandCommand`, and `IslandAction` — permanent-teardown lifecycle state machine preventing resurrection after unmount.
