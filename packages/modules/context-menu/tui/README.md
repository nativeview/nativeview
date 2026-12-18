<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-context-menu-tui`

[![crates.io](https://img.shields.io/crates/v/nativeview-context-menu-tui.svg)](https://crates.io/crates/nativeview-context-menu-tui)
[![docs.rs](https://docs.rs/nativeview-context-menu-tui/badge.svg)](https://docs.rs/nativeview-context-menu-tui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-context-menu-tui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/context-menu/tui)

Terminal (`TuiTableSystem`) leaf for `nativeview-context-menu` (`nv.context_menu`).

Renders an interactive bordered popup menu onto [`TuiPainter`](https://docs.rs/nativeview-context-menu-tui/latest/nativeview_context_menu_tui/?search=TuiPainter) using the shared light/dark
palette from [`nativeview_context_menu::policy`](https://docs.rs/nativeview-context-menu/latest/nativeview_context_menu/?search=policy) with keyboard navigation (`ArrowUp`,
`ArrowDown`, `ArrowRight`, `ArrowLeft`, `Home`, `End`, `Enter`, `Space`, `Escape`), nested
submenus, tri-state checkmarks (`✓`, `−`), destructive highlighting, and live deferred item
resolution. Defers cleanly (`return false`) when closed so underlying node content renders
untouched.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
