# `nativeview-updater`

Standalone Direct-FFI self-update and signed WASM/asset OTA capability module for Native View Engine.

## Features

- `ota` (default): Signed Ed25519 WASM + `NVAM0001` asset OTA manifests, store-compliance binary scanner, atomic A/B slot manager with automatic crash rollback and bounded blacklist ring, live hot-swap coordinator, and C boot-resolution entry points (`nv_updater_boot_resolve_slot`, `nv_updater_mark_healthy`).
- `native` (default): Deterministic `InstallOrigin` detection, `.nvdelta` (`NVDELTA1`) zstd binary delta applier, detached desktop bundle swapper with crash-rollback markers, and C platform-bridge vtable.
- `direct-apk` (opt-in): Android direct APK sideloading capability; off by default.
- `cdylib`: Loadable per-module `cdylib`/WASM exports.
- `devtools`: Optional updater diagnostics hooks.
