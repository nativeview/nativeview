<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-fit`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-fit.svg)](https://crates.io/crates/nativeview-media-fit)
[![docs.rs](https://docs.rs/nativeview-media-fit/badge.svg)](https://docs.rs/nativeview-media-fit)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-media-fit) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-fit)

Pure, zero-platform-dependency media placement and sampling math for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-media-fit` defines the canonical [`ImageFit`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageFit) and [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling) enums alongside
exact source-crop, destination-rectangle, downscaling, and resampling resolution routines shared
by `nativeview-image`, `nativeview-video`, `nativeview-camera`, and every native rendering host.
Keeping this math in a dependency-free leaf guarantees identical visual framing across Skia,
Web, Apple, Android, GTK, Qt, Windows, and Flutter without pulling layout or GPU crates.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Compute exact source and destination rectangles for fitting a media frame into a viewport, or
resolve a semantic [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling) policy into a concrete GPU filter mode:

```rust
use nativeview_media_fit::{
    compute_placement, compute_scaled_dimensions, resolve_sampling_mode, ImageFit,
    ImageSampling, ResolvedSampling,
};

// Fit a 200x100 frame into a 100x100 square with CSS `object-fit: cover`.
let placement = compute_placement(0.0, 0.0, 100.0, 100.0, 200, 100, ImageFit::Cover)
    .expect("valid positive dimensions");
assert_eq!((placement.src_x, placement.src_w), (50.0, 100.0));
assert_eq!((placement.dst_w, placement.dst_h), (100.0, 100.0));

// Cap decoded texture edges to 512px while preserving aspect ratio.
assert_eq!(compute_scaled_dimensions(4000, 2000, 512), (512, 256));

// Resolve `Auto` sampling when minifying (not an exact 1:1 pixel copy).
assert_eq!(
    resolve_sampling_mode(ImageSampling::Auto, false, true),
    ResolvedSampling::Trilinear,
);
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `serde` | `Serialize` and `Deserialize` implementations for [`ImageFit`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageFit) and [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling). |

## Key Types & Functions

- [`ImageFit`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageFit) — CSS/NV `object-fit` modes (`Cover`, `Contain`, `Fill`, `None`, `ScaleDown`).
- [`ImageSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImageSampling) & [`ResolvedSampling`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ResolvedSampling) — semantic resampling intent and concrete GPU filter
  resolution via [`resolve_sampling_mode`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=resolve_sampling_mode) and [`compute_matrix_sampling_flags`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=compute_matrix_sampling_flags).
- [`ImagePlacement`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=ImagePlacement) — exact clipped source/destination rects from [`compute_placement`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=compute_placement) and
  [`compute_placement_scaled`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=compute_placement_scaled).
- [`unclipped_image_dest_rect`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=unclipped_image_dest_rect) — unclipped destination bounds for hosts that clip at the view
  boundary.
- [`compute_scaled_dimensions`](https://docs.rs/nativeview-media-fit/latest/nativeview_media_fit/?search=compute_scaled_dimensions) — aspect-preserving downscale target calculation.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
