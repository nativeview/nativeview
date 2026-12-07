<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg.svg)](https://crates.io/crates/nativeview-svg)
[![docs.rs](https://docs.rs/nativeview-svg/badge.svg)](https://docs.rs/nativeview-svg)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg)

Standalone vector SVG primitive (`nv.svg` / `nv.res.svg_picture`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-svg` is a pure-spec capability module with zero backend dependencies. It defines
the published [`Svg`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=Svg) table, the content-hashed [`SvgPicture`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPicture) flat op-stream resource
([`SVG_PICTURE_CODEC_DESC`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SVG_PICTURE_CODEC_DESC)), a bounded panic-free SVG path `d="..."` parser
([`parse_svg_path_data`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=parse_svg_path_data)), and deterministic XSS-safe inline `<svg>` emission. Every native
leaf (Skia, Web, Apple, Android, GTK, Qt, Windows, Flutter) replays the exact same flat word
stream onto its platform vector API.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-svg-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-svg-light.svg">
  <img alt="nativeview-svg Vector Paths, Fill Rules, and RTL Mirroring" src="https://nativeview.org/assets/docs/module-svg-light.svg">
</picture>

## Quick Start

Build an [`SvgPicture`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPicture) from SVG path strings, intern it onto an [`Svg`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=Svg) node in `NodeStore`,
or emit a deterministic inline `<svg>` fragment:

```rust
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_svg::{ColorRgba, Svg, SvgPicture};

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
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `markup` | Runtime XML SVG parsing (`SvgPicture::from_markup`, `SvgMarkupResourceDecoder`, `SvgMarkupError`). Apps baking icons via `nativeview-svg-macros` can leave this off. |
| `layout` | `layout_hooks::SvgMeasureHook` and `layout_hooks::SvgHitTestHook` for `LaidOutScene`. |
| `proc-macro` | Zero-dependency `proc_macro` token builders (`macro_support`) shared by icon/SVG proc-macro crates. |

## Key Types & Functions

- [`Svg`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=Svg) (`nv.svg`) — sparse published table holding `picture`, optional `tint`, and RTL `mirror_directional`.
- [`SvgPicture`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPicture) & [`SvgPictureView`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPictureView) — immutable content-hashed vector picture and zero-copy flat view.
- [`VectorShape`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=VectorShape), [`VectorPathCmd`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=VectorPathCmd), [`Paint`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=Paint), [`FillRule`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=FillRule), [`StrokeCap`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=StrokeCap), & [`StrokeJoin`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=StrokeJoin) — typed vector geometry.
- [`parse_svg_path_data`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=parse_svg_path_data) & [`write_path_data_into`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=write_path_data_into) — bounded SVG `d="..."` parser and formatter.
- [`SVG_PICTURE_CODEC_DESC`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SVG_PICTURE_CODEC_DESC) — single-source flat op-stream descriptor mirrored to C++, Swift, Java, Dart, and TypeScript.
- [`svg_decoders`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=svg_decoders) & [`SvgFlatResourceDecoder`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgFlatResourceDecoder) — `nativeview-resources` decoder chain integration.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
