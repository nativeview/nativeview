<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-style`

[![crates.io](https://img.shields.io/crates/v/nativeview-style.svg)](https://crates.io/crates/nativeview-style)
[![docs.rs](https://docs.rs/nativeview-style/badge.svg)](https://docs.rs/nativeview-style)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-style) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/style)

Framework-agnostic typed style builder ([`TypedStyle`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=TypedStyle), aliased [`Style`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=Style)), `Arc`-shared
interaction/responsive/container rules, and O(1) [`StyleOverrideMask`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=StyleOverrideMask) application directly
onto `NodeStore` word tables with zero CSS string parsing.

`nativeview-style` writes layout, visual, typography, grid, scroll, transform, interaction,
and responsive rules directly into typed `NodeStore` rows (`Layout`, `Visual`, `Typography`,
`GridLayout`, `GridItem`, `Scroll`, `Transform`, `Interaction`, `Responsive`). Most
applications use [`TypedStyle`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=TypedStyle) via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`nativeview::prelude::TypedStyle`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/core-style-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/core-style-light.svg">
  <img alt="nativeview-style TypedStyle and StyleCascade" src="https://nativeview.org/assets/docs/core-style-light.svg">
</picture>

## Quick Start

Build a composable [`TypedStyle`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=TypedStyle) with layout, visual styling, hover/focus state rules, and
responsive breakpoints, then apply it directly to a `NodeStore` transaction:

```rust
use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{register_core_tables, Layout, Visual};
use nativeview_tables::StylePatchExt;

let card_style = TypedStyle::col()
    .padding(16.0)
    .gap(8.0)
    .radius(12.0)
    .align_items(FlexAlign::FlexStart)
    .bg(ColorRgba::rgb(0x1E, 0x29, 0x3B))
    .on_hover_with(|p| p.bg(ColorRgba::rgb(0x33, 0x41, 0x55)));

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let node = {
    let mut tx = store.tx();
    let nid = tx.create();
    tx.set_children(NodeId::ROOT, &[nid]);
    card_style.apply_to_tx(&mut tx, nid);
    tx.commit_into(&mut changes);
    nid
};

assert_eq!(store.row::<Layout>(node).row_gap().value(), 8.0);
assert_eq!(store.row::<Visual>(node).border_radius(), 12.0);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `macros` | **Yes** | Re-exports compile-time style macros (`tw!`, `recipe!`, `define_tokens!`, `create_theme!`, `css_theme!`, `include_css_theme!`). |
| `physics` | No | Enables spring and easing transition curves backed by `nativeview-physics`. |

## Architecture & Key Types

- [`TypedStyle`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=TypedStyle) (aliased [`Style`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=Style)) — fluent binary style builder with bitmask field tracking
  and zero-alloc `Arc::clone` sharing for state, `@media`, and `@container` rule vectors.
- [`PendingStylePatch`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=PendingStylePatch), [`PendingStateRule`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=PendingStateRule), [`PendingResponsiveRule`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=PendingResponsiveRule), &
  [`PendingContainerRule`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=PendingContainerRule) — staged table patches for `:hover`/`:focus`/`:active`, viewport
  queries, and ancestor `@container` queries.
- [`LayoutMask`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=LayoutMask), [`StyleMask`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=StyleMask), [`LayoutExtMask`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=LayoutExtMask), & [`StyleOverrideMask`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=StyleOverrideMask) — O(1) bitmasks
  coordinating standalone fast-lane modifiers with `.style(...)` updates and clears.
- [`StyleExtension`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=StyleExtension) — table-agnostic extension hook allowing capability modules (such as
  `nativeview-adaptive-paint`) to attach sparse style metadata without adding module deps.
- [`ShowOn`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=ShowOn) & [`pack_media_query`](https://docs.rs/nativeview-style/latest/nativeview_style/?search=pack_media_query) — conditional visibility by viewport/environment query.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
