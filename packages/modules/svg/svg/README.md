<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg-export`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg-export.svg)](https://crates.io/crates/nativeview-svg-export)
[![docs.rs](https://docs.rs/nativeview-svg-export/badge.svg)](https://docs.rs/nativeview-svg-export)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg-export) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg/svg)

Vector-export [`SvgTableSystem`](https://docs.rs/nativeview-svg-export/latest/nativeview_svg_export/?search=SvgTableSystem) leaf adapter for `nativeview-svg` (`nv.svg`).

Streams validated [`SvgPictureView`](https://docs.rs/nativeview-svg/latest/nativeview_svg/?search=SvgPictureView) flat op-streams directly
into `nativeview-backend-svg` as native vector paths, gradients, clips, and filters (zero
rasterization). Picture `<defs>` are hoisted into the root `<defs>` block once per
`content_hash` so repeated icons or illustrations share definitions without ID collisions.

## Example

```rust
use nativeview_backend_svg::SvgBackend;

let mut backend = SvgBackend::new();
nativeview_svg_export::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
