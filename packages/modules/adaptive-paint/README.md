<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-adaptive-paint`

[![crates.io](https://img.shields.io/crates/v/nativeview-adaptive-paint.svg)](https://crates.io/crates/nativeview-adaptive-paint)
[![docs.rs](https://docs.rs/nativeview-adaptive-paint/badge.svg)](https://docs.rs/nativeview-adaptive-paint)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-adaptive-paint) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/adaptive-paint)

OS-native adaptive system colors and custom Light/Dark color pairs for **Native View Engine**.

`nativeview-adaptive-paint` defines the sparse 4-word [`AdaptivePaint`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaint) (`nv.adaptive_paint`)
table, semantic [`SystemColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SystemColor) OS roles, coarse [`SemanticTone`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SemanticTone) hints, and the ergonomic
[`AdaptiveColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptiveColor) / [`AdaptivePaintSpec`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintSpec) types. Nodes using plain fixed RGBA colors pay
**zero** `AdaptivePaint` row overhead.

Most applications access adaptive styling via the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or enable this crate's `style` / `view` features directly.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-adaptive-paint-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-adaptive-paint-light.svg">
  <img alt="nativeview-adaptive-paint System Colors and Light/Dark Pairs" src="https://nativeview.org/assets/docs/module-adaptive-paint-light.svg">
</picture>

## Platform Color Precedence

1. `*_system != SystemColor::None` — resolved natively by the OS host (SwiftUI `Color.*`,
   Android Material You `@android:color/system_*`, Windows Adaptive Cards / WinUI).
2. `dark_*` is `Some` — custom Light/Dark pair (Light in `Visual` / `Typography`, Dark in `AdaptivePaint`).
3. Otherwise — fixed `Visual` / `Typography` RGBA.

## Quick Start

Construct system roles, custom Light/Dark pairs, or fixed colors and attach them to `NodeStore`:

```rust
use nativeview_abi::ColorRgba;
use nativeview_adaptive_paint::{
    AdaptiveColor, AdaptivePaint, SemanticTone, SystemColor,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

// System role with automatic Light/Dark fallbacks for downlevel renderers:
let surface = AdaptiveColor::system(SystemColor::SurfaceElevated);
let (light, adaptive) = surface.split();
assert_eq!(light, ColorRgba::rgb(255, 255, 255));
assert!(adaptive.is_some());

// Custom Light/Dark pair stored in a 16-byte sparse `AdaptivePaint` row:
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
```

## Feature Flags

| Feature | Enables | Key Items |
| :--- | :--- | :--- |
| *(default)* | Pure `nv.adaptive_paint` table, [`SystemColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SystemColor), [`SemanticTone`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SemanticTone), [`AdaptiveColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptiveColor), [`AdaptivePaintSpec`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintSpec) | Crate root |
| `style` | `TypedStyle` extension trait for `.bg_adaptive(...)`, `.color_adaptive(...)`, `.border_adaptive(...)` | `typed_style_ext::TypedStyleAdaptiveExt` |
| `view` | Standalone `Modifier`s and `Node`/`LeafNode`/`TextView` builders (implies `style`) | `view_ext::{AdaptiveNodeExt, adaptive_bg, adaptive_color, adaptive_border_color}` |

## Key Types

- [`AdaptivePaint`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaint) / [`AdaptivePaintValue`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintValue) — Sparse 4-word (16 B) `nv.adaptive_paint` table.
- [`SystemColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SystemColor) — Cross-platform semantic OS color roles (`Surface*`, `Label*`, `Border*`, `Accent`, status tones).
- [`SemanticTone`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=SemanticTone) — Coarse tone hints for platforms like Windows Adaptive Cards.
- [`AdaptiveColor`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptiveColor) — Unified fixed RGBA, custom Light/Dark pair, or OS system color value.
- [`AdaptivePaintSpec`](https://docs.rs/nativeview-adaptive-paint/latest/nativeview_adaptive_paint/?search=AdaptivePaintSpec) — In-memory style specification attached to `TypedStyle` (with `feature = "style"`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
