# `nativeview-view`

`NodeStore`-native fine-grained Push-Pull UI view layer for Native View Engine.

## Highlights

- **Zero VDOM, Direct Word Tables**: `Node`, `LeafNode` (compile-time child-free), and single-node `Text(TextProp)` write directly into `NodeStore` `Transaction`s with zero intermediate DOM/VDOM diffing.
- **4-Type Marker-Parameterized Props**: `Prop<T>`, `OptProp<T>` (`SignalSome`/`MemoSome` with zero `Box` and zero `T: Clone`, clean bare `None` inference), `TextProp` (zero-alloc `&'static str` and `Signal<FlatStr>`), and `OptTextProp` (`Option<String>` sole `Option<_>` impl for bare `None` inference).
- **Deferred Batched `ChildGroup` & Control Flow**: zero `ChildGroup` overhead on static containers; `Region::Switch` isolates inactive branch mutations and toggles `NodeStore::is_connected`; `Show`, `Match`, `For` (inline LIS reconciler + duplicate-key dedup), `ForKeyed` (0 per-row signals), `KeyedRemount`, `SuspenseBoundary`, and `ErrorBoundary` (unified native + `wasm32`).
- **Uniform Zero-Alloc `EventRegistry`**: stack-allocated ancestor bubbling (`[NodeId; MAX_TREE_DEPTH]`), re-entrant `EventBatchBuf`, `stop_propagation()`, `prevent_default()`, `global_key_targets`, `unconsumed_key`, and `close_request`.
- **`ReactiveSurface`**: strict `poll_work` / `wait_for_work` / `reconcile` split, deterministic two-wave effect flushing, optional `hot-reload` `HotPatchIndex` integration, and safe `Drop` keeping `EnterGuard` active across root scope teardown.
