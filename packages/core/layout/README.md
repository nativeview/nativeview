# `nativeview-layout`

Shared `NodeStore` layout layer (`packages/core/layout`, **Core layer**): the `StoreLayoutEngine` / `TextMeasurer` traits, the deterministic `HeuristicTextMeasurer`, and the default `TaffyStoreLayout` engine (direct Taffy 0.16 low-level layout over `NodeStore` word columns, zero `TaffyTree` duplication).

## Key Public API

- `StoreLayoutEngine`, `DynLayoutEngine`, `TextMeasurer`, `HeuristicTextMeasurer`
- `TextStyle<F>`: the resolved, inherited typography every measurer receives
  (`TextMeasurer::measure(text, &TextStyle<&str>, max_width)`); `ResolvedTextStyle` =
  `TextStyle<StrSpan>` kept per node, `resolve_inherited_text` shared by Taffy and Yoga
- `TaffyStoreLayout`, `MAX_TREE_DEPTH`

```rust
use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let store = NodeStore::new();
let mut layout = TaffyStoreLayout::new();
layout.sync_changes(&store, &ChangeSet::default());
layout.compute_layout(&store, NodeId::ROOT, Viewport::default());
assert_eq!(layout.name(), "taffy");
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-tables`, `nativeview-engine`, `nativeview-store`, `taffy`.
- **Used by**: `nativeview-backend-headless`, `nativeview-backend-skia`, `nativeview-runtime`, `packages/modules/layout-yoga`.
- **Must NOT depend on**: backends, `dioxus*`, `web-sys`, `skia-safe`, `serde_json`, `packages/modules/*`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-layout
cargo bench -p nativeview-layout --bench taffy_hoisted_bench -- --test
```
