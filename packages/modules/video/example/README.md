# `nativeview-video` Standalone Showcase Examples

Interactive cross-platform showcases exercising [`nativeview-video`](../README.md) across Desktop Skia, Web WASM, Apple macOS SwiftUI, Apple iOS Simulator SwiftUI, Android, and Flutter:

- **Control plane (`DirectVideoClient`, `AppleVideoHost`, `AndroidVideoHost`, `NvVideoPlatformBackend`)**:
  - `capabilities`, `create_session` / `createSession`, `set_source` / `setSource`, `play`, `pause`, `seek_ms` / `seekMs`, `set_volume` / `setVolume`, `set_muted` / `setMuted`, `set_looping` / `setLooping`, `set_playback_rate` / `setPlaybackRate` (`0.5x`, `1.0x`, `1.5x`, `2.0x`), `playback_state` / `playbackState` snapshot readout, and `close_session` / `closeSession`.
- **Single-source validation & rejection probes**:
  - Safe `https://`, `http://`, and `file://` media URIs alongside blocked schemes (`javascript:`, `data:`), missing authority, embedded NUL, invalid playback rates (`0.0`, `-1.0`), and non-finite volume (`NaN`), surfacing structured `InvalidArg` errors without disturbing the active session.
- **Declarative `nv.video_player` (`VideoPlayer`) presentation & push events**:
  - Resize mode (`contain`, `cover`, `fill`) and `controls` presentation switching, plus live wire-decoded `ready`, `stateChanged`, `progress`, `ended`, and `error` events.

Run `cargo xtask codegen abi` once on a fresh checkout so generated ABI, table, and policy files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (pure-spec `MemoryVideo` over Direct-FFI):

```bash
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml
```

Run headless CPU-Skia smoke, PNG screenshot capture, and native unit/SSR/Skia tests:

```bash
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml -- --headless-smoke
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/video/example/Cargo.toml -- --screenshot /tmp/video-showcase.png
CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/video/example/Cargo.toml
```

## Web WASM (Rust)

Run live browser verification and build the Web bundle backed by `VideoWebSystem` (`<video playsinline>`):

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/video/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

wasm-pack build packages/modules/video/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/video/example/web/` with any static HTTP server and open `index.html`.

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/video/example/macos/` depending on `NativeViewVideoApple` and `NativeViewVideoAppleCore`. Switch between `Apple AVPlayer` (`AppleVideoHost` + `NvAppleVideoPlayerView` `AVPlayerLayer`) and `In-Memory Driver` (`InMemoryVideoHost`) in the header segmented control; `swift test` runs offline and verifies both drivers and wire-decoded events.

```bash
swift run --package-path packages/modules/video/example/macos VideoShowcaseApp
swift build --package-path packages/modules/video/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/video/example/macos -Xswiftc -warnings-as-errors
```

## Apple SwiftUI (iOS Simulator)

Standalone iOS Simulator `.app` bundle in `packages/modules/video/example/ios/` reusing `ShowcaseKit` and `NativeViewVideoApple` (`AppleVideoHost` + `NvAppleVideoPlayerView` `UIViewRepresentable` `AVPlayerLayer` alongside `InMemoryVideoHost`).

```bash
./packages/modules/video/example/ios/build-simulator.sh
```

Bundle output: `packages/modules/video/example/ios/build/NvVideoShowcase.app` (`io.github.nativeview.video-showcase`).

## Android

Standalone Android SDK Views application in `packages/modules/video/example/android/` depending on `nativeview-video-android` and `nativeview-host-java` with zero AndroidX dependencies in `main`. Embeds `VideoPlayerContainerView` (`SurfaceView` + `SurfaceSizing`) bound to `AndroidVideoHost`, switches between `Offline Driver` (`OfflineMediaBackend`) and `Android MediaPlayer` (`AndroidMediaBackend`), exercises session create/close, source presets, play/pause/seek, playback rates (`0.5x`, `1.0x`, `1.5x`, `2.0x`), volume/mute/loop/background-audio toggles, `VideoResizeMode` (`contain`, `cover`, `fill`), `capabilities`, `VideoEventSink` callbacks, and single-source `NvVideoPolicy` / `UriPolicy` rejection probes (`ModStatus.INVALID_ARG`):

```bash
./gradlew -p packages/modules/video/example/android testDebugUnitTest assembleDebug --no-daemon
./scripts/test-android.sh :nativeview-video-example-android:testDebugUnitTest :nativeview-video-example-android:assembleDebug
```

Debug APK output: `packages/modules/video/example/android/build/outputs/apk/debug/nativeview-video-example-android-debug.apk`.

## Flutter

Standalone Flutter showcase in `packages/modules/video/example/flutter/` depending on `nativeview_video_dart` (`package:nativeview_video_dart/web.dart` — zero `dart:ffi` so it stays Flutter Web compatible). Switch between `In-Memory Driver` (`InMemoryVideoBackend`) and `Flutter Channel` (`MethodChannel`) in the header toggle.

Generated Flutter platform runner directories (`macos/`, `ios/`, `android/`, `linux/`, `windows/`, `web/`) are omitted from git. To analyze and run widget tests:

```bash
cd packages/modules/video/example/flutter
flutter pub get
flutter analyze
flutter test
```

To launch the interactive Flutter app on a platform (for example macOS), generate the local platform runner scaffolding once inside `packages/modules/video/example/flutter/` before running `flutter run`:

```bash
cd packages/modules/video/example/flutter
flutter create --platforms=macos .
flutter run -d macos
```
