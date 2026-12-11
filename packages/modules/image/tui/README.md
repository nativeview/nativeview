<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-image-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-image-tui.svg)](https://crates.io/crates/nativeview-image-tui)
[![docs.rs](https://docs.rs/nativeview-image-tui/badge.svg)](https://docs.rs/nativeview-image-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-image-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/image/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=TuiTableSystem) leaf adapter for `nativeview-image` (`nv.image`).

Decodes [`Image`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=Image) sources through [`ImageCache`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=ImageCache), respects [`ImageFit`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=ImageFit), [`ImageSampling`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=ImageSampling),
and `SrcIn` tinting, presents pixels through [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-image-tui/latest/nativeview_image_tui/?search=TuiPainter%3A%3Apaint_raster_keyed) (Kitty `U=1`,
iTerm2, Sixel, or pure-Unicode blocks), and renders accessible alt-text / loading / broken
placeholder frames when pixels are not yet available.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_image_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
