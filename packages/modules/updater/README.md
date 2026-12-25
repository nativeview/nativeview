# `nativeview-updater`

Standalone Direct-FFI self-update and signed WASM/asset OTA capability module for Native View Engine.

## Features

- `ota` (default): Signed Ed25519 WASM + `NVAM0001` asset OTA manifests, store-compliance binary scanner, atomic A/B slot manager with automatic crash rollback and bounded blacklist ring, live hot-swap coordinator, and C boot-resolution entry points (`nv_updater_boot_resolve_slot`, `nv_updater_mark_healthy`).
- `native` (default): Deterministic `InstallOrigin` detection, `.nvdelta` (`NVDELTA1`) zstd binary delta applier, detached desktop bundle swapper with crash-rollback markers, and C platform-bridge vtable.
- `direct-apk` (opt-in): Android direct APK sideloading capability; off by default.
- `cdylib`: Loadable per-module `cdylib`/WASM exports.
- `devtools`: Optional updater diagnostics hooks.

## Platform Leaves & SDK Bindings

- `apple/`: macOS & iOS Swift/ObjC++ host bridge (`StoreKit` / `itms-apps://` / `macappstore://`, TestFlight/MAS/Homebrew/App Translocation detection, optional `NvSparkleAdapter` SPI).
- `android/`: Google Play In-App Updates (`AppUpdateManager` Flexible & Immediate, progress bridge, `getInstallSourceInfo` origin detection; zero sideload permissions).
- `android-direct/`: Strictly opt-in Gradle module (`PackageInstaller.Session` + `FileProvider` + `canRequestPackageInstalls`) for `distribution = "direct"` sideload apps.
- `windows/`: C++20/WinRT leaf (`GetCurrentPackageFullName`, `StoreContext` / MSIX `PackageManager`, Authenticode `WinVerifyTrust`).
- `linux/`: Thin C++ registration shim delegating Flatpak/Snap/AppImage/dpkg/rpm detection and atomic swap to Rust.
- `web/` & `js/`: Service Worker update host (`NV_SKIP_WAITING`, `controllerchange`, `sw-manifest.json` ETag polling, live `NVAM0001` asset refresh) and `@nativeview/updater` TypeScript bindings.
- `dart/`: `nativeview_updater` Dart/Flutter bindings (`UpdaterClient` streams + conditional Flutter Web `dart.library.js_interop` SW updater).
- `cxx/`: Single-source C11 policy header (`nv/updater/policy.h`) and thin C++20 host boot helper (`nv/updater/host.hpp`).
