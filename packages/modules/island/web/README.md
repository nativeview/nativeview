# `nativeview-island-web`

Web leaf (`WebTableSystem`) for [`nativeview-island`](../README.md).

## Responsibilities

- `IslandWebSystem` (`Island`): emits `<div data-nv-island="{instance}" data-nv-hydrate="{trigger}">` wrapping an unadopted mount root `<div data-nv-root id="{instance}" data-nv-scope="{instance}" data-nv-app="{app}">`; optionally embeds server-rendered Frame-0 HTML (`with_frame0`) while keeping the host reconciler and hydration out of the island's DOM subtree (`owns_children() == true`).
- `IslandRegionWebSystem` (`IslandRegion`): emits `data-nv-island="{id}" data-nv-hydrate="{trigger}"` on the region's own element; its subtree stays the host's.
- On `wasm32`, one controller (driven by the rows through `sync_connected`, so regions created after a client-side navigation work too) watches every island's `IslandTrigger`; when it fires the element gets `data-nv-hydrated="true"` and dispatches a bubbling `nv:island-hydrated` (`detail: { islandId, trigger }`). An `Island` then loads its ES module and drives `mount_island(app, mountId, config)`, `suspend()`, `resume()`, `reset()`, and `unmount()` through `document.__nvHost.islands`, mirroring its lifecycle in `data-nv-island-state`.
- Attribute names come from `nativeview_island::attr` only.
