# `nativeview-desktop-menu` Standalone Showcase Example

Pure-spec Desktop Skia showcase exercising `nativeview-desktop-menu` (`NV_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`) over Direct-FFI (`DirectDesktopMenuClient` + `DesktopMenuDesktopBridge` registering `MemoryDesktopMenu` without linking OS native cores into the app crate):

- Validated flat menu DAG construction via `MenuBuilder` / `MenuTree` (submenus, checkboxes, radio groups, separators, and `PredefinedMenuRole` items),
- Full `DirectDesktopMenuClient` method coverage (`capabilities`, `set_app_menu`, `set_window_menu`, O(1) `update_item`, `show_context_menu`, `set_tray_icon`, O(1) `update_tray_icon`, `get_tray_anchor_rect`, and `remove_tray_icon`),
- Portable zero-allocation `Accelerator` parsing, per-platform formatting (`macOS`, `Windows`, `Linux`), and live key-chord matching (`Accelerator::matches`).

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml -- --screenshot /tmp/desktop-menu-showcase.png
```

## Run Headless & CPU-Skia Verification

```bash
cargo test --manifest-path packages/modules/desktop-menu/example/Cargo.toml
```
