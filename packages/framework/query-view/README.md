# `nativeview-query-view`

Zero-Dioxus reactive query/action hooks, `QuerySuspense` SSR streaming boundary, and progressive `ActionForm` built on `nativeview-query`, `nativeview-reactive`, `nativeview-view`, and `nativeview-web-html`.

## Highlights

- **Detached `Trigger` slot bridge**: `QueryBridge` maps `QuerySlotId` to detached `Trigger`s flushed via pre-poll `ReactiveRuntime` drain hooks with 0 steady-state heap allocations.
- **RAII `SuspendGuard` (no `SuspendWaiter`)**: each suspending `use_query` scope holds a `nativeview_reactive::SuspendGuard` on its enclosing `SuspenseContext` — sibling boundaries share one fetch without duplicate waiters, and `ErrorBoundary` unmounts auto-drop guards with zero deadlocks.
- **`QuerySuspense` streaming wrapper contract**: emits a dedicated `data-nv-suspense` wrapper `Node` (`StreamBoundaryView`) as sole owner of its `NvStreamSlot` fallback child, preserving `BoundaryQuerySet::retain_live_as_errored()` before `ErrorBoundary` scope disposal.
- **Progressive `ActionForm` & `use_action_form`**: zero `nativeview-ui` dependency; emits semantic `<form method="post" novalidate>` via `HtmlForm`, validates locally with `FormDecode`, and submits CBOR RPC actions.

## Verification

```bash
cargo test -p nativeview-query-view
cargo clippy -p nativeview-query-view --all-targets -- -D warnings
cargo check -p nativeview-query-view --target wasm32-unknown-unknown
```
