# `nativeview-companion`

Companion Shell framework crate for Native View Engine:

> **Rust-only crate:** `nativeview-companion` is the Rust application state machine, `view!` / `nativeview-ui` launcher and Dev Sheet UI, and shell-specific C ABI for Native View Companion host shells. It does not ship standalone Swift, Kotlin, Dart, C++, or TypeScript client SDKs. To embed Native View surfaces or call capability modules from foreign languages, see [Language SDKs](https://nativeview.org/docs/sdks) and [Live Pairing](https://nativeview.org/docs/interop/live-pairing).

- **Canonical URI Router (`uri`)**: Parses `nv://open?url=...`, `nv://pair?...`, `nv://home`, and `https://...` Universal/App Links with strict percent-decoding, `userinfo@` rejection, and local-dev loopback gating.
- **Controller (`controller`)**: Manages active Companion mode (`Launcher`, `WasmGuest`, `PairSession`, `ErrorRecovery`), atomic `SurfaceRuntime` switching, binary `nativeview-storage` persistence (`nativeview-codec`, zero `serde_json`), per-origin permissions & storage inspection, and lock-free `DevSheetSnapshot` telemetry.
- **Launcher & Dev Sheet UI (`ui`)**: Declarative `nativeview-view` (`view!`) + `nativeview-ui` apps for the Companion Home screen (URL/Pair bar, QR scanner over `nativeview-camera` + `nativeview-haptics`, Featured Showcase, Recent Apps & Dev Sessions, Permissions & Storage Inspector) and the host-isolated secondary-surface Dev Sheet.
- **C ABI (`c_api`, `include/nv/companion/api.h`)**: Panic-contained `nv_companion_*` entry points for native OS Companion shells, linked together with `nv_runtime_get_interface` in `packages/framework/companion/runtime`.
- **Apple Host Glue (`apple/`, `include/nv/companion/apple/bridge.h`)**: Objective-C++ & CMake bridge for macOS AppKit and iOS UIKit (lifecycle, deep-link / Universal Link routing, frame polling, macOS `Cmd+Shift+K` + `Companion` menu + `NSPanel` Dev Sheet, and iOS shake gesture + `UISheetPresentationController` Dev Sheet), enabled on `hosts/macos-shell` and `hosts/ios-shell` via `-DNV_ENABLE_COMPANION=ON`.
