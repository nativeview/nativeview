# `nativeview-secure-store` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-secure-store` across Desktop Skia, Apple SwiftUI (macOS & iOS Simulator `Security.framework` Keychain), Android (`AndroidKeyStore` AES-256-GCM), Linux GTK4 + GIO (`org.freedesktop.secrets`), and Flutter:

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

## Apple iOS Simulator (`ios/`)

Standalone iOS Simulator `.app` bundle in `packages/modules/secure-store/example/ios/` mounting the shared `ShowcaseKit` (`SecureStoreShowcaseView`) over `AppleSecureStoreHost` (`Security.framework` Keychain) and `In-Memory Preview`. `build-simulator.sh` ad-hoc signs the Simulator bundle with `entitlements.plist` (`application-identifier` and `keychain-access-groups`) to configure Keychain entitlements for Simulator testing (live iOS Simulator `securityd` verification remains pending healthy `CoreSimulatorService`). Any Keychain errors are surfaced in the UI, and `In-Memory Preview` remains available for local testing.

```bash
# Build NvSecureStoreShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/secure-store/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/secure-store/example/ios/build/NvSecureStoreShowcase.app
xcrun simctl launch booted io.github.nativeview.secure-store-showcase
```

## Android

Standalone Gradle Android application in `packages/modules/secure-store/example/android/` depending on `nativeview-secure-store-android` (`AndroidSecureStoreHost`) with pure `android.app.Activity` / Android SDK Views (zero AndroidX in `main` source). Supports switching between `AndroidKeyStore` (hardware-backed, honestly returning `UNSUPPORTED` when absent) and an injectable `EphemeralAesKeyProvider` exercising the real AES-256-GCM + per-key AAD + atomic file persistence path, preset UTF-8/binary secrets, UTF-8 + hex readback, entry counts, and strict `INVALID_ARG` validation probes.

Run Robolectric unit tests and assemble the debug APK (requires JDK 17+ and Android SDK 36):

```bash
JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home" \
ANDROID_HOME="$HOME/Library/Android/sdk" \
./gradlew -p packages/modules/secure-store/example/android testDebugUnitTest assembleDebug --no-daemon --console=plain
```

## Linux GTK4 + GIO (`linux/`)

Standalone CMake C++20/C11 GTK4 showcase (`packages/modules/secure-store/example/linux/`) wired directly to `nv::secure_store_linux::LinuxSecureStoreHost` (`org.freedesktop.secrets` over GIO GDBus, with zero plaintext fallback).

```bash
cmake -S packages/modules/secure-store/example/linux -B packages/modules/secure-store/example/linux/build
cmake --build packages/modules/secure-store/example/linux/build
ctest --test-dir packages/modules/secure-store/example/linux/build --output-on-failure
packages/modules/secure-store/example/linux/build/secure_store_linux_showcase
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
