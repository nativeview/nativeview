# `nativeview-sync-view`

Zero-Dioxus reactive multiplayer and Server-Driven UI (SDUI) bridge connecting `nativeview-sync` to `nativeview-reactive` and `nativeview-view`.

## Highlights

- **Zero-allocation steady-state reactivity**: `SyncBridge` registers a pre-poll drain hook on `ReactiveRuntime` and notifies detached `Trigger`s directly — incoming CRDT deltas and 30 Hz remote cursor updates reconcile `ReactiveSurface` with 0 heap allocations.
- **Native slot recycling**: per-slot `Trigger`s recycle straight back into `ReactiveRuntime`'s free list via `Trigger::dispose` on `on_cleanup` or key rebind, eliminating tombstone pools.
- **Split presence isolation**: `use_presence` and `use_presence_reader` separate `presence_meta_trigger` (join/leave/metadata) from `presence_cursor_trigger` (30 Hz cursor coordinates).
- **Declarative Shadow DOM slots**: `LiveSlot` and `LiveInputSlot` emit `StreamBoundary` rows (`Output` vs `Input`) directly via `nativeview_web_html::view::StreamBoundaryView`.

## Verification

```bash
cargo test -p nativeview-sync-view
cargo clippy -p nativeview-sync-view --all-targets -- -D warnings
cargo check -p nativeview-sync-view --target wasm32-unknown-unknown
```
