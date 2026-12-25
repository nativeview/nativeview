<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-desktop-menu-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-desktop-menu-web.svg)](https://crates.io/crates/nativeview-desktop-menu-web)
[![docs.rs](https://docs.rs/nativeview-desktop-menu-web/badge.svg)](https://docs.rs/nativeview-desktop-menu-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-desktop-menu-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/desktop-menu/web)

Pure-WASM browser leaf for `nativeview-desktop-menu` (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`).

Browsers have no OS menu bar, native OS context menu hook, or system tray icon API, so
[`WebDesktopMenu::capabilities`](https://docs.rs/nativeview-desktop-menu-web/latest/nativeview_desktop_menu_web/?search=WebDesktopMenu%3A%3Acapabilities) honestly returns all-`false` (`0` heap allocations) so apps
gracefully render portable `nativeview-ui` in-window menus while reusing zero-alloc shortcut matching
via [`Accelerator`](https://docs.rs/nativeview-desktop-menu-web/latest/nativeview_desktop_menu_web/?search=Accelerator).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
