# `nve-desktop-menu`

Standalone opt-in native desktop menu bar, context menu, and system tray capability module (`NVE_MOD_DESKTOP_MENU_SERVICE_ID = 0x0017`, `SLOT_DESKTOP_MENU`) built on Direct-First Hybrid FFI (`spec/desktop_menu.nve.rs`) with zero GTK3, `muda`, `tray-icon`, or `libappindicator` dependencies.

## Features

- Flat parent-indexed DOD menu schema with strict ingress DAG & RGBA validation (`validate`).
- Zero-allocation portable keyboard accelerator parser, OS formatter, and key matcher (`accelerator`).
- Direct C-ABI ops (`NveModDesktopMenuHostOps` / `DirectDesktopMenuClient`), single-binary `ServiceSlots` dispatch, and `MemoryDesktopMenu` for headless tests & SSR.
- Native leaves: macOS AppKit (`NSMenu` / `NSStatusItem`), Win32 (`HMENU` / `TrackPopupMenuEx` / `Shell_NotifyIconW`), GTK4 (`GMenu` / `GtkPopoverMenu` / `GDBus` SNI), Qt 6 (`QMenuBar` / `QMenu` / `QSystemTrayIcon`), and honest Web/raw-winit capability reporting (`nve-desktop-menu-web`).
