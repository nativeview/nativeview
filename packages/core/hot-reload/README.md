# `nativeview-hot-reload`

Dev-optional Tier-1 binary hot-patch engine operating directly on `nativeview_store::Transaction` with zero `nativeview-view` or `dioxus-*` dependencies.

## Design

- **Direct O(1) `AnchorKey` lookup**: `HotPatchIndex` maps `AnchorKey(u64) -> InlineNodes` (inline for 1–2 mounted instances, spilling to `Vec<NodeId>` for multi-instance `For` loops), completely eliminating positional `store.children(cur)[idx]` suffix walking.
- **O(1) swap-remove eviction**: Generation-checked `nativeview_store::NodeSlotTable` reverse index evicts unmounted or recycled `NodeId`s in O(1) while preserving stale-generation isolation.
- **Bounded zero-alloc queue**: `PendingHotPatchQueue` caps pending patches at `256` entries / `256 KiB` arena, shrinks post-burst spikes on `clear()`, and applies `RowPatch`, `text_replacements`, `text_updates`, and `target_test_id` fallbacks with zero steady-state heap allocations.
