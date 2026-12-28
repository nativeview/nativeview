<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-tui-app`

[![crates.io](https://img.shields.io/crates/v/nativeview-tui-app.svg)](https://crates.io/crates/nativeview-tui-app)
[![docs.rs](https://docs.rs/nativeview-tui-app/badge.svg)](https://docs.rs/nativeview-tui-app)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-tui-app) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/tui-app)

Runs Native View Engine apps in a terminal: raw mode and its restoration, the frame loop over
[`TuiBackend`](https://docs.rs/nativeview-tui-app/latest/nativeview_tui_app/?search=TuiBackend), keyboard, mouse and paste input, the clipboard (OSC 52), the window title,
light and dark mode, suspend and resume, and hot reload.

An app calls `nativeview::tui::run_reactive_app`, which registers all standard controls and
ends up here. Use this crate directly to register other table systems.

## Quick Start

```toml
[dependencies]
nativeview-tui-app = "0.1"
nativeview-view = "0.1"
```

[`snapshot`](https://docs.rs/nativeview-tui-app/latest/nativeview_tui_app/?search=snapshot) draws one frame without a terminal; [`run`](https://docs.rs/nativeview-tui-app/latest/nativeview_tui_app/?search=run) takes the same arguments without the
size and stays until the app quits:

```rust
use nativeview_tui_app::{snapshot, TuiAppOptions, TuiAppSource, TuiSystems};
use nativeview_view::Text;

// Text and boxes need no table system. Register the `register_on` of a control's crate here.
let systems = TuiSystems { register: |_backend| {}, set_wake: |_wake| {} };
let app = TuiAppSource::from_view(|| Text("Hello, terminal"));
let frame = snapshot(app, &TuiAppOptions::default(), systems, 20, 1)?;
assert_eq!(frame.text.trim_end(), "Hello, terminal");
```

## Screen readers

Run `nativeview-tui-shell --screen-reader` or set `NV_TUI_SCREEN_READER=1` to append plain text to the terminal. The first frame lists exposed labels and roles in document order. Later frames announce changed lines, focus and live regions. Normal keyboard navigation still works. Terminal queries, mouse reporting, clipboard escapes and screen switching stay off.

`TERM=dumb` selects this mode automatically. Set `NV_TUI_SCREEN_READER=0` to use the grid. In an embedded app, set `TuiAppOptions.screen_reader` to `ScreenReaderMode::Linear`, `Grid` or `Auto`. Headless snapshots use the grid by default. Explicit linear snapshots return a transcript and no SVG.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
