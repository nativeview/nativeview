<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-context-menu-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-context-menu-skia.svg)](https://crates.io/crates/nativeview-context-menu-skia)
[![docs.rs](https://docs.rs/nativeview-context-menu-skia/badge.svg)](https://docs.rs/nativeview-context-menu-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-context-menu-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/context-menu/skia)

Skia adapter for `nativeview-context-menu` (`SkiaTableSystem`).

Renders an interactive popup menu surface via Skia when a [`ContextMenu`](https://docs.rs/nativeview-context-menu-skia/latest/nativeview_context_menu_skia/?search=ContextMenu) node is active,
supporting rounded chrome, tri-state checkmarks, destructive red items, nested submenus,
inline sections, separator lines, live deferred item updates, pointer hit-testing, and
keyboard navigation. Defers cleanly (`return false`) when closed so host node content and
children render untouched.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
