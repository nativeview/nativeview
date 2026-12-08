# `nativeview-secure-store` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-secure-store` across Desktop Skia, macOS SwiftUI (`Security.framework` Keychain), and Flutter:

- Storing, reading (masked/revealed), overwriting, and deleting both UTF-8 text and arbitrary binary payloads (including embedded `0x00` bytes),
- Key validation rejecting empty and embedded-NUL `(service, account)` pairs with `InvalidArg`,
- Honest `Unsupported` behavior when no OS keychain/keystore backend is bound (zero plaintext fallback).

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI bindings exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (backed by `MemorySecureStore` over Direct-FFI without touching your OS Keychain):

```bash
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/secure-store/example/Cargo.toml -- --screenshot /tmp/secure-store.png
cargo test --manifest-path packages/modules/secure-store/example/Cargo.toml
```

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/secure-store/example/macos/` depending on `NativeViewSecureStoreApple` (`AppleSecureStoreHost`). Toggle between `macOS Keychain` and `In-Memory Preview` in the header control; `swift test` verifies CRUD against the in-memory driver and key-validation probes against both drivers without writing to your login Keychain.

```bash
swift build --package-path packages/modules/secure-store/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/secure-store/example/macos -Xswiftc -warnings-as-errors
swift run --package-path packages/modules/secure-store/example/macos SecureStoreShowcaseApp
```

## Flutter

Standalone Flutter showcase in `packages/modules/secure-store/example/flutter/` using `nativeview_secure_store_dart/web.dart` (`validateSecureStoreKey`, `InMemorySecureStoreBackend`, and `UnsupportedSecureStoreBackend`). Because the repository omits generated Flutter platform runner scaffolding, run `flutter create --platforms=macos .` (or your target platform) once locally before `flutter run`:

```bash
cd packages/modules/secure-store/example/flutter
flutter pub get
flutter analyze
flutter test
flutter create --platforms=macos .
flutter run -d macos
```
