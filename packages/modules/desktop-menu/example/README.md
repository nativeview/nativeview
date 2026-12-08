# `nativeview-desktop-menu` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-desktop-menu` across Desktop Skia and macOS SwiftUI (`NSMenu` / `NSStatusItem`):

- Validated flat menu trees with submenus, checkboxes, radio groups, separators, keyboard accelerators, and predefined roles (`PredefinedMenuRole`),
- Full menu and system-tray operations (`capabilities`, `setAppMenu` / `set_app_menu`, O(1) `updateItem` / `update_item`, native context menus, Retina 1×/2× `setTrayIcon` / `set_tray_icon`, O(1) `updateTrayIcon` / `update_tray_icon`, `getTrayAnchorRect` / `get_tray_anchor_rect`, and `removeTrayIcon` / `remove_tray_icon`),
- Live event logging (`menuAction`, `contextMenuClosed`, `trayActivated`, `trayAvailabilityChanged`) and embedded-NUL contract validation probes.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI bindings exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (backed by `MemoryDesktopMenu` over Direct-FFI):

```bash
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/desktop-menu/example/Cargo.toml -- --screenshot /tmp/desktop-menu-showcase.png
cargo test --manifest-path packages/modules/desktop-menu/example/Cargo.toml
```

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/desktop-menu/example/macos/` depending on `NativeViewDesktopMenuApple` (`NvDesktopMenuAppleHost`). The GUI executable installs menus and a Retina status-bar item directly on macOS AppKit (`applyToNSApp: true`); `swift test` runs with `applyToNSApp: false` for the menu bar (so it never mutates `NSApp.mainMenu`), while briefly exercising a real `NSStatusItem` with clean teardown on `shutdown()`.

```bash
swift build --package-path packages/modules/desktop-menu/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/desktop-menu/example/macos -Xswiftc -warnings-as-errors
swift run --package-path packages/modules/desktop-menu/example/macos DesktopMenuShowcaseApp
```
