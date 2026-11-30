# `nve-island-web`

Web leaf (`WebTableSystem`) for [`nve-island`](../README.md).

## Responsibilities

- Emits `<div data-nve-island-host="{app}" data-nve-trigger="{trigger}">` wrapping an unadopted mount root `<div data-nve-root id="{instance}" data-nve-scope="{instance}" data-nve-app="{app}">`.
- Optionally embeds server-rendered Frame-0 HTML (`IslandWebSystem::with_frame0`) while keeping the host reconciler and hydration out of the island's DOM subtree (`owns_children() == true`).
- On `wasm32`, lazily loads the island ES module per `IslandTrigger` and drives `mount_island(app, mountId, config)`, `suspend()`, `resume()`, `reset()`, and `unmount()` through `document.__nveHost.islands`.
