# `nativeview-webview` Standalone Showcase Examples

Interactive cross-platform showcases exercising [`nativeview-webview`](../README.md) across Desktop Skia, Web WASM, macOS & iOS Simulator SwiftUI, Android, and Flutter:

- **Control plane (`DirectWebViewClient` / `AppleWebViewHost` / `AndroidWebViewHost` / `NvWebViewHost`)**:
  - `capabilities`, `create_session` / `createSession`, `navigate` (`https://` and `about:blank`, plus blocked `javascript:alert(1)`, `file:///etc/passwd`, `data:text/html,...`, embedded NUL, CRLF, missing authority, and oversized URL rejections surfacing exact `InvalidArg` / `ModStatus.INVALID_ARG`),
  - `load_html` / `loadHtml` (offline interactive HTML document with zero network dependency), `go_back` / `goBack`, `go_forward` / `goForward`, `reload`, `stop_loading` / `stopLoading`, `set_allows_back_forward` / `setAllowsBackForward`, `navigation_state` / `navigationState`, `current_url` / `currentUrl`, `post_message` / `postMessage`, async `evaluate_script` / `evaluateScript` (with cancellation), and `close_session` / `closeSession`.
- **Declarative `nv.web_view` (`WebView`) surface**:
  - Live `session_id`, `scrollable`, and `initial_url` binding rendered as a sandboxed `<iframe>` on Web (`install_webview_web`), a mounted `WKWebView` via `NvWebViewHostView` on macOS and iOS SwiftUI, a mounted `android.webkit.WebView` via `AndroidWebViewHost` on Android SDK Views, and native platform views (`AppKitView` / `UiKitView` / `AndroidView` / `HtmlElementView`) over `FlutterWebViewChannelBackend` on Flutter.
- **Push events**:
  - Live `load_start` / `loadStart`, `load_end` / `loadEnd`, `error`, and `message` event decoding and logging.

Run `cargo xtask codegen abi` first on a fresh checkout so generated ABI and policy files exist for all targets:

```bash
cargo xtask codegen abi
```

## Desktop Skia (Rust)

Run the interactive Skia window (backed by `MemoryWebView` over Direct-FFI):

```bash
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml
```

Run headless smoke, screenshot capture, and native tests:

```bash
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml -- --headless-smoke
CARGO_TARGET_DIR=$PWD/target cargo run --manifest-path packages/modules/webview/example/Cargo.toml -- --screenshot /tmp/webview-showcase.png
CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/webview/example/Cargo.toml
```

## Web WASM (Rust)

Run browser verification and build the Web bundle:

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  CARGO_TARGET_DIR=$PWD/target cargo test --manifest-path packages/modules/webview/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser

wasm-pack build packages/modules/webview/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/webview/example/web/` with any static HTTP server and open `index.html`.

## Apple SwiftUI (macOS)

Standalone SwiftPM showcase in `packages/modules/webview/example/macos/` depending on `NativeViewWebViewApple` and `NativeViewWebViewSwiftUI`. Mounts a real `WKWebView` via `NvWebViewHostView`, loads an offline interactive HTML page with JS-to-native `postMessage` and native-to-JS `MessageEvent` round-trips, decodes wire push events (`loadStart`, `loadEnd`, `error`, `message`), and exercises URL-policy rejection probes without external network access.

```bash
swift run --package-path packages/modules/webview/example/macos WebViewShowcaseApp
swift build --package-path packages/modules/webview/example/macos -Xswiftc -warnings-as-errors
swift test --package-path packages/modules/webview/example/macos -Xswiftc -warnings-as-errors
```

## Apple iOS Simulator Showcase (`ios/`)

Standalone iOS Simulator `.app` bundle (`packages/modules/webview/example/ios/`) mounting the shared `ShowcaseKit` (`WebViewShowcaseView`) over `AppleWebViewHost` (`WKWebView`) and `NvWebViewHostView`. Launches directly into the offline interactive HTML document with JS-to-native `postMessage`, script evaluation, navigation controls, URL-policy rejection probes, and a live wire-decoded event log.

```bash
# Build NvWebViewShowcase.app for iOS Simulator (Swift 6, warnings as errors)
./packages/modules/webview/example/ios/build-simulator.sh

# Install and launch on a booted iOS Simulator
xcrun simctl install booted packages/modules/webview/example/ios/build/NvWebViewShowcase.app
xcrun simctl launch booted io.github.nativeview.webview-showcase
```

## Android

Standalone Android SDK Views application in `packages/modules/webview/example/android/` depending on `nativeview-webview-android` and `nativeview-host-java` with zero AndroidX dependencies in `main`. Embeds a real `android.webkit.WebView` managed by `AndroidWebViewHost`, exercises session create/close, offline `loadHtml` documents, safe URL presets, back/forward/reload/stop controls, JavaScript/DOM storage/custom User-Agent/scrollable settings, `postMessage`, async `evaluateScript` + cancellation, `capabilities`, and single-source `NvWebviewPolicy` rejection probes (`ModStatus.INVALID_ARG`):

```bash
./gradlew -p packages/modules/webview/example/android testDebugUnitTest assembleDebug --no-daemon
./scripts/test-android.sh :nativeview-webview-example-android:testDebugUnitTest :nativeview-webview-example-android:assembleDebug
```

## Flutter

Standalone Flutter showcase in `packages/modules/webview/example/flutter/` depending on `nativeview_webview_flutter` and `nativeview_webview_dart`. Switch between `Native Plugin` (`FlutterWebViewChannelBackend` + native platform view) and `In-Memory` (`InMemoryWebViewBackend`) in the app bar. Because the repository omits generated Flutter platform runner scaffolding, run `flutter create --platforms=macos .` (or your target platform) once locally before `flutter run`:

```bash
cd packages/modules/webview/example/flutter
flutter pub get
flutter analyze
flutter test
flutter create --platforms=macos .
flutter run -d macos
```
