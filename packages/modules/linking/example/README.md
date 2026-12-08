# `nativeview-linking` Standalone Showcase Examples

Interactive cross-platform showcases exercising `nativeview-linking` across Desktop Skia, Web WASM, Apple SwiftUI (macOS), Android, and Flutter:

- Probing handler availability (`can_open_url` / `canOpenUrl`) and opening preset or custom URLs (`https://`, `mailto:`, `nvdemo://`, `nv://`),
- Enforcing single-source URL validation and `NvDeepLinkPolicy` limits (8 KiB max URL length, 16-entry bounded deep-link queue, RFC 3986 scheme rules, control/NUL byte rejection, and blocked dangerous schemes such as `javascript:`, `file:`, and `data:`),
- Simulating launch URLs (`initialUrl`), surface-targeted vs broadcast inbound deep links, `url_received` wake-ups, single-step draining (`take_pending_url` / `takePendingUrl`), full queue polling (`pollDeepLinks`), and `discardSurface`,
- Live `nv.link` (`Link`) table anchor rendering on Web (`LinkWebSystem`).

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (pure-spec Direct-FFI preview backed by `MemoryLinking`; OS `NativeLinking` is supplied by host shells such as `hosts/skia-shell`):

```bash
cargo run --manifest-path packages/modules/linking/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
cargo run --manifest-path packages/modules/linking/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/linking/example/Cargo.toml -- --screenshot /tmp/linking-showcase.png
cargo test --manifest-path packages/modules/linking/example/Cargo.toml
```

## Web WASM (Rust)

Run live browser verification and build the Web bundle backed by `WebLinking` + `LinkWebSystem`:

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/linking/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

wasm-pack build packages/modules/linking/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/linking/example/web/` with any static HTTP server and open `index.html`.

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/linking/example/macos/` depending on `NativeViewLinkingApple`. Switch between `Apple NSWorkspace` (`AppleLinkingHost`) and `In-Memory Driver` (`InMemoryLinkingHost`) in the header segmented control; `swift test` verifies both drivers without launching external browsers or triggering modal LaunchServices alerts.

```bash
swift run --package-path packages/modules/linking/example/macos LinkingShowcaseApp
swift build --package-path packages/modules/linking/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/linking/example/macos -Xswiftc -warnings-as-errors
```

## Android (`android/`)

Standalone Android application in `packages/modules/linking/example/android/` depending on `nativeview-linking-android` (`ActivityLinking`, `NativeLinkingHost`, `UrlValidator`, generated `NvDeepLinkPolicy`) and `nativeview-host-java`. Declares `<queries>` and `ACTION_VIEW`/`BROWSABLE` intent filters for `nvdemo://` and `nv://` so deep links route directly into `ShowcaseActivity.onCreate` / `onNewIntent`.

```bash
# Run Robolectric unit tests and assemble the debug APK
./gradlew -p packages/modules/linking/example/android testDebugUnitTest assembleDebug --no-daemon

# Install on an Android emulator or device and deliver a live deep link
adb install -r packages/modules/linking/example/android/build/outputs/apk/debug/nativeview-linking-example-android-debug.apk
adb shell am start -a android.intent.action.VIEW -d "nvdemo://docs/getting-started"
```

## Flutter

Standalone Flutter showcase in `packages/modules/linking/example/flutter/` depending on `nativeview_linking_dart/web.dart` (`LinkingPlatformAdapter`, `PendingUrlQueue`, `validateLinkingUrl`, `NvDeepLinkPolicy`; zero `dart:ffi`). There is no OS Flutter plugin for `linking` yet, so the showcase runs against `InMemoryLinkingAdapter` and `UnsupportedLinkingAdapter` via the header driver toggle.

Generated Flutter platform runner directories (`macos/`, `ios/`, `android/`, `linux/`, `windows/`, `web/`) are intentionally omitted from git. To analyze and run widget tests:

```bash
cd packages/modules/linking/example/flutter
flutter pub get
flutter analyze
flutter test
```

To launch the interactive Flutter app on a platform (for example macOS), generate the local platform runner scaffolding once inside `packages/modules/linking/example/flutter/` before running `flutter run`:

```bash
cd packages/modules/linking/example/flutter
flutter create --platforms=macos .
flutter run -d macos
```
