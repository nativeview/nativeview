<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-desktop-menu`

[![crates.io](https://img.shields.io/crates/v/nativeview-desktop-menu.svg)](https://crates.io/crates/nativeview-desktop-menu)
[![docs.rs](https://docs.rs/nativeview-desktop-menu/badge.svg)](https://docs.rs/nativeview-desktop-menu)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/desktop-menu) · [API Reference](https://docs.rs/nativeview-desktop-menu) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/desktop-menu)

Native desktop menu bars, per-window menus, non-blocking context menus, system tray / status
bar icons, and zero-allocation keyboard shortcut parsing and matching for Native View Engine.

Zero GTK3, `muda`, `tray-icon`, or `libappindicator` dependencies.

## Platform backends

| Platform | Implementation |
| :--- | :--- |
| macOS | AppKit `NSMenu` / `NSStatusItem` (app menu bar, context menus, tray icons, live tray titles, anchor rects) |
| Windows | Win32 `HMENU` / `TrackPopupMenuEx` / `Shell_NotifyIconW` (per-window menu bar, context menus, DPI-aware tray icons, anchor rects) |
| Linux (Rust `native` feature) | GIO D-Bus `StatusNotifierItem` + `com.canonical.dbusmenu` (system tray and tray menu) |
| Linux GTK4 / Qt 6 hosts | `GMenu` / `GtkPopoverMenu` / SNI (GTK4) and `QMenuBar` / `QMenu` / `QSystemTrayIcon` (Qt 6) |
| Web | `nativeview-desktop-menu-web` (validates inputs and reports all capabilities as unsupported) |
| Tests & SSR | [`MemoryDesktopMenu`](https://docs.rs/nativeview-desktop-menu/latest/nativeview_desktop_menu/?search=MemoryDesktopMenu) |

## Quickstart

```rust
use nativeview_desktop_menu::{
    DesktopMenuBackend, MemoryDesktopMenu, MenuBuilder, MenuItemPatch, PredefinedMenuRole,
};

let backend = MemoryDesktopMenu::new();
let tree = MenuBuilder::new()
    .submenu(1, "File", |m| {
        m.action(10, "Save", "CmdOrCtrl+S")
            .separator(11)
            .predefined(12, PredefinedMenuRole::Quit)
    })
    .build()
    .expect("valid menu tree");

backend.set_app_menu(tree.into_items()).expect("set app menu");
backend
    .update_item(MenuItemPatch {
        item_id: 10,
        label: Some("Save Changes".to_owned()),
        enabled: Some(true),
        checked: None,
    })
    .expect("patch item");
assert_eq!(backend.app_menu()[1].label, "Save Changes");
```

Full guides live in `packages/modules/desktop-menu/docs/`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
