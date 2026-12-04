# `nativeview-desktop-menu-web`

Pure-WASM browser leaf for `nativeview-desktop-menu` (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`).

## Behavior

- `WebDesktopMenu::capabilities()` honestly returns `DesktopMenuCapabilities { has_app_menu_bar: false, has_window_menu_bar: false, has_native_context_menu: false, has_system_tray: false }` with zero heap allocations so `nativeview-ui` renders portable in-window menus on browsers.
- Mutating calls still run strict ingress DAG & RGBA validation (`InvalidArg` on malformed input) and return `ServiceError::Unsupported` on valid input.
- Re-exports `Accelerator`, `AcceleratorKey`, `AcceleratorPlatform`, `Modifiers`, `MenuBuilder`, and `MenuTree` for zero-alloc browser shortcut matching.
