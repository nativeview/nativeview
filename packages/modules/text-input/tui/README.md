# `nativeview-text-input-tui`

Terminal (`TuiBackend`) leaf adapter for `nv.text_input` (`nativeview-text-input`).

Registers [`TextInputTuiSystem`] (implementing `TuiTableSystem` and exposing the shared
`TextInputEditController` `EditHandler`) and [`TextInputTuiMeasureHook`] (cell-multiple intrinsic
sizing) onto `TuiBackend`.

## Usage

```rust,no_run
use nativeview_backend_tui::TuiBackend;

let mut backend = TuiBackend::new(80, 24);
nativeview_text_input_tui::register_on(&mut backend);
```

## Capabilities

- Single-line horizontal scroll and multiline word-wrap with vertical scroll tracking the caret
- Hardware terminal cursor anchoring (`CursorShape::Bar`) clamped to the visible clipped inner
  rect when focused and editable; hidden when blurred, read-only, or disabled
- Selection reverse-video highlighting, dimmed placeholders, password bullet (`•`) masking,
  IME preedit underline, and `nv.res.text_input_spans` inline color/background/attribute styling
- Shared UAX #29 editing, clipboard copy/cut/paste, pointer caret placement/drag selection, and
  `value_gen`/`selection_gen` reconciliation via `TextInputEditController`
