# `nativeview-widgets-view`

Lean `nativeview-view` / `nativeview-reactive` integration leaf for `packages/modules/widgets`:

- **Lean default DAG (`widgets-appex-lean-dag`)**: depends on `nativeview-view` (`default-features = false`), `nativeview-reactive`, `nativeview-engine` (`default-features = false`), and `nativeview-widgets` — pulling **zero** `skia-safe`, `taffy`, `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, `anyhow`, `serde_json`, `nativeview-dioxus`, or `nativeview-ui` (critical for the iOS 30 MB `.appex` Jetsam cap).
- **`ViewWidgetProducer` & `ViewWidgetBatchSession`**: implements `nativeview_widgets::WidgetProducer` (`Send + Sync`) and thread-confined `WidgetBatchSession` (`!Send`), holding one `ReactiveSurface` + root `LocalSignal<WidgetEntryState>` + `NodeStore`. Entry 0 mounts the root view once; entries `1..N` mutate `WidgetEntryState` in-place via `LocalSignal::with_mut` and call `surface.reconcile(frame_id)` for zero-VDOM, zero-allocation steady-state slab reuse.
- **Zero-Tokio `WidgetLocalWorker` & `OwnedWidgetFrame`**: optional `Send + Sync` persistent 1-thread `std::sync::mpsc` worker with an LRU session cache, configurable idle TTL eviction, panic isolation, and heap-pinned `OwnedWidgetFrame` snapshots safe to send across threads.
- **`Modifier` & `&mut Transaction` Adapters**:
  - `widget_style()` fluent builder implementing `nativeview_view::Modifier` directly (`Node::new().with(widget_style().accentable().container_relative_shape())`) plus reactive `widget_style_modifier(...)`.
  - `WidgetActionCallExt` for `#[widget_action]` and `#[widget_rpc]` handles (`.into_modifier()`, `.write_to(tx, node)`, `.into_action_row()`), plus `WidgetDomainDispatcher` and app-mode `widget_press_action_with` / `widget_press_action_for_domain` modifiers.

## Verification

```bash
cargo test -p nativeview-widgets-view
cargo clippy -p nativeview-widgets-view --all-targets -- -D warnings
cargo bench -p nativeview-widgets-view -- --quick
```
