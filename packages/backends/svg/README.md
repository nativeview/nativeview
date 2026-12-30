<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-backend-svg`

[![crates.io](https://img.shields.io/crates/v/nativeview-backend-svg.svg)](https://crates.io/crates/nativeview-backend-svg)
[![docs.rs](https://docs.rs/nativeview-backend-svg/badge.svg)](https://docs.rs/nativeview-backend-svg)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-backend-svg) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/backends/svg)

Standalone vector document export backend (`SvgBackend`) over [`LaidOutScene`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=LaidOutScene),
[`CompositorScene`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=CompositorScene), and [`CosmicTextEngine`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=CosmicTextEngine).

`nativeview-backend-svg` implements [`StoreBackend`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=StoreBackend) over
`nativeview-layout` and `nativeview-compositor`, replays the committed scene through
[`SvgReplaySink`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=SvgReplaySink) with content-hashed `<defs>` deduplication and reusable staging buffers, and
emits a self-contained SVG document sized to the viewport in logical points.

## Text and fonts

All text (`DrawText` and multi-run `DrawParagraph`) is shaped with `nativeview-text` and
emitted as deduplicated `<path id="pN"/>` glyph outlines in `<defs>` instanced via `<use>`.
Exported documents contain zero `<text>` elements and render identically without viewer fonts.
Pass an explicit [`CosmicTextEngine`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=CosmicTextEngine) via [`SvgBackend::with_text_engine`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=SvgBackend%3A%3Awith_text_engine) to pin bundled fonts
across operating systems.

## Plugins and limitations

Capability modules extend export via [`SvgTableSystem`](https://docs.rs/nativeview-backend-svg/latest/nativeview_backend_svg/?search=SvgTableSystem) without creating backend-to-module
dependencies (for example `nativeview-svg-export` embeds `nv.svg` vector streams natively and
`nativeview-canvas-svg` emits `nv.canvas` shapes as vector elements).

Directional blur uses a one-axis Gaussian in the requested direction. Standalone SVG
omits cross-layer `backdrop-filter` sampling. Transforms with constant positive `w` use
homogeneous division. Varying perspective uses an affine approximation at the center of the visible content.

## Example

```rust
use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{CornerCurve, Layout, TextContent, Typography, Visual};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
{
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(320.0))
        .height(Length::points(180.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(18, 22, 32))
        .border_radius(20.0)
        .corner_curve(CornerCurve::Continuous);
    tx.edit::<TextContent>(NodeId::ROOT).text("NativeView");
    tx.edit::<Typography>(NodeId::ROOT)
        .font_size(18.0)
        .font_weight(600)
        .color(Rgba::rgb(245, 247, 252));
    tx.commit_into(&mut changes);
}

let mut backend = SvgBackend::new();
backend.set_viewport(
    SurfaceId::ROOT,
    Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
);
backend.commit(&store, &changes).expect("commit");

let svg = backend.export_svg_with_options(
    &store,
    SvgExportOptions::with_clear_color(ColorRgba::rgb(10, 12, 18)),
);
assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
assert!(svg.ends_with("</svg>"));
assert!(!svg.contains("<text"));
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
