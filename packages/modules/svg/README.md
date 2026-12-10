<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg.svg)](https://crates.io/crates/nativeview-svg)
[![docs.rs](https://docs.rs/nativeview-svg/badge.svg)](https://docs.rs/nativeview-svg)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/svg) · [API Reference](https://docs.rs/nativeview-svg) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg)

Standalone vector SVG primitive (`nv.svg` / `nv.res.svg_picture`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-svg` defines the published [`Svg`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=Svg) table, the immutable content-hashed
[`SvgPicture`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPicture) flat op-stream resource ([`SVG_PICTURE_CODEC_DESC`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SVG_PICTURE_CODEC_DESC)), a bounded SVG path
`d="..."` parser ([`parse_svg_path_data`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=parse_svg_path_data)), opt-in runtime XML parsing (`markup`), layout
hooks (`layout`), and deterministic XSS-safe inline `<svg>` emission. For guides covering
compile-time baking (`nativeview-svg-macros::svg_picture!`), `currentColor` tinting,
gradients, filters, and host registration, see the module guides in
`packages/modules/svg/docs/` (`index.mdx`, `getting-started.mdx`,
`styling-and-effects.mdx`, `testing-and-platforms.mdx`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-svg-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-svg-light.svg">
  <img alt="nativeview-svg Vector Paths, Fill Rules, and RTL Mirroring" src="https://nativeview.org/assets/docs/module-svg-light.svg">
</picture>

## Quickstart

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_svg::{ColorRgba, Svg, SvgPicture};

fn main() {
    let check = SvgPicture::from_stroked_paths(24.0, 24.0, 2.0, &["M5 13l4 4L19 7"]);
    assert_eq!(check.shape_count(), 1);
    assert!(check.has_current_color());

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let icon = tx.create();
    tx.set_children(NodeId::ROOT, &[icon]);
    tx.edit::<Svg>(icon)
        .picture(Some(&check))
        .tint(Some(Rgba::rgb(34, 197, 94)));
    tx.commit_into(&mut ChangeSet::default());

    let html = check.to_inline_svg_html(24.0, 24.0, Some(ColorRgba::rgb(34, 197, 94)));
    assert!(html.contains("viewBox=\"0 0 24 24\""));
    assert!(html.contains("#22c55e"));
}
```

## Platforms & Feature Flags

Every native leaf replays the same validated flat word stream onto its platform vector API:
Skia (`nativeview-svg-skia`), Web/WASM (`nativeview-svg-web`), Apple/SwiftUI (CoreGraphics +
CoreImage), Android Views & Jetpack Compose (`android.graphics.Path`), Windows (Direct2D 1.1),
Linux GTK4 (Cairo), Linux Qt 6 (`QPainter`), and Dart/Flutter (`dart:ui`).

- `markup`: runtime `<svg>` XML parser (`SvgPicture::from_markup`, `SvgMarkupResourceDecoder`,
  `SvgMarkupError`). Leave off when baking icons at compile time via `nativeview-svg-macros`.
- `layout`: `SvgMeasureHook` and `SvgHitTestHook` for `LaidOutScene`.
- `proc-macro`: token builders (`macro_support`) shared by SVG/icon proc-macro crates.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
