<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-devtools`

[![crates.io](https://img.shields.io/crates/v/nativeview-devtools.svg)](https://crates.io/crates/nativeview-devtools)
[![docs.rs](https://docs.rs/nativeview-devtools/badge.svg)](https://docs.rs/nativeview-devtools)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-devtools) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/devtools)

Interactive Elements & Styles DevTools UI (`nativeview-devtools`).

Renders completely inside its own isolated `ReactiveSurface` / `NodeStore` and communicates
with the inspected application solely through [`nativeview_engine::devtools::DevToolsTransport`](https://docs.rs/nativeview-engine/latest/nativeview_engine/?search=devtools%3A%3ADevToolsTransport),
eliminating observer effect and sharing one UI across:
- **Mode B (default)**: docked right or bottom inside the app window ([`DevToolsDockMode::Right`](https://docs.rs/nativeview-devtools/latest/nativeview_devtools/?search=DevToolsDockMode%3A%3ARight)
  / [`DevToolsDockMode::Bottom`](https://docs.rs/nativeview-devtools/latest/nativeview_devtools/?search=DevToolsDockMode%3A%3ABottom)).
- **Mode A**: detached pop-out OS window or browser tab ([`DevToolsDockMode::Detached`](https://docs.rs/nativeview-devtools/latest/nativeview_devtools/?search=DevToolsDockMode%3A%3ADetached)).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
