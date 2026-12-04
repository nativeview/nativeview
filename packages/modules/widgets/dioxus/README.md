# `nativeview-widgets-dioxus`

Lean Dioxus 0.7 integration leaf for `packages/modules/widgets` (`docs/design/widgets.md` §1.1, §1.3, §1.4):

- **Lean default DAG (`widgets-appex-lean-dag`)**: depends on `nativeview-dioxus`, `nativeview-ui`, `nativeview-engine`, and `dioxus-core` with `default-features = false`, pulling **zero** `skia-safe`, `taffy`, `subsecond`, `memmap2`, `libloading`, `tokio`, `hyper`, or `serde_json` (critical for the iOS 30 MB `.appex` Jetsam cap).
- **`DioxusWidgetProducer` & `DioxusWidgetBatchSession`**: implements `nativeview_widgets::WidgetProducer` (`Send + Sync`) and thread-confined `WidgetBatchSession` (`!Send`), holding one `DioxusSurface` + root `Signal<WidgetEntryState>` + `NodeStore`. Entry 0 builds via `rebuild`; entries `1..N` update the root signal inside `surface.in_root_scope(|| ...)` and call `surface.reconcile(frame_id)` to reuse `NodeStore` slabs with zero `NoCurrentRuntime` panics.
- **Zero-Tokio `WidgetLocalWorker` & `OwnedWidgetFrame`**: optional `Send + Sync` persistent 1-thread `std::sync::mpsc` worker with an LRU session cache, configurable idle TTL eviction, and heap-pinned `OwnedWidgetFrame` snapshots safe to send across threads.
- **Ergonomic UI Integration**:
  - `widget_style()` fluent builder and `widget_style_attr(WidgetStyleRow)` for zero-wrapper attachment (`Card { nv_table: widget_style().accentable().into(), ... }`).
  - `PressAction` / `ToggleAction` adapters for `#[widget_action]` and `#[widget_rpc]` handles, attaching `nv.widget.action` with canonical `WidgetActionPayload` resources plus optional app-mode `WidgetDomain::apply` or `app-rpc` (`DioxusQueryBridge`) dispatch via non-hook `try_consume_context` inside the invoke closure.

## Verification

```bash
cargo test -p nativeview-widgets-dioxus
cargo test -p nativeview-widgets-dioxus --features app-rpc
cargo clippy -p nativeview-widgets-dioxus --all-targets -- -D warnings
cargo bench -p nativeview-widgets-dioxus -- --quick
```
