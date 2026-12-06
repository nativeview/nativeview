# `nativeview-island`

Pure-spec capability module (`nv.island` table) for mounting independently built, lazily loaded applications as coordinated islands inside an NV host surface.

## Exports

- `Island` / `IslandValue` (generated) — sparse `NvTable` describing `app`, `src`, `instance`, `config`, `trigger`, `generation`, and `suspended`.
- `IslandTrigger` — single canonical trigger enum (`Load`, `Visible`, `Idle`, `Interaction`) shared across `nativeview-island`, `nativeview-mdx`, `nativeview-docs`, and `hosts/web-shell`.
- `IslandConfig`, `percent_encode`, `percent_decode`, and `island_storage_key` — injection-safe config and storage-key codecs.
- `IslandState`, `IslandCommand`, and `IslandAction` — permanent-teardown lifecycle state machine preventing resurrection after unmount.
