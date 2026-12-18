<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-tables`

[![crates.io](https://img.shields.io/crates/v/nativeview-tables.svg)](https://crates.io/crates/nativeview-tables)
[![docs.rs](https://docs.rs/nativeview-tables/badge.svg)](https://docs.rs/nativeview-tables)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-tables) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/tables)

Cross-platform core word tables ([`tables`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=tables)), responsive/state style patches ([`StylePatchExt`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=StylePatchExt)),
typed paint fills ([`paint`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=paint)), 2D transforms ([`transform`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=transform)), and accessibility semantics
([`semantics`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=semantics)) for Native View Engine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate. Depend on `nativeview-tables` directly when building layout engines, compositors,
accessibility adapters, or capability modules that read/write core [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore)
tables (`Layout`, `Visual`, `Typography`, `TextContent`, `Interaction`, `Scroll`, `Overlay`,
`Transform`, `Responsive`, `Accessibility`, `DragDrop`) with zero runtime CSS string parsing.

## Quick Start

Build a typed [`RowPatch`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=RowPatch) using [`StylePatchExt`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=StylePatchExt) and apply it directly to a
[`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) node:

```rust
use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeStore, Rgba, RowPatch, RowPatchView};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Layout, Visual};
use nativeview_tables::StylePatchExt;

register_core_tables();
let mut store = NodeStore::new();
let mut changes = ChangeSet::default();

let patch = RowPatch::new()
    .width_pct(100.0)
    .height_px(64.0)
    .flex_row()
    .padding(16.0)
    .bg(ColorRgba::rgb(15, 23, 42))
    .radius(8.0);

let mut words = Vec::new();
assert!(patch.write_words(&mut words));
let view = RowPatchView::from_words(&words).expect("valid patch");

let node = {
    let mut tx = store.tx();
    let node = tx.create();
    tx.apply_row_patch(node, view);
    tx.commit_into(&mut changes);
    node
};

let layout = store.row::<Layout>(node);
assert_eq!(layout.width(), Length::percent(100.0));
assert_eq!(layout.flex_direction(), FlexDirection::Row);
assert_eq!(store.row::<Visual>(node).background(), Rgba::rgb(15, 23, 42));
```

## Architecture & Key Modules

- [`tables`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=tables) — Core `#[derive(NvTable)]` schemas (`Layout`, `Visual`, `Typography`,
  `TextContent`, `Transform`, `Scroll`, `Overlay`, `Interaction`, `Accessibility`, `DragDrop`,
  `Responsive`, `DebugId`) and their flat resources.
- [`style`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=style) — Ergonomic [`StylePatchExt`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=StylePatchExt) fluent builder over [`RowPatch`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=RowPatch) and cascade layer
  helpers ([`style_layers`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=style_layers)).
- [`media`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=media) & [`container`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=container) — Zero-string CSS `@media` and `@container` size/name query
  predicates and flat rule tables.
- [`interaction`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=interaction) — Pseudo-state [`InteractionState`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=InteractionState) bitflags, [`CursorKind`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=CursorKind),
  `:focus-visible` modality rules, and zero-alloc cascade traversal.
- [`filter`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=filter) — CSS `filter` / `backdrop-filter` lists, their spec color matrices, lowering to
  blur / color-matrix / drop-shadow stages, and list interpolation.
- [`paint`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=paint) & [`transform`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=transform) — Linear/radial gradients, premultiplied color interpolation, and
  2D affine transforms.
- [`semantics`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=semantics) & [`a11y_action`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=a11y_action) — WAI-ARIA role/accname resolution, semantic queries, and
  platform-independent assistive-technology actions.
- [`snapshots`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=snapshots) & [`layout_ext`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=layout_ext) — Compact layout/visual snapshots, CSS Grid types, and
  `position: sticky` clamping math; [`reveal`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=reveal) — one-axis scroll-into-view deltas.
- [`keyboard`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=keyboard) & [`client_hints`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=client_hints) — Cross-platform soft-keyboard insets, [`keyboard::KeyboardMode`](https://docs.rs/nativeview-tables/latest/nativeview_tables/?search=keyboard%3A%3AKeyboardMode),
  browser keyboard geometry, and RFC 8941 SSR
  `Sec-CH-*` Client Hints parsing.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
