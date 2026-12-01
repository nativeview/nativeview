# Project-Wide OS Unification Plan (`native-view-engine`)

> **Status:** Approved (2026-12-01) — Scope: **entire project** (all 7 Direct-FFI OS modules + `dart:ffi` native OS-ops binding in `hosts/flutter-plugin` + `hosts/apple-common` ↔ `hosts/swiftui-kit` core deduplication + CMake/scaffold/arch-invariant guards).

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

1. **Phase 0 — Layout + `clipboard` Pilot**:
   - Canonical Apple `.m` core + Windows `.c` core shared across Cargo, CMake, and SwiftPM; OS-first GTK/Qt routing; Linux Wayland/X11 for `skia-shell`; Android `hasText()` privacy fix; `write_text_async` + Web `cut` listener.
2. **Phase 1 — Pure OS Quick Wins (`haptics` + `secure-store`) + Flutter `dart:ffi` Native OS Bundle Foundation**:
   - Collapse 4× Apple Keychain, 2× Win32 CredMan, 4× Apple Haptics; promote `gtk/NveSecureStoreGtk.cpp` → `linux/` (giving `skia-shell` Linux real Secret Service); delete `gtk/` & `qt/` leaves for `haptics` and `secure-store`.
   - Introduce the optional `libnve_os_modules` C-ABI target (built from `packages/modules/*/CMakeLists.txt`, strictly outside `packages/core/*`) and wire `hosts/flutter-plugin`'s `NveDirectOsModules` via `dart:ffi` for `clipboard`, `haptics`, and `secure-store` (with automatic pure-Dart fallback when unloaded).
3. **Phase 2 — `linking` + `system-env` + `dart:ffi` wiring**:
   - Collapse 4× Apple / 2–3× Win32 / 3× Linux outgoing linking; unify Swift onto shared `IncomingUrls`; add macOS inbound URL hook for `skia-shell`.
   - Collapse 3× Apple / 2× Win32 `system-env`; move Linux `org.freedesktop.portal.Settings` out of `gtk/` → `linux/`.
   - Expose both through `libnve_os_modules` for Flutter `dart:ffi`.
4. **Phase 3 — `filesystem` + `dart:ffi` wiring**:
   - Collapse Apple & Win32 `filesystem` cores → **`skia-shell` gets real native macOS & Windows file pickers**.
   - Add `linux/` XDG paths + `org.freedesktop.portal.FileChooser`; expose through `libnve_os_modules` for Flutter `dart:ffi`.
5. **Phase 4 — `desktop-menu` + Delete `host-services/{apple_objc.rs, win32_str.rs}`**:
   - Collapse 3× Apple AppKit (`2,933 → ~800 LOC`) and 2× Win32 (`2,756 → ~900 LOC`); promote pure-GIO SNI tray to `linux/` (giving `skia-shell` Linux SNI tray).
   - Delete `packages/core/host-services/src/apple_objc.rs` and `win32_str.rs` completely (zero raw `objc_msgSend` transmutes left in workspace).
6. **Phase 5 — `hosts/apple-common` ↔ `hosts/swiftui-kit` Core Deduplication**:
   - Extract shared `extern "C"` Apple package (compiled by both SwiftPM and CMake):
     - **5A**: `NveAppleImageCore` (ImageCache + ImageDecoder + LRU).
     - **5B**: `NveAppleTextCore` + `NveAppleTextInputHintsCore`.
     - **5C**: `NveAppleCgDrawCore` (`DrawList` + `SvgPicture` over `CGContextRef`) + SwiftUI wrappers over `packages/modules/{blur,webview,video,camera}/apple/`.
7. **Phase 6 — OS-First CMake Routing, Scaffolding & Mechanical Invariants**:
   - Refactor `cxx/cmake/NveOsModules.cmake` + `NveModuleCxx.cmake` to route by **OS first** (`APPLE`/`WIN32`/`LINUX`), reserving `gtk`/`qt` targets strictly for Linux display-coupled leaves.
   - Update `packages/tools/scaffold` (`nve new module --spec direct`) templates to generate OS-first cores.
   - Add `[INV:os-module-single-source]` in `packages/tools/arch-invariants` banning:
     - `gtk/` or `qt/` leaves in Pure-OS modules (`secure-store`, `haptics`),
     - `#if defined(__APPLE__)` / `#if defined(_WIN32)` OS-API implementations inside `gtk/` or `qt/` leaves,
     - raw `objc_msgSend` or duplicate Win32 `#[link(name = "user32" | "advapi32" | "shell32")]` in `packages/modules/*/src/`.
   - Full verification matrix: macOS, Linux CI, Windows MSVC (`samuel-pc`), iOS Sim, Android/Compose, Flutter, Web.
