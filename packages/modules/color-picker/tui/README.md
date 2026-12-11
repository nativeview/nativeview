<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-color-picker-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-color-picker-tui.svg)](https://crates.io/crates/nativeview-color-picker-tui)
[![docs.rs](https://docs.rs/nativeview-color-picker-tui/badge.svg)](https://docs.rs/nativeview-color-picker-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-color-picker-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/color-picker/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-color-picker` (`nv.color_picker`).

Paints standalone [`ColorPicker`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=ColorPicker) swatch triggers (`[ ██ #3B82F6 ]`) and bordered 4×6 terminal
palette swatch grids onto [`TuiPainter`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=TuiPainter) using the shared color math from
[`nativeview_color_picker`](https://docs.rs/nativeview-color-picker/latest/nativeview_color_picker/) and light/dark palette from [`nativeview_color_picker::policy`](https://docs.rs/nativeview-color-picker/latest/nativeview_color_picker/?search=policy),
sized to exact cell multiples via [`ColorPickerTuiMeasureHook`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=ColorPickerTuiMeasureHook).

- Compact trigger renders `[ ██ #3B82F6 ]` (or `[ ▒▓ #3B82F680 ]` over the checkerboard policy
  colors when `supports_alpha` is enabled and `alpha < 255`).
- Expanded standalone nodes (`Accessibility::expanded == True` and bounds `>= 20×7` cells)
  paint a bordered 4×6 terminal palette swatch grid with nearest-swatch selection and a
  zero-allocation `H:… S:…% V:…%` readout.
- Exports [`TERMINAL_PALETTE`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=TERMINAL_PALETTE), [`ColorChannel`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=ColorChannel), [`step_color_channel`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=step_color_channel),
  [`nearest_palette_index`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=nearest_palette_index), and [`paint_color_palette_popup`](https://docs.rs/nativeview-color-picker-tui/latest/nativeview_color_picker_tui/?search=paint_color_palette_popup).
- Defers (`return false`) whenever visual children exist.

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_color_picker_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
