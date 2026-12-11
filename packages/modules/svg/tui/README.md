<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-svg-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-svg-tui.svg)](https://crates.io/crates/nativeview-svg-tui)
[![docs.rs](https://docs.rs/nativeview-svg-tui/badge.svg)](https://docs.rs/nativeview-svg-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-svg-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/svg/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-svg-tui/latest/nativeview_svg_tui/?search=TuiTableSystem) leaf adapter for `nativeview-svg` (`nv.svg`).

Replays validated [`SvgPictureView`](https://docs.rs/nativeview-svg-tui/latest/nativeview_svg_tui/?search=SvgPictureView) op streams through `tiny-skia` into a bounded `SlabLru`
RGBA8 cache ([`SvgTuiCache`](https://docs.rs/nativeview-svg-tui/latest/nativeview_svg_tui/?search=SvgTuiCache)) and presents pixels via [`TuiPainter::paint_raster_keyed`](https://docs.rs/nativeview-svg-tui/latest/nativeview_svg_tui/?search=TuiPainter%3A%3Apaint_raster_keyed)
(Kitty `U=1` Unicode placeholders, iTerm2, Sixel, or pure-Unicode half-block/sextant/braille).

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_svg_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
