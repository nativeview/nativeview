# `nativeview-storage` Standalone Showcase Example

Interactive cross-platform showcase exercising `nativeview-storage` (`StorageBackend` — crash-safe pure-Rust append-only WAL `NativeStorage` on Skia desktop, `BrowserStorage` over `window.localStorage` on Web/WASM, and `MemoryStorage` in headless tests):

- Scoped key-value persistence (`open`, `put`, `get`, `delete`, `scan_prefix`, atomic `commit_batch`, and WAL `compact`),
- Preset UTF-8 string keys (`theme_pref`, `draft_note`) and binary 4-byte little-endian `u32` counter (`counter_bytes`),
- Live key-count badge, sorted key listing, per-key inspector readout, reload, delete, compact, and namespace clear,
- Persistence verified across fresh app restarts (on-disk WAL recovery on desktop, `window.localStorage` unmount/remount in live headless Chrome).

## Run Desktop Skia Window (`NativeStorage` WAL)

```bash
cargo run --manifest-path packages/modules/storage/example/Cargo.toml
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --data-dir /tmp/nv-storage-demo
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --screenshot /tmp/storage-showcase.png
```

## Run Native Headless & Skia Verification

```bash
cargo test --manifest-path packages/modules/storage/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/storage/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/storage/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/storage/example/web/` with any static HTTP server and open `index.html`.

## C++20 Host Showcase (`cxx/`)

Standalone CMake C++20 showcase in `packages/modules/storage/example/cxx/` calling the generated `nv::hybrid::StorageDirectClient` and `nv::hybrid::StorageBatch` (`nv/storage/StorageHybridSpec.generated.hpp`) against a minimal Direct-FFI `cdylib` (`ffi/`) backed by `DirectStorageEngine`.

Run `cargo xtask codegen abi` first on a fresh checkout so `StorageHybridSpec.generated.hpp` exists, then build and test:

```bash
cargo xtask codegen abi
cmake -S packages/modules/storage/example/cxx -B packages/modules/storage/example/cxx/build
cmake --build packages/modules/storage/example/cxx/build
ctest --test-dir packages/modules/storage/example/cxx/build --output-on-failure

# Run interactive CLI (in-memory or with on-disk WAL persistence)
./packages/modules/storage/example/cxx/build/storage_cxx_showcase
./packages/modules/storage/example/cxx/build/storage_cxx_showcase --data-dir /tmp/nv-storage-cxx-demo
```

## macOS SwiftUI Showcase (`macos/`)

Standalone Swift 6 macOS SwiftUI showcase in `packages/modules/storage/example/macos/` wired to `NativeViewStorageApple` (`AppleStorageHost` backed by an isolated `UserDefaults(suiteName:)` domain and `AppleFileStorageHost` backed by atomic files in a dedicated directory).

Run `cargo xtask codegen abi` first on a fresh checkout so `StorageHybridSpec.generated.swift` and `StorageHybridAbi.generated.h` exist, then test, build, and run:

```bash
cargo xtask codegen abi
swift test --package-path packages/modules/storage -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/storage/example/macos -Xswiftc -warnings-as-errors
swift build --package-path packages/modules/storage/example/macos -Xswiftc -warnings-as-errors
swift run --package-path packages/modules/storage/example/macos StorageShowcaseApp
```

## Android Showcase (`android/`)

Standalone Android SDK (`android.app.Activity`) showcase in `packages/modules/storage/example/android/` wired to `AndroidStorageHost` (`packages/modules/storage/android`, backed by `SharedPreferences` with deterministic hex key scoping and base64 binary envelopes).

Run `cargo xtask codegen abi` first on a fresh checkout so `StorageHybridSpec.generated.kt` exists, then run the Robolectric JVM unit test suites:

```bash
cargo xtask codegen abi
./scripts/test-android.sh :nativeview-storage-android:testDebugUnitTest :nativeview-storage-example-android:testDebugUnitTest --no-daemon
```

## Flutter Showcase (`flutter/`)

Standalone Flutter showcase in `packages/modules/storage/example/flutter/` wired to `nativeview_storage_dart` (`packages/modules/storage/dart`), exercising `StorageDirectClient` and coalesced atomic `StorageBatch` directly against `libnv_storage_cxx_example` via `dart:ffi` (with `InMemoryStorageStore` fallback when `NV_STORAGE_DYLIB` is unset).

```bash
cargo xtask codegen abi
cargo build --manifest-path packages/modules/storage/example/cxx/ffi/Cargo.toml
DYLIB="$PWD/packages/modules/storage/example/cxx/ffi/target/debug/libnv_storage_cxx_example.dylib"
(cd packages/modules/storage/dart && dart analyze && NV_STORAGE_DYLIB="$DYLIB" dart test)
(cd packages/modules/storage/example/flutter && flutter pub get && flutter analyze && NV_STORAGE_DYLIB="$DYLIB" flutter test)
```
