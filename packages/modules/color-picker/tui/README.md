# `nativeview-color-picker-tui`

Terminal (`TuiTableSystem`) leaf for `nativeview-color-picker` (`nv.color_picker`).

Paints standalone `ColorPicker` nodes onto `nativeview-backend-tui`'s `CellGrid` using the shared
hex/HSV color math from `nativeview-color-picker` and light/dark colors from
`nativeview_color_picker::policy`, with exact cell-multiple sizing via `ColorPickerTuiMeasureHook`.

- Compact trigger renders `[ ██ #3B82F6 ]` (or `[ ▒▓ #3B82F680 ]` over the checkerboard policy
  colors when `supports_alpha` is enabled and `alpha < 255`), automatically quantizing cell colors
  through `AnsiFlusher` for TrueColor, 256-color, and 16-color terminals.
- Focused triggers apply heavy focus framing and highlighted hex readout while keeping the swatch
  cells in true color.
- Expanded or tall standalone nodes (`Accessibility::expanded == True` or bounds `>= 20×7`) paint
  a bordered 4×6 terminal palette swatch grid with nearest-swatch selection and a zero-allocation
  `H:…° S:…% V:…%` readout.
- Exports `TERMINAL_PALETTE`, `ColorChannel`, `step_color_channel`, `nearest_palette_index`, and
  `paint_color_palette_popup`.
- Nodes with visual children defer (`return false`).

## Registration

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_color_picker_tui::register_on(&mut backend);
```
