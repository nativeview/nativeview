<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-adaptive-paint`

[![crates.io](https://img.shields.io/crates/v/nativeview-adaptive-paint.svg)](https://crates.io/crates/nativeview-adaptive-paint)
[![docs.rs](https://docs.rs/nativeview-adaptive-paint/badge.svg)](https://docs.rs/nativeview-adaptive-paint)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/adaptive-paint) · [API Reference](https://docs.rs/nativeview-adaptive-paint) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/adaptive-paint)

OS-native adaptive system colors, semantic tone hints, and custom Light/Dark color pairs for
**Native View Engine**.

`nativeview-adaptive-paint` provides semantic [`SystemColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SystemColor) roles, coarse [`SemanticTone`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SemanticTone)
hints, and [`AdaptiveColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptiveColor) / [`AdaptivePaintSpec`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintSpec) values backed by the sparse
[`AdaptivePaint`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaint) table. Nodes using plain fixed RGBA colors attach no `AdaptivePaint` row.
Most applications access these APIs via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or depend on this crate directly with optional `style`
and `view` features.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-adaptive-paint-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-adaptive-paint-light.svg">
  <img alt="nativeview-adaptive-paint System Colors and Light/Dark Pairs" src="https://nativeview.org/assets/docs/module-adaptive-paint-light.svg">
</picture>

## Quick Start

```rust
use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn main() {
    let surface = AdaptiveColor::system(SystemColor::SurfaceElevated);
    let (light, adaptive) = surface.split();
    assert_eq!(light, ColorRgba::rgb(255, 255, 255));
    assert!(adaptive.is_some());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<AdaptivePaint>(node)
        .bg_system(SystemColor::SurfaceBase)
        .bg_tone(SemanticTone::Emphasis)
        .dark_bg(Some(Rgba::rgb(24, 24, 27)));
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<AdaptivePaint>(node).expect("adaptive row");
    assert_eq!(row.bg_system(), SystemColor::SurfaceBase);
}
```

## Platform Summary

- **Rust (Desktop, Mobile, `wasm32`)**: Core `AdaptivePaint` table, `SystemColor`,
  `SemanticTone`, `AdaptiveColor`, and optional `TypedStyle` (`style`) / `view` (`view`)
  integrations.
- **Apple (Swift 6)**, **Android (Java/Kotlin)**, **Windows (C/C++20 & Adaptive Cards)**, and
  **Dart / Flutter**: Generated table bindings and 3-tier precedence helpers (`SystemColor` >
  `dark_*` pair > fixed RGBA).

## Feature Flags

| Feature | Enables | Key Items |
| :--- | :--- | :--- |
| *(default)* | [`AdaptivePaint`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaint), [`SystemColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SystemColor), [`SemanticTone`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SemanticTone), [`AdaptiveColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptiveColor), [`AdaptivePaintSpec`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintSpec) | Crate root |
| `style` | `TypedStyle` extension trait (`.bg_adaptive`, `.color_adaptive`, `.border_adaptive`) | `typed_style_ext::TypedStyleAdaptiveExt` |
| `view` | Standalone `Modifier`s and `Node`/`LeafNode`/`TextView` builders (implies `style`) | `view_ext::{AdaptiveNodeExt, adaptive_bg, adaptive_color, adaptive_border_color}` |

## Guides

Full guides, platform tables, and recipes live in `packages/modules/adaptive-paint/docs/`:

- [Overview & Platform Guide](https://github.com/nativeview/nativeview/blob/main/packages/modules/adaptive-paint/docs/index.mdx)
- [TypedStyle & View Modifiers](https://github.com/nativeview/nativeview/blob/main/packages/modules/adaptive-paint/docs/style-and-view.mdx)

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
