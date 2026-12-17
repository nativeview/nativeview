<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-fit`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-fit.svg)](https://crates.io/crates/nativeview-media-fit)
[![docs.rs](https://docs.rs/nativeview-media-fit/badge.svg)](https://docs.rs/nativeview-media-fit)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/media-fit) · [API Reference](https://docs.rs/nativeview-media-fit) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-fit)

Pure, zero-platform-dependency media placement, texture downscaling, and resampling math for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-media-fit` defines the canonical [`ImageFit`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageFit) and [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling) enums, the
[`Framing`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=Framing) of content in a box (fit, [`ObjectPosition`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ObjectPosition), [`ViewBox`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ViewBox) crop), and the placement,
downscale-dimension, and resampling helpers shared by `nativeview-image`, `nativeview-video`,
`nativeview-camera`, and every native rendering host.

## Quick Start

```rust
use nativeview_media_fit::{
    compute_placement, compute_scaled_dimensions, resolve_sampling_mode, Framing, ImageFit,
    ImageSampling, ObjectPosition, ResolvedSampling, ViewBox,
};

let placement = compute_placement(0.0, 0.0, 100.0, 100.0, 200.0, 100.0, ImageFit::Cover)
    .expect("valid positive dimensions");
assert_eq!((placement.src_x, placement.src_w), (50.0, 100.0));
assert_eq!((placement.dst_w, placement.dst_h), (100.0, 100.0));

// Crop to the top-left quarter and pin it to the box's top edge.
let framing = Framing::new(ImageFit::Contain)
    .with_view_box(ViewBox::new(0.0, 0.0, 0.5, 0.5))
    .with_position(ObjectPosition::TOP);
let p = compute_placement(0.0, 0.0, 100.0, 100.0, 200.0, 100.0, framing).unwrap();
assert_eq!((p.src_w, p.src_h), (100.0, 50.0));
assert_eq!((p.dst_y, p.dst_w, p.dst_h), (0.0, 100.0, 50.0));

assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));
assert_eq!(
    resolve_sampling_mode(ImageSampling::Auto, false, true),
    ResolvedSampling::Trilinear,
);
```

## Platforms & Features

- **Platforms**: Pure Rust with no `#[cfg]` target gates (Skia desktop, Web/WASM, headless
  tests), mirrored by C++20 (`nv/media_fit/placement.hpp`), Swift 6 (`NativeViewMediaFit`),
  Android Java (`MediaFitPlacement`), and pure Dart (`nativeview_media_fit_dart`).
- **`serde`** *(optional)*: Enables `Serialize` and `Deserialize` on [`ImageFit`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageFit) and
  [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling).

## Guides & Example

- Full guide (recipes, anchor alignment, matrix sampling, platform table, troubleshooting):
  colocated in `packages/modules/media-fit/docs/index.mdx`.
- Interactive showcase: `packages/modules/media-fit/example/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
