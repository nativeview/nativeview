# Project-Wide OS Unification Plan (`native-view-engine`)

> **Status:** **Complete (Phases 0–6 landed, 2026-12-02)** — Scope: **entire project** (all 7 Direct-FFI OS modules + `dart:ffi` native OS-ops binding in `hosts/flutter-plugin` + `hosts/apple-common` ↔ `hosts/swiftui-kit` core deduplication + OS-first CMake routing, `nve new module` scaffold, and `[INV:os-module-single-source]` mechanical guard).

---

## 1. Goal & Core Principle

Unify platform implementations around **OS differentiation** (`apple/`, `windows/`, `linux/`, `android/`, `web/`) instead of duplicating logic across **languages** (Rust raw `objc_msgSend`/Win32 FFI vs ObjC++ vs Swift 6 vs C++20 vs Dart) or **UI toolkits** (`gtk/`, `qt/`, `flutter-plugin`, `swiftui-kit`).

Every OS-level capability has **one canonical implementation per OS**, exposed through a tiny `extern "C"` core API and/or `NveMod<Cap>HostOps*` factory:

- **Apple (macOS + iOS)**: Objective-C (`.m`, `-fobjc-arc`) + `.h` under `apple/Sources/<Cap>AppleCore/`, compiled directly from the same file by **SwiftPM** (zero `.unsafeFlags`, zero viral C++ interop), **CMake** (`cxx/cmake/NveModuleCxx.cmake`), and **Cargo** (`build.rs` via workspace `cc`).
- **Windows (Win32)**: C11 or C++20 with an `extern "C"` `.h` under `windows/`, compiled directly by **CMake** and **Cargo** (`cc`).
- **Linux**: C11/C++20 GIO/D-Bus cores under `linux/` (for `org.freedesktop.secrets`, `portal.Settings`, `portal.FileChooser`, SNI tray — zero GTK UI dependency, preserving `[INV:desktop-zero-gtk3-muda-tray-icon]`) compiled by **CMake** and **Cargo** (`cc`), plus Rust `winit`-display-handle Wayland/X11 for `skia-shell` clipboard.
- **Android**: Single Kotlin/Java + JNI leaf under `android/` shared by `android-shell` and `compose-kit`.
- **Web**: Single `wasm32` crate under `web/`.
- **Flutter (`dart:ffi`)**: Optional native OS-module bundle (`libnve_os_modules.{dylib,so,dll}`, or `DynamicLibrary.process()` on iOS — strictly outside `packages/core/*` and `libnve_runtime` per `[INV:module-and-host-boundaries]`) exporting `nve_<cap>_os_host_ops_create()` / `destroy()`. `NveDirectOsModules` opens it via `dart:ffi` and registers the native `NveMod<Cap>HostOps*` **directly** onto `libnve_runtime`:
  - Eliminates the `Rust → Dart NativeCallable (UI-isolate-only) → MethodChannel → OS` double-hop.
  - Unlocks thread-safe background calls & `nve pair` inbound RPCs on Flutter, plus real Keychain/CredMan/SecretService, sync clipboard, native file pickers, and haptics.
  - Keeps pure-Dart `Flutter*Adapter`s strictly as fallback when no native bundle is loaded (headless Dart VM tests, Flutter Web, or Android `Context`-dependent leaves if not natively attached).

---

## 2. Classification Matrix (Entire Project)

### Tier A — Pure OS Services (1 leaf per OS; ZERO `gtk/` or `qt/` leaves)

| Module | Canonical Leaves | Deleted / Retired Duplicates |
| :--- | :--- | :--- |
| `secure-store` | `apple/` (Keychain), `windows/` (CredMan), `linux/` (GIO `org.freedesktop.secrets`), `android/` (`AndroidKeyStore`), `web/` (`Unsupported`) | Rust `macos_keychain.rs` + Win32 `native.rs`, Swift Keychain copy, `qt/NveSecureStoreQt.cpp` Keychain copy, `gtk/` wrapper (promoted to `linux/` → gives `skia-shell` Linux real Keyring) |
| `haptics` | `apple/` (AppKit/UIKit), `android/` (`VibratorManager`), `web/` (`navigator.vibrate`), `Unsupported` on Linux/Win | Rust `native.rs`, Swift copy, `qt/NveHapticsQt*`, `gtk/NveHapticsGtk*`, `windows/NveHapticsWin*` stubs |
| `framework/i18n` | Already OS-differentiated (`apple_cf`, `wasm_intl`, `fallback`; future `win_icu` / `android_icu`) | None |

### Tier B — OS Core + Thin Host Handle or Linux Display-Server Exception

| Module | Canonical OS Leaves | Legitimate Toolkit / Host Exception |
| :--- | :--- | :--- |
| `clipboard` *(Phase 0 pilot)* | `apple/`, `windows/`, `android/`, `web/`, `linux/` (`winit` Wayland/X11) | Linux-only `GdkClipboard` (`gtk-shell`) & `QClipboard` (`qt-shell`) — avoids Wayland `wl_data_device` DnD/serial clashes and main-thread self-paste deadlock with `GtkEntry`/`QLineEdit` |
| `filesystem` | `apple/` (paths + `NSOpenPanel`/`NSSavePanel`/`UIDocumentPickerViewController` with optional parent window/VC), `windows/` (`SHGetKnownFolderPath` + `IFileDialog` with optional `HWND`), `linux/` (XDG + `org.freedesktop.portal.FileChooser`), `android/` (SAF `Activity`), `web/` | Optional Linux `GtkFileDialog`/`QFileDialog` parented fallback only if portal unavailable; gives `skia-shell` native macOS/Windows/Linux pickers for free |
| `linking` | `apple/` (outgoing + shared `IncomingUrls` + macOS `kAEGetURL` hook for `skia-shell`), `windows/` (`ShellExecuteW`/`AssocQueryStringW` + inbound), `linux/` (GIO/`xdg-open` + inbound), `android/` (already unified `NveLinkingAndroid` + `NativeLinkingHost`), `web/` | Thin host-lifecycle hooks feeding inbound URLs into the shared `IncomingUrls` core |
| `system-env` | `apple/` (AppKit/UIKit traits + observers), `windows/` (Registry/DWM/DPI/`WM_SETTINGCHANGE`), `linux/` (`org.freedesktop.portal.Settings` D-Bus + locale/scale), `android/`, `web/` | Thin Linux fallback to `GtkSettings` / `QStyleHints` only when portal is absent |
| `desktop-menu` | `apple/` (1 AppKit core serving `skia-shell`, `macos-shell`, `swiftui-kit`), `windows/` (1 Win32 core serving `skia-shell`, `windows-shell`), `linux/` (pure-GIO SNI D-Bus tray serving GTK + `skia-shell`), `web/` | Linux-only `gtk/` (`GMenu`/`GtkPopoverMenuBar`) and `qt/` (`QMenuBar`/`QMenu`/`QSystemTrayIcon`) for window-attached native menu bars |

### Tier C — Host-Level Shared OS Cores (`hosts/apple-common` ↔ `hosts/swiftui-kit`)

| Subsystem | Current Duplication | Target Shared `extern "C"` Apple Core |
| :--- | :--- | :--- |
| Image cache + decoder | `NveAppleImageCache.mm` + `Decoder.mm` (937 LOC) vs `NveImageCache.swift` + `Decoder.swift` + `Lru.swift` + `Clock.swift` (1,143 LOC) | One `NveAppleImageCore` returning `CGImageRef` + natural size + C callback (tracks `BACKLOG.md` Slice 1B follow-up) |
| CoreText layout & typography | `NveAppleTextLayout.mm` + `Support.mm` (~780 LOC) vs `NveCoreTextMeasurer.swift` + `NveTypography.swift` (872 LOC) | One `NveAppleTextCore` (`CTFramesetter` / `CTLine` measure + font resolution) |
| TextInput hints | `NveAppleTextInputHints.mm` (299 LOC) vs `NveTextInputHints.swift` (291 LOC) | One shared C-ABI helper mapping `TextInput` table flags to AppKit/UIKit traits |
| CoreGraphics DrawList & SVG | `NveAppleCanvasView.mm` + `SvgView.mm` (421 LOC) vs `NveDrawListRenderer.swift` + `NveSvgPictureRenderer.swift` (396 LOC) | One `NveAppleCgDrawCore` painting directly onto any `CGContextRef` |
| Native views (`blur`, `webview`, `video`, `camera`) | `packages/modules/*/apple/*.mm` vs `swiftui-kit/NveNativeViewRegistry.swift` (548 LOC, placeholder video) | SwiftUI wraps the single `packages/modules/*/apple/` `NSView`/`UIView` implementations via `NSViewRepresentable`/`UIViewRepresentable` |

### Explicitly Kept Toolkit / Renderer-Bound (Do NOT Force OS Unification)

- **`accessibility`**: UI toolkit owns the live a11y tree (`AccessKit`, UIA, `GtkAccessible`, `QAccessibleInterface`, `NSAccessibility`/`UIAccessibility`, `AccessibilityNodeInfo`, ARIA). Shared semantics stay in `nve-tables::semantics`.
- **`svg`, `canvas`, `motion`, `tv`**: Renderer-bound (`skia`, `web`, host 2D APIs), except sharing `CGContext` drawing within Apple above.

---

## 3. Phased Execution Plan

Each phase lands directly onto `main` after full verification before starting the next:

1. **Phase 0 — Layout + `clipboard` Pilot** (`499f6d2e0`, **Landed**):
   - Canonical Apple `.m` core + Windows `.c` core shared across Cargo, CMake, and SwiftPM; OS-first GTK/Qt routing; Linux Wayland/X11 for `skia-shell`; Android `hasText()` privacy fix; `write_text_async` + Web `cut` listener.
2. **Phase 1 — Pure OS Quick Wins (`haptics` + `secure-store`) + Flutter `dart:ffi` Native OS Bundle Foundation** (`feb4c1ec7`, **Landed**):
   - Collapsed 4× Apple Keychain, 2× Win32 CredMan, 4× Apple Haptics; promoted `gtk/NveSecureStoreGtk.cpp` → `linux/` (giving `skia-shell` Linux real Secret Service); deleted `gtk/` & `qt/` leaves for `haptics` and `secure-store`.
   - Introduced optional `libnve_os_modules` C-ABI target (built from `packages/modules/*/CMakeLists.txt`, strictly outside `packages/core/*`) and wired `hosts/flutter-plugin`'s `NveDirectOsModules` via `dart:ffi` for `clipboard`, `haptics`, and `secure-store` (with automatic pure-Dart fallback when unloaded).
3. **Phase 2 — `linking` + `system-env` + `dart:ffi` wiring** (`6303c655d`, **Landed**):
   - Collapsed 4× Apple / 2–3× Win32 / 3× Linux outgoing linking; unified Swift onto shared `IncomingUrls`; added macOS inbound URL hook for `skia-shell`.
   - Collapsed 3× Apple / 2× Win32 `system-env`; moved Linux `org.freedesktop.portal.Settings` out of `gtk/` → `linux/`.
   - Exposed both through `libnve_os_modules` for Flutter `dart:ffi`.
4. **Phase 3 — `filesystem` + `dart:ffi` wiring** (`d327626cd`, **Landed**):
   - Collapsed Apple & Win32 `filesystem` cores → **`skia-shell` gets real native macOS & Windows file pickers**.
   - Added `linux/` XDG paths + `org.freedesktop.portal.FileChooser`; exposed through `libnve_os_modules` for Flutter `dart:ffi`.
5. **Phase 4 — `desktop-menu` + Delete `host-services/{apple_objc.rs, win32_str.rs}`** (`cf8073a2f`, **Landed**):
   - Collapsed 3× Apple AppKit and 2× Win32; promoted pure-GIO SNI tray to `linux/` (giving `skia-shell` Linux SNI tray).
   - Deleted `packages/core/host-services/src/apple_objc.rs` and `win32_str.rs` completely (zero raw `objc_msgSend` transmutes left in workspace) and namespaced Apple core ObjC `@interface` classes under `*_RUST_BUILD`.
6. **Phase 5 — `hosts/apple-common` ↔ `hosts/swiftui-kit` Core Deduplication** (**Landed**):
   - **5A** (`b70076c77`): Extracted `NveAppleCore` (`hosts/apple-common/Package.swift`) with `NveAppleImageCore`, `NveAppleTextCore`, and `NveAppleTextInputHintsCore`.
   - **5B** (`72a10c84f`): Added `NveAppleCgDrawCore` (`DrawList` + `SvgPicture` over `CGContextRef`) and canonical pure-ObjC `Nve{Blur,WebView,Video}AppleCore` native views shared by `apple-common` and `swiftui-kit`.
7. **Phase 6 — OS-First CMake Routing, Scaffolding & Mechanical Invariants** (**Landed**):
   - Refactored `cxx/cmake/NveOsModules.cmake` (`nve_resolve_os_module_leaf_suffix`) to route declaratively by **OS first** (`APPLE`/`WIN32`/`LINUX`), removed all 5 dead Qt platform-duplication args (`QT_MAC_SOURCES`, `QT_MAC_FRAMEWORKS`, `QT_WIN_LIBS`, `QT_LINUX_GIO_DEFINE`, `QT_LINUX_GIO_SOURCES`) from `cxx/cmake/NveModuleCxx.cmake`, and wired `cxx/os-modules` (`libnve_os_modules` + `nve_os_modules_c_api_test`) as a first-class `os-modules` suite in `scripts/check-suites.sh`, `scripts/check-all.sh`, `scripts/land-check.sh`, and `scripts/tests/test_land_check.py`.
   - Updated `packages/tools/scaffold` (`nve new module <cap> --spec direct`) to emit OS-first module roots (`CMakeLists.txt` calling `nve_define_os_module`, ARC ObjC `apple/Sources/Nve<Pascal>AppleCore/` with `NVE_<UPPER>_APPLE_RUST_BUILD` namespacing, C11 `windows/` + `linux/` cores compiled by CMake + Cargo `build.rs`, zero `gtk/`/`qt/` boilerplate).
   - Added permanent mechanical guard [INV:os-module-single-source] in `packages/tools/arch-invariants/src/os_unification_guard.rs` (registered in `REPO_GUARDS` and verified by `os_unification_invariants`, `module_scaffold_roundtrip`, and `spec_registry_tests`).
