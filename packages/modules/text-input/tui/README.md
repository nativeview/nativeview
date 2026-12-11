<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text-input-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-text-input-tui.svg)](https://crates.io/crates/nativeview-text-input-tui)
[![docs.rs](https://docs.rs/nativeview-text-input-tui/badge.svg)](https://docs.rs/nativeview-text-input-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-text-input-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/text-input/tui)

TUI [`TuiTableSystem`](https://docs.rs/nativeview-text-input-tui/latest/nativeview_text_input_tui/?search=TuiTableSystem) + [`EditHandler`](https://docs.rs/nativeview-text-input-tui/latest/nativeview_text_input_tui/?search=EditHandler) leaf adapter for `nv.text_input`
([`TextInputTuiSystem`](https://docs.rs/nativeview-text-input-tui/latest/nativeview_text_input_tui/?search=TextInputTuiSystem)).

Renders single-line and multiline [`TextInput`](https://docs.rs/nativeview-text-input-tui/latest/nativeview_text_input_tui/?search=TextInput) fields onto terminal cell grids with hardware
cursor anchoring (`CursorShape::Bar`), horizontal/vertical caret scrolling, reverse-video
selection, dimmed placeholders, password bullet masking (`•`), IME preedit underline, and
`nv.res.text_input_spans` inline styling, backed by the shared [`TextInputEditController`](https://docs.rs/nativeview-text-input-tui/latest/nativeview_text_input_tui/?search=TextInputEditController).

## Registration

```rust
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_text_input_tui::register_on(&mut backend);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
